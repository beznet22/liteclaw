# Automation/Code Execution — Sandboxed Python with Programmatic Tool Calls

> **Status**: Implementation-ready. Phase 1 ABI. See `docs/progress-tracker.md` for status.
>
> **Parent feature**: [`docs/features/automation/overview.md`](../../features/automation/overview.md) (when that lands per `docs/build-plan.md` §3).
>
> **Kernel ABI**: `crates/api/src/code_execution.rs` (lands with this spec).

---

## 1. Purpose

Code execution lets the agent write a Python script that calls other
Liteclaw tools programmatically. Without it, a workflow of 5 dependent
tool calls costs 5 sequential LLM turns (each round-tripping through the
model with the full conversation history). With `execute_code`, the
model writes one script that drives all 5 calls in a single turn, and
only the script's `print()` output is returned to the model — the
intermediate tool results never enter the context window.

The default sandbox is subprocess-isolated CPython with a curated set of
Liteclaw tools exposed as Python functions over a sidecar JSON-RPC
channel. By default, `delegate_task` is blocked (no recursion); shell
access is gated by the host's `Sandbox` implementation
(`zeroclaw-runtime/src/security/traits.rs:22-52`).

This is the Liteclaw port of Hermes's `execute_code` tool
(`hermes-agent/website/docs/user-guide/features/code-execution.md:7-29`,
`hermes-agent/tools/code_execution_tool.py:1066`) adapted to the
subprocess RPC model documented in
`my_research/code-execution-python-rpc.md:32-45`.

---

## 2. Source of Truth

Every claim in this spec is grounded in a `file:line` citation per
`docs/code-standards.md` §5.3.

| Source | Lines | What we cite |
|--------|-------|--------------|
| `crates/api/src/code_execution.rs` (lands) | — | The four traits in §3 |
| `zeroclaw-runtime/src/tools/shell.rs` | 1-1182 | The simpler alternative (subprocess shell + `Sandbox` wrap + env scrub + timeout + 1MB cap) |
| `zeroclaw-runtime/src/tools/shell.rs` | 11-13, 18-54, 59-82, 312-327, 369-413, 374-389 | `MAX_OUTPUT_BYTES`, `ChildGroupGuard` SIGKILL-on-drop, `SAFE_ENV_VARS`, `env_clear()`, timeout path, stdout truncation |
| `zeroclaw-runtime/src/tools/shell.rs` | 99-138, 222-415, 558-565 | Constructor pattern, full `Tool` impl, exit-code propagation |
| `zeroclaw-runtime/src/security/traits.rs` | 19-21, 22-52, 60-80 | `Send + Sync` requirement, the `Sandbox` trait, `NoopSandbox` default |
| `zeroclaw-runtime/src/security/mod.rs` | 22-48 | Sandbox backends (bubblewrap, docker, firejail, landlock, seatbelt) |
| `zeroclaw-runtime/src/agent/loop_.rs` | 380-427 | `scrub_credentials` regex used in step 8 |
| `hermes-agent/website/docs/user-guide/features/code-execution.md` | 7-29, 129-156, 160-176, 188-197, 294-296 | UX, modes, resource limits, error surface, platform support |
| `hermes-agent/toolsets.py` | 59 | `execute_code` in `_HERMES_CORE_TOOLS` — we invert (opt-in, not default) |
| `hermes-agent/tools/delegate_tool.py` | 45-53 | `DELEGATE_BLOCKED_TOOLS` — the canonical block list |
| `hermes-agent/tools/code_execution_tool.py` | 1066-1100, 1066-1452, 1609-1670, 1822-1825 | The Hermes orchestrator we replace; the fresh-env-per-call rationale; interpreter resolution; registration |
| `my_research/code-execution-python-rpc.md` | 32-45, 55-122, 145-178, 215-263, 280-284 | The 5-step flow, JSON-RPC protocol + error codes, `liteclaw_rpc.py` stub, security caps, opt-in registration |
| `docs/architecture.md` | 9, 117-280, 286-361, 347-360, 362-end | Library-not-platform rule, four kernel-ABI traits, `Runtime` builder, `CancellationToken`, agent loop |
| `docs/code-standards.md` | 117-141, 332-346, 369-393 | Object-safety rules, inline `file:line` rule, test categories |

---

## 3. Kernel ABI Surface

The four traits below land in `crates/api/src/code_execution.rs:1-200` (approximate). All are `async_trait` + `Send + Sync` per `docs/code-standards.md` §2. Method bodies are omitted — the implementation in `crates/core/src/tools/execute_code.rs` fills them in following `zeroclaw-runtime/src/tools/shell.rs:222-415` as the template.

```rust
// crates/api/src/code_execution.rs

pub struct ExecuteCodeTool {
    runtime: Arc<Runtime>,
    sandbox: Arc<dyn Sandbox>,
    interpreter: Arc<dyn CodeInterpreter>,
    allowed_tools: Vec<String>,
    blocked_tools: Vec<String>,    // default: EXECUTE_CODE_BLOCKED_TOOLS
    max_output_bytes: usize,       // default: 20_000 (20 KB)
    max_code_bytes: usize,         // default: 100_000 (sanity)
}

impl Tool for ExecuteCodeTool {
    fn name(&self) -> &str { "execute_code" }
    fn description(&self) -> &str {
        "Execute a Python script that can call other tools programmatically"
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "code": { "type": "string", "description": "The Python source to execute" },
                "timeout_secs": {
                    "type": "integer", "default": 30,
                    "description": "Max execution time in seconds"
                }
            },
            "required": ["code"]
        })
    }
    async fn execute(&self, args: Value) -> Result<ToolResult> { /* ... */ }
}

/// Sandbox abstraction — the host provides the isolation mechanism.
/// Default: subprocess isolation (a fresh `python3` process per call).
#[async_trait]
pub trait Sandbox: Send + Sync {
    /// Run `code` in a sandboxed subprocess. Returns the stdout, stderr,
    /// and exit code. The host chooses the isolation level (chroot,
    /// gVisor, firejail, Docker, etc.) per
    /// `zeroclaw-runtime/src/security/traits.rs:22-52`.
    async fn run(&self, code: &str, timeout_secs: u64) -> Result<SandboxResult>;
}

pub struct SandboxResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub timed_out: bool,
}

/// The interpreter that runs the script. Default: CPython 3.x via
/// subprocess. Hosts can plug in Pyodide, RustPython, or a custom
/// interpreter.
#[async_trait]
pub trait CodeInterpreter: Send + Sync {
    async fn execute(
        &self,
        code: &str,
        tool_dispatcher: Arc<dyn ToolDispatcher>,
        timeout_secs: u64,
    ) -> Result<InterpreterResult>;
}

pub struct InterpreterResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub tool_calls: Vec<ToolCallInfo>,
    pub timed_out: bool,
}

/// The dispatcher that the interpreter uses to invoke tools by name.
/// The host provides this so the interpreter can call the runtime's tools.
/// Mirrors the dispatcher the agent loop uses; the script is just another caller.
#[async_trait]
pub trait ToolDispatcher: Send + Sync {
    async fn dispatch(&self, tool_name: &str, args: Value) -> Result<ToolResult>;
}

pub struct ToolCallInfo {
    pub tool_name: String,
    pub arguments: Value,
    pub success: bool,
    pub duration_ms: u64,
}
```

**Object-safety**: all four traits compile the canonical
`let _: Box<dyn Trait>;` test per
`docs/code-standards.md:117-141`. They are object-safe because none of
their methods have a `Self` return type or generic parameters.

**`Send + Sync` requirement**: same as `Sandbox` in
`zeroclaw-runtime/src/security/traits.rs:19-21` — the trait object may
be shared across concurrent tool executions on the Tokio runtime.

---

## 4. Execution Flow

The full lifecycle of one `execute_code` call, following
`my_research/code-execution-python-rpc.md:32-45` and
`zeroclaw-runtime/src/tools/shell.rs:222-415`:

1. **Tool call** — the agent calls
   `execute_code(code="result = await search_web('rust async')", timeout_secs=30)`.
2. **Pre-execution validation** — the runtime validates the code:
   - rejects empty `code` (see §6).
   - rejects `code` larger than `max_code_bytes` (100,000 chars).
   - scans for any tool-name string that appears in
     `blocked_tools` (e.g. `delegate_task`) — pre-block at parse
     time, not at runtime.
3. **Interpreter spawn** — `CodeInterpreter::execute()` spawns a
   subprocess. Default: `python3 -c "<wrapped_code>"` with
   `stdin`/`stdout`/`stderr` piped. The subprocess is created in its
   own process group so the `ChildGroupGuard` pattern from
   `zeroclaw-runtime/src/tools/shell.rs:18-54` can SIGKILL the entire
   subtree on timeout.
4. **Tool exposure** — the interpreter injects a `liteclaw_rpc` module
   on `PYTHONPATH` and wraps the user's `code` with a stub that exposes
   each name in `allowed_tools` as a synchronous Python function. For
   example, if `search_web` is in the allowlist, the script can call
   `search_web("rust async")` directly. The stub speaks JSON-RPC 2.0
   over the subprocess's `stdin`/`stdout`
   (`my_research/code-execution-python-rpc.md:55-122`).
5. **Execution** — the script runs. Each `search_web(...)` call is
   serialized to JSON, sent over the sidecar, the runtime's
   `ToolDispatcher::dispatch` invokes the tool, and the result is
   returned to the script. The runtime also appends to
   `tool_calls: Vec<ToolCallInfo>` for the final result.
6. **Timeout** — if the script runs longer than `timeout_secs`, the
   subprocess receives `SIGTERM`; if it hasn't exited within 1 second,
   `SIGKILL` fires (per
   `zeroclaw-runtime/src/tools/shell.rs:369-413` and the Grace Period
   doc comment at `zeroclaw-runtime/src/tools/shell.rs:13`). The
   `ToolResult` carries `success: false, error: Some("timed out")`.
7. **Result aggregation** — once the subprocess exits, the runtime
   collects `stdout`, `stderr`, `exit_code`, and the `tool_calls` list.
   `ToolResult { success: exit_code == 0, output: stdout, error: if
   stderr.is_empty() { None } else { Some(stderr) } }`.
8. **Sanitization** — the runtime scrubs `output` and `error` through
   `scrub_credentials` at `zeroclaw-runtime/src/agent/loop_.rs:386-427`
   to redact API keys, tokens, and passwords before the result
   reaches the model. If scrubbing removes more than 90% of stdout, a
   warning is logged (see §6).

---

## 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Validating: tool call received
    Validating --> Idle: rejected (empty / too large / blocked)
    Validating --> Spawning: validation passed
    Spawning --> Idle: spawn failed (interpreter unavailable)
    Spawning --> Running: subprocess started
    Running --> Completed: exit code 0
    Running --> Crashed: exit code != 0
    Running --> TimedOut: timeout fired (SIGTERM + SIGKILL)
    Completed --> Sanitized: output collected
    Crashed --> Sanitized: stderr captured
    TimedOut --> Sanitized: partial output captured
    Sanitized --> Idle: result returned to model
    Idle --> [*]
```

The transitions are implemented as a small enum inside `ExecuteCodeTool::execute()`. The `Idle` state is the implicit "no call in progress" baseline; each call creates a new logical state machine that lives for the duration of that call. Concurrent calls are independent state machines (see §10 test 14).

---

## 6. Error Paths

Every fallible path returns a `ToolResult { error: Some(...) }` (or
`Ok(_)` with `success: false`) per the convention in
`zeroclaw-runtime/src/tools/shell.rs:273-278, 401-413`:

| Trigger | Return shape |
|---------|--------------|
| `code` is empty or whitespace-only | `ToolResult { success: false, output: "", error: Some("empty code") }` |
| `code` exceeds `max_code_bytes` (100,000 chars) | `ToolResult { success: false, output: "", error: Some("code too large") }` |
| Code contains a blocked tool name in `blocked_tools` | `ToolResult { success: false, output: "", error: Some("tool not allowed: {name}") }` |
| `Sandbox::run()` cannot spawn the subprocess (e.g. `python3` not in `PATH`) | `ToolResult { success: false, output: "", error: Some("interpreter unavailable") }` |
| Subprocess crashes with non-zero exit code | `ToolResult { success: false, output: stdout, error: Some(stderr) }` |
| Subprocess times out (SIGTERM + 1s SIGKILL grace) | `ToolResult { success: false, output: stdout_at_kill, error: Some("timed out after {n}s") }` |
| Script calls a tool not in `allowed_tools` | `ToolDispatcher::dispatch` returns `Err("tool not allowed: {name}")`; the script sees the error and decides what to do |
| Script calls a tool that returns `Err` | The error is propagated through the JSON-RPC bridge; the script catches it or crashes |
| Script raises an unhandled exception | The traceback is captured in `stderr`; subprocess exits non-zero; path above applies |
| `stdout` exceeds `max_output_bytes` (default 20,000 chars) | Truncate to 20,000 chars at the last char-boundary; append `"\n... [output truncated at 20KB]"` (mirrors `zeroclaw-runtime/src/tools/shell.rs:374-389`) |
| Scrubbing removes >90% of stdout | Log a `tracing::warn!` event with the original and redacted lengths; return the scrubbed output anyway — do not silently drop |
| `CancellationToken` fires mid-execution | Same path as timeout: SIGTERM + SIGKILL, return `success: false, error: Some("interrupted")` |

The runtime NEVER panics on a script error. `scrub_credentials` is the
only place the implementation may `unwrap` a regex compilation (the
regex is `static` and known-valid at
`zeroclaw-runtime/src/agent/loop_.rs:380-381`).

---

## 7. Concrete Examples

### 7.1 The default `PythonInterpreter` + `SubprocessSandbox`

```rust
// crates/core/src/tools/execute_code/default.rs

pub struct PythonInterpreter { /* python3 path, env config */ }
pub struct SubprocessSandbox { /* NoopSandbox-equivalent; tightened per host */ }

impl CodeInterpreter for PythonInterpreter {
    async fn execute(
        &self,
        code: &str,
        dispatcher: Arc<dyn ToolDispatcher>,
        timeout_secs: u64,
    ) -> Result<InterpreterResult> {
        // 1. Wrap the user code in a sidecar client + tool stubs.
        let wrapped = format!(r#"
import sys, json
def call_tool(name, args):
    request = json.dumps({{"method": "tool", "name": name, "args": args}})
    sys.stdout.write("__LITECLAW_RPC__" + request + "\n")
    sys.stdout.flush()
    response = sys.stdin.readline()
    return json.loads(response)

{code}
"#);

        // 2. Spawn python3 with the wrapped code, stdio piped.
        let output = Command::new("python3")
            .arg("-c").arg(&wrapped)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .env_clear()                                                  // mirror shell.rs:312
            .env("PATH", "/usr/bin:/usr/local/bin")                       // safe var only
            .output()?;

        // 3. Parse __LITECLAW_RPC__ lines, call dispatcher for each, return InterpreterResult.
        // ... (see my_research/code-execution-python-rpc.md:145-178 for the parser)
    }
}
```

### 7.2 A simple script the agent writes

```python
# Search for the latest version of a crate
result = await search_web("tokio latest version 2026")
print(f"Latest version: {result}")
# Write to a memory entry
await memory_store(key="tokio_version", content=result, category="core")
```

### 7.3 Default allowed tools

```rust
// crates/core/src/tools/execute_code/default.rs

pub const DEFAULT_ALLOWED_TOOLS: &[&str] = &[
    "memory_store", "memory_recall", "memory_forget",
    "skill_view",
    "http_request",
    // "shell" is NOT in the default allowlist (must be opted in by the host).
    // "delegate_task" is NEVER allowed (blocked to prevent recursion).
];
```

### 7.4 Blocked tools

```rust
// Intersects with hermes-agent/tools/delegate_tool.py:45-53 DELEGATE_BLOCKED_TOOLS

pub const EXECUTE_CODE_BLOCKED_TOOLS: &[&str] = &[
    "delegate_task",        // no recursion (mirrors delegate_tool.py:47)
    "execute_code",         // no nested scripts
    "checkpoint_create",    // not safe to expose to a script
    "checkpoint_rollback",
];
```

### 7.5 Registration

```rust
let sandbox: Arc<dyn Sandbox> = Arc::new(SubprocessSandbox::default());
let interpreter: Arc<dyn CodeInterpreter> = Arc::new(PythonInterpreter::new());

let runtime = Runtime::builder()
    .tool(ExecuteCodeTool::new(
        runtime.clone(),
        sandbox,
        interpreter,
        DEFAULT_ALLOWED_TOOLS.to_vec(),
    ))
    .build()?;
```

### 7.6 A timeout example

```rust
// 60-second script
execute_code(code="import time; time.sleep(120)", timeout_secs=60)
// Returns: ToolResult { success: false, error: Some("timed out after 60s") }
```

---

## 8. Cross-References

- Spec: `docs/specs/automation/delegation.md` — `delegate_task` is blocked from `execute_code` (mirrors `hermes-agent/tools/delegate_tool.py:45-53`).
- Spec: `docs/specs/core/tools.md` — the kernel `Tool` trait this extends; object-safety rules.
- Source: `zeroclaw-runtime/src/tools/shell.rs:1-1182` — the simpler `shell` alternative; patterns copied at lines 11-13, 18-54, 59-82, 222-415, 312-327, 369-413, 374-389, 558-565.
- Source: `zeroclaw-runtime/src/security/traits.rs:22-52, 60-80` — the `Sandbox` trait and `NoopSandbox` default.
- Source: `zeroclaw-runtime/src/security/mod.rs:22-48` — production sandbox backends.
- Source: `zeroclaw-runtime/src/agent/loop_.rs:380-427` — the `scrub_credentials` regex applied in flow step 8.
- Source: `hermes-agent/website/docs/user-guide/features/code-execution.md:7-296` — the Hermes `execute_code` UX we're porting.
- Source: `hermes-agent/toolsets.py:59` and `hermes-agent/tools/delegate_tool.py:45-53` — default-toolset posture (we invert) and block list.
- Source: `hermes-agent/tools/code_execution_tool.py:1066-1825` — the Hermes orchestrator we replace.
- Source: `my_research/code-execution-python-rpc.md:1-502` — the prior research; protocol at lines 55-122, stub at 145-178.
- Architecture: `docs/architecture.md` §1, §3, §4.2 (lines 9, 117-280, 282-end).
- Standards: `docs/code-standards.md` §1, §2, §5 (lines 117-141, 332-346, 369-393).

---

## 9. Liteclaw Adaptation

The spec preserves the library-not-platform principle (per `docs/architecture.md:9`):

- **The `Sandbox` trait is pluggable.** The host picks the isolation level — the default `SubprocessSandbox` calls `python3` directly; production hosts plug in gVisor, firejail, Docker, or a custom kernel-mode sandbox. The trait surface matches `zeroclaw-runtime/src/security/traits.rs:22-52`, so existing ZeroClaw `Sandbox` impls port over unchanged.
- **The `CodeInterpreter` is pluggable.** CPython (default), Pyodide (browser/edge), RustPython (embedded, no `python3` required), or any custom impl. The trait only requires `Send + Sync` + `async_trait`.
- **The default `allowed_tools` is conservative.** `memory_store`, `memory_recall`, `memory_forget`, `skill_view`, `http_request` — read/write memory, read skills, one network verb. `shell` is NOT in the default; the host opts in. `delegate_task` is in `EXECUTE_CODE_BLOCKED_TOOLS` and cannot be re-added.
- **The blocked tools are a `const &[&str]`.** Hosts extend the block list by constructing `ExecuteCodeTool` directly with their own `blocked_tools: Vec<String>`.
- **The interpreter is a subprocess.** No embedded Python. The host adds `pyo3` only if it wants in-process CPython; the default uses `std::process::Command::new("python3")` per `zeroclaw-runtime/src/tools/shell.rs:284-296`.
- **Scrubbing is host-controllable.** The default wires `scrub_credentials` from `zeroclaw-runtime/src/agent/loop_.rs:386-427` to redact `API_KEY=...` patterns. Hosts pass a custom `Box<dyn Fn(&str) -> String>` to override.
- **`execute_code` is opt-in.** Inverts Hermes's default-in posture (`hermes-agent/toolsets.py:59`). The host must explicitly call `.tool(ExecuteCodeTool::new(...))` in the `Runtime` builder, per `my_research/code-execution-python-rpc.md:280-284`.

---

## 10. Test Strategy

Test categories per `docs/code-standards.md:369-393`. No `assert!(true)` or snapshot tests — each is a real-world scenario.

1. **`execute_code_simple_script`** — `code="print('hello')"` → `success: true, output: "hello\n"`.
2. **`execute_code_calls_tool`** — `code="result = memory_recall('rust', 5)\nprint(result)"`; `tool_calls` contains one `ToolCallInfo` for `memory_recall`.
3. **`execute_code_timeout_fires`** — `time.sleep(120)` with `timeout_secs: 5` → `success: false, error: Some("timed out after 5s")` (mirrors `zeroclaw-runtime/src/tools/shell.rs:406-413`).
4. **`execute_code_blocked_tool`** — script calls `delegate_task`; pre-execution validator rejects with `tool not allowed: delegate_task` (mirrors `hermes-agent/tools/delegate_tool.py:47`).
5. **`execute_code_non_allowed_tool`** — script calls `shell` when not in `allowed_tools`; `ToolDispatcher` returns `Err("tool not allowed: shell")`.
6. **`execute_code_subprocess_crash`** — `code="raise Exception('boom')"` → `success: false, error: Some("Traceback...")`.
7. **`execute_code_subprocess_exit_code_propagated`** — `code="import sys; sys.exit(42)"` → `exit_code: 42` in `InterpreterResult` (mirrors `zeroclaw-runtime/src/tools/shell.rs:558-565`).
8. **`execute_code_scrubs_credentials`** — `print("API_KEY=sk-1234567890abcdef")` → `sk-` suffix redacted (verifies `zeroclaw-runtime/src/agent/loop_.rs:386-427` is wired in).
9. **`execute_code_empty_code`** — `code=""` → `ToolResult { error: Some("empty code") }`.
10. **`execute_code_code_too_large`** — 100,001-char `code` → `ToolResult { error: Some("code too large") }`.
11. **`execute_code_interpreter_unavailable`** — `python3` not in `PATH` (test via `PATH=""`) → `ToolResult { error: Some("interpreter unavailable") }`.
12. **`execute_code_stdout_truncation`** — 1MB of stdout → first 20,000 chars + truncation notice (mirrors `zeroclaw-runtime/src/tools/shell.rs:374-389`).
13. **`execute_code_tool_call_count_visible`** — script makes 5 tool calls; `InterpreterResult.tool_calls.len() == 5` (mirrors `hermes-agent/website/docs/user-guide/features/code-execution.md:197`).
14. **`execute_code_concurrent_safe`** — `tokio::join!` 3 parallel calls with disjoint scripts; all 3 subprocesses run independently; no JSON-RPC cross-talk (mirrors `zeroclaw-runtime/src/security/traits.rs:19-21`).
15. **`execute_code_cancellation`** — start a 60s script, call `runtime.cancel()` after 1s → subprocess killed, `success: false, error: Some("interrupted")` (mirrors `docs/architecture.md:347-360`).

---

## 11. Open Questions

- **Long-lived vs one-shot subprocess.** One-shot is current (simpler, no state-leak risk between scripts); a `LongLivedInterpreter` feature flag with a persistent JSON-RPC channel is a future extension. Mirrors the fresh-env-per-call pattern at `hermes-agent/tools/code_execution_tool.py:1066-1452`.
- **`os.environ` access.** No — the sandbox's `env_clear()` strips the parent env; only safe vars (`zeroclaw-runtime/src/tools/shell.rs:312-318`) reach the subprocess. Hosts extend via a custom `Sandbox`.
- **Tool-call visibility in the result.** Full list of `ToolCallInfo` entries, so the model sees what the script did (mirrors the `tool_calls_made` field at `hermes-agent/website/docs/user-guide/features/code-execution.md:197`).
- **Multi-file scripts.** No for v1; hosts can use `http_request` to fetch helpers, or pass a custom `PYTHONPATH` via the `Sandbox` impl.
- **Wall-clock vs CPU-time timeout.** Wall-clock only for v1 (`zeroclaw-runtime/src/tools/shell.rs:329-369`); CPU-time via `getrusage(RUSAGE_CHILDREN)` is a future extension.
- **Cross-platform support.** Hermes's `execute_code` is Linux/macOS-only (Unix sockets; `hermes-agent/website/docs/user-guide/features/code-execution.md:294-296`); Liteclaw's stdin/stdout RPC is cross-platform. Current decision: best-effort Windows support; `python3` must be on `PATH`; the host can override the interpreter path.
