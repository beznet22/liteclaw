# Automation / Delegation

> **Spec status:** canonical reference for the `delegate_task` tool
> and the child-runtime builder. The host-registered
> `DelegateTaskTool` spawns an isolated child `Runtime` per call,
> with a restricted toolset and a bounded iteration cap. The parent
> blocks on the child's summary; the child's session history is
> discarded. This is the Liteclaw port of Hermes's `delegate_task`
> tool (`hermes-agent/tools/delegate_tool.py:1-17`).

## 1. Purpose

Subagent delegation lets a parent agent spawn a child agent with an
isolated session, restricted toolset, and bounded iteration cap. The
child runs independently, returns a summary to the parent, and the
parent can choose to incorporate the result or discard it. By
default, the host caps concurrent subagents at 3 (matches Hermes's
`_DEFAULT_MAX_CONCURRENT_CHILDREN = 3` at
`hermes-agent/tools/delegate_tool.py:132`); the child's
`max_iterations` defaults to 10 (Liteclaw's runtime default) and is
overridable per call.

Delegation is **synchronous** and **turn-scoped**: the parent's
`chat_session` blocks until the child finishes. The child's
intermediate turns and tool calls never enter the parent's session
history. The child's `Memory` writes (if it calls `memory_store`)
land in the parent's `Arc<dyn Memory>` backend — memory isolation
is purely at the session/history layer
(`my_research/subagent-delegation.md:504-510`,
`hermes-agent/website/docs/user-guide/features/delegation.md:33-56`).

## 2. Source of Truth

- `zeroclaw/crates/zeroclaw-runtime/src/subagent/mod.rs:43-200` — `SubAgentOverrides`, `SubAgentContext`, `SubAgentSpawn::build` (identity-inheritance model Liteclaw adapts).
- `zeroclaw/crates/zeroclaw-runtime/src/tools/spawn_subagent.rs:20-205` — upstream `SpawnSubagentTool`, depth-1 cap, prompt validation, inline tests at `:211-415`.
- `hermes-agent/tools/delegate_tool.py:44-53` — canonical `DELEGATE_BLOCKED_TOOLS`; `:132-139` — concurrency defaults; `:706-714` — `_strip_blocked_tools`; `:1970-2024` — `delegate_task` entry.
- `hermes-agent/website/docs/user-guide/features/delegation.md:7-285` — user-facing semantics (parallel batch, context isolation, toolset selection, child timeout, depth limit).
- `my_research/subagent-delegation.md:1-693` — prior Liteclaw research, including the "kept / simplified / dropped" table at `:571-589`.
- `docs/architecture.md:226-248` — `Tool` trait; `:286-360` — `RuntimeBuilder` and `Runtime`; `:362-407` — agent loop; `:693-711` — `SecurityPolicy`.
- `docs/code-standards.md:18-49` — type-safety rules; `:172-189` — tool errors are structured `ToolResult` failures.

## 3. Kernel ABI Surface

The `Tool` trait, `ToolResult`, and `ToolSpec` are copied VERBATIM
from `docs/architecture.md:226-248` (no new ABI types).
`DelegateTaskTool` is a host-registered tool, not a new trait; it
composes against the existing `Tool` and `Runtime` surfaces.
`DelegationRequest` and `DelegationResult` are
`serde::Serialize`/`Deserialize` structs that travel over the
`Tool::execute` JSON boundary. The `ChildRuntimeBuilder` returned
by `Runtime::child_builder()` is `pub(crate)` — internal to the
`liteclaw` core crate, not part of the kernel ABI.

```rust
/// The delegation tool, host-registered on the runtime.
pub struct DelegateTaskTool {
    runtime: Arc<Runtime>,           // shared with the parent
    max_concurrent: usize,           // default 3, host-configurable
    active: Arc<AtomicUsize>,        // tracked for the concurrency gate
    cancel_token: CancellationToken, // propagated to every child
}

/// Deserialized from the LLM's tool-call JSON. The child does not
/// see the parent's conversation history
/// (`hermes-agent/website/docs/user-guide/features/delegation.md:33-56`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DelegationRequest {
    /// The subtask. Be specific — the child has no parent context.
    pub task: String,
    /// Optional whitelist; `None` = all tools minus the blocklist (§4 step 3).
    pub tool_allowlist: Option<Vec<String>>,
    /// Per-call blocklist. Applied AFTER `tool_allowlist` and AFTER
    /// `DELEGATE_BLOCKED_TOOLS`, so hosts can compose additional
    /// blocks without losing the canonical ones.
    pub tool_blocklist: Option<Vec<String>>,
    /// Override the model for this child. `None` inherits.
    pub model_override: Option<String>,
    /// Override `max_iterations`. `None` = runtime cap (10). Unlike
    /// Hermes, which drops model-supplied `max_iterations`
    /// (`hermes-agent/tools/delegate_tool.py:2030-2040`), Liteclaw
    /// respects the override because the host owns the policy.
    pub max_iterations_override: Option<usize>,
    /// Append text to the child's system prompt (augmentation only).
    pub system_prompt_append: Option<String>,
}

/// The structured result returned to the parent.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DelegationResult {
    pub success: bool,
    /// The child's final text response.
    pub summary: String,
    /// Tool calls the child made during its run.
    pub tool_calls_made: usize,
    /// Iterations of the agent loop the child consumed.
    pub iterations_used: usize,
    /// Structured error on failure (gate, child error, cap, cancel).
    pub error: Option<String>,
}

impl Tool for DelegateTaskTool {
    fn name(&self) -> &str { "delegate_task" }
    fn description(&self) -> &str {
        "Spawn a child agent to perform a subtask in isolation"
    }
    fn parameters_schema(&self) -> Value { /* see §7.2 for the JSON */ }
    async fn execute(&self, args: Value) -> Result<ToolResult> { /* §4, §7 */ }
}

/// Tools a child delegate may never use, regardless of allowlist.
/// The first entry is load-bearing: a child calling `delegate_task`
/// would create unbounded recursion. Matches Hermes at
/// `hermes-agent/tools/delegate_tool.py:44-53`; the trailing three
/// are Liteclaw-specific provenance guards.
pub const DELEGATE_BLOCKED_TOOLS: &[&str] = &[
    "delegate_task",     // no recursion
    "clarify",           // no user interaction
    "memory",            // no shared persistent memory writes
    "send_message",      // no cross-platform side effects
    "execute_code",      // children should reason step-by-step
    "skill_manage",      // provenance enforcement at a higher level
    "checkpoint_create", // could snapshot files of the parent
    "checkpoint_rollback",
];

/// Cap on concurrent subagents spawned via `DelegateTaskTool`.
/// Default: 3 (matches Hermes at
/// `hermes-agent/tools/delegate_tool.py:132`).
pub fn max_concurrent_subagents(mut self, n: usize) -> Self { ... }

/// Create a child runtime builder. Inherits the parent's
/// provider, memory, system prompt, and `SecurityPolicy`. Mirrors
/// `zeroclaw/crates/zeroclaw-runtime/src/subagent/mod.rs:97-200`
/// minus the config-resolution layer.
pub fn child_builder(&self) -> ChildRuntimeBuilder { ... }
```

(`DelegateTaskTool` lands in `crates/core/src/tools/delegate_task.rs`;
the trait body at `docs/architecture.md:226-240` is unchanged.)

## 4. Execution Flow

Numbered steps. Cite matches
`zeroclaw/crates/zeroclaw-runtime/src/tools/spawn_subagent.rs:78-205`
and `hermes-agent/tools/delegate_tool.py:1970-2370`.

1. **Tool call** — parent calls `delegate_task(task="...", tools=["shell", "http_request"], max_iterations=20)`. Runtime dispatches via the concurrent tool-dispatch contract at `docs/architecture.md:457-475`.

2. **Concurrency gate** — `active.fetch_add(1, AcqRel)`. If the previous value was `>= max_concurrent`, decrement and return `ToolResult { success: false, error: Some("max concurrent subagents reached") }`. The `active` counter is held by a RAII guard so it's decremented on every return path (panic, cancellation, success). The parent's turn continues unchanged; the LLM may retry on a later turn.

3. **Blocked-tool filter** — the requested `tool_allowlist` is intersected with the parent's registered toolset, then filtered against `DELEGATE_BLOCKED_TOOLS` (§3) and the runtime's `SecurityPolicy::denied_tools` (`docs/architecture.md:697-711`). Unknown names and blocked names are silently dropped with a `tracing::warn!` (`docs/architecture.md:741-748`), mirroring `hermes-agent/tools/delegate_tool.py:706-714`.

4. **Child session + runtime** — `child_runtime.new_session()` creates an isolated `Session` with a fresh UUID (`docs/architecture.md:336-345`). The child `Runtime` is built via `self.runtime.child_builder().tools_filter(allowlist).max_iterations(req.max_iterations_override.unwrap_or(10)).model(req.model_override.unwrap_or_default()).system_prompt_append(req.system_prompt_append.unwrap_or_default()).build()`. The child:
   - shares the parent's `Arc<dyn Provider>` (no credential cloning; `my_research/subagent-delegation.md:103-122`),
   - shares the parent's `Arc<dyn Memory>` (read/write — isolation is at the history layer, not the storage layer),
   - clones the parent's `SecurityPolicy` via `Arc::clone` (Liteclaw has no policy-narrowing override in MVP; matches `zeroclaw/crates/zeroclaw-runtime/src/subagent/mod.rs:175-176`),
   - restricts `tools` to the filtered allowlist, overrides `max_iterations` if `Some`, augments `system_prompt` with `system_prompt_append` (parent's prompt preserved verbatim, then a newline and the appended text).

5. **Child execution** — `tokio::select!` between `child_token.cancelled()` and `child_runtime.chat_session(&mut child_session, &req.task)`. The child runs the full agent loop with its restricted toolset. The parent's `chat_session` blocks here (Liteclaw is synchronous in MVP; background mode is future per `my_research/subagent-delegation.md:667-675`).

6. **Result aggregation** — the child returns a `ChatResponse` (`docs/architecture.md:165-170`). Extract: `text` → `DelegationResult.summary`; `tool_calls.len()` → `tool_calls_made`; the child's iteration counter → `iterations_used`.

7. **Tool result to parent** — `ToolResult { success: true, output: format!("Child agent completed: {summary}\n\nUsed {tool_calls_made} tool calls in {iterations_used} iterations."), error: None }`. The text is what the LLM sees in the next turn; the parent can `memory_store` it or ignore it (Liteclaw doesn't auto-persist).

8. **Cleanup + release** — the child `Runtime` is dropped; the child `Session` is discarded (owned by the local stack frame, out of scope when `execute` returns). The child's history never enters the parent's `Session::history` (`my_research/subagent-delegation.md:17-23`). The RAII guard's `Drop` decrements `active` so the slot is freed even on panic or cancellation. The `CancellationToken` propagates: cancelling the parent cancels every in-flight child via `cancel_token.child_token()` (matches `zeroclaw/crates/zeroclaw-runtime/src/tools/delegate.rs:967-1015`'s "Race the delegation against cancellation" pattern).

## 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> None
    None --> Spawned: concurrency gate passed, child runtime built
    Spawned --> Running: child chat_session awaited
    Running --> Completed: child returned final answer
    Running --> Failed: child returned Err or hit iteration cap
    Running --> Cancelled: parent cancel_token fired
    Completed --> CleanedUp: child dropped, active decremented
    Failed --> CleanedUp: child dropped, active decremented
    Cancelled --> CleanedUp: child dropped, active decremented
    CleanedUp --> [*]
```

`Cancelled` is triggered when the parent's `CancellationToken`
fires; the child's `child_token` sees the signal and aborts at the
next agent-loop boundary (`docs/architecture.md:442-448`). `Failed`
wraps both `Provider` errors and iteration-cap hits; the parent's
turn continues and the model sees a `ToolResult` with
`success=false`. States are observed via `tracing` events
(`docs/architecture.md:741-748`): `subagent.spawned` (INFO,
`subagent_id`, `task_preview`), `subagent.started` (INFO,
`subagent_id`, `tool_count`), `subagent.completed` (INFO,
`subagent_id`, `iterations`, `tool_calls`), `subagent.failed`
(WARN, `subagent_id`, `error`), `subagent.cancelled` (INFO,
`subagent_id`, `iteration`), `subagent.cleaned` (DEBUG,
`subagent_id`).

## 6. Error Paths

Every `Result::Err` case mapped to the structured `ToolResult` shape
(`docs/architecture.md:247`, `docs/code-standards.md:172-189`). All
errors are **logged, not swallowed**
(`docs/code-standards.md:192-206`).

| Condition | Outcome |
|-----------|---------|
| `active >= max_concurrent` | `success: false, error: Some("max concurrent subagents reached")`; parent's turn continues. |
| `tools: ["<blocked_tool>"]` (in `DELEGATE_BLOCKED_TOOLS`) | Silently filter; `tracing::warn!(tool = %name, "blocked tool filtered from delegation")`. |
| `tools: ["<unknown_tool>"]` | Silently filter; `tracing::warn!(tool = %name, "unknown tool filtered from delegation")`. |
| Child's `chat_session` returns `Err` | `success: false, error: Some(format!("child run failed: {e}"))`; parent's turn continues. |
| Child hits `max_iterations` | `success: false, error: Some("max_iterations")`; child's summary text is still returned as `output` so the parent has the partial result. |
| Parent `cancel_token` fires during child run | `tokio::select!` resolves to the cancellation branch; child dropped with `child_token` signaled; `success: false, error: Some("cancelled")`; parent's graceful shutdown (`docs/architecture.md:498-514`) makes a final toolless LLM call. |
| Child's `Provider::chat` returns `Err` | `success: false, error: Some(format!("provider error: {e}"))`; parent's turn continues. |
| `args` deserialization fails (missing `task`, wrong types) | `Err(serde_json::Error)` from `serde_json::from_value` propagates; runtime converts to `ToolResult { success: false, error: Some(...) }`. Matches `zeroclaw/crates/zeroclaw-runtime/src/tools/spawn_subagent.rs:122-136`. |

## 7. Concrete Examples

### 7.1 The `DelegateTaskTool::execute` body

Full body, adapted from
`zeroclaw/crates/zeroclaw-runtime/src/tools/spawn_subagent.rs:78-205`.
Type-safe per `docs/code-standards.md:18-49`; tool errors are
structured (`docs/code-standards.md:172-189`).

```rust
impl DelegateTaskTool {
    pub fn new(
        runtime: Arc<Runtime>,
        max_concurrent: usize,
        cancel_token: CancellationToken,
    ) -> Self {
        Self {
            runtime, max_concurrent,
            active: Arc::new(AtomicUsize::new(0)),
            cancel_token,
        }
    }
}

impl Tool for DelegateTaskTool {
    fn name(&self) -> &str { "delegate_task" }
    fn description(&self) -> &str {
        "Spawn a child agent for an isolated subtask"
    }
    fn parameters_schema(&self) -> Value { /* see §3 */ }

    async fn execute(&self, args: Value) -> Result<ToolResult> {
        let req: DelegationRequest = serde_json::from_value(args)?;

        // RAII guard: releases the slot on every return path.
        struct ActiveGuard(Arc<AtomicUsize>);
        impl Drop for ActiveGuard {
            fn drop(&mut self) { self.0.fetch_sub(1, Ordering::Release); }
        }

        // 1. Concurrency gate
        let prev = self.active.fetch_add(1, Ordering::AcqRel);
        if prev >= self.max_concurrent {
            self.active.fetch_sub(1, Ordering::Release);
            return Ok(ToolResult {
                success: false, output: String::new(),
                error: Some("max concurrent subagents reached".into()),
            });
        }
        let _guard = ActiveGuard(Arc::clone(&self.active));

        // 2. Blocked-tool filter (silently drops blocked/unknown names
        //    and emits a tracing::warn! for each; see §4 step 3).
        let allowlist = req.tool_allowlist.unwrap_or_else(
            || self.runtime.tools.keys().cloned().collect()
        );
        let allowlist: Vec<String> = allowlist.into_iter()
            .filter(|n| {
                let blocked = DELEGATE_BLOCKED_TOOLS.contains(&n.as_str());
                let known = self.runtime.tools.contains_key(n);
                if blocked { tracing::warn!(tool = %n, "blocked tool filtered from delegation"); }
                if !known  { tracing::warn!(tool = %n, "unknown tool filtered from delegation"); }
                !blocked && known
            }).collect();

        // 3. Build child runtime
        let child_runtime = self.runtime.child_builder()
            .tools_filter(allowlist)
            .max_iterations(req.max_iterations_override.unwrap_or(10))
            .model(req.model_override.unwrap_or_default())
            .system_prompt_append(req.system_prompt_append.unwrap_or_default())
            .build()
            .map_err(|e| ToolResult {
                success: false, output: String::new(),
                error: Some(format!("child runtime build failed: {e:#}")),
            })?;

        // 4. Race the child against the parent's cancellation token
        let child_token = self.cancel_token.child_token();
        let mut child_session = child_runtime.new_session();
        let response_result = tokio::select! {
            () = child_token.cancelled() => Err("cancelled".to_string()),
            result = child_runtime.chat_session(&mut child_session, &req.task) => {
                result.map_err(|e| e.to_string())
            }
        };

        // 5. Return to parent
        match response_result {
            Ok(response) => Ok(ToolResult {
                success: true,
                output: format!(
                    "Child agent completed: {}\n\nUsed {} tool calls in {} iterations.",
                    response.text,
                    child_session.tool_call_count(),
                    child_session.iteration_count(),
                ),
                error: None,
            }),
            Err(e) => Ok(ToolResult {
                success: false, output: String::new(), error: Some(e),
            }),
        }
    }
}
```

### 7.2 Registration and the LLM-facing schema

Hosts opt in by registering the tool on the builder — the same
pattern as every other Liteclaw tool (`docs/architecture.md:294-300`).
A host that doesn't want delegation simply doesn't register the
tool; the agent never sees `delegate_task` in its schema
(`docs/architecture.md:233-239` — `spec()` is auto-generated from
the registered set).

```rust
let runtime = Runtime::builder()
    .provider(my_provider)
    .tool(Arc::new(DelegateTaskTool::new(
        runtime.clone(),  // the Arc<Runtime> the tool holds
        3,                // max concurrent subagents
        cancel_token,     // propagated to children
    )))
    .build()?;
```

The LLM sees an auto-generated `ToolSpec` derived from `name`,
`description`, and `parameters_schema`:

```json
{
  "name": "delegate_task",
  "description": "Spawn a child agent for an isolated subtask.",
  "parameters": {
    "type": "object",
    "properties": {
      "task":           { "type": "string",  "description": "The subtask to perform" },
      "tools":          { "type": "array",   "items": { "type": "string" },
                          "description": "Whitelist of tool names (optional)" },
      "model":          { "type": "string",  "description": "Override the model (optional)" },
      "max_iterations": { "type": "integer", "description": "Override max_iterations (default 10)" }
    },
    "required": ["task"]
  }
}
```

## 8. Cross-References

- Spec: `docs/specs/core/tools.md` — the `Tool` trait surface this spec composes against.
- Spec: `docs/specs/automation/cron.md` — scheduled tasks may use delegation for batched subagent runs (TBD when the cron spec lands).
- Spec: `docs/specs/learning-loop/02-background-review.md` — the L2 background review uses a similar child-runtime fork pattern, but is a *background review*, not a *delegation*: it reads skills and proposes changes; it does not accept a task and return a summary.
- Source: `hermes-agent/tools/delegate_tool.py:1-17` — reference tool; blocklist at `:44-53`; concurrency defaults at `:132-139`; depth check at `:2011-2024`.
- Source: `hermes-agent/website/docs/user-guide/features/delegation.md:7-285` — user-facing semantics.
- Source: `zeroclaw-runtime/src/subagent/mod.rs:43-200` — the upstream `SubAgentSpawn` builder that Liteclaw's `ChildRuntimeBuilder` adapts.
- Source: `zeroclaw-runtime/src/tools/spawn_subagent.rs:20-205` — upstream tool; depth-1 cap via `is_subagent_caller` at `:23-47`.
- Research: `my_research/subagent-delegation.md:1-693` — prior Liteclaw research, including the "kept / simplified / dropped" table at `:571-589`.
- Architecture: `docs/architecture.md:226-248` (Tool trait), `:286-360` (Runtime Builder), `:362-407` (Agent Loop).
- Standards: `docs/code-standards.md:18-49` (Type Safety), `:172-189` (Tool Errors), `:192-206` (Errors are Logged).

## 9. Liteclaw Adaptation

How Automation/Delegation preserves the **library-not-platform**
principle (`docs/architecture.md:7-13`):

- **Host-registered, not auto-registered.** `DelegateTaskTool` registers like `EchoTool`, `ShellTool`, and the memory tools (`docs/architecture.md:294-300`). A host that doesn't want delegation simply doesn't register the tool; the agent never sees `delegate_task`. Liteclaw ships the tool as part of the default bundle, but the host has the final say.
- **The child runtime is a clone of the parent.** No global state, no separate process, no `tokio::spawn` of a new event loop. The child is just another `Runtime` with restricted tools. Its `Provider`, `Memory`, and `SecurityPolicy` are `Arc`-shared with the parent (`my_research/subagent-delegation.md:103-122`), the only way to run a real agent loop without duplicating the entire kernel.
- **`max_concurrent_subagents` is per-Runtime, not global.** Two `Runtime` instances in the same process have independent caps. A Tauri app that embeds two agents (chat pane + background search) does not see one pane starve the other.
- **The blocked-tools list is a `const`, not a config key.** Hosts that need a different blocklist (e.g. to allow `execute_code` for trusted children) implement a custom `DelegateTaskTool` with a different `&[&str]`. The canonical blocklist stays visible in the source, and hosts can't accidentally disable `delegate_task` recursion.
- **The child session is NOT auto-persisted to the parent's `Memory`.** The parent has the summary; if it wants the child's full output in long-term memory, it must call `memory_store` explicitly. Matches Hermes's "synchronous, not durable" rule (`hermes-agent/website/docs/user-guide/features/delegation.md:223-235`).
- **The cancellation token propagates.** Cancelling the parent (via `runtime.cancel()`, `docs/architecture.md:349-360`) signals every in-flight child's child_token. The child aborts on its next agent-loop boundary (`docs/architecture.md:442-448`) — the only way the host can reliably stop a misbehaving child without a watchdog task.
- **No config layer.** ZeroClaw's `SubAgentSpawn::for_agent` resolves a parent's identity from `[agents.<alias>]` config (`zeroclaw/crates/zeroclaw-runtime/src/subagent/mod.rs:108-134`). Liteclaw has no equivalent — the parent is just the `Runtime`. The `ChildRuntimeBuilder` skips the resolution step.
- **No background mode in MVP.** Hermes's `background: true` spawns a tokio task and returns a `task_id` (`hermes-agent/website/docs/user-guide/features/delegation.md:223-235`). Liteclaw's `DelegateTaskTool` is synchronous only. Background mode is future per `my_research/subagent-delegation.md:667-675`; hosts that need durability should layer it on top via `cron` or their own scheduler.

## 10. Test Strategy

Every test must validate a real-world scenario
(`docs/code-standards.md:371-393` — no dummy tests, no
`assert!(true)`). Unit tests are inline in
`crates/core/src/tools/delegate_task.rs`; integration tests live at
`tests/test_delegation.rs`.

### 10.1 Unit tests (inline)

| # | Test | What it validates |
|---|------|-------------------|
| 1 | `delegate_basic_task` | Parent calls `delegate_task(task="echo hello")`; result has `success: true` and non-empty `output`. |
| 2 | `delegate_with_tool_allowlist` | Child runs with only the specified tools; a non-allowlisted tool is filtered and emits `tracing::warn!`. |
| 3 | `delegate_blocks_delegate_task_recursion` | `delegate_task` is filtered by `DELEGATE_BLOCKED_TOOLS`; the child has only the other requested tools. |
| 4 | `delegate_max_concurrent_rejects_overflow` | With `max_concurrent_subagents(1)`, a second concurrent call returns the gate-rejection error immediately. |
| 5 | `delegate_max_iterations_enforced` | Child with `max_iterations: 5` exits at 5 with `error: Some("max_iterations")`. |
| 6 | `delegate_cancellation_propagates` | Parent `cancel_token` fires during a child run; child aborts; parent's `ToolResult` has `error: Some("cancelled")`. |
| 7 | `delegate_child_failure_does_not_fail_parent` | Child's `Provider::chat` returns `Err`; parent's `chat_session` continues; the model sees the failure. |
| 8 | `delegate_child_session_isolated` | After a child run, `parent_session.history.len()` is unchanged. |
| 9 | `delegate_result_aggregated` | Child makes 3 tool calls across 7 iterations; returned `DelegationResult` has `tool_calls_made: 3, iterations_used: 7`. |
| 10 | `delegate_model_override_applied` | `model: "gpt-4o-mini"`; child calls `provider.chat(request, "gpt-4o-mini", …)` (verified via a `RecordingProvider` test double). |
| 11 | `delegate_max_iterations_override_applied` | `max_iterations: 5`; child's `Runtime::max_iterations` is 5, not the parent's 10. |
| 12 | `delegate_system_prompt_augmented` | `system_prompt_append: "Focus on tests"`; child's first `ChatMessage::system` content ends with that text. |
| 13 | `delegate_unknown_tool_filtered` | `tools: ["nonexistent_tool"]`; dropped from the allowlist; `tracing::warn!` fires. |
| 14 | `delegate_concurrent_3_children` | Three children run in parallel; all return `success: true`; `active` is 0 after. |
| 15 | `delegate_sequential` | Child A runs and completes; then child B runs and completes. `active` is 0 between and after. |
| 16 | `delegate_object_safety_compiles` | `let _: Box<dyn Tool> = Box::new(DelegateTaskTool::new(...));` — compile-time object-safety test per `docs/code-standards.md:115-126`. |

### 10.2 Integration tests (at `tests/test_delegation.rs`)

| # | Test | What it validates |
|---|------|-------------------|
| 17 | `delegate_e2e_with_fake_provider` | End-to-end: a `FakeProvider` returns a tool call to `delegate_task`, which spawns a child that runs a single tool call and returns a summary. Parent's final result contains the child's summary. |
| 18 | `delegate_child_memory_shared_with_parent` | Child calls `memory_store(key="subagent_note", content="hi")`. After the child returns, the parent's `memory.get("subagent_note")` returns the entry. |
| 19 | `delegate_concurrency_cap_releases_on_panic` | A child that panics still decrements `active` via the RAII guard; a subsequent `delegate_task` succeeds. |
| 20 | `delegate_unknown_tool_emits_warning` | A `tracing::test` subscriber captures a `WARN` event with `tool = "nonexistent_tool"` when the filter drops the entry. |
| 21 | `delegate_with_blocked_tool_emits_warning` | Captures a `WARN` event with `tool = "delegate_task"` when `DELEGATE_BLOCKED_TOOLS` drops the recursive entry. |
| 22 | `delegate_three_maxed_out_then_fourth_fails` | With `max_concurrent_subagents(3)`, spawn 3 children. While they run, a 4th returns the gate-rejection error. After the first 3 complete, a 4th retry succeeds. |

## 11. Open Questions

- **Should the child session history be queryable by the parent** (via a follow-up tool call, e.g. `delegate_get_history`)? Current decision: **no**; the child session is discarded, the parent has the summary only. Rationale: exposing the full history would silently balloon the parent's context, defeating the "isolated subtask" property (`hermes-agent/website/docs/user-guide/features/delegation.md:33-56`). Revisit if a host can show a concrete consumer.
- **Should `DelegateTaskTool` be a built-in tool or a host-registered one?** Current decision: **host-registered**, ships as a `liteclaw` core default (the crate auto-registers it in `Runtime::builder()` unless the host opts out). Matches every other Liteclaw tool (`docs/architecture.md:586-619`) and preserves the "library, not platform" rule (`docs/architecture.md:7-13`).
- **Should the child runtime's `system_prompt` be the parent's, augmented, or replaced?** Current decision: **augmented** via `system_prompt_append`. The parent's prompt is preserved verbatim; the append is concatenated with a newline. The child inherits the parent's identity by sharing the `Arc<dyn Provider>` and `Arc<dyn Memory>`; replacing the system prompt would create a "different agent", not a child.
- **Should `max_concurrent` be enforced via a semaphore (strict) or a soft warning?** Current decision: **strict semaphore**; the tool returns the gate-rejection error when the cap is hit. Matches Hermes's `max_concurrent_children` floor (`hermes-agent/website/docs/user-guide/features/delegation.md:23-31`). A soft warning would let the host pay for unbudgeted tokens.
- **Should the child be allowed to use the parent's `Memory` (read-write) or read-only?** Current decision: **read-write by default**; the child shares the parent's `Arc<dyn Memory>` verbatim. Matches ZeroClaw's "memory allowlist is the parent's" default (`zeroclaw/crates/zeroclaw-runtime/src/subagent/mod.rs:121-133`). Hosts needing stricter isolation can wrap the parent's `Memory` in a read-only adapter before passing it to the child — but Liteclaw does not enforce this.
- **Should the child `cancel_token` propagation also cancel grandchildren?** Current decision: **yes, transitively**. The parent's `cancel_token` is the root of a tree; every child gets a `child_token`; every grandchild gets a `child_token` of its own. The cost is one `Arc` per level; the benefit is a single `runtime.cancel()` call from the host tears down the entire delegation tree.
