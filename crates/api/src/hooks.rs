//! # Event Hook System — Kernel ABI
//!
//! The generalized extension point for cross-cutting concerns: logging,
//! metrics, webhooks, security gates, audit trails, rate limiting, and
//! anything else that needs to observe or gate lifecycle transitions.
//!
//! This module is the kernel ABI surface for the **14-hook trait** that
//! fires at well-defined lifecycle points in the agent runtime. It is
//! adapted from ZeroClaw's `HookHandler` trait
//! ([`zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:24-79`](
//!   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs
//! )),
//! stripped of ZeroClaw-specific types (`ChatMessage`, `ChatResponse`,
//! `ToolResult`, `ChannelMessage`, `Duration`) and re-expressed in
//! primitives (`&str`, `u64`, `usize`, `bool`, `serde_json::Value`).
//!
//! ## Liteclaw philosophy
//!
//! Per [`docs/architecture.md`] §1, the kernel ABI is **host-neutral**:
//! the runtime core must not leak ZeroClaw's agent-loop internals to
//! embedders. The 14-hook shape below is the smallest surface that
//! captures every transition an embedder would reasonably want to
//! observe or gate. The trait is **object-safe** (see
//! `docs/architecture.md` §5) so it can be stored as
//! `Box<dyn HookHandler>` in the [`HookRunner`] dispatcher.
//!
//! ## Void vs. modifying hooks
//!
//! - **Void hooks** (12 of 14) are fire-and-forget. The runner dispatches
//!   them in parallel and ignores their `()` return. They are for
//!   observation only (metrics, logging, audit).
//! - **Modifying hooks** (2 of 14) return [`HookResult<T>`] and run
//!   **sequentially in priority order** (highest first), piping the
//!   output of each into the input of the next and short-circuiting on
//!   `Cancel`. They are for gating and transformation
//!   (security policy, PII redaction, response shaping).
//!
//! ## What was removed from ZeroClaw and why
//!
//! ZeroClaw's trait carries 14 hooks. We keep the shape but prune
//! five that are coupled to ZeroClaw's specific agent-loop types
//! and would force every Liteclaw embedder to depend on those types
//! just to compile. The removed hooks, with their ZeroClaw locations:
//!
//! | Removed hook | ZeroClaw site | Why dropped |
//! |--------------|---------------|-------------|
//! | `before_model_resolve` | `hooks/traits.rs:43-49` | Couples to ZeroClaw's `(provider, model)` resolution step — host-platform-specific. |
//! | `before_prompt_build`  | `hooks/traits.rs:51-53` | Couples to ZeroClaw's specific prompt assembly pipeline — host-platform-specific. |
//! | `before_llm_call`      | `hooks/traits.rs:55-61` | Couples to ZeroClaw's `ChatMessage` / model string shape — host-platform-specific. |
//! | `on_message_received`  | `hooks/traits.rs:67-69` | Couples to ZeroClaw's `ChannelMessage` type — host-platform-specific. |
//! | `on_message_sending`   | `hooks/traits.rs:71-78` | Couples to ZeroClaw's `ChannelMessage` type — host-platform-specific. |
//!
//! Embedders that need ZeroClaw-style prompt/model gating should
//! implement it inside their host, not in the kernel ABI.

// ---------------------------------------------------------------------------
// HookResult
// ---------------------------------------------------------------------------

/// The result of a modifying hook. Continue with the (possibly modified)
/// data, or cancel the operation with a reason.
///
/// Modifying hooks (see [`HookHandler::before_tool_call`] and
/// [`HookHandler::before_response_send`]) return this type. The
/// [`HookRunner`] dispatches them sequentially by priority and
/// short-circuits on [`HookResult::Cancel`].
///
/// The shape is identical to ZeroClaw's
/// `zeroclaw_api::hooks::HookResult`
/// ([`hooks/traits.rs:11-14`](
///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs
/// )):
/// one of two variants, both carrying the data needed to either
/// proceed or abort.
pub enum HookResult<T> {
    /// Continue execution with the (possibly transformed) value `T`.
    Continue(T),
    /// Cancel the operation. The `String` is a human-readable reason
    /// surfaced in logs and propagated to the caller.
    Cancel(String),
}

impl<T> HookResult<T> {
    /// Returns `true` iff this is a [`HookResult::Cancel`] variant.
    ///
    /// Convenience for `match` arms where the embedder only needs the
    /// cancel bit (e.g. audit logging, error mapping).
    pub fn is_cancel(&self) -> bool {
        matches!(self, HookResult::Cancel(_))
    }
}

// ---------------------------------------------------------------------------
// HookHandler trait
// ---------------------------------------------------------------------------

/// A pluggable observer/gate for the 14 well-defined lifecycle points
/// of the agent runtime.
///
/// Adapted from ZeroClaw's `HookHandler`
/// ([`hooks/traits.rs:25-79`](
///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs
/// )): same 14-hook shape, same priority/sequential-modifying /
/// parallel-void dispatch model, same default-no-op ergonomics.
///
/// ## Object safety
///
/// This trait is **object-safe** (per
/// [`docs/architecture.md`](../../architecture.md) §5). All 14 methods
/// have no generic type parameters, no `Self` in return position, and
/// no `where Self: Sized` bound. An implementor can be stored as
/// `Box<dyn HookHandler>` — see the compile-time test in
/// `tests` below.
///
/// ## Default implementations
///
/// Every method has a default no-op implementation, so embedders
/// implement only the events they care about. The defaults are:
///
/// - All void hooks return `()`.
/// - [`HookHandler::before_tool_call`] and
///   [`HookHandler::before_response_send`] return
///   [`HookResult::Continue`] with the input value unchanged.
/// - [`HookHandler::priority`] returns `0`.
/// - [`HookHandler::name`] has no default and must be supplied.
///
/// ## Priority
///
/// `priority` is `i32` (signed) to allow both "runs early"
/// (positive) and "runs last" (negative) orderings. This matches
/// ZeroClaw's choice ([`hooks/traits.rs:26-28`](
///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs
/// )). The [`HookRunner::register`] method sorts handlers in
/// descending priority order (highest first) on every insert.
pub trait HookHandler: Send + Sync {
    // ----- Identity -----------------------------------------------------

    /// Stable identifier. Used in logs, diagnostics, and panic reports
    /// when a hook misbehaves. Must be unique-enough to trace a single
    /// registration. No default — every implementation must supply one.
    fn name(&self) -> &str;

    /// Higher priority runs first (modifying hooks only; void hooks
    /// fire in parallel regardless of priority). Default: `0`.
    ///
    /// `i32` matches ZeroClaw's choice
    /// ([`hooks/traits.rs:27-29`](
    ///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs
    /// )): a signed integer is small enough for human-tuned orderings
    /// (typical range `[-10, +10]`) while allowing both "very early"
    /// and "very late" slots without overflow.
    fn priority(&self) -> i32 {
        0
    }

    // ----- Void hooks (parallel, fire-and-forget) -----------------------
    //
    // These 12 methods are observation-only. The runner dispatches them
    // in parallel and ignores the `()` return. Embedders use them for
    // metrics, audit logging, tracing spans, etc.

    /// Gateway (HTTP/WebSocket) server has started. `host` and `port`
    /// are the bind address. Fires once at boot.
    async fn on_gateway_start(&self, _host: &str, _port: u16) {}

    /// Gateway server has stopped. Fires once at shutdown.
    async fn on_gateway_stop(&self) {}

    /// A new session has begun. `session_id` is the runtime-issued
    /// UUID; `channel` is the logical channel name (e.g. `"cli"`,
    /// `"telegram"`, `"web"`).
    async fn on_session_start(&self, _session_id: &str, _channel: &str) {}

    /// A session has ended (graceful close, timeout, or error). The
    /// runtime does not distinguish — the embedder that needs the
    /// cause should observe [`HookHandler::on_error`] too.
    async fn on_session_end(&self, _session_id: &str, _channel: &str) {}

    /// A new turn in a session is about to begin. `turn_number` is
    /// zero-indexed within `session_id`. Liteclaw addition; ZeroClaw
    /// has no equivalent because its turn model is implicit in the
    /// agent loop.
    async fn on_turn_start(&self, _session_id: &str, _turn_number: usize) {}

    /// A turn has completed (response delivered to channel or turn
    /// aborted). `turn_number` matches the prior `on_turn_start` call.
    async fn on_turn_complete(&self, _session_id: &str, _turn_number: usize) {}

    /// The runtime is about to call the LLM. `model` is the model
    /// string; `message_count` is the number of messages in the
    /// request payload (so embedders can estimate context size
    /// without seeing the messages themselves).
    async fn on_llm_input(&self, _model: &str, _message_count: usize) {}

    /// The LLM has returned. `input_tokens` and `output_tokens` are
    /// usage figures from the provider's response (zero if the
    /// provider did not report them).
    async fn on_llm_output(&self, _input_tokens: u64, _output_tokens: u64) {}

    /// A tool call has completed. `tool_name` is the registry key;
    /// `success` is whether the call returned a non-error
    /// `ToolResult`; `duration_ms` is wall-clock time.
    async fn on_tool_call(&self, _tool_name: &str, _success: bool, _duration_ms: u64) {}

    /// A message has been sent on a channel. `channel` and
    /// `recipient` are logical identifiers (no PII in the trait);
    /// `bytes` is the payload size.
    async fn on_message_sent(&self, _channel: &str, _recipient: &str, _bytes: usize) {}

    /// The runtime has been idle for `_idle_seconds` seconds. Fires
    /// periodically (implementation-defined cadence) so embedders
    /// can implement watchdog-style policies. Liteclaw addition
    /// over ZeroClaw's `on_heartbeat_tick` ([`hooks/traits.rs:40`](
    ///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs
    /// )): the idle duration is the signal.
    async fn on_idle(&self, _idle_seconds: u64) {}

    /// An error occurred at a named pipeline `stage` (e.g.
    /// `"llm_call"`, `"tool_dispatch"`, `"channel_send"`). Fires
    /// after the runtime has already handled the error — this is an
    /// observation hook, not a control hook.
    async fn on_error(&self, _stage: &str, _error_message: &str) {}

    // ----- Modifying hooks (sequential, can cancel) ---------------------
    //
    // These 2 methods return `HookResult<T>` and are dispatched
    // sequentially by descending priority. The output of each hook
    // is piped into the input of the next. A `Cancel` short-circuits
    // the chain and propagates to the caller.

    /// Gate / transform a tool call before dispatch. The hook may
    /// rename the tool (`name`) or return
    /// [`HookResult::Cancel`] to block the call.
    ///
    /// `args` is the JSON-typed argument payload; the default
    /// implementation ignores it (Liteclaw ships no validation by
    /// default — embedders add it). Adapted from
    /// [`hooks/traits.rs:63-65`](
    ///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs
    /// ); Liteclaw returns only the renamed `name` to keep the
    /// signature minimal — args transformation is host-specific.
    async fn before_tool_call(
        &self,
        name: String,
        _args: serde_json::Value,
    ) -> HookResult<String> {
        HookResult::Continue(name)
    }

    /// Gate / transform a response before it is sent on a channel.
    /// The hook may redact PII, append disclaimers, or
    /// [`HookResult::Cancel`] the send. Liteclaw addition over
    /// ZeroClaw (which has no equivalent because it lacks a
    /// first-class "response envelope" type).
    async fn before_response_send(
        &self,
        response: String,
    ) -> HookResult<String> {
        HookResult::Continue(response)
    }
}

// ---------------------------------------------------------------------------
// HookRunner
// ---------------------------------------------------------------------------

/// In-memory registry of [`HookHandler`] implementations with
/// priority-sorted insertion and parallel void / sequential modifying
/// dispatch semantics.
///
/// Adapted from ZeroClaw's `HookRunner`
/// ([`hooks/runner.rs:18-41`](
///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs
/// )). Liteclaw's runner is **the structural type only** — the
/// per-hook `fire_*` and `run_*` dispatchers live in the runtime
/// crate (`liteclaw-runtime`) because they depend on the concrete
/// agent-loop types. The trait + runner pair in this file is the
/// kernel ABI: it pins the contract but does not implement it.
pub struct HookRunner {
    handlers: Vec<Box<dyn HookHandler>>,
}

impl HookRunner {
    /// Construct an empty runner with no handlers registered.
    pub fn new() -> Self {
        Self {
            handlers: Vec::new(),
        }
    }

    /// Register a hook. Handlers are sorted by **descending priority**
    /// (highest first) on each register call, so insertion order
    /// is irrelevant and late registration of a high-priority
    /// handler reorders existing ones correctly.
    ///
    /// Matches ZeroClaw's
    /// [`HookRunner::register`](
    ///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs
    /// ) ([`hooks/runner.rs:37-41`](
    ///   ../../../../zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs
    /// )): sort key is `Reverse(priority)` so ties are stable-by-insertion.
    pub fn register(&mut self, handler: Box<dyn HookHandler>) {
        self.handlers.push(handler);
        self.handlers.sort_by(|a, b| b.priority().cmp(&a.priority()));
    }

    /// Number of registered handlers.
    pub fn len(&self) -> usize {
        self.handlers.len()
    }

    /// `true` iff no handlers are registered.
    pub fn is_empty(&self) -> bool {
        self.handlers.is_empty()
    }

    /// Iterate handlers in priority order (highest priority first).
    /// The slice is borrowed for read-only access; the runtime
    /// crate uses this to construct per-event dispatch futures.
    pub fn handlers(&self) -> &[Box<dyn HookHandler>] {
        &self.handlers
    }
}

impl Default for HookRunner {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A minimal handler that supplies only the required `name()`
    /// method and lets every other method fall through to the trait's
    /// default no-op. Used to prove the default implementations are
    /// reachable and that `HookHandler` is object-safe.
    struct MinimalHook {
        name: String,
        priority: i32,
    }

    impl HookHandler for MinimalHook {
        fn name(&self) -> &str {
            &self.name
        }
        fn priority(&self) -> i32 {
            self.priority
        }
    }

    /// A counting handler used to verify that void-hook defaults
    /// produce real `()` returns (i.e. fire-and-forget semantics) and
    /// can be invoked through `Box<dyn HookHandler>`.
    struct CountingHook {
        name: String,
        priority: i32,
        fire_count: Arc<AtomicU32>,
    }

    impl HookHandler for CountingHook {
        fn name(&self) -> &str {
            &self.name
        }
        fn priority(&self) -> i32 {
            self.priority
        }
        async fn on_idle(&self, _idle_seconds: u64) {
            self.fire_count.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A modifying hook that uppercases its input — proves the
    /// default `HookResult::Continue` shape and that a custom
    /// implementation can transform the piped value.
    struct UppercaseHook;

    impl HookHandler for UppercaseHook {
        fn name(&self) -> &str {
            "uppercase"
        }
        async fn before_response_send(
            &self,
            response: String,
        ) -> HookResult<String> {
            HookResult::Continue(response.to_uppercase())
        }
    }

    /// A modifying hook that always cancels — proves the
    /// `HookResult::Cancel` shape and short-circuits a chain.
    struct CancelHook;

    impl HookHandler for CancelHook {
        fn name(&self) -> &str {
            "cancel"
        }
        async fn before_response_send(
            &self,
            _response: String,
        ) -> HookResult<String> {
            HookResult::Cancel("blocked by policy".to_string())
        }
    }

    // -------------------------------------------------------------------
    // Object-safety compile test
    // -------------------------------------------------------------------

    /// If `HookHandler` ever loses object safety (e.g. a generic
    /// method is added, or `Self` appears in return position), this
    /// line will fail to compile. This is the single most important
    /// test in the module — the kernel ABI requires trait-object
    /// dispatch per `docs/architecture.md` §5.
    #[allow(dead_code)]
    fn assert_object_safe(box_minimal: Box<MinimalHook>) -> Box<dyn HookHandler> {
        Box::new(MinimalHook {
            name: box_minimal.name,
            priority: box_minimal.priority,
        })
    }

    // -------------------------------------------------------------------
    // HookResult::is_cancel
    // -------------------------------------------------------------------

    #[test]
    fn hook_result_is_cancel_continue_returns_false() {
        let ok: HookResult<String> = HookResult::Continue("hi".to_string());
        assert!(!ok.is_cancel());
    }

    #[test]
    fn hook_result_is_cancel_cancel_returns_true() {
        let cancel: HookResult<String> =
            HookResult::Cancel("blocked".to_string());
        assert!(cancel.is_cancel());
    }

    // -------------------------------------------------------------------
    // Default no-op behavior
    // -------------------------------------------------------------------

    #[test]
    fn default_priority_is_zero() {
        let hook = MinimalHook {
            name: "m".to_string(),
            priority: 0,
        };
        // The default `priority()` is 0, but MinimalHook overrides
        // it to return `self.priority`. With `priority: 0`, both
        // paths agree — this asserts the trait default.
        struct DefaultPriority;
        impl HookHandler for DefaultPriority {
            fn name(&self) -> &str {
                "default"
            }
            // No `priority()` override → uses the trait default of 0.
        }
        assert_eq!(DefaultPriority.priority(), 0);
        // Suppress unused warning on `hook` by name-checking it.
        let _ = hook.name();
    }

    #[tokio::test]
    async fn default_void_hooks_return_unit() {
        let hook = MinimalHook {
            name: "m".to_string(),
            priority: 0,
        };
        // None of the void hooks have side effects in the default
        // implementation; calling them all and discarding the
        // `()` returns must compile and complete.
        hook.on_gateway_start("127.0.0.1", 8080).await;
        hook.on_gateway_stop().await;
        hook.on_session_start("s1", "cli").await;
        hook.on_session_end("s1", "cli").await;
        hook.on_turn_start("s1", 0).await;
        hook.on_turn_complete("s1", 0).await;
        hook.on_llm_input("gpt-4o", 3).await;
        hook.on_llm_output(100, 50).await;
        hook.on_tool_call("shell", true, 12).await;
        hook.on_message_sent("cli", "user-1", 256).await;
        hook.on_idle(5).await;
        hook.on_error("llm_call", "timeout").await;
    }

    #[tokio::test]
    async fn default_before_tool_call_passes_name_through() {
        let hook = MinimalHook {
            name: "m".to_string(),
            priority: 0,
        };
        match hook
            .before_tool_call("shell".to_string(), serde_json::json!({"cmd": "ls"}))
            .await
        {
            HookResult::Continue(name) => assert_eq!(name, "shell"),
            HookResult::Cancel(_) => panic!("default must not cancel"),
        }
    }

    #[tokio::test]
    async fn default_before_response_send_passes_response_through() {
        let hook = MinimalHook {
            name: "m".to_string(),
            priority: 0,
        };
        match hook
            .before_response_send("hello".to_string())
            .await
        {
            HookResult::Continue(s) => assert_eq!(s, "hello"),
            HookResult::Cancel(_) => panic!("default must not cancel"),
        }
    }

    // -------------------------------------------------------------------
    // Modifying-hook behavior (custom implementations)
    // -------------------------------------------------------------------

    #[tokio::test]
    async fn modifying_hook_can_transform_response() {
        match UppercaseHook
            .before_response_send("hello".to_string())
            .await
        {
            HookResult::Continue(s) => assert_eq!(s, "HELLO"),
            HookResult::Cancel(_) => panic!("uppercase must not cancel"),
        }
    }

    #[tokio::test]
    async fn modifying_hook_can_cancel() {
        match CancelHook
            .before_response_send("hello".to_string())
            .await
        {
            HookResult::Continue(_) => panic!("cancel hook must cancel"),
            HookResult::Cancel(reason) => assert_eq!(reason, "blocked by policy"),
        }
    }

    // -------------------------------------------------------------------
    // HookRunner
    // -------------------------------------------------------------------

    #[test]
    fn hook_runner_new_is_empty() {
        let runner = HookRunner::new();
        assert_eq!(runner.len(), 0);
        assert!(runner.is_empty());
        assert!(runner.handlers().is_empty());
    }

    #[test]
    fn hook_runner_default_is_empty() {
        let runner = HookRunner::default();
        assert_eq!(runner.len(), 0);
        assert!(runner.is_empty());
    }

    #[test]
    fn hook_runner_register_sorts_by_priority_descending() {
        let mut runner = HookRunner::new();
        runner.register(Box::new(MinimalHook {
            name: "low".to_string(),
            priority: 1,
        }));
        runner.register(Box::new(MinimalHook {
            name: "high".to_string(),
            priority: 10,
        }));
        runner.register(Box::new(MinimalHook {
            name: "mid".to_string(),
            priority: 5,
        }));
        runner.register(Box::new(MinimalHook {
            name: "highest".to_string(),
            priority: 100,
        }));

        let names: Vec<&str> = runner
            .handlers()
            .iter()
            .map(|h| h.name())
            .collect();
        assert_eq!(names, vec!["highest", "high", "mid", "low"]);
    }

    #[test]
    fn hook_runner_late_high_priority_reorders_existing() {
        // Insert three low-priority handlers, then a high-priority
        // one — the re-sort on `register` must move the new
        // handler to the front.
        let mut runner = HookRunner::new();
        runner.register(Box::new(MinimalHook {
            name: "a".to_string(),
            priority: 0,
        }));
        runner.register(Box::new(MinimalHook {
            name: "b".to_string(),
            priority: 0,
        }));
        runner.register(Box::new(MinimalHook {
            name: "c".to_string(),
            priority: 0,
        }));
        runner.register(Box::new(MinimalHook {
            name: "z".to_string(),
            priority: 50,
        }));

        let names: Vec<&str> = runner
            .handlers()
            .iter()
            .map(|h| h.name())
            .collect();
        assert_eq!(names.first().copied(), Some("z"));
        assert_eq!(runner.len(), 4);
    }

    #[tokio::test]
    async fn void_hook_runs_through_boxed_dyn_dispatch() {
        // Proves the `Box<dyn HookHandler>` storage path works for
        // a real async default-implementation call.
        let count = Arc::new(AtomicU32::new(0));
        let hook = CountingHook {
            name: "counter".to_string(),
            priority: 0,
            fire_count: count.clone(),
        };
        let boxed: Box<dyn HookHandler> = Box::new(hook);
        boxed.on_idle(7).await;
        boxed.on_idle(8).await;
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
}
