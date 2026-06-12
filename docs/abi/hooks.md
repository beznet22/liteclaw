# HookHandler — Kernel ABI

> **Module**: `crates/api/src/hooks.rs`
> **Status**: Stable ABI surface — embedders depend on it
> **Source of truth**: `crates/api/src/hooks.rs:1-329` (trait, `HookResult`, `HookRunner`)

---

## 1. Purpose

The `HookHandler` trait is the cross-cutting extension point in the
Liteclaw kernel. It fires at 14 well-defined lifecycle points in the
agent runtime (gateway start/stop, session start/end, turn start/complete,
LLM input/output, tool dispatch, idle, error) and lets embedders observe
or gate those transitions. Adapted from ZeroClaw's `HookHandler`
([`zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79`](
../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs)) and
re-expressed in host-neutral primitives (`&str`, `u64`, `usize`, `bool`,
`serde_json::Value`) — no `ChatMessage`, `ChannelMessage`, `ToolResult`,
or `Duration` in the surface. The trait is **object-safe** per
[`docs/architecture.md`](../architecture.md) §5 and storable as
`Box<dyn HookHandler>` inside the `HookRunner` dispatcher
([`hooks.rs:135`](../../crates/api/src/hooks.rs)).

The 14 hooks split into two classes: **12 void hooks** dispatched in
parallel via `join_all` (fire-and-forget, for metrics/audit), and
**2 modifying hooks** dispatched sequentially in priority order with
short-circuit on `Cancel` (for security gates and response shaping).
The split is fixed in the trait: void hooks cannot affect control flow,
and modifying hooks cannot return `()`. See
[`hooks.rs:27-37`](../../crates/api/src/hooks.rs).

---

## 2. Source of Truth

| Citation | What it pins |
|----------|--------------|
| `crates/api/src/hooks.rs:75-91` | `HookResult<T>` definition + `is_cancel` |
| `crates/api/src/hooks.rs:135-261` | `HookHandler` trait (16 methods, 14 hooks) |
| `crates/api/src/hooks.rs:279-329` | `HookRunner` struct + methods |
| `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79` | Upstream trait (ZeroClaw) |
| `zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs:18-251` | Upstream runner + dispatchers |
| `zeroclaw/crates/zeroclaw-runtime/src/hooks/builtin/command_logger.rs:32-58` | Reference `CommandLoggerHook` (void observer) |
| `zeroclaw/crates/zeroclaw-runtime/src/hooks/builtin/webhook_audit.rs:250-344` | Reference `WebhookAuditHook` (modifying + void pair) |
| `hermes-agent/website/docs/user-guide/features/hooks.md:9-15` | Hermes hook taxonomy (gateway / plugin / shell — comparison reference only) |
| `docs/architecture.md` §1, §3, §5 | Host-neutrality, ABI placement, object-safety rules |
| `docs/code-standards.md` §5.3 | Inline `file:line` citation rule |

---

## 3. Kernel ABI Surface

### 3.1 `HookResult<T>` — the modifying-hook return type

```rust
pub enum HookResult<T> {
    Continue(T),
    Cancel(String),
}

impl<T> HookResult<T> {
    pub fn is_cancel(&self) -> bool { ... }
}
```

[`hooks.rs:75-91`](../../crates/api/src/hooks.rs). Identical shape to
ZeroClaw's [`hooks/traits.rs:11-20`](
../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs).
`Continue(T)` carries the (possibly transformed) value; `Cancel(String)`
carries a human-readable reason surfaced in logs and propagated to the
caller.

### 3.2 `HookHandler` trait — 16 methods, 14 hooks

All 14 hooks have **default no-op implementations**. `name()` has no
default (required for log correlation); `priority()` defaults to `0`.
Object safety is verified by the compile-time test at
[`hooks.rs:422-428`](../../crates/api/src/hooks.rs).

#### Identity (2)

```rust
fn name(&self) -> &str;                               // hooks.rs:141 — required
fn priority(&self) -> i32 { 0 }                       // hooks.rs:152-154
```

#### Void hooks (12) — parallel, fire-and-forget

```rust
async fn on_gateway_start(&self, _host: &str, _port: u16) {}              // hooks.rs:164
async fn on_gateway_stop(&self) {}                                         // hooks.rs:167
async fn on_session_start(&self, _session_id: &str, _channel: &str) {}    // hooks.rs:172
async fn on_session_end(&self, _session_id: &str, _channel: &str) {}      // hooks.rs:177
async fn on_turn_start(&self, _session_id: &str, _turn_number: usize) {}  // hooks.rs:183
async fn on_turn_complete(&self, _session_id: &str, _turn_number: usize) {} // hooks.rs:187
async fn on_llm_input(&self, _model: &str, _message_count: usize) {}      // hooks.rs:193
async fn on_llm_output(&self, _input_tokens: u64, _output_tokens: u64) {}// hooks.rs:198
async fn on_tool_call(&self, _tool_name: &str, _success: bool, _duration_ms: u64) {} // hooks.rs:203
async fn on_message_sent(&self, _channel: &str, _recipient: &str, _bytes: usize) {} // hooks.rs:208
async fn on_idle(&self, _idle_seconds: u64) {}                            // hooks.rs:216
async fn on_error(&self, _stage: &str, _error_message: &str) {}           // hooks.rs:222
```

#### Modifying hooks (2) — sequential, can `Cancel`

```rust
async fn before_tool_call(
    &self,
    name: String,
    _args: serde_json::Value,
) -> HookResult<String> { HookResult::Continue(name) }                     // hooks.rs:242-248

async fn before_response_send(
    &self,
    response: String,
) -> HookResult<String> { HookResult::Continue(response) }                // hooks.rs:255-260
```

`before_tool_call` returns only the renamed `name` — `args` transformation
is host-specific and intentionally out of scope. `before_response_send`
is a Liteclaw addition; ZeroClaw has no equivalent because it lacks a
first-class "response envelope" type.

### 3.3 `HookRunner` — the registry

```rust
pub struct HookRunner {
    handlers: Vec<Box<dyn HookHandler>>,
}
```

[`hooks.rs:279-281`](../../crates/api/src/hooks.rs). The struct holds
trait objects only — no per-hook dispatch logic. The `fire_*` and
`run_*` dispatchers live in the runtime crate (`liteclaw-runtime`)
because they depend on the concrete agent-loop types.

```rust
impl HookRunner {
    pub fn new() -> Self { ... }                                           // hooks.rs:285-289
    pub fn register(&mut self, handler: Box<dyn HookHandler>) { ... }      // hooks.rs:302-305
    pub fn len(&self) -> usize { ... }                                     // hooks.rs:308-310
    pub fn is_empty(&self) -> bool { ... }                                 // hooks.rs:313-315
    pub fn handlers(&self) -> &[Box<dyn HookHandler>] { ... }              // hooks.rs:320-322
}
impl Default for HookRunner { ... }                                        // hooks.rs:325-329
```

`register` is the only mutating method: it pushes the handler and
re-sorts the vector by `b.priority().cmp(&a.priority())` (descending)
on every insert. Late registration of a high-priority handler reorders
existing ones correctly.

---

## 4. Execution Flow

1. **Priority-sorted registration.** `HookRunner::register` calls
   `self.handlers.push(handler)` then
   `sort_by(|a, b| b.priority().cmp(&a.priority()))`
   ([`hooks.rs:302-305`](../../crates/api/src/hooks.rs)). Insertion
   order is irrelevant; a late high-priority handler reorders the
   vector. Matches ZeroClaw's
   [`hooks/runner.rs:36-41`](
   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs).
2. **Parallel void dispatch.** For each void event, the runtime crate
   builds `let futs = handlers.iter().map(h.on_xxx).collect();` and
   awaits `join_all(futs).await`. The `()` return is discarded. Pattern
   from [`hooks/runner.rs:47-122`](
   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs).
3. **Sequential modifying dispatch.** For each modifying event, the
   runtime iterates handlers in priority order. The output of each
   `Continue(v)` is piped into the next handler's input. A `Cancel`
   short-circuits the chain and propagates to the caller. Pattern from
   [`hooks/runner.rs:128-319`](
   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs).
4. **Panic safety via `catch_unwind`.** Each handler call is wrapped
   in `AssertUnwindSafe(future).catch_unwind().await`. On `Err(_)`
   (panic), the runner logs the error with the hook's `name()` and
   continues: with the previous value (modifying) or by skipping
   (void). A misbehaving hook can never crash the agent loop.
5. **No `Result::Err` reaches the caller.** Hooks return `()` (void)
   or `HookResult<T>` (modifying). Per
   [`docs/architecture.md`](../architecture.md) §6, a panicking
   handler is the only error path.

---

## 5. Lifecycle Coverage

| # | Hook | Trigger point in the agent loop |
|---|------|---------------------------------|
| 1 | `on_gateway_start` | Gateway binds to `host:port` (boot, once) |
| 2 | `on_gateway_stop` | Gateway has stopped (shutdown, once) |
| 3 | `on_session_start` | First turn of a new `Session` — before any LLM call |
| 4 | `on_session_end` | `Session` dropped, closed, or `chat_session` returns its final value |
| 5 | `on_turn_start` | Beginning of a single `chat` / `chat_session` call (turn N, 0-indexed) |
| 6 | `on_turn_complete` | End of the turn — response delivered or turn aborted |
| 7 | `on_llm_input` | Just before `provider.chat()` is awaited (request payload built) |
| 8 | `on_llm_output` | Immediately after `provider.chat()` returns (token accounting) |
| 9 | `on_tool_call` | After a single tool dispatch completes (fires once per call) |
| 10 | `on_message_sent` | Just before `channel.send()` is awaited (response delivery) |
| 11 | `on_idle` | Idle watchdog tick — fires every `_idle_seconds` seconds |
| 12 | `on_error` | After the runtime has handled a pipeline `stage` error (observation only) |
| 13 | `before_tool_call` | Before each tool dispatch — can rename `name` or `Cancel` |
| 14 | `before_response_send` | Before the response is sent to the channel — can rewrite or `Cancel` |

---

## 6. Error Paths

- **`HookResult::Cancel(reason)` (modifying hooks).** A handler returned
  `Cancel`. The runner returns `HookResult::Cancel(reason)` to the
  caller. `before_tool_call` cancel → runtime skips the call and feeds
  `ToolResult { success: false, error: reason }` back to the LLM
  (per [`docs/code-standards.md`](../code-standards.md) §2.2).
  `before_response_send` cancel → runtime drops the response.
- **Handler panic.** `AssertUnwindSafe(future).catch_unwind().await`
  returns `Err(_)`. The runner logs the panic with `name()` and
  continues. For modifying hooks, the previous value is retained; for
  void hooks, the panicked handler is skipped. Lifted from
  [`hooks/runner.rs:147-155, 206-214, 238-247`](
  ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs).
- **`HookResult::Continue` after a transform.** The new value
  propagates to the next handler in the chain. A `Continue(input_unchanged)`
  is a no-op transform.
- **`is_cancel()` convenience.** `Cancel(_).is_cancel() == true`
  ([`hooks.rs:88-90`](../../crates/api/src/hooks.rs));
  `Continue(_).is_cancel() == false`. For audit log lines that only
  need the cancel bit.
- **Empty runner.** `HookRunner::new().is_empty() == true`; `len() ==
  0`. All dispatches are no-ops; modifying hooks return
  `HookResult::Continue(input)` unchanged. Per
  [`hooks.rs:555-561`](../../crates/api/src/hooks.rs).
- **Priority ties.** `sort_by_key(|h| std::cmp::Reverse(h.priority()))`
  is stable, so equal-priority handlers run in insertion order
  ([`hooks/runner.rs:39-40`](
  ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs)).

---

## 7. Cross-References

- [`docs/architecture.md`](../architecture.md) §1, §3, §5, §6
- [`docs/code-standards.md`](../code-standards.md) §5
- [`docs/library-docs.md`](../library-docs.md) — embedder entry point
- [`docs/specs/hooks/`](../specs/hooks/) — per-mechanism deep spec
  (when it lands per `docs/build-plan.md` §3)
- [`docs/features/observability/overview.md`](../features/observability/overview.md)
- [`zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79`](
  ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs)
- [`zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs:18-251`](
  ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs)
- [`hermes-agent/website/docs/user-guide/features/hooks.md:9-15`](
  ../../../../hermes-agent/website/docs/user-guide/features/hooks.md) —
  Hermes comparison (gateway / plugin / shell hooks)

---

## 8. Liteclaw Adaptation

Per [`docs/architecture.md`](../architecture.md) §1, the kernel ABI is
host-neutral: the runtime core must not leak ZeroClaw's agent-loop
internals to embedders. The 14-hook shape is the smallest surface that
captures every transition an embedder would reasonably want to observe
or gate. Liteclaw strips ZeroClaw's five type-coupled hooks
(`before_model_resolve`, `before_prompt_build`, `before_llm_call`,
`on_message_received`, `on_message_sending`) per
[`hooks.rs:46-51`](../../crates/api/src/hooks.rs), and adds four
host-neutral primitives: `on_turn_start` / `on_turn_complete` (turn
model), `before_response_send` (response envelope), and `on_idle`
(replaces ZeroClaw's `on_heartbeat_tick` with idle duration as the
signal). Embedders that need ZeroClaw-style prompt/model gating
implement it inside their host, not in the kernel ABI.

### 8.1 Holes in ZeroClaw's runtime — five hooks defined but never fired

ZeroClaw's `HookRunner` defines five `fire_*` dispatchers that are
**never called** from `zeroclaw-runtime/src/agent/loop_.rs` (audit: a
grep for `fire_session_start | fire_session_end | fire_heartbeat_tick
| fire_message_sent | fire_gateway_stop` across
`crates/zeroclaw-runtime/src/agent/` returns zero matches). They are
dead dispatchers in the upstream codebase — the methods exist
([`hooks/runner.rs:56-122`](
../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs))
but the agent loop never invokes them.

| Hook (Liteclaw name) | ZeroClaw site | ZeroClaw status | Liteclaw promise |
|---------------------|---------------|------------------|------------------|
| `on_session_start` | `hooks/runner.rs:61-68` | Defined, never fired in `agent/loop_.rs` | **Will fire** at first turn of every new `Session` |
| `on_session_end` | `hooks/runner.rs:70-77` | Defined, never fired | **Will fire** on `Session` drop / final turn |
| `on_idle` (Liteclaw replacement for `on_heartbeat_tick`) | `hooks/runner.rs:115-122` | Defined, never fired | **Will fire** from the runtime's idle watchdog |
| `on_message_sent` | `hooks/runner.rs:106-113` | Defined, never fired | **Will fire** before every `channel.send()` |
| `on_gateway_stop` | `hooks/runner.rs:56-59` | Defined, never fired | **Will fire** at gateway shutdown |

This is the load-bearing promise of the Liteclaw `HookHandler` ABI:
every one of the 14 hooks is reachable from the runtime. None are
decorative methods that compile but never fire. The runtime crate
(`liteclaw-runtime`) is the implementation site; this file is the
contract that pins the wiring.
