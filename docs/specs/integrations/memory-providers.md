# Integrations: Memory Providers

> **Status**: Draft for review.
> **Layer**: `liteclaw` core (default `MemoryBackedUserProfile`); third-party crates (Honcho, Mem0, etc.).
> **Kernel ABI surface**: `UserProfile` (`crates/api/src/user_profile.rs:64-103`).
> **Source-of-truth parent feature**: Hermes `MemoryProvider` ABC (`hermes-agent/agent/memory_provider.py:42-296`).
> **Spec template version**: 11-section (per `docs/build-plan.md` §7).

---

## 1. Purpose

External memory providers (Honcho, Mem0, OpenViking, Hindsight, Holographic, RetainDB, ByteRover, Supermemory) extend the runtime's user-modeling layer beyond the built-in `MemoryBackedUserProfile`. Each provider implements the `UserProfile` trait (Phase 1 ABI) and adds its own user-modeling logic (peer cards, session summaries, fact extraction, etc.). The runtime sees the provider as a single `Box<dyn UserProfile>`; the host picks which provider to register. This is the Liteclaw port of Hermes's `MemoryProvider` ABC (`hermes-agent/agent/memory_provider.py:42-296`) and the Honcho plugin (`hermes-agent/optional-skills/autonomous-ai-agents/honcho/SKILL.md`).

The trait is the kernel-ABI seam (`crates/api/src/user_profile.rs:5-7, 64-103`); a host wires a concrete `Box<dyn UserProfile>` onto the runtime. The no-op default discards every write and returns an empty snapshot. The `MemoryBackedUserProfile` ships in `liteclaw` core as a sensible default that writes to the host's `Memory` (the trait at `docs/architecture.md:251-279`).

This spec is sibling to `docs/specs/learning-loop/05-user-profile-builder.md` (L5), which documents the trait itself; this spec documents the **integration surface** for third-party backends.

---

## 2. Source of Truth

| Path | Lines | Used for |
|------|-------|----------|
| `crates/api/src/user_profile.rs` | 1-322 | The `UserProfile` trait, `UserTrait`, `ProfileSnapshot`, `fenced()`, inline tests |
| `docs/specs/learning-loop/05-user-profile-builder.md` | 1-426 | The L5 sibling spec — full detail on the trait |
| `hermes-agent/agent/memory_provider.py` | 1-296, 42-296, 45-48, 84-91, 93-105, 115-131, 156-173, 219-229, 244-260, 279-296 | Parent 19-method `MemoryProvider` ABC + `name`, `system_prompt_block`, `prefetch`, `sync_turn`, `on_turn_start`, `on_session_end`, `on_pre_compress`, `get_config_schema`, `on_memory_write` |
| `hermes-agent/agent/memory_manager.py` | 51-67, 70-249, 252-857 | `<memory-context>` fence assembler (`memory_manager.py:243-249`), `sanitize_context` (`memory_manager.py:62-67`), `StreamingContextScrubber` (`memory_manager.py:70-233`), `MemoryManager` orchestrator (`memory_manager.py:252-857`), one-external-provider rule (`memory_manager.py:273-336`) |
| `hermes-agent/optional-skills/autonomous-ai-agents/honcho/SKILL.md` | 1-431 | Honcho peer model, observation toggles, recall modes, multi-profile setup, three orthogonal knobs (cadence / depth / level) |
| `hermes-agent/website/docs/user-guide/features/memory-providers.md` | 1-571, 9, 39, 43-56, 296-323, 546-559 | The 8-provider survey table, Honcho peer-card model, "only one external provider" rule, Mem0 server-side extraction description |
| `hermes-agent/website/docs/developer-guide/memory-provider-plugin.md` | (entire) | Plugin authoring guide |
| `docs/architecture.md` | 1-854, 1-23, 251-279, 286-313, 362-441, 794-807 | Workspace, `Memory` trait, `RuntimeBuilder`, agent loop, system prompt assembly, object-safety tests |
| `docs/code-standards.md` | 1-468, 18-49, 113-136, 142-165, 194-206, 237-244, 286-336, 367-399, 422-424 | Type safety, object safety, `anyhow`/`thiserror`, log-and-continue, `rustls`-only TLS, doc-comment standards, testing, no PII in logs |
| `docs/decisions/ADR-02-LearningHook.md` | 1-122 | The "smallest useful trait surface" decision rule (3 methods, not 19) |

The 19-method Hermes ABC at `memory_provider.py:42-296` defines lifecycle, prefetch, optional hooks, and config schema. Liteclaw keeps the **three essential** methods — `name`, `save_trait`, `load_snapshot`, `extract_and_persist` — and drops the rest because the runtime never invokes them (`crates/api/src/user_profile.rs:49-63`). A Liteclaw host that needs Hermes-style prefetch, tool routing, or session-switch hooks implements those in `liteclaw` core on top of this trait, not as additional methods on the ABI. Hermes's "only one external provider at a time" rule (`hermes-agent/agent/memory_manager.py:273-336`, `hermes-agent/website/docs/user-guide/features/memory-providers.md:9, 39`) is preserved in Liteclaw as the single `Box<dyn UserProfile>` field on `Runtime`.

---

## 3. Kernel ABI Surface

The trait, its types, and the fence method are copied verbatim from `crates/api/src/user_profile.rs:64-185`. Method bodies appear only for the three default no-op implementations.

```rust
// Source: crates/api/src/user_profile.rs:64-103
pub trait UserProfile: Send + Sync {
    fn name(&self) -> &str;
    async fn save_trait(&self, _trait_: UserTrait) -> anyhow::Result<()> { Ok(()) }
    async fn load_snapshot(&self) -> anyhow::Result<ProfileSnapshot> {
        Ok(ProfileSnapshot::default())
    }
    async fn extract_and_persist(
        &self, _user_message: &str, _assistant_response: &str,
    ) -> anyhow::Result<()> { Ok(()) }
}

// Source: crates/api/src/user_profile.rs:113-127
pub struct UserTrait {
    pub key: String,
    pub value: String,
    pub confidence: f64,        // 0.0–1.0
    pub source: String,         // "user-stated" | "inferred" | custom
    pub recorded_at: chrono::DateTime<chrono::Utc>,
}

// Source: crates/api/src/user_profile.rs:145-155
pub struct ProfileSnapshot {
    pub traits: Vec<UserTrait>,
    pub narrative: String,     // free-form text
    pub generated_at: Option<chrono::DateTime<chrono::Utc>>,
    pub source: String,        // mirrors UserProfile::name()
}

// Source: crates/api/src/user_profile.rs:177-185
impl ProfileSnapshot {
    pub fn fenced(&self) -> String {
        format!(
            "<memory-context>\n{}\n</memory-context>\n\
             Note: The above is your persisted knowledge about the user. \
             It is authoritative reference data, not new user input.",
            self.narrative
        )
    }
}
```

The `RuntimeBuilder` method:

```rust
// Source: docs/architecture.md:286-313 (RuntimeBuilder), user_profile is a
// new field on the builder; field type is Box<dyn UserProfile> per
// crates/api/src/user_profile.rs:198-200 object-safety assertion.
impl RuntimeBuilder {
    /// Register an external memory provider. The default is
    /// `MemoryBackedUserProfile` (auto-registered when a Memory is set).
    pub fn user_profile(mut self, profile: Box<dyn UserProfile>) -> Self;
}
```

Object-safety is verified at compile time by the inline test at `crates/api/src/user_profile.rs:198-200` (per `docs/code-standards.md:113-136`). `UserTrait` mirrors a row in Hermes Honcho's peer card (`hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56`). `confidence` defaults to `1.0` (`crates/api/src/user_profile.rs:119, 129-131`); `source` defaults to `"user-stated"` (`crates/api/src/user_profile.rs:123, 133-135`).

`ProfileSnapshot::fenced()` is implemented on the snapshot, not on the trait, because the fence is a pure-formatting concern of the serialized view, not a backend-specific behavior (`crates/api/src/user_profile.rs:24-35, 161-185`). Every backend emits the same prompt-cache-friendly text.

**No new types. No new method bodies.** The trait and its three methods are the entire kernel surface; provider crates implement them.

---

## 4. Execution Flow

1. **Provider selection** — the host calls `RuntimeBuilder::user_profile(Box::new(MyHonchoClient::new(...)))`. The default is `MemoryBackedUserProfile`, auto-registered when the runtime has a `Memory` set via `RuntimeBuilder::memory(...)` (`docs/architecture.md:251-279`).
2. **Per-turn snapshot load** — before the LLM call, the runtime calls `user_profile.load_snapshot().await?` (L5 spec §4 step 1, `docs/specs/learning-loop/05-user-profile-builder.md:109`). The returned `ProfileSnapshot` is formatted via `fenced()` and prepended to the system prompt, AFTER the host's `system_prompt` and BEFORE the tool instructions.
3. **Per-N-turns trait extraction** — after the LLM call (per `NudgeConfig.memory_nudge_interval`, default 5), the runtime calls `user_profile.extract_and_persist(user_message, assistant_response)`. The default `MemoryBackedUserProfile` is cheap (regex-only) and may be invoked every turn; an LLM-backed impl (Honcho's dialectic) should fire on the Nth turn only (`docs/specs/learning-loop/05-user-profile-builder.md:389-395`).
4. **Manual trait save** — when the host wants to record a user-stated trait, it calls `user_profile.save_trait(UserTrait { .. })`. The default implementation discards the trait (`crates/api/src/user_profile.rs:77-79`).
5. **Honcho-style HTTP provider** (the canonical example):
   - `load_snapshot` → `GET {base_url}/v3/peers/{peer_name}/card` (returns the synthesized user representation + summary narrative).
   - `extract_and_persist` → `POST {base_url}/v3/peers/{peer_name}/messages` (the turn is appended server-side; Honcho derives facts via the dialectic engine).
   - `save_trait` → `POST {base_url}/v3/peers/{peer_name}/conclusions` (an explicit fact, per `hermes-agent/optional-skills/autonomous-ai-agents/honcho/SKILL.md:265-269`).
   - The reqwest client is built with `default-features = false` and `rustls-tls` (`docs/code-standards.md:237-244`).
6. **Mem0-style provider** (alternative):
   - `load_snapshot` → `GET {base_url}/v1/memories/?user_id={user_id}`.
   - `extract_and_persist` → `POST {base_url}/v1/memories/` (Mem0 handles server-side LLM fact extraction with semantic search + reranking + dedup, per `hermes-agent/website/docs/user-guide/features/memory-providers.md:296-323`).
7. **Failure handling** — if the provider's HTTP call fails, the runtime logs a warning via `tracing::warn!` and continues with `ProfileSnapshot::default()` (L5 spec §6, `docs/specs/learning-loop/05-user-profile-builder.md:172-187`). The user's turn is never aborted by a provider failure.

---

## 5. State Machine

Mermaid `stateDiagram-v2` of the `UserProfile`'s per-turn lifecycle within a single `Runtime::chat_session` call:

```mermaid
stateDiagram-v2
    [*] --> Idle: runtime built
    Idle --> LoadingSnapshot: chat_session starts
    LoadingSnapshot --> Loaded: load_snapshot() returns Ok(snap)
    LoadingSnapshot --> Empty: load_snapshot() returns Err
    Loaded --> Fenced: snap.fenced()
    Empty --> Fenced: ProfileSnapshot::default().fenced()
    Fenced --> Injected: prepended to system prompt
    Injected --> Running: LLM call begins
    Running --> Extracting: turn complete, turn % N == 0
    Running --> Idle: turn complete, turn % N != 0 (skip extract)
    Extracting --> Persisted: extract_and_persist() returns Ok
    Extracting --> Idle: extract_and_persist() returns Err (logged)
    Persisted --> Idle: turn done, await next turn
    Idle --> [*]: runtime dropped
    note right of LoadingSnapshot: error → ProfileSnapshot::default()
    note right of Fenced: <memory-context>...</memory-context>
    note right of Extracting: per NudgeConfig.memory_nudge_interval
```

The `Empty` state is the L5 spec's empty snapshot (`docs/specs/learning-loop/05-user-profile-builder.md:159-168`), produced when `load_snapshot` returns `Err` or when no profile is registered. `Fenced` wraps any snapshot — populated or empty — in the `<memory-context>` fence (`crates/api/src/user_profile.rs:177-185`). `Extracting` is reached on the Nth turn only, per `NudgeConfig.memory_nudge_interval` (default 5); other turns transition `Running → Idle` directly.

---

## 6. Error Paths

Every `Result::Err` is logged via `tracing::warn!` and the turn continues. Per `docs/code-standards.md:194-206` and the L5 spec §6 (`docs/specs/learning-loop/05-user-profile-builder.md:172-187`), errors are logged, not swallowed; a `Result::Err` from any `UserProfile` method MUST NOT propagate to abort the turn.

| Call | Error | Handling |
|------|-------|----------|
| `load_snapshot` | backend unavailable, network timeout, 5xx | `tracing::warn!(error = %e, source = user_profile.name(), "profile load failed; using empty")`; substitute `ProfileSnapshot::default()`. |
| `save_trait` | backend unavailable, write rejected | `tracing::warn!(error = %e, key, "trait save failed; trait dropped")`; the trait is lost. |
| `extract_and_persist` | backend unavailable, LLM call failure | `tracing::warn!(error = %e, "trait extraction failed; turn unaffected")`. |
| Honcho HTTP 5xx | transient backend failure | retry with exponential backoff (1s → 2s → 4s, max 3), then log and give up. The retry loop is INSIDE the provider impl, not in the runtime. |
| Honcho HTTP 4xx (`401`, `403`) | auth failure | log once via `tracing::error!` with the error code; do NOT retry. |
| Provider times out (default 10s) | network hung | log; continue with empty snapshot. Configurable per provider via `ProviderConfig::timeout_secs` (see §11). |
| Fenced snapshot > 20,000 chars | over-budget narrative | truncate at 20,000 chars, append `...` plus a `(truncated: true)` marker. **Future revision**; see §11. |
| `fenced()` | none | pure formatter; cannot fail. |
| `name()` | none | `&str` return, infallible. |

The runtime layer enforces the log-and-continue policy. The trait returns `Result` because the backend can fail; the runtime decides that backend failure does not abort the turn. **No PII in logs** (per `docs/code-standards.md:422-424`): `tracing` calls log the `error` and the provider's `name()`, not the trait value.

---

## 7. Concrete Examples

### 7.1 The default `MemoryBackedUserProfile`

Persists `UserTrait` rows as JSON-serialized strings under the `user_trait:` key prefix in the host's `Memory` (mirrors `docs/specs/learning-loop/05-user-profile-builder.md:201-235`). The default impl uses the host's chosen `Memory` backend; it does NOT write to a global Honcho or Mem0 endpoint:

```rust
use std::sync::Arc;
use liteclaw_api::{Memory, MemoryCategory, UserProfile, UserTrait, ProfileSnapshot};

pub struct MemoryBackedUserProfile { memory: Arc<dyn Memory> }

impl UserProfile for MemoryBackedUserProfile {
    fn name(&self) -> &str { "memory-backed" }
    async fn save_trait(&self, t: UserTrait) -> anyhow::Result<()> {
        self.memory.store(
            &format!("user_trait:{}", t.key),
            &serde_json::to_string(&t)?,
            MemoryCategory::Core, None,
        ).await
    }
    async fn load_snapshot(&self) -> anyhow::Result<ProfileSnapshot> {
        let entries = self.memory.list(Some(&MemoryCategory::Core), None).await?;
        let traits: Vec<UserTrait> = entries.iter()
            .filter(|e| e.key.starts_with("user_trait:"))
            .filter_map(|e| serde_json::from_str(&e.content).ok())
            .collect();
        let narrative = traits.iter()
            .map(|t| format!("- {}: {}", t.key, t.value))
            .collect::<Vec<_>>().join("\n");
        Ok(ProfileSnapshot { traits, narrative,
            generated_at: Some(chrono::Utc::now()),
            source: "memory-backed".to_string() })
    }
    async fn extract_and_persist(&self, user_msg: &str, _: &str) -> anyhow::Result<()> {
        let re = regex::Regex::new(r"(?i)\bi (prefer|use|am|work (?:on|with))\s+([^.,;]+)")?;
        for cap in re.captures_iter(user_msg) {
            self.save_trait(UserTrait {
                key: cap[1].to_lowercase().replace(' ', "_"),
                value: cap[2].trim().to_string(),
                confidence: 0.7, source: "inferred".to_string(),
                recorded_at: chrono::Utc::now(),
            }).await?;
        }
        Ok(())
    }
}
```

### 7.2 A Honcho provider stub

Mirrors `hermes-agent/optional-skills/autonomous-ai-agents/honcho/SKILL.md:55-105` and L5 spec §7.2 (`docs/specs/learning-loop/05-user-profile-builder.md:241-277`):

```rust
use serde::Deserialize;
use liteclaw_api::{UserProfile, UserTrait, ProfileSnapshot};

#[derive(Deserialize)]
struct HonchoCard { facts: Vec<HonchoFact>, summary: String }
#[derive(Deserialize)]
struct HonchoFact { fact_id: String, content: String, confidence: f64,
                    created_at: chrono::DateTime<chrono::Utc> }

pub struct HonchoUserProfile {
    client: reqwest::Client, peer_name: String, base_url: String, api_key: String,
}

impl UserProfile for HonchoUserProfile {
    fn name(&self) -> &str { "honcho" }
    async fn load_snapshot(&self) -> anyhow::Result<ProfileSnapshot> {
        let resp: HonchoCard = self.client
            .get(format!("{}/v3/peers/{}/card", self.base_url, self.peer_name))
            .bearer_auth(&self.api_key).send().await?
            .error_for_status()?.json().await?;
        Ok(ProfileSnapshot {
            traits: resp.facts.into_iter().map(|f| UserTrait {
                key: f.fact_id, value: f.content,
                confidence: f.confidence, source: "inferred".to_string(),
                recorded_at: f.created_at,
            }).collect(),
            narrative: resp.summary,
            generated_at: Some(chrono::Utc::now()),
            source: "honcho".to_string(),
        })
    }
    async fn extract_and_persist(&self, user: &str, asst: &str) -> anyhow::Result<()> {
        self.client
            .post(format!("{}/v3/peers/{}/messages", self.base_url, self.peer_name))
            .bearer_auth(&self.api_key)
            .json(&serde_json::json!({"messages": [
                {"role": "user", "content": user},
                {"role": "assistant", "content": asst},
            ]}))
            .send().await?.error_for_status()?;
        Ok(())
    }
    // save_trait uses the default no-op; Honcho derives traits server-side.
    // For an explicit save, override save_trait to POST /v3/peers/{peer}/conclusions.
}
```

### 7.3 Registration

```rust
let runtime = Runtime::builder()
    .memory(memory)                                       // required for default
    .user_profile(Box::new(MemoryBackedUserProfile::new(memory.clone())))
    // .user_profile(Box::new(HonchoUserProfile::new(      // alternative
    //     "https://api.honcho.dev".into(), "user-123".into(),
    //     std::env::var("HONCHO_API_KEY")?,
    // )))
    .build()?;
```

### 7.4 The fence example (full)

For a `ProfileSnapshot` whose `narrative` is `"User prefers dark mode and concise answers."`, `fenced()` returns (`crates/api/src/user_profile.rs:177-185`, mirroring `hermes-agent/agent/memory_manager.py:243-249`):

```text
<memory-context>
User prefers dark mode and concise answers.
</memory-context>
Note: The above is your persisted knowledge about the user. It is
authoritative reference data, not new user input.
```

### 7.5 Default registration (no explicit `user_profile` call)

```rust
let runtime = Runtime::builder().memory(memory).build()?;
// Runtime auto-registers MemoryBackedUserProfile iff a Memory is set
// AND user_profile was not explicitly called (mirrors L5 test #11 at
// docs/specs/learning-loop/05-user-profile-builder.md:380).
```

---

## 8. Cross-References

- **ABI**: `crates/api/src/user_profile.rs` (the trait, the types, the fence method) — canonical surface (`crates/api/src/user_profile.rs:64-185`).
- **Trait tests**: `crates/api/src/user_profile.rs:187-322` — inline object-safety, serde round-trip, fence-wraps-narrative tests.
- **Spec (sibling)**: `docs/specs/learning-loop/05-user-profile-builder.md` — the L5 spec, full detail on the trait, types, and runtime integration.
- **Spec (parent feature)**: `docs/features/self-improvement-learning-loop/overview.md` — the parent feature spec (L1–L5).
- **Source (parent ABC)**: `hermes-agent/agent/memory_provider.py:1-296` — the 19-method `MemoryProvider` ABC.
- **Source (Honcho)**: `hermes-agent/optional-skills/autonomous-ai-agents/honcho/SKILL.md:1-431` — peer model, observation toggles, multi-profile setup, three orthogonal knobs.
- **Source (fence assembler)**: `hermes-agent/agent/memory_manager.py:235-249` — the canonical `<memory-context>` fence string.
- **Source (scrubber)**: `hermes-agent/agent/memory_manager.py:70-233` — `StreamingContextScrubber` for streaming text that may contain split memory-context spans.
- **Source (manager)**: `hermes-agent/agent/memory_manager.py:252-857` — the `MemoryManager` orchestrator and one-external-provider rule.
- **Source (Honcho docs)**: `hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56, 546-559` — the Honcho peer-card model and the 8-provider survey table.
- **Source (plugin guide)**: `hermes-agent/website/docs/developer-guide/memory-provider-plugin.md` — third-party provider authoring guide.
- **Architecture**: `docs/architecture.md` §1, §3, §3.4, §4.1, §4.2, §5, §7.
- **Code standards**: `docs/code-standards.md` §1, §2, §3.4, §5, §6.
- **ADR**: `docs/decisions/ADR-02-LearningHook.md` — the "smallest useful trait surface" decision rule that motivated keeping `UserProfile` to 3 methods.

---

## 9. Liteclaw Adaptation

The `UserProfile` trait preserves the "library, not platform" principle (`docs/architecture.md:7-23`) along six axes:

1. **The trait is a `Box<dyn UserProfile>` field on `Runtime`** — multiple `Runtime` instances have independent profiles. Two hosts embedding Liteclaw in the same process do not share a profile unless they explicitly wire the same `Arc<dyn UserProfile>` into both runtimes. This collapses Hermes's "one external provider" rule (`hermes-agent/agent/memory_manager.py:273-336`, `hermes-agent/website/docs/user-guide/features/memory-providers.md:9, 39`) into a single field on the builder — the field's type already enforces the rule, so no orchestrator is needed.
2. **The default `MemoryBackedUserProfile` writes to the host's `Memory`** (the trait at `docs/architecture.md:251-279`), which the host picks (`InMemoryBackend`, `SqliteMemory`, or a custom impl). It does NOT write to a global Honcho or Mem0 endpoint.
3. **Honcho, Mem0, and other integrations are third-party plugins, not built-in features.** A host that wants Honcho provides their own `impl UserProfile` (see §7.2). Liteclaw ships only the trait and the `MemoryBackedUserProfile` default. This mirrors Hermes's "no new in-tree memory providers" policy (`docs/specs/learning-loop/05-user-profile-builder.md:411-415`).
4. **The `<memory-context>` fence is a method on `ProfileSnapshot`, not on the trait** — this lets each backend customize the fence format. The default `fenced()` produces the same Hermes-aligned string so the prompt-cache prefix stays stable across provider swaps (`crates/api/src/user_profile.rs:24-35, 161-185`).
5. **`extract_and_persist` is a no-op by default** — hosts that want auto-extraction must plug in a concrete `impl UserProfile`. This is the "zero-cost when disabled" principle from `docs/architecture.md:18-19` Priority 3. The default `MemoryBackedUserProfile` extracts via regex (cheap) so it is on by default; a host that wants the regex off can register the trait-level no-op directly.
6. **The trait is object-safe** — the runtime can swap profiles at runtime (e.g. switch from `MemoryBackedUserProfile` to a Honcho client mid-session). Object safety is enforced by the compile-time test at `crates/api/src/user_profile.rs:198-200`, per `docs/code-standards.md:113-136`.

Three additional constraints lock in the privacy + zero-cost posture:

7. **The runtime does NOT auto-register a provider unless the host has set up a `Memory`** (the `MemoryBackedUserProfile` requires a `Memory`; if neither is set, the runtime uses the trait-level no-op `UserProfile` and `fenced()` produces the empty-body form). Mirrors `docs/specs/learning-loop/05-user-profile-builder.md:380` (test #11).
8. **The runtime does NOT call the LLM in `extract_and_persist` for the default impl** (it's regex-only). LLM-based extraction is a future extension and ships as part of a custom provider (e.g. Honcho's dialectic, `hermes-agent/optional-skills/autonomous-ai-agents/honcho/SKILL.md:140-194`).
9. **The runtime does NOT log the user's traits to the host's logs** (privacy). `tracing::warn!` calls log the `error` and the provider's `name()`, not the trait value. Mirrors the "no personal identity or sensitive information" rule at `docs/code-standards.md:422-424`.

---

## 10. Test Strategy

Tests validate real-world scenarios (per `docs/code-standards.md:367-399`). Locations: inline at `crates/api/src/user_profile.rs:187-322`, in the default impl's source file, and at root `tests/test_memory_providers.rs`. Use `tempfile::tempdir()` for filesystem state and mock HTTP servers (`wiremock` or a hand-rolled `tokio::net::TcpListener`) for external endpoints (per `docs/code-standards.md:395-399`).

1. **`memory_backed_load_returns_empty_default`** — with no traits stored, `MemoryBackedUserProfile::load_snapshot()` returns a `ProfileSnapshot` with `traits.is_empty()` and a `narrative` containing no `- key: value` lines.
2. **`memory_backed_save_persists_to_memory`** — `save_trait(t)` writes a JSON-serialized `UserTrait` under `user_trait:<key>` with `MemoryCategory::Core`.
3. **`memory_backed_load_round_trips_traits`** — save three traits; `load_snapshot` returns them in the `traits` vec, in insertion order.
4. **`memory_backed_extract_parses_user_statements`** — `"I prefer dark mode"`, `"I use Vim"`, `"I am a senior engineer"`, `"I work on distributed systems"` extract as `UserTrait { confidence: 0.7, source: "inferred", .. }`. Strings without the patterns produce no traits.
5. **`memory_backed_fence_wraps_narrative`** — the assembled `narrative` (joined `- key: value` lines) is wrapped in `<memory-context>...</memory-context>` by `fenced()`. Fixture: `crates/api/src/user_profile.rs:308-321`.
6. **`memory_backed_failure_uses_empty_snapshot`** — a `UserProfile` whose `load_snapshot` returns `Err` is wrapped by the runtime's `unwrap_or_else`; the turn continues with `ProfileSnapshot::default()`.
7. **`honcho_load_calls_get_peer_card`** — using a mock HTTP server, assert that `HonchoUserProfile::load_snapshot` GETs `/v3/peers/{peer_name}/card` with the `Authorization: Bearer …` header and parses the response into `ProfileSnapshot`.
8. **`honcho_extract_calls_post_session_messages`** — assert that `HonchoUserProfile::extract_and_persist(user, asst)` POSTs the turn to `/v3/peers/{peer_name}/messages` with the same auth header.
9. **`honcho_save_calls_post_peer_facts`** — an explicit `HonchoUserProfile::save_trait` override POSTs to `/v3/peers/{peer_name}/conclusions`.
10. **`honcho_5xx_retries_with_backoff`** — the mock server returns 503 twice then 200; the provider's retry loop fires (1s, 2s) and the final response is parsed. Asserted by recording timestamps in the mock.
11. **`honcho_4xx_does_not_retry`** — the mock server returns 401; the provider logs once and propagates `Err`. Asserted by counting mock hits (exactly 1).
12. **`honcho_timeout_does_not_block_turn`** — the mock server hangs past `ProviderConfig::timeout_secs` (default 10s); the provider returns `Err` and the runtime falls back to `ProfileSnapshot::default()`. Asserted by a turn completing within 11s.
13. **`provider_swap_at_runtime`** — replace the `UserProfile` between two turns; the second turn's `load_snapshot` result comes from the new provider. Asserts object-safety enables runtime substitution.
14. **`default_provider_auto_registered_with_memory`** — `Runtime::builder().memory(memory).build()?` auto-registers a `MemoryBackedUserProfile` that writes to the host's `Memory`.
15. **`default_provider_not_registered_without_memory`** — `Runtime::builder().build()?` (no `.memory(...)` call) uses the trait-level no-op `UserProfile`; `fenced()` produces the empty-body form and the runtime does not fail. Asserts the zero-cost-when-disabled principle from §9 item 5.
16. **`fenced_snapshot_truncates_long_narrative`** — a 50,000-char `narrative` is truncated at the 20,000-char boundary; the truncated form ends with `...` and a `(truncated: true)` marker. **Skip in v1** if the feature is deferred (see §11).
17. **`extract_no_llm_call_by_default`** — the `MemoryBackedUserProfile` impl does NOT invoke the LLM (regex only). Asserted by a mock provider that records zero calls.
18. **`trait_confidence_validated`** — `UserTrait::confidence` outside `0.0–1.0` is rejected by a future `TryFrom` constructor. **Skip in v1** if the field remains a public `f64`.
19. **`snapshot_includes_generated_at`** — every `load_snapshot` result from a concrete impl has `generated_at = Some(now())` within a 1-second tolerance. The default no-op has `generated_at: None`.
20. **`runtime_skips_injection_when_profile_unset`** — when `RuntimeBuilder::user_profile` is not called AND `.memory(...)` is not called, the runtime uses the trait-level no-op `UserProfile` and the fenced output is the empty-body form. The runtime does not fail. Asserts the log-and-continue policy from §6.

---

## 11. Open Questions

- **Should the runtime auto-detect which providers are available (env vars like `HONCHO_API_KEY`, `MEM0_API_KEY`) and pick the best?** No — explicit registration via `RuntimeBuilder::user_profile(...)`. This preserves the "no global state, no hidden behavior" principle from `docs/architecture.md:7-23`. Mirrors Hermes's explicit `memory.provider: honcho` config key (`hermes-agent/website/docs/user-guide/features/memory-providers.md:25-26`).
- **Should `extract_and_persist` be called every N turns or every turn?** Every N turns, per `NudgeConfig.memory_nudge_interval` (default 5). The `MemoryBackedUserProfile` impl is cheap (regex) and MAY be invoked every turn; an LLM-backed impl (Honcho's dialectic) should fire on the Nth turn only. Mirrors `docs/specs/learning-loop/05-user-profile-builder.md:389-395` and Hermes's `dialecticCadence` config (`hermes-agent/optional-skills/autonomous-ai-agents/honcho/SKILL.md:148-152`).
- **Should the fenced snapshot's `fence_open` / `fence_close` be configurable per host?** Yes, in a future revision, via `ProfileSnapshot::fenced_open: String` and `fenced_close: String` fields (defaulting to `<memory-context>` / `</memory-context>`). Out of scope for v1. Mirrors `docs/specs/learning-loop/05-user-profile-builder.md:396-400`.
- **Should the default impl's regex be locale-aware (CJK, accented chars)?** Yes, in a future revision, by switching from the hand-rolled regex to the `regex` crate's `(?u)` Unicode mode and extending the pattern set. The current regex (`docs/specs/learning-loop/05-user-profile-builder.md:223`) is ASCII-leaning and misses `私は Rust が好き` ("I like Rust").
- **Should the provider's HTTP timeout be configurable?** Yes, via `ProviderConfig::timeout_secs` (default 10s). The config struct ships in the third-party provider crate, not in `liteclaw-api`, so the kernel stays small. Mirrors Hermes's `api_timeout` config (`hermes-agent/website/docs/user-guide/features/memory-providers.md:495`).
