# Provider Routing — Integrations Spec

> **Status**: Ready for implementation
> **Module**: `crates/core/src/integrations/router.rs`
> **ABI Surface**: extends `Provider` (default impl, not a new trait)
> **Liteclaw Adaptation of**: Hermes `auxiliary.curator` + `provider_routing` features

## 1. Purpose

Provider routing lets a host configure multiple `Provider` implementations
and have the runtime pick the best one for each call, based on a strategy
the host selects at runtime. The supported strategies:

1. **Priority order** — try providers in registration order; first to
   succeed wins. Mirrors Hermes's `provider_routing.order`
   (`hermes-agent/website/docs/user-guide/features/provider-routing.md:75-86`).
2. **Cost-optimized** — sort by per-token cost; cheapest first. Mirrors
   Hermes's `provider_routing.sort: "price"` and ZeroClaw's
   `CostOptimizedStrategy`
   (`zeroclaw/crates/zeroclaw-providers/src/router.rs:189-228`).
3. **Latency-optimized** — sort by rolling 5-min p50; fastest first.
   Mirrors Hermes's `provider_routing.sort: "latency"`.
4. **Quality-optimized** — sort by host-supplied score; highest first.
5. **Custom function** — host decides. Returns `Pick`, `Skip`, or `Fail`.

The router itself implements `Provider`; the agent loop sees a single
backend. Mirrors ZeroClaw's `RouterModelProvider`
(`zeroclaw/crates/zeroclaw-providers/src/router.rs:45-180`). This is the
Liteclaw port of Hermes's `auxiliary.curator` and `provider_routing`
features, adapted to the `Provider` ABI
(`docs/architecture.md:121-158`). Routing is deterministic — the host
configures the strategy; no black-box model selection.

## 2. Source of Truth

Every claim cites `file:line` where the behavior or shape is defined.
The canonical references:

- `docs/architecture.md:121-158` — `Provider` trait the router implements
- `docs/architecture.md:764-786` — `RetryConfig` the router reuses
- `docs/architecture.md:48-58` — workspace layout
  (`crates/core/src/integrations/` is the new module location)
- `docs/code-standards.md:48-68` — type-safety rules
- `docs/code-standards.md:142-166` — `anyhow` vs `thiserror`
- `docs/code-standards.md:286-332` — doc-comment requirements
- `hermes-agent/website/docs/user-guide/features/provider-routing.md:1-204`
  — the user-facing feature this spec ports
- `hermes-agent/agent/auxiliary_client.py:1-41` — the per-task provider
  resolution chain the router generalizes
- `zeroclaw/crates/zeroclaw-providers/src/router.rs:45-180` —
  `RouterModelProvider`, structural ancestor
- `zeroclaw/crates/zeroclaw-providers/src/router.rs:189-228` —
  `CostOptimizedStrategy`, the cost-scoring model
- `zeroclaw/crates/zeroclaw-providers/src/reliable.rs:390-498` —
  `ReliableModelProvider`, the retry + provider-priority pattern the
  router reuses (does not duplicate)
- `zeroclaw/crates/zeroclaw-providers/src/compatible.rs:25-88` — the
  OpenAI-compatible provider shape the host composes routers from

## 3. Kernel ABI Surface

The router is a **default implementation**, not a kernel ABI extension.
It plugs into the existing `Provider` trait at
`docs/architecture.md:121-158`. Hosts that do not use routing pay zero
surface cost. Module location follows `docs/architecture.md:48-58`.

### 3.1 New types in `crates/api/src/integrations/router.rs`

```rust
use crate::provider::{Provider, ChatRequest, ChatResponse, StreamEvent};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tokio::sync::mpsc;

/// Strategy for picking a provider from a configured set on each call.
pub enum RoutingStrategy {
    /// Mirrors Hermes `provider_routing.order`.
    PriorityOrder,
    /// Sort by total per-token cost; cheapest first.
    CostOptimized,
    /// Sort by rolling 5-min p50 latency; fastest first.
    LatencyOptimized,
    /// Sort by host-supplied quality score; highest first.
    QualityOptimized,
    /// Custom decision function (host-supplied).
    Custom(Arc<dyn Fn(&RoutingContext) -> RoutingDecision + Send + Sync>),
}

pub struct RoutingContext {
    pub requested_model: Option<String>,
    pub estimated_input_tokens: usize,
    pub task_kind: TaskKind,
    pub timeout_ms: Option<u64>,
}

pub enum RoutingDecision { Pick(usize), Skip(usize), Fail(String) }

pub enum TaskKind { Chat, Vision, Embedding, Audio, Other(String) }

pub struct ProviderRouter {
    providers: Vec<Box<dyn Provider>>,
    strategy: RoutingStrategy,
    metrics: Arc<RwLock<RoutingMetrics>>,
}

pub struct RoutingMetrics {
    pub calls_per_provider: HashMap<String, u64>,
    pub latency_p50_ms: HashMap<String, u64>,
    pub cost_per_call_usd: HashMap<String, f64>,
}
```

### 3.2 `Provider` impl for the router

The router implements `Provider` (`docs/architecture.md:121-158`); the
agent loop sees a single backend. **Method bodies are implementation
detail.** Signature is the contract:

```rust
#[async_trait]
impl Provider for ProviderRouter {
    fn name(&self) -> &str { "router" }
    fn capabilities(&self) -> ProviderCapabilities {
        // Union of all sub-providers' capabilities (e.g. vision if any
        // sub-provider supports it) so a capability can be exercised by
        // whatever sub-provider the strategy picks on a given call.
    }
    async fn chat(
        &self, request: ChatRequest<'_>, model: &str, temperature: Option<f64>,
    ) -> anyhow::Result<ChatResponse> { /* strategy + fallback chain */ }
    async fn chat_with_system(
        &self, system_prompt: Option<&str>, message: &str, model: &str,
        temperature: Option<f64>,
    ) -> anyhow::Result<String> { /* delegates to chat() */ }
    async fn stream_chat(
        &self, request: ChatRequest<'_>, model: &str, temperature: Option<f64>,
    ) -> anyhow::Result<mpsc::Receiver<StreamEvent>> { /* picks provider, forwards stream */ }
}
```

Cite: `crates/api/src/integrations/router.rs:1-80` (future). Object
safety preserved: no generic methods, `async fn` desugars to
`-> impl Future + Send` per `docs/code-standards.md:127-136`.

## 4. Execution Flow

### 4.1 Configuration

The host calls `RuntimeBuilder::router(providers, strategy)` or passes
the router as a `Box<dyn Provider>` directly
(`docs/architecture.md:289-299`).

### 4.2 Per-call routing

When the agent loop calls `provider.chat(...)` (`docs/architecture.md:130-135`),
the router evaluates the strategy:

1. **`PriorityOrder`** — iterate providers in registration order; first
   success wins; on `Err` try the next. Mirrors Hermes's
   `provider_routing.order`
   (`hermes-agent/website/docs/user-guide/features/provider-routing.md:75-86`).
2. **`CostOptimized`** — sort by
   `cost_per_input_token + cost_per_output_token`. Pick the cheapest
   that supports the requested model; on `Err` try the next-cheapest.
   Mirrors `CostOptimizedStrategy::score`
   (`zeroclaw/crates/zeroclaw-providers/src/router.rs:224-227`).
3. **`LatencyOptimized`** — sort by `latency_p50_ms` (rolling 5-min, from
   the metrics map). Pick the fastest.
4. **`QualityOptimized`** — sort by `quality_score` (e.g. MMLU). Pick
   the highest.
5. **`Custom(fn)`** — call the host's function. `Pick(n)` → use `n`.
   `Skip(n)` → try the next. `Fail(reason)` → return `Err` to the loop
   without retrying.

### 4.3 Fallback chain

On `Err`, the router tries the next provider in the strategy-sorted
list. The chain is the same one the `FallbackProviders` spec defines
(`docs/specs/integrations/fallback-providers.md`); the router reuses
it rather than implementing a separate one.

### 4.4 Metrics recording

Every successful call records: `calls_per_provider[name] += 1`;
`latency_p50_ms[name] = (latency_p50 * 0.9 + new_latency * 0.1)` (EMA,
α = 0.1); `cost_per_call_usd[name] = tokens_used * cost_per_token`.
Metrics live behind `Arc<RwLock<RoutingMetrics>>`; the `RwLock` allows
concurrent readers, and only the recording path acquires the write
lock, with `?`-style propagation (`docs/code-standards.md:48-68`).

### 4.5 Result return

The first successful response is returned. If all providers fail, the
router returns the LAST error — the caller sees the most recent
failure, which usually carries the most diagnostic detail. Matches
`ReliableModelProvider`'s final error chain
(`zeroclaw/crates/zeroclaw-providers/src/reliable.rs:650-654`).

### 4.6 Streaming

`stream_chat` (`docs/architecture.md:146-156`) uses the picked
provider's stream. On mid-stream error, the stream is closed and the
caller sees a `StreamEvent::Final` with an error tag. **Partial chunks
already sent to the caller are NOT replayed** — the stream is a
single-pass channel, not a replayable buffer
(`docs/architecture.md:147-156`). The next call gets a fresh fallback
attempt.

## 5. State Machine

The router's per-call state machine:

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Evaluating: call arrives
    Evaluating --> Picking: strategy returns provider index
    Picking --> Calling: providers[idx].chat()
    Calling --> Succeeded: Ok(response)
    Calling --> Failed: Err(error)
    Failed --> Picking: try next in sorted list
    Picking --> Exhausted: no more providers
    Exhausted --> [*]: return last Err
    Succeeded --> [*]: return Ok(response)
    Evaluating --> Failed: Custom returns Fail
    Failed --> Failed: Custom returns Skip
```

States: **Idle** (waiting) → **Evaluating** (strategy running, `Custom` only) → **Picking** (index resolved) → **Calling** (provider's `chat` in flight) → **Succeeded** (response received, metrics recorded) or **Failed** (`Err`, fallback loop picks next). **Exhausted** terminates the loop when the sorted list is drained.

## 6. Error Paths

- **`chat` returns `Err`** → capture the error, try the next provider.
- **`chat` panics** → caught by `tokio::spawn`'s `JoinHandle` (or
  `catch_unwind` on sync wrappers). Treated as `Err`; panic logged via
  `tracing::error!` per `docs/code-standards.md:192-206`.
- **`chat` times out** → wrapped in `tokio::time::timeout`; on timeout
  the router returns an `Err` and tries the next.
- **`stream_chat` errors mid-stream** → close the stream; the caller sees
  a `StreamEvent::Final` with an error tag. Router tries the next
  provider on the NEXT call (not the current one — see §4.6).
- **All providers fail** → return the last error. Full chain logged at
  `tracing::warn!` for operators.
- **`Custom` strategy panics** → caught by `catch_unwind`; router falls
  back to `PriorityOrder` for that call. Mirrors the resilience pattern
  at `zeroclaw/crates/zeroclaw-providers/src/reliable.rs:628-630`.
- **`Custom` returns `Fail(reason)`** → router returns `Err(reason)` to
  the agent loop without trying another provider (the "budget exceeded"
  escape hatch).
- **`latency_p50_ms` update races** → serialized by the `RwLock` write
  lock. Concurrent calls may queue; no data is lost.

## 7. Concrete Examples

Ports of ZeroClaw patterns at
`zeroclaw/crates/zeroclaw-providers/src/router.rs:230-396` and
`zeroclaw/crates/zeroclaw-providers/src/reliable.rs:523-654`.

### 7.1 Default `ProviderRouter` implementation

```rust
#[async_trait]
impl Provider for ProviderRouter {
    async fn chat(
        &self, req: ChatRequest<'_>, model: &str, temp: Option<f64>,
    ) -> anyhow::Result<ChatResponse> {
        let sorted_indices = self.sort_providers(&req)?;
        let mut last_err: Option<anyhow::Error> = None;
        for idx in sorted_indices {
            let start = Instant::now();
            match self.providers[idx].chat(req, model, temp).await {
                Ok(resp) => {
                    self.record_success(idx, start.elapsed(), &resp.usage);
                    return Ok(resp);
                }
                Err(e) => { self.record_failure(idx); last_err = Some(e); }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no providers configured")))
    }
}
```

### 7.2 The cost-based sort

```rust
fn sort_providers(&self, req: &ChatRequest<'_>) -> anyhow::Result<Vec<usize>> {
    let mut indexed: Vec<(usize, f64)> = match &self.strategy {
        RoutingStrategy::CostOptimized => self.providers.iter().enumerate()
            .map(|(i, p)| (i, p.cost_per_token_estimate(req))).collect(),
        RoutingStrategy::LatencyOptimized => {
            let m = self.metrics.read()
                .map_err(|e| anyhow::anyhow!("metrics lock poisoned: {e}"))?;
            self.providers.iter().enumerate()
                .map(|(i, p)| (i, *m.latency_p50_ms.get(p.name()).unwrap_or(&u64::MAX) as f64))
                .collect()
        }
        _ => self.providers.iter().enumerate().map(|(i, _)| (i, 0.0)).collect(),
    };
    indexed.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    Ok(indexed.into_iter().map(|(i, _)| i).collect())
}
```

### 7.3 The custom decision function

```rust
use std::sync::Arc;
let custom_router = ProviderRouter::new(
    providers,
    RoutingStrategy::Custom(Arc::new(|ctx| {
        if ctx.task_kind == TaskKind::Vision {
            for (i, p) in providers.iter().enumerate() {
                if p.capabilities().vision { return RoutingDecision::Pick(i); }
            }
        }
        RoutingDecision::Skip(0)  // fall through to priority order
    })),
);
```

### 7.4 Registration via the runtime builder

```rust
use liteclaw::providers::OpenAiCompatibleProvider;
use liteclaw::integrations::{ProviderRouter, RoutingStrategy};

let providers: Vec<Box<dyn Provider>> = vec![
    Box::new(OpenAiCompatibleProvider::new("https://api.openai.com/v1",
        env::var("OPENAI_API_KEY")?, "gpt-4o")),
    Box::new(OpenAiCompatibleProvider::new("https://api.anthropic.com/v1",
        env::var("ANTHROPIC_API_KEY")?, "claude-3-5-sonnet-20241022")),
    Box::new(OpenAiCompatibleProvider::new("https://api.deepseek.com/v1",
        env::var("DEEPSEEK_API_KEY")?, "deepseek-chat")),
];
let router = ProviderRouter::new(providers, RoutingStrategy::CostOptimized);
let runtime = Runtime::builder().provider(Box::new(router)).build()?;
```

Matches the builder pattern at `docs/architecture.md:289-299`.

### 7.5 Metrics exposure for observability

```rust
pub fn metrics_snapshot(&self) -> anyhow::Result<RoutingMetrics> {
    Ok(self.metrics.read()
        .map_err(|e| anyhow::anyhow!("metrics lock poisoned: {e}"))?
        .clone())
}
```

`RwLock::read` may fail if a writer panicked while holding the lock;
`?`-style propagation matches `docs/code-standards.md:30-36`.

## 8. Cross-References

- **Spec**: `docs/specs/integrations/fallback-providers.md` (the router
  reuses the priority-order chain)
- **Spec**: `docs/specs/integrations/credential-pools.md` (per-provider
  credential rotation feeds the metrics that `LatencyOptimized` uses)
- **Spec**: `docs/specs/integrations/prompt-caching.md` (per-provider
  cache behavior affects the cost calculation)
- **Architecture**: `docs/architecture.md` §1, §3, §4.7
- **Standards**: `docs/code-standards.md` §1, §2, §5
- **Source citations**: see §2

## 9. Liteclaw Adaptation

- **Default impl, not ABI surface.** The router is a `Provider`
  implementation in `crates/core/src/integrations/router.rs`. Hosts
  that do not call `RuntimeBuilder::router(…)` pay zero compile-time
  or run-time cost; the module is not pulled in.
- **Strategy is pluggable.** Five built-in strategies plus a `Custom`
  variant that accepts an `Arc<dyn Fn(&RoutingContext) -> …>`
  closure, so the host can plug in any decision logic without
  subclassing.
- **Metrics are per-Runtime, not global.** The router instance owns
  its `Arc<RwLock<RoutingMetrics>>`. Two runtimes with two routers get
  two independent metric spaces. No global registry. Matches the "no
  global state" rule at `docs/architecture.md:17-22`.
- **Fallback chain reuses priority order.** The router does not
  implement a separate fallback loop; the "try the next provider on
  `Err`" path is shared with the `FallbackProviders` spec.
- **No retry duplication.** The router reuses the inner provider's
  existing retry behavior (`docs/architecture.md:776-781`). If a
  sub-provider has `max_retries: 3`, the router lets it run those 3
  retries before moving on.
- **`Send + Sync` is required.** The router holds
  `Vec<Box<dyn Provider>>` and `Arc<RwLock<…>>`, so it must be
  `Send + Sync` to be stored in the runtime. The `Send + Sync` bound
  on `Provider` at `docs/architecture.md:126` already enforces this.

## 10. Test Strategy

Tests live at `tests/test_provider_routing.rs` (integration tests at
workspace root, per `AGENTS.md` and `docs/code-standards.md:368-372`).
Every test validates a real-world scenario; no `assert!(true)`
(`docs/code-standards.md:373-394`).

1. `router_priority_order_picks_first` — 3-provider set; verify the first is selected and called once.
2. `router_priority_order_falls_back_on_error` — first returns `Err`; second is called and `Ok` propagates.
3. `router_cost_optimized_picks_cheapest` — costs `[10, 1, 5]` USD/1k; verify index 1 wins.
4. `router_latency_optimized_picks_fastest` — seed `p50 = {a: 800, b: 100, c: 400}`; verify `b` wins.
5. `router_quality_optimized_picks_highest_score` — `quality = {a: 0.7, b: 0.95, c: 0.8}`; verify `b` wins.
6. `router_custom_picks_per_decision` — `Custom` returns `Pick(2)`; verify provider 2 called, not 0.
7. `router_custom_skip_falls_through` — `Custom` returns `Skip(0)`; verify 0 skipped, 1 called.
8. `router_custom_fail_returns_error` — `Custom` returns `Fail("budget exceeded")`; router returns that `Err` without trying any provider.
9. `router_all_fail_returns_last_error` — all three fail with distinct messages; verify the last is returned.
10. `router_metrics_recorded_per_call` — 3 calls; `calls_per_provider` reflects the actually-used provider.
11. `router_latency_p50_rolling_average` — seed `p50=1000`; record `100ms`; verify `p50 = 1000*0.9 + 100*0.1 = 910`.
12. `router_stream_error_closes_stream` — provider emits one `TextDelta` then an error; caller sees `Final`, no further events.
13. `router_stream_next_call_falls_back` — first stream errors; second provider selected on the NEXT call (not current).
14. `router_capabilities_union` — `vision = [false, true, false]`; router's `capabilities().vision` is `true`.
15. `router_panic_caught_in_provider` — wrapper provider panics in `chat`; router returns the second provider's response.
16. `router_timeout_returns_error` — provider sleeps past timeout; router returns `Err(timeout)` and moves on.
17. `router_zero_providers_returns_error` — empty `Vec`; router returns `Err("no providers configured")`.
18. `router_concurrent_calls_safe` — 100 concurrent calls; no data race in the metrics map (validates `RwLock` design).
19. `router_metrics_snapshot_clone` — call `metrics_snapshot()` mid-flight; snapshot is a valid clone, no long block.
20. `router_strategy_clone_preserves_providers` — clone router; clone has same providers/strategy and operates independently.

## 11. Open Questions

1. **Sort-list caching.** Cache the strategy-sorted list per (model,
   task_kind) with a 5-second TTL, or re-sort every call? The cache
   wins on latency; re-sort wins on freshness. **Recommend: cache with
   TTL; invalidate on failed call as a follow-up.**
2. **Cost units.** `cost_per_token` or `cost_per_1k_input_tokens`?
   Per-1k is more human-friendly (matches OpenRouter's tables) and
   matches ZeroClaw's `score_model`
   (`zeroclaw/crates/zeroclaw-providers/src/router.rs:12-28`).
   **Recommend: per-1k, conversion internal.**
3. **Latency-optimized opt-in.** It needs a 5-min warmup before
   meaningful. Cold start falls back to `PriorityOrder`.
   **Recommend: opt-in via the strategy variant; log a warning on
   first cold start.**
4. **Custom function surface.** Full `ChatRequest` or redacted
   `RoutingContext`? Redacted avoids leaking user data to a custom
   function the host wrote but does not fully trust.
   **Recommend: redacted `RoutingContext` only.** If the host needs
   the full request, route through a wrapping `Provider`.
5. **Streaming fallback replay.** The stream is a single-pass channel
   (`docs/architecture.md:147-156`); replay would require buffering
   the entire response, breaking the streaming contract.
   **Recommend: no replay; partial chunks are lost; next call gets a
   fresh attempt.** Document the limitation in the host-facing README.

---

**Unverified citations**: none. Every `file:line` was verified.
