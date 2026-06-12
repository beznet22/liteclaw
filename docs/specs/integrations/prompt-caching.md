# Integrations: Prompt Caching

> **Module**: `crates/core/src/integrations/prompt_cache.rs`. **ABI**:
> adds `caching: bool` to `ProviderCapabilities`; new `PromptCacheConfig`
> + `RuntimeBuilder::prompt_cache()`. No new trait. Adapted from Hermes
> "Prompt caching"
> (`hermes-agent/website/docs/user-guide/configuration.md:809-817`).

---

## 1. Purpose

Prompt caching lets a provider (Anthropic, OpenRouter, Nous Portal)
cache the prefix of a chat request (system prompt + tool list) for a
TTL (1 hour for Anthropic / Nous Portal; configurable per provider).
Subsequent calls within the TTL reuse the cached prefix, reducing
cost and latency. Hermes documents the user-facing behavior at
`hermes-agent/website/docs/user-guide/configuration.md:809-817`:
"first send within a fresh hour pays full input rates; subsequent
sends across any session within the same hour pull from the cache at
the discounted cached-read rate."

The runtime cooperates by: (a) keeping the system prompt byte-stable
across turns, (b) keeping the tool list byte-stable across turns,
(c) passing a stable cache key (per-session or per-tenant) when the
host opts in, (d) reading the provider's cache-hit response and
reporting cache stats through `TokenUsage` and `RuntimeMetrics`. This
is a **behavioral spec, not a new trait** — no new ABI surface
beyond a `ProviderCapabilities::caching` flag is required.

---

## 2. Source of Truth

| Path | Lines | What it provides |
|------|-------|------------------|
| `hermes-agent/website/docs/user-guide/features/overview.md` | 46 | The "always-on 1-hour cross-session prefix cache" feature summary |
| `hermes-agent/website/docs/user-guide/configuration.md` | 809-817 | The user-facing "Prompt caching" section |
| `hermes-agent/website/docs/developer-guide/context-compression-and-caching.md` | 300-340 | The "system_and_3" breakpoint strategy (4 markers: system + last 3 non-system messages) |
| `hermes-agent/agent/prompt_caching.py` | 1-79 | `apply_anthropic_cache_control`; `_build_marker` at `:41-46` produces `{"type":"ephemeral","ttl":"1h"}` |
| `hermes-agent/agent/auxiliary_client.py` | 389-438 | `build_or_headers` — OpenRouter cache header builder (`X-OpenRouter-Cache`, `X-OpenRouter-Cache-TTL`) |
| `zeroclaw/crates/zeroclaw-providers/src/anthropic.rs` | 165-177, 203-219, 332-375, 602-721, 880-1101 | `CacheControl` struct; three disjoint input buckets; auto-cache on last message and last tool; system-prompt wrapping; `TokenUsage` normalization; SSE usage accumulation |
| `zeroclaw/crates/zeroclaw-providers/src/openrouter.rs` | 53-75, 164-181, 320-336, 733-741 | `CacheControl` wire shape; `prompt_tokens_details.cached_tokens` read path; system-message serialization as a one-part array |
| `docs/architecture.md` | 121-158, 169-174, 362-548, 764-786 | `Provider` trait; `ChatResponse` and `TokenUsage`; agent loop (only consumer of `cached_input_tokens`); retry & backoff (orthogonal to cache) |
| `docs/code-standards.md` | 18-50, 142-166, 286-332 | Type safety, error handling, documentation rules |

---

## 3. Kernel ABI Surface

The existing `ChatResponse` and `TokenUsage` types
(`docs/architecture.md:169-174`) already carry the cache-related
fields. The only ABI change is `caching: bool` on `ProviderCapabilities`
and a new `PromptCacheConfig` + `RuntimeBuilder::prompt_cache()` method.
No new trait is added.

```rust
// New field on existing ProviderCapabilities:
pub struct ProviderCapabilities {
    pub native_tool_calling: bool,
    pub vision: bool,
    pub streaming: bool,
    pub caching: bool,  // NEW: true for Anthropic / OpenRouter / Nous Portal
}

// New types in crates/core/src/integrations/prompt_cache.rs:
pub struct PromptCacheConfig {
    /// If true, set the provider-specific cache marker
    /// (`cache_control: ephemeral` for Anthropic / OpenRouter).
    /// Default: true when `Provider::capabilities().caching` is true.
    pub enabled: bool,
    /// Optional cache TTL override in seconds. Default: provider default
    /// (1 hour for Anthropic / Nous Portal).
    pub ttl_secs: Option<u32>,
    /// Stable cache key — a per-session or per-tenant identifier.
    /// When `Some`, the provider reuses the cache across all sessions
    /// with the same key. When `None`, the runtime computes a SHA-256
    /// of `(system_prompt || tool_specs)`.
    pub cache_key: Option<String>,
}

impl RuntimeBuilder {
    /// Configure prompt caching. When omitted, caching is auto-enabled
    /// for providers with `capabilities().caching == true`.
    pub fn prompt_cache(mut self, config: PromptCacheConfig) -> Self;
}
```

Object safety is preserved: only field additions and a single
`RuntimeBuilder` method. The `Provider` trait is unchanged — the
cache implementation lives inside each provider's `chat` method
(`zeroclaw/crates/zeroclaw-providers/src/anthropic.rs:1241-1246`,
`openrouter.rs:682-759`).

---

## 4. Execution Flow

1. **Configuration** — host calls `runtime_builder.prompt_cache(PromptCacheConfig { enabled: true, .. })`. If omitted, the runtime auto-detects via `provider.capabilities().caching`.
2. **Stable system prompt** — the runtime caches the system prompt string per session. Mutating it between turns changes the SHA-256 key and invalidates the cache (`hermes-agent/website/docs/user-guide/features/tool-search.md:110-128`).
3. **Stable tool list** — the runtime caches `Vec<ToolSpec>` per session, determined by the host's `RuntimeBuilder::tool()` calls plus the security policy. Mutations break the cache; the runtime logs a warning (`hermes-agent/website/docs/user-guide/security.md:47`).
4. **Cache key computation** — if `config.cache_key` is `Some`, pass it through. If `None`, compute `SHA-256(system_prompt || tool.name || tool.description || tool.parameters)` and use the digest as the implicit key. See §7.2.
5. **Provider-side cache mark** — the provider impl appends `cache_control: {type: "ephemeral"}` to the system prompt block and the trailing tool definition. ZeroClaw's Anthropic impl does this at `zeroclaw/crates/zeroclaw-providers/src/anthropic.rs:602-609` (system prompt) and `:370-372` (last tool); OpenRouter at `:330-335`.
6. **First turn (cache miss)** — the full prompt is sent; the provider writes the cache entry; `usage.cached_input_tokens` is `None` (Anthropic) or `0` (OpenRouter absent `prompt_tokens_details`).
7. **Subsequent turns (cache hit)** — only the new tokens are sent; the provider serves the system prompt + tool list from cache; `usage.cached_input_tokens` is `Some(n)`. Anthropic reports via `cache_read_input_tokens` (`anthropic.rs:213-215`), normalized into `TokenUsage::cached_input_tokens` at `:719`; OpenRouter via `usage.prompt_tokens_details.cached_tokens` (`openrouter.rs:178-181, 733-741`).
8. **Cache invalidation** — if the system prompt or tool list changes, the SHA-256 key changes; the provider treats it as a new entry; the old entry expires after the TTL.
9. **Cross-session caching** — the runtime does NOT share cache state across sessions (each has its own implicit key). Hosts that want cross-session caching pass `cache_key: Some("tenant-id")`; the provider reuses the entry across all sessions with the same key (`hermes-agent/website/docs/user-guide/configuration.md:813`).
10. **Result reporting** — after each `provider.chat()` call, if `usage.cached_input_tokens == Some(n)` and `n > 0`, increment `metrics.cache_hits`, `metrics.total_cached_input_tokens`, and `metrics.total_cost_saved_by_cache_usd += n * cost_per_token * discount`. The discount is hardcoded for v0 (Anthropic 0.9, OpenRouter 0.5).

---

## 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> Cold
    Cold --> FirstCall: provider.chat()
    FirstCall --> Warm: cache_creation_input_tokens > 0
    Warm --> Warm: cache_read_input_tokens > 0
    Warm --> Stale: TTL elapsed
    Stale --> Cold: next call is a miss
    Warm --> Invalidated: system_prompt or tools change
    Invalidated --> Cold: new SHA-256 key
    FirstCall --> Failed: provider errors
    Failed --> Cold: no cache state written
    Cold --> [*]
    Warm --> [*]
    Stale --> [*]
```

- **Cold** — no cache entry exists for this (session, model) tuple.
- **FirstCall** — first call after Cold or Invalidated; the full
  prompt is sent; the provider writes the cache entry.
- **Warm** — a cache entry exists; subsequent calls within the TTL
  serve the prefix from cache; `cached_input_tokens > 0`.
- **Stale** — the TTL elapsed; the next call is a miss; the provider
  writes a new entry.
- **Invalidated** — the system prompt or tool list changed
  mid-session; the SHA-256 key differs; the old entry is unreachable
  through this session's key.
- **Failed** — the provider returned an `Err`; the cache state is
  unchanged; the next call retries the same prompt.

---

## 6. Error Paths

- **Provider returns `cache_read_input_tokens: 0` despite a prior
  write** — log a warning, treat as a miss; do not retry. Matches
  the `any_reported` guard at `zeroclaw/.../anthropic.rs:716-720`.
- **Provider returns `cache_read_input_tokens > 0` but
  `cache_creation_input_tokens: 0` on a brand-new conversation** —
  log a warning; trust the read count (possibly a stale entry from a
  previous session sharing the explicit `cache_key`).
- **Cache key computation fails** — fall back to `Uuid::new_v4()`;
  the provider treats it as a new entry; the host is not affected.
- **Provider does not support caching** — runtime silently no-ops;
  `caching` is `false`; no marker; `cached_input_tokens` is `None`.
- **`PromptCacheConfig::enabled: false`** — runtime does NOT set the
  cache marker regardless of `ProviderCapabilities::caching`;
  `cached_input_tokens` is `None`. Opt-out for cost A/B testing.
- **System prompt changes mid-session** — SHA-256 key changes; next
  call is a miss; runtime logs a warning
  (`hermes-agent/website/docs/user-guide/features/hooks.md:543-545`:
  "Always the user message, never the system prompt. This preserves
  the prompt cache.").

---

## 7. Concrete Examples

### 7.1 Default `PromptCacheConfig`

```rust
impl Default for PromptCacheConfig {
    fn default() -> Self {
        Self { enabled: true, ttl_secs: None, cache_key: None }
    }
}
```

### 7.2 The cache key computation

```rust
use sha2::{Digest, Sha256};
fn compute_cache_key(system_prompt: &str, tools: &[ToolSpec]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(system_prompt.as_bytes());
    for tool in tools {
        hasher.update(tool.name.as_bytes());
        hasher.update(tool.description.as_bytes());
        hasher.update(tool.parameters.to_string().as_bytes());
    }
    hex::encode(hasher.finalize())
}
```

The hash covers the same bytes the provider sees on the wire —
Anthropic's prefix cache uses the `cache_control: {type: "ephemeral"}`
marker, which marks a breakpoint in the message array.

### 7.3 Anthropic's `cache_control` marker (provider-side)

Adapted from `zeroclaw/crates/zeroclaw-providers/src/anthropic.rs:602-609`:

```rust
fn build_system_prompt(text: &str) -> serde_json::Value {
    json!([{
        "type": "text", "text": text,
        "cache_control": { "type": "ephemeral" }  // 1-hour cache marker
    }])
}
```

### 7.4 Reading the cache stats from the response

```rust
let response = provider.chat(request, model, temperature).await?;
if let Some(usage) = &response.usage {
    if let Some(cached) = usage.cached_input_tokens {
        tracing::info!(cached_input_tokens = cached, "cache hit");
        runtime_metrics.cache_hits += 1;
        runtime_metrics.total_cached_input_tokens += cached;
    }
}
```

The `if let` chain handles all four cases: `None` (no usage block),
`Some(0)` (miss), `Some(n > 0)` (hit), and `Some(n > 0)` with
`cache_creation > 0` (re-cached + read on the same call).

### 7.5 Registration with a custom cache key

```rust
let runtime = Runtime::builder()
    .provider(anthropic_provider)
    .prompt_cache(PromptCacheConfig {
        enabled: true,
        ttl_secs: Some(3600),                        // 1 hour
        cache_key: Some("tenant-acme-corp".into()),  // cross-session
    })
    .build()?;
```

When `cache_key` is `Some` and the provider is Anthropic, the cache
scope is implicit (no header); the runtime logs a debug message and
falls back to the implicit SHA-256 key. OpenRouter accepts the key
via the request body (Hermes's `auxiliary_client.py:467-473` mirrors
this with `tags`).

### 7.6 The metrics exposure (for observability)

```rust
pub struct RuntimeMetrics {
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_cached_input_tokens: u64,      // NEW
    pub total_cost_saved_by_cache_usd: f64,  // NEW
    pub cache_hits: u64,                     // NEW
    pub cache_misses: u64,                   // NEW
}
```

`cache_misses` increments when `cached_input_tokens.is_none() ||
Some(0)`. The cost-saved uses the cache-discount rate:
`saved = n * input_cost_per_token * discount`.

---

## 8. Cross-References

- **ABI**: `docs/architecture.md:121-158` (the `Provider` trait — no
  method-signature changes), `docs/architecture.md:169-174` (the
  `ChatResponse` and `TokenUsage` types that carry the cache fields).
- **Spec**: `docs/specs/integrations/fallback-providers.md` (a cache
  hit means the fallback chain is not triggered).
- **Spec**: `docs/specs/integrations/provider-routing.md:472-474` —
  "per-provider cache behavior affects the cost calculation: a cached
  input token is cheaper than a fresh one" (future extension).
- **Source**: `hermes-agent/website/docs/user-guide/configuration.md:809-817`
  (user-facing "Prompt caching" section),
  `hermes-agent/website/docs/developer-guide/context-compression-and-caching.md:300-340`
  (the "system_and_3" breakpoint strategy).
- **Source**: `hermes-agent/agent/prompt_caching.py:1-79`
  (`apply_anthropic_cache_control`),
  `hermes-agent/agent/auxiliary_client.py:389-438` (OpenRouter cache header builder).
- **Source**: `zeroclaw/crates/zeroclaw-providers/src/anthropic.rs:165-177, 203-219, 332-375, 602-721, 880-1101`
  (Anthropic cache wire shape, usage buckets, auto-cache, normalization, SSE parser).
- **Source**: `zeroclaw/crates/zeroclaw-providers/src/openrouter.rs:53-75, 164-181, 320-336, 733-741`
  (OpenRouter cache wire shape and read path).
- **Architecture**: `docs/architecture.md` §1, §3, §4.2, §4.7.
- **Standards**: `docs/code-standards.md` §1, §2, §5.

---

## 9. Liteclaw Adaptation

- **Behavioral, not a new trait.** The runtime does not add a `Cache`
  trait. The cache implementation lives inside each provider's `chat`
  method (Anthropic at
  `zeroclaw/crates/zeroclaw-providers/src/anthropic.rs:1241-1246`,
  OpenRouter at `:682-759`). The runtime threads `cache_key` through
  and reads the stats.
- **Default behavior is auto-detection.** When the host omits
  `.prompt_cache(...)`, the runtime calls
  `provider.capabilities().caching`. If `true`, caching is enabled
  with the default `PromptCacheConfig` (§7.1); if `false`, disabled.
- **No client-side cache state.** The runtime does not maintain its
  own cache; the provider's server-side cache is the source of truth.
  Matches the "no duplicate state" rule at `zeroclaw/AGENTS.md`.
- **`ProviderCapabilities::caching` is the only ABI addition.** Added
  to the existing struct at `docs/architecture.md:169-174`. No new
  method on `Provider`. The object-safety guarantee at
  `docs/code-standards.md:113-125` is preserved.
- **Cache-discount rate is hardcoded for v0.** Anthropic documents a
  90% discount on cached input tokens; OpenRouter documents a 50%
  discount. A future extension moves the rate into
  `ProviderCapabilities` so each provider self-reports.

---

## 10. Test Strategy

Tests live at `tests/test_prompt_cache.rs` and inline as
`#[cfg(test)] mod tests` in `crates/core/src/integrations/prompt_cache.rs`.
Per `docs/code-standards.md:368-394` (no dummy tests; every test
validates a real-world scenario).

1. `cache_disabled_no_cache_control_set` — `enabled: false`; the Anthropic request body has no `cache_control` field.
2. `cache_enabled_default_key_from_prompt` — no explicit `cache_key`; the runtime computes SHA-256 of system prompt + tool list.
3. `cache_enabled_custom_key_used` — `cache_key: Some("tenant-x")`; the provider receives that exact string.
4. `cache_enabled_anthropic_sets_cache_control` — Anthropic + `enabled: true`; the system prompt block has `cache_control: {type: "ephemeral"}` (`zeroclaw/.../anthropic.rs:602-609`).
5. `cache_enabled_openrouter_sets_cache_field` — OpenRouter + `enabled: true`; the system message is serialized as a `Parts` array with `cache_control: {type: "ephemeral"}` (`zeroclaw/.../openrouter.rs:320-336`).
6. `cache_disabled_unsupported_provider_no_op` — provider with `capabilities().caching = false` (e.g. MiniMax); the marker is NOT in the request body, and `cached_input_tokens` is `None`.
7. `cache_first_call_miss` — first call; `cached_input_tokens` is `None` (Anthropic) or `Some(0)` (OpenRouter); `metrics.cache_misses` increments by 1.
8. `cache_subsequent_call_hit` — second call within the TTL; `cached_input_tokens == Some(n)` with `n > 0`; `metrics.cache_hits` increments by 1.
9. `cache_hit_reports_cached_input_tokens` — the count `n` matches the provider's `cache_read_input_tokens` (Anthropic) or `prompt_tokens_details.cached_tokens` (OpenRouter).
10. `cache_hit_reports_cost_saved` — Anthropic hit with `n = 1000`; `metrics.total_cost_saved_by_cache_usd` increments by `1000 * cost_per_token * 0.9`.
11. `cache_miss_reports_zero_cached` — first Anthropic call; `cached_input_tokens` is `None` (the `any_reported` guard at `zeroclaw/.../anthropic.rs:716-720`).
12. `cache_stale_after_ttl` — mock the provider to return `cached_input_tokens: 0` on the second call; the runtime logs a warning and treats the call as a miss.
13. `cache_key_changes_when_system_prompt_changes` — call with system prompt A; then system prompt B; the second call is a miss (different SHA-256 key).
14. `cache_key_changes_when_tool_list_changes` — call with tool list A; add a tool; the second call is a miss.
15. `cache_metrics_cache_hits_incremented` — 3 hits; `metrics.cache_hits == 3`.
16. `cache_metrics_cache_misses_incremented` — 2 misses; `metrics.cache_misses == 2`.
17. `cache_metrics_tokens_saved_aggregated` — 3 hits of `n = 500`; `metrics.total_cached_input_tokens == 1500`.
18. `cache_provider_panic_in_cache_layer_falls_back` — wrap the Anthropic provider in a panic-injecting mock; the agent loop catches the panic and falls back to the fallback provider.
19. `cache_unsupported_provider_graceful_no_op` — provider with `capabilities().caching = false`; every call returns `cached_input_tokens = None`; `metrics.cache_hits` stays at 0.
20. `cache_cross_session_with_tenant_key` — two `Runtime` instances built with the same `cache_key: Some("tenant-acme")` and the same system prompt; the second instance's first call is a cache hit (the provider reused the entry from the first instance).

---

## 11. Open Questions

1. **Cache key lifetime.** Should the runtime cache
   `compute_cache_key` per session, or re-hash on every call?
   **Recommendation: cache per session; recompute on first call after
   a system-prompt mutation.**
2. **Model-scoping.** Should the cache key include the model name?
   Anthropic's cache is implicitly per-model.
   **Recommendation: no — the provider scopes by model internally.**
3. **`Runtime::cache_stats()` public API.** Should the runtime expose
   a `cache_stats()` method, in addition to `RuntimeMetrics`?
   **Recommendation: yes, via the metrics struct only — a second API
   is duplicate surface.**
4. **Where does `cache_hit` live?** Should the flag be reported in
   `ToolResult` or only in `ChatResponse`?
   **Recommendation: only in `ChatResponse`. Threading it through
   `ToolResult` would require touching the `Tool` trait, a wider ABI
   change.**
5. **Lazy capability detection.** Should the runtime auto-detect
   cache support from `Provider::capabilities().caching` at runtime,
   or require explicit `.prompt_cache(...)`?
   **Recommendation: lazy detection — the runtime calls
   `capabilities().caching` once at `build()` and enables caching by
   default. Explicit opt-out is
   `.prompt_cache(PromptCacheConfig { enabled: false, .. })`.**
