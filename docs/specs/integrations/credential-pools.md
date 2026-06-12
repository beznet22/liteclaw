# Spec — Integrations / Credential Pools

> **Status**: Implementation-ready
> **Upstream**: `hermes-agent/agent/credential_pool.py:1-50`,
> `hermes-agent/agent/credential_pool.py:96-114` (strategies + cooldowns),
> `hermes-agent/agent/credential_pool.py:129-228` (`PooledCredential`),
> `hermes-agent/agent/credential_pool.py:449-700` (`CredentialPool`),
> `hermes-agent/agent/credential_sources.py:1-117` (per-source removal),
> `hermes-agent/website/docs/user-guide/features/credential-pools.md:1-259`
> **Downstream**: `zeroclaw/crates/zeroclaw-providers/src/compatible.rs:25-88`
> (per-credential `OpenAiCompatibleModelProvider` + `AuthStyle`),
> `zeroclaw/crates/zeroclaw-api/src/model_provider.rs:367-475` (upstream
> `ModelProvider` shape)
> **Target**: `crates/core/src/integrations/pool.rs` (future)

---

## 1. Purpose

A credential pool distributes LLM calls across multiple API keys for
the same provider. The pool rotates keys on a configurable strategy
(round-robin, least-recently-used, random, or weighted). When a key
hits a rate limit, the pool temporarily quarantines it and routes to
the next available key. This is useful for: increasing rate-limit
headroom (sum of N keys' limits), distributing cost across multiple
accounts, and fault tolerance (one key revoked doesn't break the
system).

Liteclaw ports the Hermes
[`CredentialPool`](https://github.com/NousResearch/hermes-agent/blob/main/agent/credential_pool.py)
(`hermes-agent/agent/credential_pool.py:1-50`,
`hermes-agent/agent/credential_pool.py:449-700`) into Rust as a
default implementation of the Liteclaw `Provider` trait
(`docs/architecture.md:121-158`). The pool is **not** a kernel ABI
surface — it is a concrete default that hosts opt into via
`RuntimeBuilder::provider(Box::new(pool))`. This matches Liteclaw's
"minimal surface" principle (`docs/architecture.md:11-12`).

The pool sits **inside** the fallback chain, not above it. Per
`hermes-agent/website/docs/user-guide/features/credential-pools.md:10-12`:
"This is different from fallback providers, which switch to a
*different* provider entirely. Credential pools are same-provider
rotation; fallback providers are cross-provider failover. Pools are
tried first — if all pool keys are exhausted, *then* the fallback
provider activates." Liteclaw preserves that ordering: the pool
implements `Provider` itself, and `FallbackProvider` (see
`docs/specs/integrations/fallback-providers.md`) wraps it.

Hermes supports four rotation strategies
(`hermes-agent/website/docs/user-guide/features/credential-pools.md:128-131`):
`fill_first`, `round_robin`, `least_used`, `random`. Liteclaw drops
`fill_first` (degenerate round-robin pinned to index 0) and adds
`Weighted` (probability proportional to credential `weight`).

---

## 2. Source of Truth

- `hermes-agent/agent/credential_pool.py:96-105` — the four
  supported strategies (`fill_first`, `round_robin`, `random`,
  `least_used`)
- `hermes-agent/agent/credential_pool.py:108-114` — cooldown
  durations per error class (401 = 5 min, 429 = 1 h, default = 1 h)
- `hermes-agent/agent/credential_pool.py:129-228` — `PooledCredential`
  fields: `provider`, `id`, `label`, `auth_type`, `priority`,
  `source`, `access_token`, `refresh_token`, `last_status`,
  `last_status_at`, `last_error_*`, `base_url`, `expires_at`,
  `request_count`
- `hermes-agent/agent/credential_pool.py:446-457` —
  `DEFAULT_MAX_CONCURRENT_PER_CREDENTIAL = 1` (Liteclaw drops this)
- `hermes-agent/agent/credential_pool.py:449-700` — the
  `CredentialPool` class
- `hermes-agent/agent/credential_pool.py:510-540` —
  `_mark_exhausted` only called for `STATUS_EXHAUSTED`, not 5xx
- `hermes-agent/agent/credential_pool.py:860-1114` — OAuth refresh
  paths (Anthropic / Codex / xAI / Nous; Liteclaw out of scope)
- `hermes-agent/agent/credential_sources.py:1-117` — `RemovalResult`
  / `RemovalStep` registry (Liteclaw out of scope; see §9)
- `hermes-agent/website/docs/user-guide/features/credential-pools.md:1-50`
  — feature overview and pool-vs-fallback distinction
- `hermes-agent/website/docs/user-guide/features/credential-pools.md:128-131`
  — strategy table
- `hermes-agent/website/docs/user-guide/features/credential-pools.md:135-144`
  — error-recovery matrix: 429 rotates, 402 rotates (24 h cooldown),
  401 tries refresh then rotates
- `hermes-agent/website/docs/user-guide/features/credential-pools.md:201-203`
  — thread-safety note (threading lock on all mutations)
- `zeroclaw/crates/zeroclaw-providers/src/compatible.rs:25-73` —
  per-credential `OpenAiCompatibleModelProvider`
- `zeroclaw/crates/zeroclaw-providers/src/compatible.rs:76-88` —
  `AuthStyle` enum
- `zeroclaw/crates/zeroclaw-api/src/model_provider.rs:367-475` —
  upstream `ModelProvider` shape (Liteclaw `Provider` is the minimal
  4-method adaptation at `docs/architecture.md:121-158`)
- `docs/architecture.md:121-158` — Liteclaw `Provider` trait
- `docs/architecture.md:764-786` — §4.7 Provider Retry & Backoff
- `docs/code-standards.md` §1, §2, §5 — type safety, error handling,
  doc/citation rules

---

## 3. Kernel ABI Surface

The pool is **not** a kernel ABI surface — it is a default
implementation in `crates/core/src/integrations/pool.rs` that impls
`Provider` (`docs/architecture.md:121-158`) and slots into
`Runtime::builder().provider(Box<dyn Provider>)` like any single-key
provider. The same integration shape `FallbackProvider` uses.

### 3.1 Public types

```rust
// crates/core/src/integrations/pool.rs (future)

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

pub struct CredentialPool {
    pool_name: String,
    credentials: Vec<PoolCredential>,
    rotation_strategy: RotationStrategy,
    quarantine_duration: Duration,         // default 5 minutes
    metrics: Arc<RwLock<PoolMetrics>>,
}

pub struct PoolCredential {
    pub id: String,                        // e.g. "openai-key-1"
    pub api_key: String,                   // the secret
    pub base_url: String,                  // e.g. "https://api.openai.com/v1"
    pub model: String,                     // e.g. "gpt-4o"
    pub weight: u32,                       // default 1; used by Weighted
}

pub enum RotationStrategy {
    RoundRobin,
    LeastRecentlyUsed,
    Random,
    Weighted,
}

pub struct PoolMetrics {
    pub calls_per_credential: HashMap<String, u64>,
    pub quarantined_credentials: HashMap<String, Instant>,
    pub rate_limit_hits: HashMap<String, u64>,
    pub last_used_at: HashMap<String, Instant>,
}
```

Struct shapes derive from
`hermes-agent/agent/credential_pool.py:129-228` and
`hermes-agent/agent/credential_pool.py:449-468`, with these
Liteclaw adaptations (see §9 for rationale):

1. **Dropped fields**: `label`, `auth_type`, `priority`, `source`,
   `refresh_token`, `last_error_*`, `extra`. Host owns credential
   sourcing.
2. **Added `weight`**: required by `Weighted` rotation. Hermes has
   no weight concept.
3. **`quarantine_duration` is per-pool, not per-credential.** Hermes
   uses a tiered TTL keyed on error class
   (`hermes-agent/agent/credential_pool.py:108-114`); Liteclaw
   uses a single 5-minute default.
4. **`metrics` is `Arc<RwLock<…>>`** — the pool is shared across
   concurrent `chat()` calls.

### 3.2 `Provider` impl

```rust
#[async_trait]
impl Provider for CredentialPool {
    // crates/core/src/integrations/pool.rs (future)
}
```

Full impl in §7. The pool introduces no new trait, no new
associated types, no new fields on `ProviderCapabilities`
(`zeroclaw/crates/zeroclaw-api/src/model_provider.rs:320-330`),
no kernel-level registry. Per `docs/architecture.md:11-12`, the
host instantiates and passes the pool explicitly.

---

## 4. Execution Flow

1. **Acquire read lock on `metrics`** and filter `credentials` to
   exclude any whose `quarantined_credentials[id]` is more recent
   than `Instant::now() - quarantine_duration` (§7.4).
2. **Apply rotation strategy** to the available set:
   - `RoundRobin` — atomic counter `c ∈ [0, available.len())`,
     pick `available[c]` (§7.2).
   - `LeastRecentlyUsed` — pick the credential with the oldest
     `metrics.last_used_at[id]`, excluding quarantined.
   - `Random` — uniform random pick (Hermes `STRATEGY_RANDOM`,
     `hermes-agent/agent/credential_pool.py:98`).
   - `Weighted` — probability proportional to `credential.weight`
     (§7.3). Return `Err(ZeroWeights)` if `Σ weight == 0`.
3. **Delegate to the picked credential's `Provider` impl** — typically
   a lazy `OpenAiCompatibleProvider` constructed from
   `PoolCredential { api_key, base_url, model }`. The pool itself
   does not implement HTTP transport; the per-credential provider
   does (`zeroclaw/crates/zeroclaw-providers/src/compatible.rs:25-73`).
4. **Classify the response**:
   - `Ok(response)` → increment `metrics.calls_per_credential[id]`,
     set `metrics.last_used_at[id] = Instant::now()`, return
     `Ok(response)`. Per
     `hermes-agent/website/docs/user-guide/features/credential-pools.md:144`:
     success resets the retry state.
   - `Err(e)` where `is_rate_limited(&e)` (HTTP 429) → quarantine
     the credential for `quarantine_duration`, increment
     `metrics.rate_limit_hits[id]`, **retry with the next available
     credential** (loop to step 1; the freshly quarantined credential
     is now excluded). Matches
     `hermes-agent/website/docs/user-guide/features/credential-pools.md:139`:
     "429 → rotate to next pool key".
   - `Err(e)` for any other status → return `Err(e)` immediately.
     Only 429 triggers rotation
     (`hermes-agent/website/docs/user-guide/features/credential-pools.md:139-141`).
5. **All credentials exhausted** — return the **last** `Err` observed.
   This differs from Hermes
   (`hermes-agent/website/docs/user-guide/features/credential-pools.md:142`):
   "All keys exhausted → Fall through to `fallback_model`". In
   Liteclaw, the fallback is the caller's responsibility (typically
   a wrapping `FallbackProvider`).
6. **Metrics invariant**: `metrics.last_used_at[id]` is updated
   **before** the call returns, marking *when the credential was
   selected* (not when the response arrived), keeping LRU monotonic
   under concurrency.

---

## 5. State Machine

Per-call state machine for a single `chat()`:

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Selecting: chat() called
    Selecting --> QuarantineFilter: apply rotation strategy
    QuarantineFilter --> Picked: one credential selected
    Picked --> Calling: delegate to per-credential Provider
    Calling --> Succeeded: Ok(response) received
    Calling --> RateLimited: Err(429) received
    Calling --> Failed: Err(other) received
    RateLimited --> QuarantineFilter: quarantine picked, re-select
    Succeeded --> [*]: return Ok(response)
    Failed --> [*]: return Err(e)
    QuarantineFilter --> NoAvailable: all credentials excluded
    NoAvailable --> [*]: return Err(last error)
```

Per-credential quarantine state machine (independent for each
`PoolCredential`):

```mermaid
stateDiagram-v2
    [*] --> Healthy
    Healthy --> Quarantined: chat() returns Err(429)
    Quarantined --> Healthy: now - quarantined_at >= quarantine_duration
    Healthy --> Healthy: chat() returns Ok or Err(other)
    Quarantined --> Quarantined: clock not yet at threshold
```

Transitions are driven by `available_credentials()` (§7.4),
re-evaluated at the start of every `chat()` call. No background
timer — the quarantine is a logical timestamp compared on demand.

---

## 6. Error Paths

| Outcome | Action | Quarantine? | Return |
|---------|--------|-------------|--------|
| `chat()` returns `Ok` | record success | no | `Ok(response)` |
| `chat()` returns `Err(429)` | quarantine + retry with next | yes | loop; on exhaustion, last `Err` |
| All credentials quarantined | n/a | n/a | `Err(NoAvailableCredentials)` (last 429) |
| `chat()` returns `Err(5xx)` | propagate | no | `Err(e)` |
| `chat()` returns `Err(4xx ≠ 429)` | propagate | no | `Err(e)` |
| `chat()` returns `Err(401)` | propagate | no | `Err(e)` |
| `chat()` returns `Err(403)` | propagate | no | `Err(e)` |
| `chat()` panics | caught by per-credential retry wrapper | no | `Err(e)` |
| `chat()` times out | propagate | no | `Err(e)` |
| `credentials.is_empty()` | n/a | n/a | `Err(EmptyPool)` |
| `Weighted` with `Σ weight == 0` | n/a | n/a | `Err(ZeroWeights)` |

Notes:

- **401 is a permanent error in Liteclaw** — unlike Hermes
  (`hermes-agent/website/docs/user-guide/features/credential-pools.md:141`:
  "401 auth expired → Try refreshing the token (OAuth)"), Liteclaw's
  pool does not implement OAuth refresh (see §9).
- **5xx does not quarantine** per Hermes
  (`hermes-agent/agent/credential_pool.py:510-540` — `_mark_exhausted`
  is only called for `STATUS_EXHAUSTED`, not transient 5xx). A
  transient 5xx is a provider-wide problem; quarantining one
  credential would just deny headroom.
- **`NoAvailableCredentials` is structural** — every credential is
  currently quarantined. The pool returns the last 429 it observed
  (Hermes returns the same — see
  `hermes-agent/agent/credential_pool.py:670-720`).
- **Panics are caught at the per-credential provider boundary** —
  `OpenAiCompatibleProvider` wraps its HTTP call in a retry loop
  (`docs/architecture.md:764-786`); a panic in a child future
  becomes an `Err` via `tokio::spawn` cancellation.

---

## 7. Concrete Examples

All examples assume the imports in §3.1 and the trait impl shape
from `docs/architecture.md:121-158`.

### 7.1 The default `chat()` impl

```rust
#[async_trait]
impl Provider for CredentialPool {
    async fn chat(
        &self, req: ChatRequest<'_>, model: &str, temp: Option<f64>,
    ) -> Result<ChatResponse> {
        let mut last_err: Option<anyhow::Error> = None;
        for _ in 0..self.credentials.len() {
            let available = self.available_credentials().await;
            if available.is_empty() { break; }
            let cred = self.pick_credential(&available).await?;
            let provider = self.provider_for(&cred);
            match provider.chat(req, model, temp).await {
                Ok(resp) => { self.record_success(&cred).await; return Ok(resp); }
                Err(e) if is_rate_limited(&e) => {
                    self.quarantine(&cred).await; last_err = Some(e); continue;
                }
                Err(e) => { self.record_failure(&cred).await; return Err(e); }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow!("no available credentials")))
    }
}
```

The `for _ in 0..self.credentials.len()` bound ensures termination
when all credentials are sequentially quarantined.

### 7.2 Round-robin selection

```rust
async fn pick_round_robin<'a>(
    &'a self, available: &[&'a PoolCredential],
) -> Result<&'a PoolCredential> {
    let mut counter = self.counter.write().await;
    let n = available.len();
    if n == 0 { return Err(anyhow!("no available credentials")); }
    let idx = *counter % n;
    *counter = (*counter + 1) % n;
    Ok(available[idx])
}
```

`counter: RwLock<usize>` is a private field on `CredentialPool`
(not in the public §3.1 shape). The `RwLock` is required because
`chat()` is called concurrently from multiple sessions.

### 7.3 Weighted selection

```rust
fn pick_weighted<'a>(
    &'a self, available: &[&'a PoolCredential],
) -> Result<&'a PoolCredential> {
    let total: u32 = available.iter().map(|c| c.weight).sum();
    if total == 0 { return Err(anyhow!("zero weights")); }
    let mut rng = rand::thread_rng();
    let pick = rng.gen_range(0..total);
    let mut acc: u32 = 0;
    for c in available {
        acc += c.weight;
        if pick < acc { return Ok(*c); }
    }
    Ok(available[available.len() - 1])  // last-resort (FP-safe)
}
```

### 7.4 Quarantine filter

```rust
async fn available_credentials(&self) -> Vec<&PoolCredential> {
    let now = Instant::now();
    let metrics = self.metrics.read().await;
    self.credentials.iter().filter(|c| {
        metrics.quarantined_credentials.get(&c.id)
            .map_or(true, |since| now.duration_since(*since) >= self.quarantine_duration)
    }).collect()
}
```

Entries auto-expire on the next read; no background sweeper.

### 7.5 Registration

```rust
let pool = CredentialPool {
    pool_name: "openai-primary".to_string(),
    credentials: vec![
        PoolCredential {
            id: "openai-key-1".to_string(),
            api_key: std::env::var("OPENAI_API_KEY_1")?,
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o".to_string(),
            weight: 1,
        },
        PoolCredential {
            id: "openai-key-2".to_string(),
            api_key: std::env::var("OPENAI_API_KEY_2")?,
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o".to_string(),
            weight: 1,
        },
        PoolCredential {
            id: "openai-key-3".to_string(),
            api_key: std::env::var("OPENAI_API_KEY_3")?,
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o".to_string(),
            weight: 1,
        },
    ],
    rotation_strategy: RotationStrategy::RoundRobin,
    quarantine_duration: Duration::from_secs(300),  // 5 minutes
    metrics: Arc::new(RwLock::new(PoolMetrics::default())),
};
let runtime = Runtime::builder().provider(Box::new(pool)).build()?;
```

The host is responsible for sourcing the secrets. Per
`hermes-agent/agent/credential_pool.py:18-22` and
`hermes-agent/agent/credential_sources.py:1-44`, Hermes aggregates
from `env:`, `~/.hermes/.env`, `auth.json`,
`~/.claude/.credentials.json`, etc. Liteclaw's pool takes
already-resolved strings.

### 7.6 Rate-limit detection

```rust
fn is_rate_limited(e: &anyhow::Error) -> bool {
    if let Some(http) = e.downcast_ref::<reqwest::Error>() {
        return http.status() == Some(reqwest::StatusCode::TOO_MANY_REQUESTS);
    }
    if let Some(status) = e.downcast_ref::<u16>() {
        return *status == 429;
    }
    e.chain().any(|c| c.to_string().contains("429"))
}
```

`reqwest::Error::status()` returns `Option<StatusCode>`, so HTTP 429
is the primary signal. The string fallback covers plain `u16`
statuses or domain-typed errors whose `Display` mentions "429".

---

## 8. Cross-References

- ABI: `docs/architecture.md:121-158` — the Liteclaw `Provider` trait
- Architecture: `docs/architecture.md:764-786` — §4.7 Provider Retry
  & Backoff (per-key retry the pool delegates to)
- Spec: `docs/specs/integrations/fallback-providers.md` — the
  cross-provider failover the pool composes with (pool inside
  fallback, per
  `hermes-agent/website/docs/user-guide/features/credential-pools.md:10-12`)
- Source: `hermes-agent/agent/credential_pool.py:1-50, 96-114,
  129-228, 446-457, 449-700, 510-540, 860-1114`
- Source: `hermes-agent/agent/credential_sources.py:1-117`
- Source: `hermes-agent/website/docs/user-guide/features/credential-pools.md:1-50, 128-131, 135-144, 201-203`
- Source: `zeroclaw/crates/zeroclaw-providers/src/compatible.rs:25-88`
- Source: `zeroclaw/crates/zeroclaw-api/src/model_provider.rs:320-475`
- Standards: `docs/code-standards.md` §1, §2, §5

---

## 9. Liteclaw Adaptation

1. **Default impl, not a kernel ABI surface.** Hermes exposes
   `CredentialPool` as a top-level class. Liteclaw keeps the ABI
   minimal (`docs/architecture.md:11-12`); the pool is a
   `Provider` impl in `crates/core/src/integrations/pool.rs`, not
   a new trait in `liteclaw-api`.
2. **Pluggable rotation (4 defaults + custom).** The variants in
   `RotationStrategy` (§3.1) cover the upstream set
   (`hermes-agent/agent/credential_pool.py:96-105`). Liteclaw
   drops `fill_first` and adds `Weighted`. Hosts needing a custom
   strategy wrap the pool in their own `Provider` impl.
3. **Quarantine duration is per-pool, single 5-min default.**
   Hermes uses a tiered TTL keyed on error class
   (`hermes-agent/agent/credential_pool.py:108-114`: 401 = 5 min,
   429 = 1 h, default = 1 h). Liteclaw uses one
   `Duration::from_secs(300)`: the pool only quarantines on 429
   (§6), so the single 5-min value covers the only trigger.
4. **Credentials are host-resolved.** Hermes aggregates from
   `env:`, `auth.json`, `~/.claude/.credentials.json`, 10+ other
   sources (`hermes-agent/agent/credential_sources.py:1-44`).
   Liteclaw's pool takes already-resolved `String` secrets; the
   host reads from `std::env`, a vault, or wherever. The
   `RemovalStep` / `RemovalResult` machinery
   (`hermes-agent/agent/credential_sources.py:53-117`) has no
   counterpart in Liteclaw.
5. **No API-key values in logs.** Only the credential `id` appears
   in `tracing` events. Hard rule from `zeroclaw/AGENTS.md`
   applied to runtime telemetry. See test 18 in §10.
6. **No OAuth refresh path.** Hermes refreshes Anthropic / Codex /
   xAI / Nous tokens inline
   (`hermes-agent/agent/credential_pool.py:860-1114`). Liteclaw
   is API-key-only. 401 is therefore *terminal* in Liteclaw
   (§6), *recoverable* in Hermes
   (`hermes-agent/website/docs/user-guide/features/credential-pools.md:141`).
7. **No `max_concurrent_per_credential` lease.** Hermes caps
   concurrent calls per credential at 1
   (`hermes-agent/agent/credential_pool.py:446-457`). Liteclaw
   drops this — rotation already amortises load across N keys; a
   per-key concurrency cap is a different mechanism (token bucket)
   and is out of scope.
8. **Value type, not a singleton.** Per `docs/architecture.md:11-12`,
   the host constructs the pool and passes it via
   `Runtime::builder().provider(Box::new(pool))`. Multiple pools
   coexist by stacking them in a `FallbackProvider`.

---

## 10. Test Strategy

20 numbered test cases, run via `cargo test --package liteclaw`. Unit
tests live inline in `crates/core/src/integrations/pool.rs` as
`#[cfg(test)] mod tests`; integration tests live at the workspace
root in `tests/test_credential_pool.rs`. All tests use a `MockProvider`
injected as the per-credential impl (not the real
`OpenAiCompatibleProvider`) so 429 / 5xx / 401 are driven
deterministically without an HTTP server (per `AGENTS.md` "Test error
paths, not just happy paths").

1. `pool_round_robin_distributes_evenly` — N=3 keys, 30 calls; each
   key used exactly 10 times via `metrics.calls_per_credential`.
2. `pool_round_robin_skips_quarantined` — N=3 keys, key #2 hits 429;
   next 6 calls distribute across #1 and #3 only.
3. `pool_lru_picks_oldest` — N=3 keys with `last_used_at`
   {key1: t=0, key2: t=10s, key3: t=20s}; next call picks key1; after
   call, key1's `last_used_at` is the largest.
4. `pool_random_distribution_within_tolerance` — N=3 keys, 10 000
   calls; each key gets 2 800–3 800 calls (uniform ±20%).
5. `pool_weighted_distribution_matches_weights` — weights {1, 2, 3},
   10 000 calls; key-1 ~16.6%, key-2 ~33.3%, key-3 ~50.0% (±5%).
6. `pool_429_quarantines_credential` — key #1 returns 429; assert
   `metrics.quarantined_credentials` contains `id1` with
   `now - quarantined_at < quarantine_duration`.
7. `pool_quarantine_expires_after_duration` — quarantine key #1,
   advance a mocked `Clock` past `quarantine_duration`, assert key #1
   is selected again.
8. `pool_5xx_does_not_quarantine` — key #1 returns 500; assert
   `metrics.quarantined_credentials` does **not** contain `id1`.
9. `pool_401_does_not_quarantine` — key #1 returns 401; assert no
   quarantine, `Err(401)` propagated.
10. `pool_4xx_does_not_quarantine` — key #1 returns 400; same as
    test 8.
11. `pool_all_quarantined_returns_error` — quarantine all 3 keys;
    next `chat()` returns `Err`; the last 429 is the inner error.
12. `pool_empty_pool_returns_error` — `credentials: vec![]`; next
    `chat()` returns `Err(EmptyPool)` without calling
    `pick_credential()`.
13. `pool_metrics_calls_per_credential` — 10 successful calls across
    3 keys; `metrics.calls_per_credential` sums to 10.
14. `pool_metrics_rate_limit_hits` — 5 calls hit 429 across 2 keys;
    `metrics.rate_limit_hits` sums to 5.
15. `pool_concurrent_calls_safe` — `tokio::join!` 100 `chat()` calls
    on a 3-key pool; no panic, no double-quarantine, final
    `metrics.calls_per_credential` sums to 100.
16. `pool_panic_caught` — per-credential `MockProvider` panics; the
    pool returns `Err` (not a process abort) and does not quarantine
    the panicked credential.
17. `pool_timeout_does_not_quarantine` — per-credential `chat()`
    exceeds a 100 ms timeout; the pool returns `Err(timeout)` and
    does not quarantine.
18. `pool_api_key_never_logged` — capture `tracing` output via
    `tracing_subscriber::fmt::TestWriter`; trigger a quarantine + a
    successful call; assert no captured line contains any
    `api_key` value.
19. `pool_fallback_interop_works` — wrap the pool in a
    `FallbackProvider` whose second tier is a single-key
    `OpenAiCompatibleProvider`; quarantine all pool keys; the next
    `chat()` reaches the fallback.
20. `pool_zero_weights_returns_error` — 3 keys, all `weight: 0`;
    `RotationStrategy::Weighted`; `chat()` returns
    `Err(ZeroWeights)` without calling any per-credential provider.

The `Clock` trait object referenced in test 7: the pool accepts a
`clock: Arc<dyn Clock>` field (defaulting to `SystemClock` in
non-test builds) so tests can advance time deterministically without
`tokio::time::sleep`. The `Clock` field is **not** in the public
§3.1 struct shape — it is a `#[cfg(test)]`-only seam, exactly like
`tempfile::tempdir()` for filesystem tests
(`docs/code-standards.md:§6.4`).

---

## 11. Open Questions

1. **Should the pool be per-provider or per-`Runtime`?** Per
   `docs/architecture.md:316-328`, the `Runtime` holds a single
   `Box<dyn Provider>`. A pool is therefore per-`Runtime`, but
   multiple pools can coexist by stacking them in a
   `FallbackProvider` (one pool per upstream provider). This is
   consistent with the upstream "Custom Endpoint Pools" pattern
   (`hermes-agent/website/docs/user-guide/features/credential-pools.md:146-171`).

2. **Should `quarantine_duration` be constant or exponential
   backoff?** Hermes uses a constant TTL keyed on error class
   (`hermes-agent/agent/credential_pool.py:108-114`). Liteclaw
   matches: one constant per pool, default 5 minutes. Exponential
   backoff is rejected for v1 because it requires a per-credential
   `quarantine_count` field and complicates the LRU invariant
   (`last_used_at` is for ordering, not for retry timing).

3. **Should the pool expose `last_used_at` per credential for
   observability?** Yes — via `PoolMetrics.last_used_at` (§3.1).
   Hosts can surface "key-2 last used 14 minutes ago" in their own
   observability hook (see
   `docs/specs/automation/event-hooks.md`).

4. **Should `weight` be `u32` or `f64`?** `u32`. Rationale: `f64`
   introduces floating-point comparison hazards in the weighted-pick
   loop (test 5 would need epsilon tuning); `u32` sums cleanly into
   the `gen_range(0..total)` upper bound and matches the `u32` shape
   used elsewhere in the workspace.

5. **Should the pool support per-credential `cooldown` (vs. all
   sharing the same)?** No for v1. Per-credential cooldown interacts
   with the rotation strategy (LRU would need a virtual
   `last_used_at` offset) and with the metrics struct
   (`HashMap<String, Duration>` vs. the simpler
   `HashMap<String, Instant>`). Keep it simple; revisit if a host
   has a concrete use case.

6. **Should the pool support a `Fixed(usize)` strategy that pins
   selection to one credential until a 429?** This is essentially
   Hermes's `fill_first` (`hermes-agent/agent/credential_pool.py:96`),
   which Liteclaw dropped. Add it back only if a host asks for it —
   keep the four-variant `RotationStrategy` minimal per
   `AGENTS.md` ("No speculative config / feature flags 'just in case'").
