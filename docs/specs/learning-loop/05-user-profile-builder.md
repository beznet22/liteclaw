# L5 — User Profile Builder

> **Spec tier**: low-level (ready for direct implementation)
> **Phase**: 5 of 9 (per `docs/build-plan.md` §3)
> **ABI surface**: `crates/api/src/user_profile.rs`
> **Source-of-truth parent feature**: `docs/features/self-improvement-learning-loop/overview.md`

---

## 1. Purpose

L5 is the cross-session user-modeling layer. Every N turns, the
`UserProfile::extract_and_persist()` method analyzes a turn and persists
user traits. Before every turn, `UserProfile::load_snapshot()` returns a
`ProfileSnapshot` that is injected into the system prompt, wrapped in a
`<memory-context>` fence so the model treats it as reference data. The
default Liteclaw implementation is memory-backed; Honcho or other
backends are pluggable via the trait.

The trait is the kernel-ABI seam; a host wires a concrete
`Box<dyn UserProfile>` onto the runtime. The no-op default discards every
write and returns an empty snapshot
(`crates/api/src/user_profile.rs:5-7`).

---

## 2. Source of Truth

| Source | Lines | Used for |
|--------|-------|----------|
| `crates/api/src/user_profile.rs` | 1-185 | The trait, the types, the fence method |
| `crates/api/src/user_profile.rs` | 187-322 | Inline object-safety + serde + fence tests |
| `hermes-agent/agent/memory_provider.py` | 1-296, 45-48, 84-91, 93-105, 115-131, 156-163, 165-173, 279-296 | Parent `MemoryProvider` ABC + `name`, `system_prompt_block`, `prefetch`, `sync_turn`, `on_turn_start`, `on_session_end`, `on_memory_write` |
| `hermes-agent/agent/memory_manager.py` | 235-249 | The canonical `<memory-context>` fence assembler |
| `hermes-agent/plugins/memory/honcho/__init__.py` | 578-620 | Honcho's `system_prompt_block` — same fence |
| `hermes-agent/website/docs/user-guide/features/memory-providers.md` | 43-56 | Honcho peer-card model that `UserTrait` mirrors |
| `hermes-agent/website/docs/developer-guide/memory-provider-plugin.md` | (entire) | Plugin authoring guide |
| `docs/architecture.md` | 1, 3, 3.4 | Workspace, kernel ABI, `Memory` trait |
| `docs/code-standards.md` | 1, 5 | Type safety, error handling, citation rules |

The 19-method Hermes ABC at `memory_provider.py:42-296` defines
lifecycle, prefetch, optional hooks, and config schema. Liteclaw keeps
the **three essential** methods — `name`, `save_trait`, `load_snapshot`,
`extract_and_persist` — and drops the rest because the runtime never
invokes them (`crates/api/src/user_profile.rs:49-63`). A Liteclaw host
that needs Hermes-style prefetch, tool routing, or session-switch hooks
implements those in `liteclaw` core on top of this trait, not as
additional methods on the ABI.

---

## 3. Kernel ABI Surface

The trait, its types, and the fence method are copied verbatim from
`crates/api/src/user_profile.rs:64-185`. Method bodies appear only for
the three default no-op implementations. The line ranges below
(`:NN-MM`) give the source location of each block.

```rust
// Source: crates/api/src/user_profile.rs:64-103
pub trait UserProfile: Send + Sync {
    fn name(&self) -> &str;
    async fn save_trait(&self, _trait_: UserTrait) -> anyhow::Result<()> { Ok(()) }
    async fn load_snapshot(&self) -> anyhow::Result<ProfileSnapshot> { Ok(ProfileSnapshot::default()) }
    async fn extract_and_persist(
        &self, _user_message: &str, _assistant_response: &str,
    ) -> anyhow::Result<()> { Ok(()) }
}

// Source: crates/api/src/user_profile.rs:113-127
pub struct UserTrait {
    pub key: String,
    pub value: String,
    pub confidence: f64,        // 0.0–1.0
    pub source: String,         // "user-stated" | "inferred" |
                                //  "background-review" | "curator" | custom
    pub recorded_at: chrono::DateTime<chrono::Utc>,
}

// Source: crates/api/src/user_profile.rs:145-155
pub struct ProfileSnapshot {
    pub traits: Vec<UserTrait>,
    pub narrative: String,     // free-form text
    pub generated_at: Option<chrono::DateTime<chrono::Utc>>,
    pub source: String,        // mirrors UserProfile::name()
}

// Source: crates/api/src/user_profile.rs:157-185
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

Object-safety is verified at compile time by the inline test at `crates/api/src/user_profile.rs:198-200` (per `docs/code-standards.md` §1.5). `UserTrait` mirrors a row in Hermes Honcho's peer card (`hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56`). `confidence` defaults to `1.0` (`crates/api/src/user_profile.rs:119,129-131`) and `source` defaults to `"user-stated"` (`crates/api/src/user_profile.rs:123,133-135`).

`ProfileSnapshot::fenced()` is implemented on the snapshot, not on the trait, because the fence is a pure-formatting concern of the serialized view, not a backend-specific behavior (`crates/api/src/user_profile.rs:24-35, 161-176`). Every backend emits the same prompt-cache-friendly text.

---

## 4. Execution Flow

1. **Per-turn: load + inject** — the runtime calls `user_profile.load_snapshot().await?` BEFORE the first LLM call of each turn (`docs/architecture.md` §4.2). The returned `ProfileSnapshot` is formatted via `fenced()` and prepended to the system prompt, AFTER the host's `system_prompt` string and BEFORE the tool instructions. The fence tells the model to treat the text as reference data, not new user input (the format mirrors `hermes-agent/agent/memory_manager.py:243-249`).

2. **Per-N-turns: extract + persist** — the runtime calls `user_profile.extract_and_persist(user_message, assistant_response).await?` AFTER the turn completes, in `on_turn_complete` or an equivalent hook. `N` is configurable via `NudgeConfig.memory_nudge_interval` or a separate `UserProfileConfig` (see §11). When the default no-op `UserProfile` is registered, this call is a zero-cost `Ok(())` (`crates/api/src/user_profile.rs:96-102`).

3. **Manual trait save** — the host (or a tool) calls `user_profile.save_trait(UserTrait { … })` directly. This is the entry point for explicit user statements ("I prefer dark mode") and for the background review fork's LLM-synthesized trait extractions. The default implementation discards the trait (`crates/api/src/user_profile.rs:77-79`).

4. **Honcho-style providers** — a custom `UserProfile` impl (e.g. Honcho) calls out to a remote service. `extract_and_persist` POSTs the turn to Honcho's `/messages` endpoint; `load_snapshot` GETs the synthesized user representation and the free-form `narrative` field.

5. **Fence injection** — `ProfileSnapshot::fenced()` produces:

   ```text
   <memory-context>
   User prefers dark mode and concise answers.
   </memory-context>
   Note: The above is your persisted knowledge about the user. It is
   authoritative reference data, not new user input.
   ```

   The exact format string is at `crates/api/src/user_profile.rs:178-184`.

The runtime also exposes opt-in `UserProfileReadTool` / `UserProfileWriteTool` so the agent can read and write traits explicitly when the host registers them (see §7.4). Tools are NOT part of the `UserProfile` trait itself; they are separate `Tool` impls that hold an `Arc<dyn UserProfile>`.

---

## 5. State Machine

### 5.1 Confidence evolution

`UserTrait::confidence` evolves as a single dimension in the runtime's mental model. The trait itself does not store the state; the implementor is responsible for promoting traits across these bands (`UserTrait::confidence` is `pub f64` at `crates/api/src/user_profile.rs:120`).

```mermaid
stateDiagram-v2
    [*] --> Proposed: extract_and_persist
    Proposed --> Confirmed: repeated observation
    Proposed --> Authoritative: user-stated
    Confirmed --> Authoritative: user-stated
    Authoritative --> Authoritative: re-affirmed
    Confirmed --> Confirmed: repeated observation
    Proposed --> [*]: contradicted / pruned
    Confirmed --> [*]: contradicted / pruned
    note right of Proposed: 0.0–0.5, source "inferred"
    note right of Confirmed: 0.5–0.9, "inferred"/"curator"
    note right of Authoritative: 0.9–1.0, "user-stated"
```

### 5.2 Snapshot lifecycle

`ProfileSnapshot` is a value type; the lifecycle of an instance is the lifecycle of a single load. The `Expired` transition is a placeholder for a future TTL-based cache invalidation revision (see §11); the current revision treats `load_snapshot` as a fresh read on every call.

```mermaid
stateDiagram-v2
    [*] --> Empty: load_snapshot() (default no-op)
    [*] --> Populated: load_snapshot() (concrete impl)
    Empty --> Fenced: fenced()
    Populated --> Fenced: fenced()
    Fenced --> Injected: system prompt assembly
    Injected --> [*]: turn completes
    Populated --> Expired: TTL exceeded (future)
    Expired --> [*]
```

---

## 6. Error Paths

Every `Result::Err` is logged via `tracing::warn!` and the turn continues. Per `docs/code-standards.md` §2.3, errors are logged, not swallowed; a `Result::Err` from any `UserProfile` method MUST NOT propagate to abort the turn.

| Call | Error | Handling |
|------|-------|----------|
| `load_snapshot` | backend unavailable, network timeout, 5xx | `tracing::warn!(error = %e, source = user_profile.name(), "profile load failed; using empty")`; substitute `ProfileSnapshot::default()`. |
| `save_trait` | backend unavailable, write rejected | `tracing::warn!(error = %e, key, "trait save failed; trait dropped")`; the trait is lost. |
| `extract_and_persist` | backend unavailable, LLM call failure | `tracing::warn!(error = %e, "trait extraction failed; turn unaffected")`. |
| Honcho HTTP 5xx | transient backend failure | retry with exponential backoff (1s → 2s → 4s, max 3), then log and give up. |
| Honcho HTTP 4xx (auth) | `401`, `403` | log once with the error code; do NOT retry. Surface to the host via `tracing::error!`. |
| Fenced snapshot > 20,000 chars | future truncation feature | truncate at 20,000 chars, append `...` plus a `(truncated: true)` marker. |
| `fenced()` | none | pure formatter; cannot fail. |
| `name()` | none | `&str` return, infallible. |

The runtime layer enforces the log-and-continue policy. The trait returns `Result` because the backend can fail; the runtime decides that backend failure does not abort the turn.

---

## 7. Concrete Examples

### 7.1 The default `MemoryBackedUserProfile`

Persists `UserTrait` rows as JSON-serialized strings under the `user_trait:` key prefix in the host's `Memory` (the `Memory` trait is at `docs/architecture.md` §3.4). The default impl deliberately uses the host's chosen `Memory` backend; it does NOT write to a global Honcho or Mem0 endpoint (see §9):

```rust
use std::sync::Arc;
use liteclaw_api::{Memory, MemoryCategory, UserProfile, UserTrait, ProfileSnapshot};

pub struct MemoryBackedUserProfile { memory: Arc<dyn Memory> }

impl UserProfile for MemoryBackedUserProfile {
    fn name(&self) -> &str { "memory-backed" }
    async fn save_trait(&self, t: UserTrait) -> anyhow::Result<()> {
        self.memory.store(&format!("user_trait:{}", t.key),
            &serde_json::to_string(&t)?, MemoryCategory::Core, None).await
    }
    async fn load_snapshot(&self) -> anyhow::Result<ProfileSnapshot> {
        let entries = self.memory.list(Some(&MemoryCategory::Core), None).await?;
        let traits: Vec<UserTrait> = entries.iter()
            .filter(|e| e.key.starts_with("user_trait:"))
            .filter_map(|e| serde_json::from_str(&e.content).ok())
            .collect();
        let narrative = traits.iter().map(|t| format!("- {}: {}", t.key, t.value))
            .collect::<Vec<_>>().join("\n");
        Ok(ProfileSnapshot { traits, narrative,
            generated_at: Some(chrono::Utc::now()),
            source: "memory-backed".to_string() })
    }
    async fn extract_and_persist(&self, user_msg: &str, _: &str) -> anyhow::Result<()> {
        // "I prefer X" / "I use X" / "I am X" / "I work on X"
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

### 7.2 The Honcho client stub

A third-party `impl UserProfile` for Honcho. Mirrors `hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56` and `hermes-agent/plugins/memory/honcho/__init__.py:578-620`. The reqwest client is built with `default-features = false` and `rustls-tls` (`docs/code-standards.md` §3.4):

```rust
pub struct HonchoUserProfile {
    client: reqwest::Client, peer_name: String,
    base_url: String, api_key: String,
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
        self.client.post(format!("{}/v3/peers/{}/messages", self.base_url, self.peer_name))
            .bearer_auth(&self.api_key)
            .json(&serde_json::json!({"messages": [
                {"role": "user", "content": user},
                {"role": "assistant", "content": asst},
            ]}))
            .send().await?.error_for_status()?;
        Ok(())
    }
    // save_trait uses the default no-op; Honcho derives traits server-side
}
```

### 7.3 The runtime integration

The runtime kernel calls `load_snapshot` at the top of each turn and injects the fenced result into the system prompt (`docs/architecture.md` §4.2). The error-fallback to `ProfileSnapshot::default()` is the log-and-continue policy from §6:

```rust
let snapshot = self.user_profile.load_snapshot().await
    .unwrap_or_else(|e| {
        tracing::warn!(error = %e, source = self.user_profile.name(),
            "user profile load failed; using empty");
        ProfileSnapshot::default()
    });
let fenced = snapshot.fenced();
let system_prompt = format!("{}\n\n{}\n\n## Available Tools\n{}",
    self.system_prompt, fenced,
    self.tools.values()
        .map(|t| format!("- {}: {}", t.name(), t.description()))
        .collect::<Vec<_>>().join("\n"));
```

### 7.4 The fence example and tool registration

For a `ProfileSnapshot` whose `narrative` is `"User prefers dark mode and concise answers."`, `fenced()` returns:

```text
<memory-context>
User prefers dark mode and concise answers.
</memory-context>
Note: The above is your persisted knowledge about the user. It is
authoritative reference data, not new user input.
```

If the host wants the agent to read and write user traits explicitly, it registers two `Tool` impls on the runtime. They hold an `Arc<dyn UserProfile>`; they are NOT part of the `UserProfile` trait:

```rust
let runtime = Runtime::builder()
    .tool(UserProfileReadTool::new(user_profile.clone()))
    .tool(UserProfileWriteTool::new(user_profile.clone()))
    .build()?;
```

---

## 8. Cross-References

- **ABI**: `crates/api/src/user_profile.rs` (the trait, the types, the
  fence method) — canonical surface.
- **Trait tests**: `crates/api/src/user_profile.rs:187-322` — inline
  object-safety, serde round-trip, fence-wraps-narrative tests.
- **Spec (sibling)**: `docs/specs/learning-loop/01-skill-provenance-lifecycle.md`
  — sibling L1 spec in the same parent feature.
- **Spec (parent feature)**:
  `docs/features/self-improvement-learning-loop/overview.md` — the
  parent feature spec (L1–L5).
- **Diagram**: `docs/diagrams/learning-loop-lifecycle.mmd` — the
  snapshot injection flow.
- **Source (parent ABC)**: `hermes-agent/agent/memory_provider.py:1-296`
  — the 19-method `MemoryProvider` ABC.
- **Source (Honcho)**: `hermes-agent/plugins/memory/honcho/` —
  exercises the same fence surface
  (`hermes-agent/plugins/memory/honcho/__init__.py:578-620`).
- **Source (fence assembler)**:
  `hermes-agent/agent/memory_manager.py:235-249` — the canonical
  `<memory-context>` fence string.
- **Source (Honcho docs)**:
  `hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56`
  — the Honcho peer-card model.
- **Source (plugin guide)**:
  `hermes-agent/website/docs/developer-guide/memory-provider-plugin.md`
  — third-party provider authoring guide.
- **Architecture**: `docs/architecture.md` §1, §3, §3.4, §4.2, §4.6.
- **Code standards**: `docs/code-standards.md` §1, §2, §5, §6.

---

## 9. Liteclaw Adaptation

The `UserProfile` trait preserves the "library, not platform" principle (`docs/architecture.md` §1, Priority 1) along six axes:

1. **The trait is a `Box<dyn UserProfile>` field on `Runtime`** — multiple `Runtime` instances have independent profiles. Two hosts embedding Liteclaw in the same process do not share a profile unless they explicitly wire the same `Arc<dyn UserProfile>` into both runtimes.
2. **The default `MemoryBackedUserProfile` writes to the host's `Memory`** (the trait at `docs/architecture.md` §3.4), which the host picks (`InMemoryBackend`, `SqliteMemory`, or a custom impl). It does NOT write to a global Honcho or Mem0 endpoint.
3. **The Honcho integration is a third-party plugin, not a built-in feature.** A host that wants Honcho provides their own `impl UserProfile` (see §7.2). Liteclaw ships only the trait and the `MemoryBackedUserProfile` default. The same pattern applies to Mem0, Holographic, and any future backend.
4. **The `<memory-context>` fence is a method on `ProfileSnapshot`, not on the trait** — this lets each backend customize the fence format. The default `fenced()` produces the same Hermes-aligned string so the prompt-cache prefix stays stable across provider swaps (`crates/api/src/user_profile.rs:24-35, 157-185`).
5. **`extract_and_persist` is a no-op by default** — hosts that want auto-extraction must plug in a concrete `impl UserProfile`. This is the "zero-cost when disabled" principle from `docs/architecture.md` §1 Priority 3. The default `MemoryBackedUserProfile` extracts via regex (cheap) so it is on by default; a host that wants the regex off can register the trait-level no-op directly.
6. **The trait is object-safe** — the runtime can swap profiles at runtime (e.g. switch from `MemoryBackedUserProfile` to a Honcho client mid-session). Object safety is enforced by the compile-time test at `crates/api/src/user_profile.rs:198-200`, per `docs/code-standards.md` §1.5.

---

## 10. Test Strategy

Tests validate real-world scenarios (per `docs/code-standards.md` §6.2). Locations: inline at `crates/api/src/user_profile.rs`, in the default impl's source file, and at root `tests/test_user_profile.rs`. Use `tempfile::tempdir()` for filesystem state and mock HTTP servers for external endpoints (per `docs/code-standards.md` §6.4).

1. **`load_snapshot_default_returns_empty`** — default no-op returns `ProfileSnapshot::default()`. Fixture: `crates/api/src/user_profile.rs:215-238`.
2. **`save_trait_persists_to_memory`** — `MemoryBackedUserProfile::save_trait` writes under `user_trait:<key>` with `MemoryCategory::Core`.
3. **`load_snapshot_round_trips_saved_traits`** — save three traits; `load_snapshot` returns them. Pattern: `crates/api/src/user_profile.rs:243-261`.
4. **`load_snapshot_fence_wraps_narrative`** — `fenced()` starts with `<memory-context>\n`, contains the narrative, ends with `</memory-context>`, includes the "authoritative reference data" note. Fixture: `crates/api/src/user_profile.rs:308-321`.
5. **`load_snapshot_failure_returns_empty_default`** — a `UserProfile` whose `load_snapshot` returns `Err` is wrapped by the runtime's `unwrap_or_else` (see §7.3); the turn continues with `ProfileSnapshot::default()`.
6. **`extract_and_persist_parses_user_statements`** — `"I prefer dark mode"`, `"I use Vim"`, `"I am a senior engineer"`, `"I work on distributed systems"` extract as `UserTrait { confidence: 0.7, source: "inferred", .. }`. Strings without the patterns produce no traits.
7. **`extract_and_persist_no_llm_call_by_default`** — the `MemoryBackedUserProfile` impl does NOT invoke the LLM (regex only). Asserted by a mock provider that records zero calls.
8. **`extract_and_persist_honcho_calls_external_api`** — using a mock HTTP server, assert that `HonchoUserProfile::extract_and_persist` POSTs the user message and assistant response with the `Authorization: Bearer …` header.
9. **`trait_object_safety`** — `let _: Box<dyn UserProfile>;` compiles. Enforced at `crates/api/src/user_profile.rs:198-200`.
10. **`runtime_injects_snapshot_into_system_prompt`** — a turn's outgoing LLM request contains the fenced snapshot in the `system` message, after the host's `system_prompt` and before tool instructions. Asserted via a `MockProvider` that captures `ChatRequest::messages`.
11. **`runtime_skips_injection_when_profile_unset`** — when `RuntimeBuilder::user_profile` is not called, the runtime uses the default no-op `UserProfile`. The `fenced()` output is the empty-body form and the runtime does not fail. Asserts the zero-cost-when-disabled principle from §9.
12. **`fenced_truncates_long_narrative`** — a 50,000-char `narrative` is truncated at the 20,000-char boundary in a future revision; the truncated form ends with `...` and a `(truncated: true)` marker (see §11). Skip in v1 if the feature is deferred.
13. **`snapshot_includes_generated_at_timestamp`** — every `load_snapshot` result from a concrete impl has `generated_at = Some(now())` within a 1-second tolerance. The default no-op has `generated_at: None`.
14. **`provider_swap_at_runtime`** — replace the `UserProfile` between two turns; the second turn's `load_snapshot` result comes from the new provider. Asserts object-safety enables runtime substitution (per §9 item 6).

---

## 11. Open Questions

- **Should `extract_and_persist` be called on EVERY turn (cheap
  regex) or only on the Nth turn (LLM call)?** Current decision:
  called on the Nth turn, where `N` is configurable via a future
  `NudgeConfig::memory_nudge_interval` (default 5). The
  `MemoryBackedUserProfile` impl can be invoked on every turn
  because the regex is cheap; an LLM-backed impl (Honcho's
  dialectic) should fire on the Nth turn.
- **Should the `<memory-context>` fence be configurable per host?**
  Current decision: yes, in a future revision, via
  `ProfileSnapshot::fenced_open: String` and `fenced_close: String`
  fields (defaulting to `<memory-context>` / `</memory-context>`).
  Out of scope for v1.
- **Should `UserTrait::confidence` be enforced as `0.0–1.0` via a
  constructor or `TryFrom`?** Current decision: `TryFrom` in a
  future revision; for now the field is `pub f64` and the
  implementor is responsible. The `pub` field is necessary for
  `serde::Deserialize` to round-trip existing on-disk data.
- **Should the `MemoryBackedUserProfile` default impl live in
  `liteclaw` core or in a separate `liteclaw-profiles` crate?**
  Current decision: `liteclaw` core, behind a `user-profile`
  feature flag (so consumers who want the no-op default only pay
  the trait cost). The flag is enabled by default.
- **Should Honcho or Mem0 integrations ship as official plugins in
  a `liteclaw-integrations` crate?** Current decision: not in v1;
  community can publish their own crates that depend on
  `liteclaw-api` and provide `Box<dyn UserProfile>` impls. This
  mirrors Hermes's "no new in-tree memory providers" policy.
- **Should the fenced snapshot support a `truncated: bool` flag and
  a 20,000-char hard limit?** Current decision: deferred to a
  future revision. When added, the truncation logic lives on
  `ProfileSnapshot::fenced` so every backend inherits the same
  limit.
- **Should `UserProfile::save_trait` accept a batch of traits
  instead of one at a time?** Current decision: keep the
  single-trait signature. Hosts that want batch writes loop at the
  call site; the trait stays small and every method maps cleanly to
  the Hermes parent
  (`hermes-agent/agent/memory_provider.py:115-131`).
