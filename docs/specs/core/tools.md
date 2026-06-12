# Core / Tools

> **Spec status:** canonical reference for the `Tool` trait and the per-turn
> toolset filter. Source of truth for the dispatch and filtering algorithms.
> Other Core specs (`core/provider.md`, `core/security.md`, `core/agent-loop.md`)
> compose against this one.

## 1. Purpose

The `Tool` trait is the kernel ABI surface for agent-callable capabilities.
A tool is a registered `Box<dyn Tool>` that the agent invokes by name
during a turn. The host owns the toolset (which tools exist); Liteclaw
owns the dispatch (how they are called concurrently and how the results
are fed back to the model). This spec covers: the trait, the
registration pattern, per-turn toolset filtering, the hook gate,
concurrent dispatch, error handling, iteration-cap behavior, and the
`SecurityPolicy` integration (deny / allow / require_approval).

## 2. Source of Truth

- `docs/architecture.md:222-242` — `Tool` trait, `ToolResult`, `ToolSpec`,
  `ToolsPayload` (architectural copy).
- `zeroclaw/crates/zeroclaw-api/src/tool.rs:44-89` — ZeroClaw trait shape
  `docs/architecture.md:222-242` is adapted from.
- `zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:210-221` —
  `apply_policy_tool_filter`; `:254-299` — `filter_tool_specs_for_turn`;
  `:301-317` — `filter_by_allowed_tools`; `:354-377` —
  `compute_excluded_mcp_tools` (the full filter pipeline).
- `zeroclaw/crates/zeroclaw-config/src/schema.rs:4353-4401` —
  `ToolFilterGroup` / `ToolFilterGroupMode` types.
- `hermes-agent/website/docs/user-guide/features/tools.md`,
  `developer-guide/adding-tools.md`, `hermes-agent/toolsets.py`,
  `hermes-agent/agent/agent.py` — Hermes reference (two-file
  registration, composable toolsets, `AIAgent` tool-call flow).
- `crates/api/src/hooks.rs:75-81` (`HookResult`), `:135-261`
  (`HookHandler`), `:200-203` (`on_tool_call`), `:242-248`
  (`before_tool_call`), `:279-323` (`HookRunner`).
- `docs/architecture.md:457-475` — concurrent dispatch contract;
  `:693-711` — `SecurityPolicy`. `docs/code-standards.md:18-49` —
  type-safety rules.

## 3. Kernel ABI Surface

The trait, associated types, and per-provider format are copied VERBATIM
from `docs/architecture.md:222-242`. No new types are introduced. The
in-place default `spec()` body shown below is the only method body
repeated here, because it pins the `ToolSpec` field set.

```rust
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn parameters_schema(&self) -> serde_json::Value;
    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult>;

    /// Default implementation builds a ToolSpec from the other methods.
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().to_string(),
            description: self.description().to_string(),
            parameters: self.parameters_schema(),
        }
    }
}
```

(`docs/architecture.md:226-240`; landed in `crates/api/src/tool.rs` per
the build plan, adapted from `zeroclaw/crates/zeroclaw-api/src/tool.rs:69-89`.)

### Associated types

| Type | Fields | Purpose |
|------|--------|---------|
| `ToolResult` | `success: bool`, `output: String`, `error: Option<String>` | Execution outcome fed back to the model (`docs/architecture.md:247`; `zeroclaw/crates/zeroclaw-api/src/tool.rs:46-50`) |
| `ToolSpec`   | `name: String`, `description: String`, `parameters: serde_json::Value` | LLM-facing tool description (`docs/architecture.md:248`; `zeroclaw/crates/zeroclaw-api/src/tool.rs:54-58`) |
| `ToolsPayload` | enum: `Gemini`, `Anthropic`, `OpenAI`, `PromptGuided` | Provider-specific tool format at the provider boundary (`docs/architecture.md:172`) |

`ToolsPayload` is owned by the provider layer (not the kernel); each
variant holds a `Vec<ToolSpec>` rendered into the wire format the
provider expects (Gemini's `function_declarations`, Anthropic's
`input_schema`, OpenAI's `tools: [{ type: "function", function: {...} }]`,
or the prompt-guided fallback for providers without native tool-calling).
The conversion lives in `crates/core/src/providers/<provider>.rs`.

### Object safety

`Tool` is object-safe: methods dispatch through `&self`, none return
`Self` by value, the async `execute` takes `&self`. Storage is
`HashMap<String, Box<dyn Tool>>` (§4 step 1); dispatch holds `&dyn Tool`
(§4 step 6). Verified at the call site by `let _: Box<dyn Tool>;` per
`docs/code-standards.md` §3.

## 4. Execution Flow

1. **Tool registration** — Host calls
   `RuntimeBuilder::tool(Box::new(MyTool))`. The tool is stored in a
   `HashMap<String, Box<dyn Tool>>` keyed by `name()`
   (`docs/architecture.md:227`). Build-time; see §11.
2. **Per-turn tool spec emission** — Agent loop calls
   `tools.values().map(|t| t.spec()).collect()` to build the
   `Vec<ToolSpec>`. `spec()` default is in §3
   (`docs/architecture.md:233-239`).
3. **LLM emits tool calls** — Model returns
   `ChatResponse { tool_calls: Vec<ToolCall> }` where each `ToolCall`
   has `id`, `name`, `arguments: serde_json::Value`
   (`docs/architecture.md:164`).
4. **Toolset filtering** — Three layers, in order:
   a. `apply_policy_tool_filter` (security policy: deny / allow /
      require_approval). Survives only when
      `SecurityPolicy.allowed_tools` admits it AND `excluded_tools`
      does not contain it; the caller-supplied `allowed_tools` is
      the second gate. Denylist takes precedence
      (`docs/architecture.md:706-707`;
      `zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:210-221`).
   b. `filter_by_allowed_tools` (capability allowlist). When
      `allowed = Some(list)`, only specs whose name appears in the
      list are retained; `None` is unrestricted
      (`zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:301-317`).
   c. `filter_tool_specs_for_turn` (per-turn tool groups). Built-in
      tools (names not starting with `mcp_`) always pass through.
      MCP tools are included if at least one `ToolFilterGroup`
      matches by glob pattern AND, in `dynamic` mode, the user
      message contains at least one configured keyword
      (case-insensitive substring)
      (`zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:254-299`).
      The dispatcher-side companion `compute_excluded_mcp_tools`
      computes the excluded set from the same inputs
      (`zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:354-377`).
5. **Hook gate** — For each surviving call, `HookRunner` fires
   `before_tool_call(name, args)` (`crates/api/src/hooks.rs:242-248`).
   Modifying hooks run sequentially in priority order (highest first)
   and short-circuit on `HookResult::Cancel(reason)`. On `Cancel`, a
   `ToolResult { success: false, error: Some(...) }` is appended in its
   place.
6. **Concurrent dispatch** — For N surviving calls, the runtime uses
   `futures::future::join_all` (`docs/architecture.md:459-473`):
   ```rust
   tool.execute(args).await.unwrap_or_else(|e| ToolResult {
       success: false, output: String::new(), error: Some(e.to_string()),
   })
   ```
   Unknown tool names produce
   `ToolResult { success: false, error: Some("unknown tool: {name}") }`
   and are fed back so the model can self-correct
   (`docs/architecture.md:475`). Single calls dispatch directly
   without `join_all` overhead (`docs/architecture.md:477`).
7. **Hook post-call** — `on_tool_call(name, success, duration_ms)`
   fires for audit/metrics/tracing (`crates/api/src/hooks.rs:200-203`).
   Void hooks run in parallel; the return is discarded.
8. **Results appended** — Each `ToolResult` becomes a
   `ToolResultMessage { tool_call_id, content }`
   (`docs/architecture.md:166`) appended to the session history. The
   `tool_call_id` matches the id from step 3.
9. **Iteration cap** — Repeat from step 4 up to `max_iterations`
   (default 10, `docs/architecture.md:441`). On cap, one final toolless
   LLM call produces a graceful text summary.

The flow is deterministic and testable: the only state read at
dispatch is the registered map, the `SecurityPolicy` allow/deny/
approval sets, the per-turn `allowed_tools`, and the
`ToolFilterGroup` list. No global mutable state.

## 5. State Machine

The single-call state diagram:

```mermaid
stateDiagram-v2
    [*] --> Registered
    Registered --> SpecEmitted: tool.spec() included in LLM request
    SpecEmitted --> Called: LLM emitted a ToolCall
    Called --> PolicyDenied: SecurityPolicy denied
    Called --> HookCancelled: before_tool_call returned Cancel
    Called --> Executing: passed policy + hook gates
    Executing --> Succeeded: success == true
    Executing --> Failed: success == false
    Executing --> Timeout: host timeout fired
    Succeeded --> [*]
    Failed --> [*]
    Timeout --> [*]
    PolicyDenied --> [*]: ToolResult(error="denied") fed back
    HookCancelled --> [*]: ToolResult(error="cancelled: {reason}") fed back
```

The outer tool-loop state (the iteration cap):

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Iterating: tool_calls non-empty, count < max_iterations
    Iterating --> Iterating: results appended, next LLM call
    Iterating --> Capped: count == max_iterations
    Capped --> Summarizing: one final toolless LLM call
    Summarizing --> Done: final text response
    Iterating --> Done: LLM returns no tool_calls
    Done --> [*]
```

Both diagrams are implementation-neutral: observable state
transitions, not internal struct fields.

## 6. Error Paths

Every `Result::Err` in the dispatch path becomes a
`ToolResult { success: false, error: Some(...) }` and is fed back to
the model. The runtime never bubbles a `Result::Err` to the channel
caller for a single tool failure.

| Failure | Conversion |
|---------|-----------|
| `Tool::execute()` returns `Err` | `ToolResult { success: false, error: Some(e.to_string()) }` (`docs/architecture.md:475`; `docs/code-standards.md:30-35` requires `?` over `unwrap`/`expect`) |
| `Tool::execute()` panics | caught by `AssertUnwindSafe + catch_unwind`; `on_error("tool_dispatch", "panic recovered")` fires; `ToolResult { error: Some("panic recovered") }` |
| Unknown tool name (LLM hallucinated) | `ToolResult { error: Some("unknown tool: {name}") }` (`docs/architecture.md:475`) |
| Tool spec invalid at registration | `Err(ToolSpecInvalid)` at build time, runtime never starts |
| `arguments` JSON parse failure | `ToolResult { error: Some("invalid arguments: {e}") }` |
| Tool exceeds host timeout (default: no timeout) | `ToolResult { error: Some("timeout after {n}s") }` |
| `before_tool_call` returns `Cancel(reason)` | `ToolResult { error: Some("cancelled by hook: {reason}") }` (`crates/api/src/hooks.rs:75-81,242-248`) |
| All tool calls denied by policy | loop ends gracefully; one final toolless LLM call for summary (`docs/architecture.md:706-711`) |

`catch_unwind` is the unconditional safety net for host-supplied
`Tool` impls; production code uses `?` to propagate errors per
`docs/code-standards.md:18-49`. `catch_unwind` is *not* a substitute
for proper error handling inside `Tool::execute()`.

## 7. Concrete Examples

### 7.1 A host-registered custom tool

```rust
use anyhow::anyhow;
use liteclaw_api::{Tool, ToolResult};
use serde_json::{json, Value};
pub struct WeatherTool { api_key: String }
impl Tool for WeatherTool {
    fn name(&self) -> &str { "get_weather" }
    fn description(&self) -> &str { "Get the current weather for a city" }
    fn parameters_schema(&self) -> Value {
        json!({ "type": "object", "properties": { "city": { "type": "string" } }, "required": ["city"] })
    }
    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        let city = args["city"].as_str().ok_or_else(|| anyhow!("missing city"))?;
        let body = reqwest_get_weather(&self.api_key, city).await?;
        Ok(ToolResult { success: true, output: format!("{city}: {body}"), error: None })
    }
}
```

### 7.2 Registration

```rust
let runtime = Runtime::builder()
    .tool(Box::new(WeatherTool { api_key: env::var("WEATHER_API_KEY")? }))
    .tool(Box::new(EchoTool))
    .tool(Box::new(ShellTool::default()))
    .build()?;
```

The builder stores each tool in the runtime's
`HashMap<String, Box<dyn Tool>>`. The map is the single source of
truth for which tools exist; no duplicate state in the channel handle,
the session, or the LLM request (no-DRY rule, `zeroclaw/AGENTS.md`).

### 7.3 Per-turn toolset filter (capability-based)

```rust
let runtime = Runtime::builder()
    .tool(Box::new(WeatherTool { .. }))
    .tool(Box::new(ShellTool::default()))
    .allowed_tools(&["get_weather"])
    .build()?;
// shell excluded from the LLM spec; only get_weather is sent.
```

Maps to `filter_by_allowed_tools`
(`zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:301-317`).

### 7.4 Security policy

```rust
let runtime = Runtime::builder()
    .tool(Box::new(ShellTool::default()))
    .deny_tool("shell")                       // always blocked
    .require_approval("http_request")         // channel.request_approval()
    .build()?;
```

Evaluation order is deny → allow → require_approval
(`docs/architecture.md:705-710`). A tool in `denied_tools` never
reaches `require_approval`; `allowed_tools` (when set) is the union
of permitted names, intersected with the not-denied set.

### 7.5 Concurrent dispatch (the dispatcher)

```rust
use futures::future::join_all;
use std::time::Instant;

let results = join_all(tool_calls.iter().map(|tc| async {
    let name = tc.name.clone();
    let args = tc.arguments.clone();
    // Hook gate (modifying hooks run sequentially in priority order)
    if let HookResult::Cancel(reason) = hooks.run_before_tool_call(name.clone(), args.clone()).await {
        return (tc.id.clone(), ToolResult { success: false, output: String::new(), error: Some(format!("cancelled: {reason}")) });
    }
    // Security policy check
    if let Err(e) = security.check(&name, channel.as_deref()).await {
        return (tc.id.clone(), ToolResult { success: false, output: String::new(), error: Some(e.to_string()) });
    }
    // Look up the tool
    let tool = match tools.get(&name) {
        Some(t) => t,
        None => return (tc.id.clone(), ToolResult { success: false, output: String::new(), error: Some(format!("unknown tool: {name}")) }),
    };
    let start = Instant::now();
    let result = tool.execute(args).await.unwrap_or_else(|e| ToolResult { success: false, output: String::new(), error: Some(e.to_string()) });
    hooks.fire_tool_call(&name, &result, start.elapsed()).await;
    (tc.id.clone(), result)
})).await;
```

The implementation in `crates/core/src/agent_loop.rs` lives in the
runtime crate (depends on the concrete `HookRunner` and
`SecurityPolicy`). The kernel ABI in `crates/api/` exposes only the
trait.

### 7.6 `Tool::spec()` default impl

The in-place default shown in §3 — a `ToolSpec` built from `name()`,
`description()`, `parameters_schema()`. A host may override `spec()` to
add version metadata, pre-render the schema for a specific provider,
or merge multiple `parameters` shapes from sub-tools
(`docs/architecture.md:233`).

## 8. Cross-References

- **ABI**: `docs/architecture.md:222-242` (the `Tool` trait surface),
  `:457-475` (concurrent dispatch contract), `:693-711`
  (`SecurityPolicy`).
- **ABI**: `crates/api/src/hooks.rs:75-81` (`HookResult`),
  `:135-261` (`HookHandler`), `:200-203` (`on_tool_call`),
  `:242-248` (`before_tool_call`), `:279-323` (`HookRunner`).
- **Spec (related)**: `docs/specs/learning-loop/02-background-review.md`
  §7.6 uses `filter_by_allowed_tools` for the background-review
  whitelist. Phase 3 / checkpoints calls `Tool::execute` for health
  probes.
- **ADR**: ADR-05 (HooksTraitShape) — pins `HookHandler` to the void /
  modifying split that `before_tool_call` / `on_tool_call` rely on.
- **Source**: `hermes-agent/website/docs/user-guide/features/tools.md`,
  `developer-guide/adding-tools.md`, `hermes-agent/toolsets.py`,
  `hermes-agent/agent/agent.py`.
- **Reference**: `zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:210-377`,
  `zeroclaw/crates/zeroclaw-config/src/schema.rs:4353-4401`
  (`ToolFilterGroup`).
- **Architecture**: `docs/architecture.md` §1, §3, §4.2, §4.4.

## 9. Liteclaw Adaptation

How Core/Tools preserves the **library-not-platform** principle
(`docs/architecture.md` §1):

- **Tools are `Box<dyn Tool>` fields on the `Runtime`.** Each
  `Runtime` is an independent kernel; multiple runtimes in the same
  process have independent toolsets. No global tool registry.
- **The host picks which tools to register.** Liteclaw ships a
  minimal default toolset (`Echo`, `Shell`, `HttpRequest`, `Memory*`)
  and exposes `RuntimeBuilder::tool` as the extension point. No
  plugin manifest, no directory scan, no code-generation step.
- **The security policy is per-Runtime, not global.** One `Runtime`
  can `deny_tool("shell")` while a sibling allows it. Enforced by
  storing the `SecurityPolicy` on the `Runtime`, not on a `LazyLock`
  (per the no-DRY rule, `zeroclaw/AGENTS.md`).
- **The hook gate is host-supplied.** The kernel fires
  `before_tool_call` and `on_tool_call` at the right points, but the
  policy of *what to do* on cancel is the host's. The kernel does
  not bake in audit, rate-limiting, or credential redaction — the
  host implements those as hooks and composes them by priority.
- **The toolset filter is a pure function** of (registered tools,
  policy, capability allowlist, per-turn groups). Deterministic,
  testable, no global state.
- **The two-file Hermes registration collapses to a single
  `Box<dyn Tool>`.** One trait, one registration point, one filter
  pipeline.

## 10. Test Strategy

Tests 1-15 are integration tests under `tests/` (the dispatch layer
needs the full `Runtime`); pure filter unit tests
(`filter_by_allowed_tools`, `filter_tool_specs_for_turn`,
`compute_excluded_mcp_tools`) live inline in the runtime crate as
`#[cfg(test)] mod tests`. Per `AGENTS.md`, every test validates a
real-world scenario: round-trip serialization, error propagation,
trait-object dispatch, iteration-cap enforcement, filter interaction.

1. `tool_register_and_dispatch` — register `WeatherTool`, invoke
   through the runtime, verify `ToolResult` reaches history as
   `ToolResultMessage`.
2. `tool_concurrent_dispatch` — 3 tools, 3 mocked LLM calls, all 3
   run in parallel, each result in the next request.
3. `tool_unknown_name_feeds_back_to_model` — call to
   `nonexistent_tool` produces
   `ToolResult { error: "unknown tool: nonexistent_tool" }`; loop
   continues.
4. `tool_security_policy_denies` — `deny_tool("shell")` blocks shell
   call; result is `ToolResult { error: "denied by policy" }`.
5. `tool_security_policy_requires_approval` —
   `require_approval("http_request")` calls
   `channel.request_approval()`; on deny, tool not invoked, denial
   result fed back.
6. `tool_hook_before_call_cancels` — `before_tool_call` returns
   `Cancel("audit")`; tool not invoked;
   `ToolResult { error: "cancelled: audit" }` in history.
7. `tool_panic_caught_by_catch_unwind` — panicking tool;
   `catch_unwind` recovers;
   `ToolResult { error: "panic recovered" }`; `on_error` fires.
8. `tool_iteration_cap_terminates_loop` — tool always returns "use
   tool X again"; loop exits at `max_iterations` with a graceful
   toolless summary.
9. `tool_spec_default_impl` — `Tool::spec()` returns `ToolSpec` with
   fields equal to `name()`, `description()`, `parameters_schema()`.
10. `tool_execution_failure_does_not_panic_loop` — tool returns
    `Err`; runtime continues.
11. `tool_result_appended_to_history` — after a tool call, the
    `ToolResultMessage { tool_call_id, content }` is in
    `session.history` immediately after the `AssistantToolCalls` it
    answers.
12. `tool_capability_allowlist_filters` —
    `allowed_tools = ["get_weather"]`; LLM's call to `shell` is
    dropped by `filter_by_allowed_tools`; spec list contains only
    `get_weather`.
13. `tool_per_turn_group_filters` — `ToolFilterGroup { mode: Dynamic,
    tools: ["mcp_browser_*"], keywords: ["browse"] }`; a turn whose
    user message does not contain "browse" excludes the matching MCP
    tools.
14. `tool_concurrent_join_all` — 5 tools with 100ms latency each;
    total wall time ~100ms (not ~500ms), proving `join_all`
    parallelism.
15. `tool_timeout_returns_failure` — tool sleeps 60s with 5s
    timeout; returns `ToolResult { error: "timeout after 5s" }`;
    loop continues.

## 11. Open Questions

- **Mutate `args` in `before_tool_call`?** Current decision
  (`crates/api/src/hooks.rs:242-248`): cancel-only. A future
  `HookResult::Modified` variant is possible if host demand emerges.
- **`ToolResult` metadata field?** Current decision: no. `output: String`
  is the model-facing surface; tool-internal diagnostics belong in
  `on_tool_call`. Add a `metadata` field in a future revision if a
  concrete embedder need surfaces.
- **Iteration cap: per-tool or per-turn?** Current decision: per-turn
  (`max_iterations` counts LLM round-trips). Matches ZeroClaw
  `agent.rs:25`. A per-tool counter is out of scope for v1.
- **Register a tool after `build()`?** Current decision: no. The
  `HashMap` is finalized at `build()`; the dispatch hot path stays
  lock-free. Hosts that need dynamic tools rebuild the runtime.
- **Policy filter on spec or call (or both)?** Current decision: both.
  Spec is filtered at step 4; the call is re-checked at step 6 (defense
  in depth, catches a `before_tool_call` hook rename-to-bypass).
