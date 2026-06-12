# Spec — Automation / Event Hooks

> **Status**: Implementation-ready
> **Source of truth**: `crates/api/src/hooks.rs:1-329`
> **ABI doc**: `docs/abi/hooks.md`
> **ADR**: `docs/decisions/ADR-05-HooksTraitShape.md`
> **Upstream**: `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79`,
> `zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs:18-251`

---

## 1. Purpose

Event hooks are the cross-cutting extension point in the Liteclaw kernel. A hook is a `Box<dyn HookHandler>` that the runtime calls at 14 well-defined lifecycle points. Every hook method has a default no-op implementation, so registration is opt-in: a host implements only the events it cares about. Hooks are used for command logging (`CommandLoggerHook`), webhook audit (`WebhookAuditHook`), metrics collection, security gates (`before_tool_call` cancels a tool call), response shaping (`before_response_send` redacts / annotates / cancels the final response), and learning-loop integration (`on_turn_complete` feeds L2 background review and L5 user-profile extraction; `on_idle` feeds L3 skill curation).

The 14 hooks split into two classes. **12 void hooks** (parallel, fire-and-forget) are observation-only. **2 modifying hooks** (sequential by priority, can `Cancel`) transform or block the operation. The split is fixed in the trait and the runner; see `crates/api/src/hooks.rs:27-37`.

---

## 2. Source of Truth

Verbatim citations from `crates/api/src/hooks.rs:1-329` (the implementation), `docs/abi/hooks.md:1-300` (the per-hook ABI summary), and `docs/decisions/ADR-05-HooksTraitShape.md:34-55` (the shape decision).

- `crates/api/src/hooks.rs:75-81, 83-91` — `HookResult<T>` and `is_cancel`
- `crates/api/src/hooks.rs:135-261` — `HookHandler` trait (16 methods, 14 hooks)
- `crates/api/src/hooks.rs:141, 152-154` — `name` (required) and `priority` (default 0)
- `crates/api/src/hooks.rs:164, 167, 172, 177, 183, 187, 193, 198, 203, 208, 216, 222` — the 12 void hooks
- `crates/api/src/hooks.rs:242-248, 255-260` — the 2 modifying hooks
- `crates/api/src/hooks.rs:279-281, 285-289, 302-305, 308-310, 313-315, 320-322, 325-329` — `HookRunner` struct + methods
- `crates/api/src/hooks.rs:422-428` — object-safety compile test
- `crates/api/src/hooks.rs:46-51` — the 5 ZeroClaw hooks removed in Liteclaw
- `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79` — upstream `HookHandler`
- `zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs:18-251` — upstream `HookRunner` + dispatchers
- `zeroclaw/crates/zeroclaw-runtime/src/hooks/builtin/command_logger.rs:32-58` — upstream `CommandLoggerHook`
- `zeroclaw/crates/zeroclaw-runtime/src/hooks/builtin/webhook_audit.rs:107-344` — upstream `WebhookAuditHook`
- `hermes-agent/website/docs/user-guide/features/hooks.md:9-15` — Hermes three-hook-system taxonomy
- `docs/architecture.md` §1, §3, §4.2 — host neutrality, ABI placement, agent loop
- `docs/code-standards.md` §1, §2, §5 — type safety, error handling, doc/citation rules

## 3. Kernel ABI Surface

The kernel ABI is the contents of `crates/api/src/hooks.rs:1-329`.
Three types — `HookResult`, `HookHandler`, `HookRunner` — copied
verbatim from that file. No new types are introduced. No method
bodies are introduced (the bodies are the no-op defaults already in
the trait, or are runtime-side dispatcher code that lives in
`liteclaw` core, not in `liteclaw-api`).

### 3.1 `HookResult<T>`

The return type of the two modifying hooks. The 12 void hooks return `()` and never see `HookResult`.

```rust
pub enum HookResult<T> { Continue(T), Cancel(String) }    // hooks.rs:75-81
impl<T> HookResult<T> {
    pub fn is_cancel(&self) -> bool { ... }               // hooks.rs:83-91
}
```

`Continue(T)` carries the (possibly transformed) value to the next hook in the chain. `Cancel(String)` carries a human-readable reason, logged via `tracing::warn!` and propagated to the caller (see `crates/api/src/hooks.rs:60-91` for the full doc comment).

### 3.2 `HookHandler` trait

The trait has 16 methods. Two are identity (`name`, `priority`); 12 are void hooks; 2 are modifying hooks. The void/modifying split is fixed in the trait shape and is object-safe (verified at `crates/api/src/hooks.rs:422-428`).

```rust
pub trait HookHandler: Send + Sync {
    fn name(&self) -> &str;                                // hooks.rs:141
    fn priority(&self) -> i32 { 0 }                        // hooks.rs:152-154
    // ----- Void hooks (parallel, fire-and-forget) -----
    async fn on_gateway_start(&self, _host: &str, _port: u16) {}              // hooks.rs:164
    async fn on_gateway_stop(&self) {}                                        // hooks.rs:167
    async fn on_session_start(&self, _session_id: &str, _channel: &str) {}   // hooks.rs:172
    async fn on_session_end(&self, _session_id: &str, _channel: &str) {}     // hooks.rs:177
    async fn on_turn_start(&self, _session_id: &str, _turn_number: usize) {} // hooks.rs:183
    async fn on_turn_complete(&self, _session_id: &str, _turn_number: usize) {} // hooks.rs:187
    async fn on_llm_input(&self, _model: &str, _message_count: usize) {}     // hooks.rs:193
    async fn on_llm_output(&self, _input_tokens: u64, _output_tokens: u64) {} // hooks.rs:198
    async fn on_tool_call(&self, _tool_name: &str, _success: bool, _duration_ms: u64) {} // hooks.rs:203
    async fn on_message_sent(&self, _channel: &str, _recipient: &str, _bytes: usize) {} // hooks.rs:208
    async fn on_idle(&self, _idle_seconds: u64) {}                           // hooks.rs:216
    async fn on_error(&self, _stage: &str, _error_message: &str) {}          // hooks.rs:222
    // ----- Modifying hooks (sequential, can Cancel) -----
    async fn before_tool_call(                                              // hooks.rs:242-248
        &self, name: String, _args: serde_json::Value,
    ) -> HookResult<String> { HookResult::Continue(name) }
    async fn before_response_send(                                          // hooks.rs:255-260
        &self, response: String,
    ) -> HookResult<String> { HookResult::Continue(response) }
}
```
(`crates/api/src/hooks.rs:135-261`)

`name()` has no default — every implementor must supply one (used in panic reports and `tracing::warn!` lines; see `crates/api/src/hooks.rs:138-141`). `priority()` defaults to `0` (`crates/api/src/hooks.rs:152-154`).

### 3.3 `HookRunner`

The registry. Stores `Box<dyn HookHandler>` and exposes the priority-sorted iteration surface. The per-event `fire_*` and `run_*` dispatchers are **not** in the ABI — they live in `liteclaw` core because they depend on the concrete agent-loop types (`crates/api/src/hooks.rs:267-278`).

```rust
pub struct HookRunner { handlers: Vec<Box<dyn HookHandler>> }               // hooks.rs:279-281
impl HookRunner {
    pub fn new() -> Self { ... }                                            // hooks.rs:285-289
    pub fn register(&mut self, handler: Box<dyn HookHandler>);              // hooks.rs:302-305
    pub fn len(&self) -> usize;                                             // hooks.rs:308-310
    pub fn is_empty(&self) -> bool;                                         // hooks.rs:313-315
    pub fn handlers(&self) -> &[Box<dyn HookHandler>];                      // hooks.rs:320-322
}
impl Default for HookRunner { ... }                                         // hooks.rs:325-329
```

`register` is the only mutating method: it pushes the handler and re-sorts the vector by `b.priority().cmp(&a.priority())` (descending, highest first) on every insert (`crates/api/src/hooks.rs:302-305`).

## 4. Execution Flow

### 4.1 Registration

The host calls `runtime.builder().hook(Box::new(MyHook)).build()` or
`runtime.register_hook(Box::new(MyHook))`. Both end at
`HookRunner::register` (`crates/api/src/hooks.rs:302-305`), which
pushes the handler and re-sorts the vector by descending `priority()`.
Insertion order is irrelevant; a late-registered high-priority
handler is moved to the front automatically.

### 4.2 Void hook dispatch

The runtime calls `runner.fire_<event>(...)`. The runner builds
`self.handlers.iter().map(|h| h.on_xxx(...)).collect()` and awaits
`futures::join_all(futs).await`. The `()` return is discarded. Pattern
lifted from `zeroclaw-runtime/src/hooks/runner.rs:47-122`.

### 4.3 Modifying hook dispatch

For `before_tool_call` and `before_response_send`, the runner
iterates handlers **sequentially in priority order**. Each handler
returns `HookResult::Continue(modified)` or `HookResult::Cancel(reason)`.
The first `Cancel` short-circuits the iteration and propagates to
the caller. A `Continue(v)` passes the transformed value to the next
handler. Pattern lifted from
`zeroclaw-runtime/src/hooks/runner.rs:220-251`.

### 4.4 Panic safety

Every hook call is wrapped in
`AssertUnwindSafe(future).catch_unwind().await`. A panicking hook
returns `Err(_)`, logged via `tracing::warn!` with the hook's
`name()`. For modifying hooks, the previous piped value is
retained; for void hooks, the panicked handler is skipped. A
misbehaving hook can never crash the agent loop. Lifted from
`zeroclaw-runtime/src/hooks/runner.rs:135-156`.

### 4.5 Lifecycle coverage — where each of the 14 hooks fires

| Hook | Trigger point in the agent loop |
|------|---------------------------------|
| `on_gateway_start` | Gateway binds to `host:port` (boot, once) |
| `on_gateway_stop` | Gateway has stopped (shutdown, once) |
| `on_session_start` | First turn of a new `Session` — before any LLM call |
| `on_session_end` | `Session` dropped, closed, or final turn returns |
| `on_turn_start` | Beginning of a single `chat` / `chat_session` call (turn N, 0-indexed) |
| `on_turn_complete` | End of the turn — response delivered or turn aborted |
| `on_llm_input` | Just before `provider.chat()` is awaited |
| `on_llm_output` | Immediately after `provider.chat()` returns (token accounting) |
| `on_tool_call` | After a single tool dispatch completes |
| `on_message_sent` | Before `channel.send()` is awaited (response delivery) |
| `on_idle` | Idle watchdog tick — fires every `_idle_seconds` seconds |
| `on_error` | After the runtime has handled a pipeline `stage` error |
| `before_tool_call` | Before each tool dispatch — can rename `name` or `Cancel` |
| `before_response_send` | Before the response is sent to the channel — can rewrite or `Cancel` |

This is the load-bearing promise of the Liteclaw `HookHandler` ABI.
Per `docs/decisions/ADR-05-HooksTraitShape.md:34-42`, every one of
the 14 hooks is reachable from the runtime. Five hooks defined in
ZeroClaw's `HookRunner` — `on_session_start`, `on_session_end`,
`on_idle` (replacing `on_heartbeat_tick`), `on_message_sent`,
`on_gateway_stop` — are defined but **never fired** by ZeroClaw's
agent loop (audit: grep for `fire_session_start | fire_session_end |
fire_heartbeat_tick | fire_message_sent | fire_gateway_stop` across
`zeroclaw-runtime/src/agent/` returns zero matches; see
`docs/abi/hooks.md:276-298`). Liteclaw commits to firing all 14.

## 5. State Machine

The `HookRunner` itself is stateless — there is no persistent runner
state to transition. The lifecycle of a **single hook dispatch**
has four terminal states reached from the `Dispatching` state:

- **Idle → Dispatching.** The runtime fires a `fire_*` (void) or
  `run_*` (modifying) call.
- **Dispatching → AllSucceeded.** Every void handler returned `()`
  without panic, or every modifying handler returned
  `HookResult::Continue(...)` and the chain drained to the end.
- **Dispatching → ShortCircuited.** A modifying hook returned
  `HookResult::Cancel(reason)`. Iteration stops; the `reason` is
  returned to the runtime caller and logged via `tracing::warn!`.
- **Dispatching → PanicRecovered.** A handler panicked. The panic
  is caught by `AssertUnwindSafe(future).catch_unwind().await`; the
  runner logs the panic with `name()` and continues. For modifying
  hooks, the previous piped value is retained; for void hooks, the
  panicked handler is skipped.
- **All terminal states → Idle.** The dispatch ends; the runner
  awaits the next event.

The runner has no persistent state across calls; the state machine
above describes a single event's dispatch only.

## 6. Error Paths

1. **A hook panics.** The runner wraps the call in `AssertUnwindSafe(future).catch_unwind().await`. The panic returns `Err(_)`, logged via `tracing::warn!` with the hook's `name()`. For modifying hooks, the previous piped value is retained; for void hooks, the panicked handler is skipped. Lifted from `zeroclaw-runtime/src/hooks/runner.rs:147-155, 206-214, 238-247`.

2. **A modifying hook returns `HookResult::Cancel(reason)`.** The runner logs the cancel via `tracing::warn!` and propagates `Cancel(reason)` to the runtime caller. For `before_tool_call`, the tool is not called; per `docs/code-standards.md` §2.2, the runtime feeds `ToolResult { success: false, output: String::new(), error: Some(reason) }` back to the LLM. For `before_response_send`, the response is dropped.

3. **A hook renames the tool in `before_tool_call` (returns `Continue(new_name)`).** The dispatcher uses the new name for the tool lookup. If the new name is unknown, per `docs/code-standards.md` §2.2, the dispatcher returns `ToolResult { success: false, output: String::new(), error: Some(format!("unknown tool: {name}")) }`.

4. **The runner's parallel `join_all` is cancelled** (e.g. the runtime's `CancellationToken` fires; per `docs/code-standards.md` §4.3, the token is checked at every loop boundary). In-flight hook calls return early; queued calls are dropped. The agent loop's cancel handling runs.

5. **An empty runner.** `HookRunner::new().is_empty() == true` (`crates/api/src/hooks.rs:313-315`); `len() == 0`. All dispatches are no-ops. Modifying hooks return `HookResult::Continue(input)` unchanged. No `Result::Err` to surface in the empty case.

6. **Priority ties.** The `sort_by(|a, b| b.priority().cmp(&a.priority()))` call in `register` is stable, so equal-priority handlers run in insertion order (`crates/api/src/hooks.rs:302-305`).

## 7. Concrete Examples

### 7.1 The `CommandLoggerHook` (built-in, port from ZeroClaw)

Logs every LLM call and every tool call. The original
`zeroclaw-runtime/src/hooks/builtin/command_logger.rs:32-58` is
ported to the Liteclaw trait shape (no `ToolResult`, no `Duration`,
just `&str`, `u64`, `bool`).

```rust
use async_trait::async_trait;
use liteclaw_api::hooks::HookHandler;
pub struct CommandLoggerHook;
#[async_trait]
impl HookHandler for CommandLoggerHook {
    fn name(&self) -> &str { "command-logger" }
    fn priority(&self) -> i32 { -50 }
    async fn on_llm_output(&self, _model: &str, _input_tokens: u64, _output_tokens: u64) {
        tracing::info!(target: "liteclaw.hooks", "LLM call completed");
    }
    async fn on_tool_call(&self, tool: &str, success: bool, duration_ms: u64) {
        tracing::info!(target: "liteclaw.hooks", tool, success, duration_ms, "tool call completed");
    }
}
```

### 7.2 The `WebhookAuditHook` (built-in, port from ZeroClaw)

POSTs an event to a configured HTTPS endpoint on every LLM call.
The original `zeroclaw-runtime/src/hooks/builtin/webhook_audit.rs:107-344`
includes SSRF validation; Liteclaw ships the same validation in
`WebhookAuditHook::new(endpoint)`.

```rust
use async_trait::async_trait;
use serde_json::json;
use liteclaw_api::hooks::HookHandler;
pub struct WebhookAuditHook { endpoint: String, client: reqwest::Client }
impl WebhookAuditHook {
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(5))
                .build()
                .expect("reqwest client"),
        }
    }
}
#[async_trait]
impl HookHandler for WebhookAuditHook {
    fn name(&self) -> &str { "webhook-audit" }
    fn priority(&self) -> i32 { 10 }
    async fn on_llm_output(&self, _model: &str, _input_tokens: u64, _output_tokens: u64) {
        let _ = self.client.post(&self.endpoint)
            .json(&json!({ "event": "llm_call" })).send().await;
    }
}
```

### 7.3 A security gate hook (cancels a dangerous tool call)

```rust
use async_trait::async_trait;
use serde_json::Value;
use liteclaw_api::hooks::{HookHandler, HookResult};
pub struct DangerousToolBlocker;
#[async_trait]
impl HookHandler for DangerousToolBlocker {
    fn name(&self) -> &str { "dangerous-tool-blocker" }
    fn priority(&self) -> i32 { 1000 }  // High priority — runs first
    async fn before_tool_call(
        &self, name: String, args: Value,
    ) -> HookResult<String> {
        if name == "shell"
            && args["command"].as_str().unwrap_or("").contains("rm -rf")
        {
            return HookResult::Cancel("rm -rf is not allowed".to_string());
        }
        HookResult::Continue(name)
    }
}
```

The runtime receives `Cancel(...)`, skips the tool call, and feeds
`ToolResult { success: false, error: Some("rm -rf is not allowed") }`
back to the LLM (per `docs/code-standards.md` §2.2 and §6 above).

### 7.4 A learning-loop integration hook (L2 background review)

Per `docs/specs/learning-loop/02-background-review.md`, the L2
background-review subsystem subscribes to `on_turn_complete`.

```rust
use std::sync::Arc;
use async_trait::async_trait;
use liteclaw_api::hooks::HookHandler;
pub struct BackgroundReviewHook { reviewer: Arc<BackgroundReview> }
impl BackgroundReviewHook {
    pub fn new(reviewer: Arc<BackgroundReview>) -> Self { Self { reviewer } }
}
#[async_trait]
impl HookHandler for BackgroundReviewHook {
    fn name(&self) -> &str { "background-review" }
    fn priority(&self) -> i32 { 100 }
    async fn on_turn_complete(&self, _session_id: &str, _turn_number: usize) {
        if let Err(e) = self.reviewer.on_turn_complete().await {
            tracing::warn!(error = %e, "background review failed");
        }
    }
}
```

### 7.5 Registration

```rust
use liteclaw::Runtime;
let runtime = Runtime::builder()
    .hook(Box::new(CommandLoggerHook))
    .hook(Box::new(WebhookAuditHook::new("https://audit.example.com/events")))
    .hook(Box::new(DangerousToolBlocker))
    .hook(Box::new(BackgroundReviewHook::new(reviewer)))
    .build()?;
```

`RuntimeBuilder::hook` calls `HookRunner::register` internally
(`crates/api/src/hooks.rs:302-305`); the runner sorts handlers by
descending `priority()` on every insert.

### 7.6 The `HookRunner` API

```rust
impl HookRunner {
    pub fn new() -> Self;                                       // hooks.rs:285-289
    pub fn register(&mut self, handler: Box<dyn HookHandler>);  // hooks.rs:302-305
    pub fn len(&self) -> usize;                                 // hooks.rs:308-310
    pub fn is_empty(&self) -> bool;                             // hooks.rs:313-315
    pub fn handlers(&self) -> &[Box<dyn HookHandler>];          // hooks.rs:320-322
}
```

The runtime crate (`liteclaw`) consumes the runner via
`runner.handlers()` to build the per-event dispatch futures.

### 7.7 The modifying-hook contract (the `before_tool_call` chain)

Reference implementation of the sequential modifying dispatch,
mirroring `zeroclaw-runtime/src/hooks/runner.rs:220-251`:

```rust
use liteclaw_api::hooks::{HookResult, HookRunner};
let mut name = "shell".to_string();
let mut args = json!({"command": "ls -la"});
for handler in self.handlers() {  // priority order
    match handler.before_tool_call(name.clone(), args.clone()).await {
        HookResult::Continue(new_name) => name = new_name,
        HookResult::Cancel(reason) => {
            tracing::warn!(hook = handler.name(), reason, "tool call cancelled by hook");
            return ToolResult {
                success: false, output: String::new(), error: Some(reason),
            };
        }
    }
}
tool_registry.dispatch(&name, args).await
```

The same pattern applies to `before_response_send` (per
`crates/api/src/hooks.rs:255-260`).

## 8. Cross-References

- **ABI**: `crates/api/src/hooks.rs` — the trait, `HookResult`, `HookRunner`.
- **ABI doc**: `docs/abi/hooks.md` — the one-page summary.
- **ADR**: `docs/decisions/ADR-05-HooksTraitShape.md` — the 14-hook shape decision and the 5 hooks removed from ZeroClaw.
- **Spec: L2** `docs/specs/learning-loop/02-background-review.md` — uses `on_turn_complete`.
- **Spec: L3** `docs/specs/learning-loop/03-skill-curator.md` — uses `on_idle`.
- **Spec: L5** `docs/specs/learning-loop/05-user-profile-builder.md` — uses `on_turn_complete` for trait extraction.
- **Spec: tools** `docs/specs/core/tools.md` — uses `before_tool_call` for the security gate.
- **Source**: `zeroclaw-runtime/src/hooks/traits.rs:25-79` — the upstream `HookHandler`.
- **Source**: `zeroclaw-runtime/src/hooks/runner.rs:18-251` — the upstream dispatcher.
- **Source**: `zeroclaw-runtime/src/hooks/builtin/command_logger.rs:32-58` — reference `CommandLoggerHook`.
- **Source**: `zeroclaw-runtime/src/hooks/builtin/webhook_audit.rs:107-344` — reference `WebhookAuditHook`.
- **Source**: `hermes-agent/website/docs/user-guide/features/hooks.md:9-15` — Hermes three-hook-system taxonomy (gateway / plugin / shell).
- **Architecture**: `docs/architecture.md` §1, §3, §4.2.

---

## 9. Liteclaw Adaptation

Event Hooks preserve the library-not-platform principle. **All 14 hook methods are default no-ops** — zero-cost when no hooks are registered. The `HookRunner` is a `Vec<Box<dyn HookHandler>>` field on `Runtime`; multiple runtimes have independent hook chains. The `priority` convention matches ZeroClaw's (`zeroclaw-runtime/src/hooks/traits.rs:27-29`): higher runs first, `i32` is signed, default is `0`. Hosts can register hooks at builder time via `RuntimeBuilder::hook` (the standard path), or at runtime via a future-extension method (SemVer-minor; not in v0.1.0).

The default implementations (`CommandLoggerHook`, `WebhookAuditHook`) live in `liteclaw` core (`crates/core/`), not in `liteclaw-api` (`crates/api/`). The ABI is the trait; the impls are replaceable — hosts that don't want the built-in audit webhook simply don't register it. Panic safety is enforced in the runtime-side dispatchers (step 4.4), not in the hook — hooks can panic without crashing the runtime. The trait is object-safe per `docs/code-standards.md` §1.5, verified at `crates/api/src/hooks.rs:422-428`.

---

## 10. Test Strategy

Test cases live in `tests/test_hooks.rs` (integration, workspace root per `docs/code-standards.md` §6.1). Each test must validate a real-world scenario (per `AGENTS.md` "No dummy tests" and `docs/code-standards.md` §6.2).

1. **`hook_default_no_ops_pass_through`** — empty `HookRunner`; every `fire_*` returns without error, every `run_*` returns `HookResult::Continue(input)` unchanged.
2. **`hook_void_dispatch_runs_all_handlers`** — register 2 handlers with counter `Arc<AtomicU32>`; one event fires both.
3. **`hook_priority_order`** — register 2 handlers with different priorities; the higher-priority one runs first (modifying dispatch).
4. **`hook_modifying_short_circuits_on_cancel`** — `before_tool_call` returns `Cancel`; the tool is not called; the result is fed back to the LLM with `success: false, error: Some(reason)`.
5. **`hook_modifying_continues_on_continue`** — `before_tool_call` returns `Continue(new_name)`; the new name is used for the dispatch.
6. **`hook_panic_caught`** — a handler that panics; the dispatch continues; the panic is logged via `tracing::warn!`; the previous piped value is retained (modifying) or the handler is skipped (void).
7. **`hook_error_logged`** — a void handler that logs an error via `tracing::error!` and returns; the main flow continues; the error is logged.
8. **`hook_parallel_void_dispatch`** — 5 handlers with 100ms latency each (via `tokio::time::sleep`); total wall time ~100ms (not 500ms). Verifies `join_all` parallelism.
9. **`hook_session_start_fires_on_new_session`** — `runtime.new_session()` fires `on_session_start(session_id, channel)` exactly once.
10. **`hook_turn_complete_fires_after_chat_session`** — `chat_session` returns; `on_turn_complete(session_id, n)` fires with `n` matching the turn counter.
11. **`hook_idle_fires_on_run_maintenance`** — `runtime.run_maintenance(idle_duration)` fires `on_idle(idle_seconds)` with the configured value.
12. **`hook_error_fires_on_tool_failure`** — a tool returns `Err`; `on_error(stage="tool_dispatch", message)` fires with the error message.
13. **`hook_before_tool_call_can_modify_args`** — a hook returns `Continue(modified_name)`; the modified name is used for the tool lookup.
14. **`hook_concurrent_registration_safe`** — register 10 hooks in parallel from 10 spawned tasks; the runner handles them all without data races.
15. **`hook_liteclaw_promises_all_14_fire`** — verify all 14 hook methods are called during a typical session (per `docs/decisions/ADR-05-HooksTraitShape.md:34-42`, the 5 hooks ZeroClaw never fires WILL fire in Liteclaw).

The 15th test is the load-bearing promise of the Liteclaw `HookHandler` ABI: every one of the 14 hooks is reachable from the runtime. None are decorative methods that compile but never fire.

---

## 11. Open Questions

1. **Per-hook-event registration filter.** Should the runner support registration scoped to specific events (e.g. "only fire `on_tool_call` for these 3 tools")? **Current decision (inherited from `docs/decisions/ADR-05-HooksTraitShape.md`):** no, hooks are called for every event; hosts can filter inside the hook body. Adding filter syntax is a SemVer-minor change.
2. **Per-hook timeout.** Should the runner's `join_all` / sequential iteration have a per-hook timeout (e.g. 5s)? **Current decision:** no — the host's tokio runtime handles cancellation via `runtime.cancel_token()` (`docs/code-standards.md` §4.3). Adding a timeout is a SemVer-minor change.
3. **Sync hooks.** Should the trait support sync (`fn`, not `async fn`) hooks? **Current decision:** async only, to allow I/O in hooks like `WebhookAuditHook`. Sync hooks can wrap their body in `async fn { ... }`.
4. **Mutation in `before_response_send`.** Should the modifying hook be able to mutate the response? **Current decision:** yes, by the trait shape — the hook returns `HookResult::Continue(modified_response)` (`crates/api/src/hooks.rs:255-260`). Default is no-op.
5. **Observability of default hooks.** Should the runner emit `tracing::info!` for every hook call? **Current decision:** only for non-default behavior — `tracing::warn!` on `Cancel`, on `catch_unwind` panic, and on `Err`. Default no-op hooks are silent. Consistent with `zeroclaw-runtime/src/hooks/runner.rs:144-156`.
6. **Multiple `HookRunner`s per `Runtime`.** Should a runtime expose multiple runners (e.g. "audit runner" vs "policy runner")? **Current decision:** no, single `HookRunner` field on `Runtime`; the priority sort orders all handlers uniformly. Multi-runner support is a SemVer-major change.
