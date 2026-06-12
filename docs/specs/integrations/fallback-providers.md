# Fallback Providers — Integrations Spec

> **Status**: Ready for implementation
> **Module**: `crates/core/src/integrations/fallback.rs`
> **ABI Surface**: extends `Provider` (default impl, not a new trait)
> **Liteclaw Adaptation of**: Hermes `fallback_providers` feature

## 1. Purpose

When the primary LLM provider fails — timeout, HTTP 5xx, rate limit (429),
or any retriable transient — the runtime automatically retries the primary
with exponential backoff and, if the retry budget is exhausted, falls
through to a configured list of backup providers. The fallback chain is
configurable per `Runtime`: **1 primary + 0+ fallbacks**, tried in
priority order. The runtime sees the whole chain as a single `Provider`.

Fallback is a focused subset of the router
(`docs/specs/integrations/provider-routing.md`): routing is for cost /
latency / quality optimization; fallback is specifically for **resilience
against provider failure**. A host that needs both wires the fallback
*inside* a router slot (or vice versa) — the two are orthogonal.

The trigger conditions are explicit and conservative. Client errors
(400, 401, 403) do **not** trigger fallback at the chain level — those
indicate the call itself is malformed or unauthorized and retrying with
a different provider will not help. They propagate immediately per
`docs/architecture.md:770-786`.

## 2. Source of Truth

Every claim cites `file:line` where the behavior or shape is defined:

- `docs/architecture.md:121-158` — `Provider` trait the fallback implements
- `docs/architecture.md:282-313` — `Runtime::builder()` the host chains the fallback into
- `docs/architecture.md:764-786` — `RetryConfig` and the per-provider retry budget the fallback refines
- `docs/architecture.md:48-58` — workspace layout (`crates/core/src/integrations/fallback.rs`)
- `docs/code-standards.md:20-206` — type-safety, error-handling, doc-comment rules
- `hermes-agent/website/docs/user-guide/features/fallback-providers.md:10-176` — primary model fallback the spec ports
- `hermes-agent/website/docs/user-guide/features/fallback-providers.md:99-121` — "when fallback triggers" table
- `hermes-agent/agent/auxiliary_client.py:1-41` — auxiliary resolution chain the fallback generalizes
- `zeroclaw/crates/zeroclaw-providers/src/reliable.rs:376-401` — `ReliableModelProvider`, structural ancestor
- `zeroclaw/crates/zeroclaw-providers/src/reliable.rs:523-649` — two-level outer-chain / inner-retry loop
- `zeroclaw/crates/zeroclaw-providers/src/reliable.rs:650-654` — "return the last error" convention
- `docs/specs/integrations/provider-routing.md:175-197` — the router's reuse of the same chain + "last error wins"

**Unverified citation**: the original task cited
`zeroclaw-providers/src/resilient.rs`; the actual ZeroClaw source file
is `reliable.rs` (section header at `reliable.rs:376` is titled
"Resilient ModelProvider Wrapper"). The spec cites the correct path
throughout — same correction as `provider-routing.md:54-56`.

## 3. Kernel ABI Surface

The fallback is a **default implementation**, not a kernel ABI extension.
It plugs into the existing `Provider` trait at
`docs/architecture.md:121-158`. Hosts that do not call
`RuntimeBuilder::fallback(...)` pay zero surface cost.

### 3.1 New types in `crates/core/src/integrations/fallback.rs`

```rust
use crate::provider::{Provider, ChatRequest, ChatResponse, StreamEvent};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// Wrap a primary provider and an ordered list of backups. The runtime
/// calls `chat()` on the wrapper; the wrapper retries the primary on
/// retriable errors and falls through to the backups on exhaustion.
pub struct FallbackProvider {
    pub primary: Box<dyn Provider>,
    pub fallbacks: Vec<Box<dyn Provider>>,
    pub retry_policy: RetryPolicy,
    circuit: Arc<Mutex<CircuitState>>,
}
    consecutive_failures: u32,
    unhealthy_until: Option<std::time::Instant>,
}

pub struct RetryPolicy {
    pub same_provider_retries: u32,       // default 3
    pub initial_backoff_ms: u64,          // default 1000
    pub max_backoff_ms: u64,              // default 30000
    pub backoff_multiplier: f64,          // default 2.0
    pub jitter_factor: f64,               // default 0.1
    pub circuit_breaker_threshold: u32,   // default 5
    pub circuit_breaker_cooldown_secs: u64, // default 60
}
```

Cite: `crates/core/src/integrations/fallback.rs:1-80` (future). The
`FallbackProvider` itself implements `Provider`; the agent loop sees a
single backend. Method bodies are implementation detail; signatures are
the contract:

```rust
#[async_trait]
impl Provider for FallbackProvider {
    fn name(&self) -> &str { /* "fallback" or primary.name() */ }
    fn capabilities(&self) -> ProviderCapabilities {
        /* Union of primary + fallbacks (mirrors provider-routing §7.4) */
    }
    async fn chat(
        &self, request: ChatRequest<'_>, model: &str, temperature: Option<f64>,
    ) -> anyhow::Result<ChatResponse> {
        /* 1. try primary w/ same_provider_retries
         * 2. on exhaustion, try fallbacks[0], then [1], ...
         * 3. return first Ok or last Err */
    }
    async fn chat_with_system(
        &self, system_prompt: Option<&str>, message: &str, model: &str,
        temperature: Option<f64>,
    ) -> anyhow::Result<String> { /* delegates to chat() */ }
    async fn stream_chat(
        &self, request: ChatRequest<'_>, model: &str, temperature: Option<f64>,
    ) -> anyhow::Result<mpsc::Receiver<StreamEvent>> {
        /* Stream from the picked provider; mid-stream error closes
         * the stream — see provider-routing.md §4.6 for the
         * no-replay contract. */
    }
}
```

Object safety preserved: no generic methods, `async fn` desugars to
`-> impl Future + Send` per `docs/code-standards.md:127-136` and
`docs/architecture.md:795-807`.

## 4. Execution Flow

### 4.1 Configuration

The host calls `RuntimeBuilder::fallback(primary, fallbacks, retry_policy)`
or constructs a `FallbackProvider` and passes it as a `Box<dyn Provider>`
to `.provider(...)` (`docs/architecture.md:289-299`).

```rust
let primary: Box<dyn Provider> = Box::new(OpenAiCompatibleProvider::new(
    "https://api.openai.com/v1", env::var("OPENAI_API_KEY")?, "gpt-4o"));
let fb1: Box<dyn Provider> = Box::new(OpenAiCompatibleProvider::new(
    "https://api.deepseek.com/v1", env::var("DEEPSEEK_API_KEY")?, "deepseek-chat"));
let fb2: Box<dyn Provider> = Box::new(OpenAiCompatibleProvider::new(
    "https://api.anthropic.com/v1", env::var("ANTHROPIC_API_KEY")?, "claude-3-5-sonnet"));
let runtime = Runtime::builder()
    .provider(Box::new(FallbackProvider::new(
        primary, vec![fb1, fb2], RetryPolicy::default())))
    .build()?;
```

### 4.2 Call attempt

When the agent loop calls `provider.chat(...)`
(`docs/architecture.md:130-135`), the `FallbackProvider` first tries the
primary. Mirrors the "primary model first" rule at
`hermes-agent/website/docs/user-guide/features/fallback-providers.md:110-117`
("Resolves credentials for the fallback provider / Builds a new API
client / Swaps the model, provider, and client in-place").

### 4.3 Retry the same provider

On a retriable error (5xx, 429, network timeout), the fallback retries
the **same** provider up to `same_provider_retries` times with
exponential backoff. This is the inner loop at
`zeroclaw/crates/zeroclaw-providers/src/reliable.rs:541-640`
(`for attempt in 0..=self.max_retries`).

### 4.4 Fall back to the next provider

If the inner retry loop exhausts without success, the outer loop walks
`fallbacks[0]`, then `fallbacks[1]`, etc. Each fallback gets its **own**
fresh retry budget per `retry_policy`. Mirrors the outer loop at
`reliable.rs:537-538` ("Outer: model fallback chain. Middle: model
_provider priority. Inner: retries.").

### 4.5 Result return

The first `Ok` response wins. If every provider fails, the fallback
returns the **last** error — the most recent failure, which usually
carries the most diagnostic detail. Matches `reliable.rs:650-654` and
`provider-routing.md:191-197`. The full per-attempt failure trail is
accumulated in a `failures: Vec<String>` (pattern from `reliable.rs:531`)
and logged at `tracing::warn!` per `docs/code-standards.md:192-206`.

### 4.6 Circuit breaker (optional)

If a provider fails `circuit_breaker_threshold` times in a row, it is
marked "unhealthy" for `circuit_breaker_cooldown_secs`. While
unhealthy, calls **skip** the provider and proceed to the next chain
entry. After cooldown, the next call probes the provider (half-open);
success resets the counter, failure extends the cooldown. State is
per-`FallbackProvider` (per-Runtime), not global — matches "no global
state" at `docs/architecture.md:17-22`.

### 4.7 Streaming

`stream_chat` (`docs/architecture.md:146-156`) calls the picked
provider's stream. On mid-stream error, the stream is closed and the
caller sees a `StreamEvent::Final` with an error tag. **Partial chunks
already sent are NOT replayed** — the stream is a single-pass channel.
(`docs/architecture.md:147-156`). The next call gets a fresh fallback
attempt. Matches `provider-routing.md:199-207`.

## 5. State Machine

### 5.1 Per-call state machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> CallingPrimary: call arrives
    CallingPrimary --> Succeeded: Ok(response)
    CallingPrimary --> Retrying: retriable error
    Retrying --> CallingPrimary: attempt < same_provider_retries
    Retrying --> CallingFallback0: attempt == same_provider_retries
    CallingFallback0 --> Succeeded: Ok
    CallingFallback0 --> RetryingFallback0: retriable error
    RetryingFallback0 --> CallingFallback0: attempt < same_provider_retries
    RetryingFallback0 --> CallingFallback1: attempt exhausted
    CallingFallback1 --> Succeeded: Ok
    CallingFallback1 --> AllFailed: exhausted
    AllFailed --> [*]: return last Err
    Succeeded --> [*]: return Ok
```

States: **Idle** (waiting) → **CallingPrimary** (primary's `chat` in
flight) → **Retrying** (backoff sleep, exponential + jitter) → either
**Succeeded** (response received) or **CallingFallback0** (primary
exhausted; walk the chain). Each fallback has the same Retrying
sub-state. **AllFailed** terminates when the chain is drained.

### 5.2 Circuit breaker state machine

```mermaid
stateDiagram-v2
    [*] --> Healthy
    Healthy --> Healthy: success (counter reset)
    Healthy --> Unhealthy: N consecutive failures
    Unhealthy --> Unhealthy: failure during cooldown
    Unhealthy --> Probing: cooldown elapsed
    Probing --> Healthy: success
    Probing --> Unhealthy: failure (cooldown restarts)
```

States: **Healthy** (normal) → **Unhealthy** (after
`circuit_breaker_threshold` consecutive failures; skip for
`circuit_breaker_cooldown_secs`) → **Probing** (cooldown elapsed; the
next call attempts the provider). Success returns to **Healthy**;
failure returns to **Unhealthy** with a fresh cooldown window. State
lives behind `Arc<Mutex<CircuitState>>` for concurrent-safety.

## 6. Error Paths

- **5xx / network timeout / 429** → retriable → retry the same provider. Mirrors `hermes-agent/website/docs/user-guide/features/fallback-providers.md:102-106`.
- **4xx other than 429 (400, 404, etc.) / 401 / 403** → non-retriable → break the inner loop and fall back immediately. Mirrors the "Auth failures / Not found" rule at `fallback-providers.md:106-107` ("immediately (no point retrying)"). The chain-level fallback *still* tries a backup — a 401 on the primary may not be a 401 on a backup with a different key.
- **All providers fail** → return the last error. Full per-attempt trail logged at `tracing::warn!`. Matches `reliable.rs:650-654`.
- **Circuit breaker triggers** → skip the unhealthy provider for `circuit_breaker_cooldown_secs`. The slot is bypassed, not removed.
- **Provider panics** → caught by `tokio::spawn`'s `JoinHandle` (or `std::panic::catch_unwind` on sync wrappers). Treated as `Err`; panic logged via `tracing::error!` per `docs/code-standards.md:192-206`. Mirrors `provider-routing.md:233-236`.
- **`Retry-After` header present** → respect it (capped at `max_backoff_ms`); otherwise use the computed exponential backoff. Pattern from `reliable.rs:452-460`.

## 7. Concrete Examples

Ports of ZeroClaw patterns at
`zeroclaw/crates/zeroclaw-providers/src/reliable.rs:500-654`.

### 7.1 Default `FallbackProvider` implementation

```rust
#[async_trait]
impl Provider for FallbackProvider {
    async fn chat(
        &self, req: ChatRequest<'_>, model: &str, temp: Option<f64>,
    ) -> anyhow::Result<ChatResponse> {
        let mut chain: Vec<&dyn Provider> = std::iter::once(&*self.primary)
            .chain(self.fallbacks.iter().map(|p| &**p))
            .collect();
        let mut last_err: Option<anyhow::Error> = None;
        for (idx, provider) in chain.iter().enumerate() {
            if !self.is_healthy(idx) { continue; }
            match self.try_with_retries(provider, req, model, temp).await {
                Ok(resp) => { self.record_success(idx); return Ok(resp); }
                Err(e) => { self.record_failure(idx); last_err = Some(e); }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no providers configured")))
    }
}
```

### 7.2 The retriability check (`is_retriable`)

```rust
fn is_retriable(err: &anyhow::Error) -> bool {
    let msg = err.to_string().to_lowercase();
    if msg.contains("401") || msg.contains("403") || msg.contains("400") {
        return false;  // client error — won't get better
    }
    msg.contains("429")
        || msg.contains("500") || msg.contains("502") || msg.contains("503")
        || msg.contains("timeout") || msg.contains("connection")
}
```

### 7.3 The circuit breaker (record_failure, record_success, is_healthy)

```rust
fn record_failure(&self, provider_idx: usize) {
    if let Ok(mut state) = self.circuit.lock() {
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        if state.consecutive_failures >= self.retry_policy.circuit_breaker_threshold {
            state.unhealthy_until = Some(std::time::Instant::now()
                + Duration::from_secs(self.retry_policy.circuit_breaker_cooldown_secs));
        }
    }
}
fn record_success(&self, _provider_idx: usize) {
    if let Ok(mut state) = self.circuit.lock() { state.consecutive_failures = 0; }
}
fn is_healthy(&self, provider_idx: usize) -> bool {
    // Per-`FallbackProvider` circuit (single shared state today; if
    // the spec later splits per-provider circuits, key on idx).
    self.circuit.lock().map(|s| match s.unhealthy_until {
        Some(t) if std::time::Instant::now() < t => false,
        _ => true,
    }).unwrap_or(true)
}
```

### 7.4 Registration: `FallbackProvider::new`

```rust
pub fn new(
    primary: Box<dyn Provider>,
    fallbacks: Vec<Box<dyn Provider>>,
    retry_policy: RetryPolicy,
) -> Self {
    Self { primary, fallbacks, retry_policy,
           circuit: Arc::new(Mutex::new(CircuitState {
               consecutive_failures: 0, unhealthy_until: None })) }
}
```

Mirrors `ReliableModelProvider::new` at `reliable.rs:403-419`.

### 7.5 The backoff computation (exponential + jitter)

```rust
fn compute_backoff(&self, attempt: u32) -> Duration {
    let base = (self.retry_policy.initial_backoff_ms as f64)
        * self.retry_policy.backoff_multiplier.powi(attempt as i32);
    let capped = base.min(self.retry_policy.max_backoff_ms as f64);
    let jitter = capped * self.retry_policy.jitter_factor;
    let randomized = capped + (jitter * 2.0 * rand::random::<f64>() - jitter);
    Duration::from_millis(randomized as u64)
}
```

### 7.6 A custom retry policy (more retries, longer backoff)

```rust
let custom = RetryPolicy {
    same_provider_retries: 6,
    initial_backoff_ms: 500,
    max_backoff_ms: 60_000,
    backoff_multiplier: 1.5,
    jitter_factor: 0.2,
    circuit_breaker_threshold: 10,
    circuit_breaker_cooldown_secs: 120,
};
```

## 8. Cross-References

- **Spec**: `docs/specs/integrations/provider-routing.md` — the router reuses the same priority-order chain (`provider-routing.md:175-181`) and the same "last error wins" convention (`provider-routing.md:191-197`).
- **Spec**: `docs/specs/integrations/credential-pools.md` — credential pool rotates keys *within* a provider; fallback rotates *providers*. They compose.
- **Spec**: `docs/specs/integrations/prompt-caching.md` — cache key includes model name; a provider switch triggers a cache miss (expected).
- **Architecture**: `docs/architecture.md` §1, §3.1, §4.1, §4.7
- **Standards**: `docs/code-standards.md` §1, §2, §5
- **Source citations**: see §2

## 9. Liteclaw Adaptation

- **Default impl, not ABI surface.** The fallback is a `Provider` implementation in `crates/core/src/integrations/fallback.rs`. Hosts that do not call `RuntimeBuilder::fallback(...)` pay zero cost.
- **Per-Runtime retry policy.** `RetryPolicy` lives inside the `FallbackProvider`; two runtimes have two independent policies. Matches "no global state" at `docs/architecture.md:17-22`.
- **Per-Runtime circuit breaker.** `CircuitState` is `Arc<Mutex<...>>` inside the `FallbackProvider`; no global breaker registry. See §4.6.
- **Reuses the inner provider's streaming.** The fallback does not re-implement SSE; it forwards the picked provider's `stream_chat`. Single-pass stream, no replay (`docs/architecture.md:147-156`).
- **Mirrors ZeroClaw's two-level loop.** The outer chain / inner retry at `reliable.rs:537-541` maps directly to the structure in §4. The fallback spec *generalizes* ZeroClaw by surfacing both as a single `Provider` rather than a wrapper on a different trait.
- **Opt-in, not on by default.** The `Runtime::builder().provider(...)` path does not wrap. Hosts opt in by constructing a `FallbackProvider` and passing it. Avoids surprising hosts that already handle failover at a higher layer.
- **Rustls-only HTTP.** The fallback's underlying `Provider` implementations must already use `rustls` (`docs/code-standards.md:233-244`); the fallback itself adds no network surface.

## 10. Test Strategy

Tests live at `tests/test_fallback_providers.rs` (integration tests at
workspace root, per `AGENTS.md` and `docs/code-standards.md:368-372`).
Inline `#[cfg(test)] mod tests` covers pure logic (backoff,
retriability, circuit state). No `assert!(true)` per
`docs/code-standards.md:373-394`.

1. `fallback_primary_succeeds_returns_immediately` — primary returns `Ok` on first attempt; fallbacks never called.
2. `fallback_primary_5xx_retries` — primary returns `500` twice then `Ok`; verify 3 calls and exponential backoff between them.
3. `fallback_primary_429_retries` — primary returns `429` with `Retry-After: 1`; verify backoff respects the header (capped at `max_backoff_ms`).
4. `fallback_primary_4xx_skips_retries` — primary returns `400`; inner loop breaks immediately, `fallbacks[0]` is tried.
5. `fallback_primary_401_skips_retries` — primary returns `401`; inner loop breaks immediately, `fallbacks[0]` is tried.
6. `fallback_primary_timeout_retries` — primary hangs past the provider-level timeout; retriable; retry the same provider.
7. `fallback_primary_retries_exhausted_tries_fallback1` — primary exhausts `same_provider_retries`; `fallbacks[0]` is called with a fresh retry budget.
8. `fallback_fallback1_succeeds_returns` — primary fails, `fallbacks[0]` returns `Ok`; response is the one returned (primary's `Err` is not re-raised).
9. `fallback_fallback1_fails_tries_fallback2` — primary fails, `fallbacks[0]` exhausts retries, `fallbacks[1]` is called.
10. `fallback_all_fail_returns_last_error` — every provider fails with a distinct message; verify the **last** is returned and the full per-attempt trail is logged.
11. `fallback_circuit_breaker_trips_after_n_failures` — N consecutive failures; verify the provider is marked unhealthy.
12. `fallback_circuit_breaker_cooldown_passes` — unhealthy + cooldown elapsed; next call is allowed (Probing state).
13. `fallback_circuit_breaker_skips_unhealthy` — provider is unhealthy; the chain call skips it (no `chat` call to that provider) and proceeds to the next entry.
14. `fallback_circuit_breaker_resets_after_success` — unhealthy provider's probing call succeeds; counter resets, returns to Healthy.
15. `fallback_backoff_exponential` — `initial=1000`, `multiplier=2.0`; verify attempt 0 ≈ 1000ms, attempt 1 ≈ 2000ms, attempt 2 ≈ 4000ms (within jitter band).
16. `fallback_backoff_capped_at_max` — `initial=1000`, `multiplier=2.0`, `max=5000`; verify attempt 5 backoff = 5000ms (not 32000ms).
17. `fallback_backoff_jitter_applied` — `jitter_factor=0.1`; verify the actual sleep is in `[delay*0.9, delay*1.1]` across 100 trials.
18. `fallback_concurrent_calls_safe` — 100 concurrent `chat()` calls on the same `FallbackProvider`; no data race in circuit-breaker state (validates `Arc<Mutex<...>>`).
19. `fallback_streaming_error_falls_back_next_call` — `stream_chat` errors mid-stream; the *current* call returns the error; the *next* call tries `fallbacks[0]` (no in-stream replay).
20. `fallback_panic_caught_in_provider` — primary panics in `chat`; fallback treats it as `Err` and tries `fallbacks[0]`, not abort the process.

## 11. Open Questions

1. **Per-call vs per-session fallback scope.** Should the fallback
   restore the primary on each new turn (per-call), or stick with the
   last successful provider for the rest of the session
   (per-session)? Hermes uses per-call
   (`hermes-agent/website/docs/user-guide/features/fallback-providers.md:119-121`).
   **Recommend: per-call** — matches Hermes; gives the primary a fresh
   chance every turn; the cost is at most one wasted attempt per turn.
2. **Per-provider-name vs per-instance circuit breaker.** A single
   `FallbackProvider` typically holds one instance per provider, so
   "per name" and "per instance" are equivalent today. The split
   matters if a host ever registers the same provider twice with
   different configs. **Recommend: per `Arc<Mutex<CircuitState>>`
   inside the `FallbackProvider`** — single state today, easy to
   split later by adding a `HashMap<String, CircuitState>`.
3. **Does `same_provider_retries` count the initial attempt?** The
   spec uses `for attempt in 0..=same_provider_retries` (initial +
   N retries), matching `reliable.rs:541`. **Recommend: no, the
   `same_provider_retries` count is retries beyond the first.** A
   value of `0` means "no retries, fall back immediately on any
   `Err`." A value of `3` means "up to 3 retries beyond the initial
   attempt, then fall back."
4. **Separate metrics exposure for the fallback.** The router exposes
   `metrics_snapshot()` (`provider-routing.md:7.5`). The fallback
   could expose a similar `FallbackMetrics { calls_per_provider,
   fallback_activations, circuit_breaker_trips, avg_attempts_per_call }`.
   **Recommend: yes — expose a `metrics_snapshot()` method** so
   operators can see "the primary failed 12 times today, the breaker
   tripped 3 times, fallback[0] handled 9 of them."
5. **Opt-in or on by default?** The fallback is opt-in (host must construct a `FallbackProvider`). **Recommend: keep opt-in.** The default `Runtime` should remain "use whatever provider the host gave you, no surprises." Hosts that want resilience wrap explicitly.
