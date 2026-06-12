# Feature: Self-Improvement Learning Loop

## 1. Purpose

The Self-Improvement Learning Loop is the parent feature for the five
sub-mechanisms that give a Liteclaw agent the ability to **learn from
experience across sessions**. It is the embeddable, library-shaped
counterpart of Hermes's background-review / curator machinery, reduced
to a 2-method trait surface (`on_turn_complete`, `on_idle`) plus
supporting data types.

This overview orients a reader to:

- the 5 sub-mechanisms and their cadences,
- the 4 design principles that govern the whole feature,
- the kernel ABI surface (`LearningHook` + supporting types),
- the unified execution flow (turn → nudge → review fork → idle curator
  → archive),
- the per-mechanism summaries, and
- the cross-references to ADRs, specs, and the ABI one-pager.

Per-mechanism deep specs live in `docs/specs/learning-loop/0X-*.md`
(placeholders — they land with the per-mechanism deliverables in
Phase 1/2 of `docs/build-plan.md`). The trait itself is a Phase 1
deliverable that has already landed at `crates/api/src/learning.rs`.

The loop is **opt-in**. `LearningConfig::default()` returns
`enabled: false`; a host that does not register a `LearningHook`
implementation pays zero runtime cost
(`crates/api/src/learning.rs:278-295`,
`docs/architecture.md` §1: "embeddable — no global state, no
mandatory async runtime").

## 2. Source of Truth

| Source | Used for |
|--------|----------|
| `hermes-agent/agent/background_review.py:1-608`, `:573-598` | L2 background review fork. |
| `hermes-agent/agent/curator.py:1-1835` | L3 curator orchestrator. |
| `hermes-agent/agent/curator.py:56-59, 255-310, 1407-1835` | Curator defaults, auto-transition walk, LLM pass. |
| `hermes-agent/agent/curator.py:1817-1835` | `maybe_run_curator` — idle hook entry point. |
| `hermes-agent/tools/skill_provenance.py:1-78` | L1 write-origin ContextVar. |
| `hermes-agent/tools/skill_manager_tool.py:894-984`, `:971-976` | L1 provenance gate. |
| `hermes-agent/tools/skill_usage.py:1-887` | L1 + L3 state, manifest, classifier, eligibility. |
| `hermes-agent/tools/skill_usage.py:53-55, 66-78, 181-201, 836-846` | State constants, `PROTECTED_BUILTIN_SKILLS`, manifest reader, `provenance(name)`. |
| `hermes-agent/agent/memory_provider.py:1-296` | L5 reference — the `MemoryProvider` ABC shape. |
| `hermes-agent/agent/agent_init.py:1110, 1118, 1230, 1233` | L2 / L5 nudge-interval defaults (`10`). |
| `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:431-450` | `MemoryStrategy` — the trait we did **not** extend. |
| `zeroclaw-memory/src/sqlite.rs:272-525` | FTS5 pattern L4 adapts. |
| `crates/api/src/learning.rs` | The Phase 1 `LearningHook` trait (landed). |
| `docs/abi/learning.md`, `docs/diagrams/learning-loop-lifecycle.mmd` | One-page ABI summary + full lifecycle sequence. |
| `docs/decisions/ADR-02-LearningHook.md`, `ADR-03-SkillProvenance.md`, `ADR-04-CuratorPolicy.md` | Trait, provenance, curator decisions. |
| `docs/architecture.md` §1, §3, §4.2 | Embeddability rule, kernel ABI shape, agent loop fire points. |
| `docs/code-standards.md` §5 | Doc-comment + object-safety rules. |

## 3. The 5 Sub-Mechanisms

| # | Sub-mechanism | Cadence | Spec doc | Primary source |
|---|---------------|---------|----------|----------------|
| L1 | Skill Provenance & Lifecycle | Per-skill-mutation | `docs/specs/learning-loop/01-skill-provenance-lifecycle.md` | `hermes-agent/tools/skill_provenance.py:37-78`, `hermes-agent/tools/skill_usage.py:181-239, 836-846`, `hermes-agent/tools/skill_manager_tool.py:971-976` |
| L2 | Background Review | Every N turns (default `10`) | `docs/specs/learning-loop/02-background-review.md` | `hermes-agent/agent/background_review.py:1-608`, `hermes-agent/agent/agent_init.py:1110, 1230` |
| L3 | Skill Curator | Every 168 hours (7 days), idle ≥ 2h | `docs/specs/learning-loop/03-skill-curator.md` | `hermes-agent/agent/curator.py:56-59, 255-310, 1407-1835` |
| L4 | Session Search | On demand (tool call) | `docs/specs/learning-loop/04-session-search.md` | `zeroclaw-memory/src/sqlite.rs:272-525` |
| L5 | User Profile Builder | Cross-session, every N turns | `docs/specs/learning-loop/05-user-profile-builder.md` | `hermes-agent/agent/memory_provider.py:1-296`, `hermes-agent/agent/agent_init.py:1110-1125` |

L1–L3 are the "self-improvement" core: they grow, govern, and prune the
agent's skill library. L4–L5 are the "recall" tier: they let the
agent surface what it learned in past sessions. All five share the
same trait surface (`LearningHook`) but each lands in its own
optional crate, so a host embeds only what it needs.

## 4. Design Principles

1. **The kernel does not learn.** The runtime only fires lifecycle hook
   points (`on_turn_complete`, `on_idle`); all learning logic lives in
   optional crates. Rationale: ADR-02 — a separate `LearningHook` trait
   keeps the kernel loop identical to a build that has the feature
   compiled out (`docs/decisions/ADR-02-LearningHook.md:74-77`).
2. **Manual skills are preserved.** Skills created by the user are
   classified `SkillProvenance::User` and the curator never touches
   them. Only the `background_review` write origin
   (`hermes-agent/tools/skill_provenance.py:75-78`) marks a skill
   `Agent`; foreground `skill_manage(create)` calls always mark `User`
   (`hermes-agent/tools/skill_manager_tool.py:971-976`).
   Rationale: ADR-03 — `Bundled` is derived at read time, not stored
   (`docs/decisions/ADR-03-SkillProvenance.md:69-87`).
3. **Agent-created skills are ephemeral by default.** The curator may
   consolidate, archive, or prune them. The user can `pin` any skill
   to exempt it; `PROTECTED_BUILTIN_SKILLS`
   (`hermes-agent/tools/skill_usage.py:66-68`) is a hard allowlist
   that always wins. Rationale: ADR-04 — the 30/90/168/2 defaults
   match Hermes, with `prune_builtins: true` and `["plan"]` as the
   default protected set (`docs/decisions/ADR-04-CuratorPolicy.md:43-54`).
4. **Crash-safe.** The curator persists `.curator_state` **before** the
   LLM pass starts (`hermes-agent/agent/curator.py:1470-1481`) and
   takes a pre-run snapshot via `curator_backup.snapshot_skills`
   (`hermes-agent/agent/curator.py:1444-1458`). It never deletes: the
   max destructive action is **archive** to `~/.hermes/skills/.archive/`
   (`hermes-agent/tools/skill_usage.py:125-126`,
   `hermes-agent/agent/curator.py:17-20` invariants).

## 5. Kernel ABI Surface

All signatures copied verbatim from `crates/api/src/learning.rs`.
**No method bodies beyond the trait's default `Ok(())` are in scope of
this overview**; see `docs/abi/learning.md` §3 for full bodies and
defaults.

```rust
pub trait LearningHook: Send + Sync {
    async fn on_turn_complete(&self, turn: &TurnContext) -> anyhow::Result<()>;
    async fn on_idle(&self, idle_duration: Duration) -> anyhow::Result<()>;
}
```

Supporting types — signatures only:

```rust
pub struct TurnContext {
    pub session_id: String,
    pub user_message: String,
    pub assistant_response: String,
    pub tool_calls: Vec<ToolCallInfo>,
    pub turn_number: usize,
    pub tool_iteration_count: usize,
}

pub struct ToolCallInfo {
    pub name: String,
    pub arguments: serde_json::Value,
    pub result: Option<String>,
}

pub enum ReviewType {
    Memory,
    Skill,
    Combined,
}

pub struct NudgeConfig {
    pub memory_nudge_interval: usize,   // default: 10
    pub skill_nudge_interval: usize,    // default: 10
}

pub struct ConsolidationConfig {
    pub interval_hours: u64,            // default: 168 (7 days)
    pub min_idle_hours: u64,            // default: 2
    pub stale_after_days: u64,          // default: 30
    pub archive_after_days: u64,        // default: 90
    pub prune_builtins: bool,           // default: true
    pub protected_builtins: Vec<String>, // default: vec!["plan"]
}

pub struct LearningConfig {
    pub nudge: NudgeConfig,
    pub consolidation: ConsolidationConfig,
    pub enabled: bool,                  // default: false (loop is opt-in)
}

pub enum SkillProvenance {
    User,
    Agent,
    Bundled,  // derived at read time from .bundled_manifest — not stored
}

pub enum SkillState {
    Active,
    Stale,
    Archived,
}

pub struct SkillEntry {
    pub name: String,
    pub category: Option<String>,
    pub content: String,
    pub provenance: SkillProvenance,
    pub state: SkillState,
    pub pinned: bool,
    pub created_at: String,             // ISO-8601 UTC
    pub usage_count: u64,
    pub last_used_at: Option<String>,   // ISO-8601 UTC, None if never used
}
```

**Object-safety assertion**
(`crates/api/src/learning.rs:390-393`): the trait is
`let _: Box<dyn LearningHook>;`-valid, so a host stores the hook as a
trait object behind `RuntimeBuilder::learning_hook(...)`. No
`as any` casts, no `unwrap()` on hook results — runtime logs and
continues on `Err` per `docs/code-standards.md` §2.3.

## 6. Execution Flow (the unified lifecycle)

The full sequence is captured at `docs/diagrams/learning-loop-lifecycle.mmd`
(mermaid `sequenceDiagram` with 11 stages). The condensed version:

```mermaid
sequenceDiagram
    autonumber
    actor User
    participant Host
    participant Runtime as Agent Loop
    participant Hook as LearningHook
    participant Review as Review Agent (fork)
    participant Store as SkillStore
    participant Curator as Curator

    User->>Host: submit turn
    Host->>Runtime: turn(user_message)
    Runtime->>Runtime: LLM + tool dispatch loop
    Runtime->>Hook: on_turn_complete(turn)

    alt nudge interval (default 10) hit
        Hook->>Review: fork(write_origin=Agent, max_iterations=5)
        Review->>Store: skill_manage.create (provenance=Agent)
        Store-->>Hook: Ok(SkillEntry { provenance: Agent })
        Hook-->>Runtime: Ok(())
    else below threshold
        Hook-->>Runtime: Ok(())
    end

    Note over Host,Curator: ... 168h of idle ...
    Host->>Hook: on_idle(idle_duration)
    Hook->>Curator: maybe_run_curator()
    Curator->>Store: apply_automatic_transitions(Active→Stale→Archived)
    Curator->>Curator: save_state (pre-LLM crash safety)
    Curator->>Review: fork(max_iterations=9999, skip_memory=True)
    Review->>Store: skill_manage.edit / archive_skill
    Store-->>Curator: Ok(archived) — never deleted
    Curator->>Curator: save_state (final summary)
    Curator-->>Hook: on_summary
```

Cross-references:

- Full mermaid: `docs/diagrams/learning-loop-lifecycle.mmd:38-138`.
- One-page summary: `docs/abi/learning.md` §4 (4 execution-flow subsections).
- Stage-by-stage citations live inline in the diagram.

## 7. Per-Mechanism Summary

### L1 — Skill Provenance & Lifecycle

**Trigger:** every `skill_manage` mutation (`create`, `edit`, `patch`, `write_file`, `remove_file`, `delete`) at `hermes-agent/tools/skill_manager_tool.py:959-984`. The handler reads `is_background_review()` from the `write_origin` ContextVar (`hermes-agent/tools/skill_provenance.py:75-78`); only true `background_review` callers get `provenance: Agent` stamped. **Result:** every `SkillEntry` carries `User` / `Agent` / `Bundled`, where `Bundled` is derived at read time from `.bundled_manifest` (`hermes-agent/tools/skill_usage.py:181-201, 836-846`). The classifier feeds the curator's eligibility filter. See `docs/specs/learning-loop/01-skill-provenance-lifecycle.md` and `docs/decisions/ADR-03-SkillProvenance.md`.

### L2 — Background Review

**Trigger:** post-turn, the runtime calls `LearningHook::on_turn_complete(turn)`. The hook checks `NudgeConfig::memory_nudge_interval` and `skill_nudge_interval` (defaults `10`, `hermes-agent/agent/agent_init.py:1110, 1230`); when one fires, the hook picks a `ReviewType` (`Memory` / `Skill` / `Combined`, `crates/api/src/learning.rs:181-189`) and forks a review agent that inherits the parent's provider but runs with a restricted tool whitelist and `_memory_write_origin = "background_review"` (`hermes-agent/agent/background_review.py:402-416`). **Result:** a forked agent authors/updates skills with `provenance: Agent`; foreground `skill_manage(create)` calls stay `User`. See `docs/specs/learning-loop/02-background-review.md` and the L2 stages of `docs/diagrams/learning-loop-lifecycle.mmd`.

### L3 — Skill Curator

**Trigger:** during idle, the runtime calls `LearningHook::on_idle(idle_duration)`. The hook evaluates `idle_duration ≥ ConsolidationConfig::min_idle_hours` (default 2h, `hermes-agent/agent/curator.py:57`) AND `now − curator_state.last_run_at ≥ ConsolidationConfig::interval_hours` (default 168h, `hermes-agent/agent/curator.py:56`). Both gates pass → `maybe_run_curator()` runs the auto-transition walk (`hermes-agent/agent/curator.py:255-310`) and the LLM consolidation pass (`hermes-agent/agent/curator.py:1407-1835`). **Result:** skills transition `Active → Stale → Archived` based on `last_used_at` vs `stale_after_days` / `archive_after_days` (defaults 30/90, `hermes-agent/agent/curator.py:58-59`); the LLM pass may merge, consolidate, or archive umbrellas. Pinned + protected built-ins are exempt on every path (`hermes-agent/tools/skill_usage.py:66-78`). The curator **never deletes** — max action is `archive_skill` → `~/.hermes/skills/.archive/`. See `docs/specs/learning-loop/03-skill-curator.md` and `docs/decisions/ADR-04-CuratorPolicy.md`.

### L4 — Session Search

**Trigger:** the agent calls a `session_search` tool exposed by the host; the host runs FTS5 against the session log (Liteclaw adapts the FTS5 pattern from `zeroclaw-memory/src/sqlite.rs:272-525`). **Result:** the agent gets ranked, snippet-bearing hits over past conversations. Session search is **not** part of the kernel ABI — it is a host-side tool that reads the `Memory` trait. See `docs/specs/learning-loop/04-session-search.md`.

### L5 — User Profile Builder

**Trigger:** cross-session, the host runs a user-profile builder on every N turns (default 10, `hermes-agent/agent/agent_init.py:1110, 1118`); the builder ports the lifecycle shape of `MemoryProvider` (`hermes-agent/agent/memory_provider.py:42-296`) — `prefetch`, `sync_turn`, `on_session_end` — but applies it to the user profile load rather than the conversation log. **Result:** a durable `USER.md`-shaped record the host injects into the system prompt on each session start, capped at `user_char_limit` (default 1375, `hermes-agent/agent/agent_init.py:1123`). See `docs/specs/learning-loop/05-user-profile-builder.md`.

## 8. Cross-References

- **ABI**: `docs/abi/learning.md` (one-page LearningHook summary);
  `docs/abi/hooks.md` (the `HookHandler` trait that wraps the
  learning loop in the broader agent loop).
- **ADRs**: ADR-02 (`LearningHook`),
  ADR-03 (`SkillProvenance`), ADR-04 (`CuratorPolicy`),
  ADR-05 (`HooksTraitShape`), ADR-06 (`SessionSearchIndex`),
  ADR-09 (`CuratorIsIdempotent`).
- **Diagram**: `docs/diagrams/learning-loop-lifecycle.mmd`.
- **Specs**: `docs/specs/learning-loop/0X-*.md` (5 files).
- **Source**: `hermes-agent/agent/background_review.py`,
  `hermes-agent/agent/curator.py`,
  `hermes-agent/tools/skill_provenance.py`,
  `hermes-agent/tools/skill_usage.py`.
- **Architecture**: `docs/architecture.md` §1 (embeddability rule),
  §3 (kernel ABI surface), §4.2 (agent loop fire points).

## 9. Liteclaw Adaptation

Every design decision in the learning loop preserves the
"library, not platform" principle of `docs/architecture.md` §1.
**Hooks are trait methods, not internal timers** — the runtime does
not own a `tokio` task that fires the loop; the host drives
`on_idle` cadence by calling the hook on its own event loop, and the
trait is two no-op defaults so a host that does not register an
implementation pays zero cost (`LearningConfig::default` returns
`enabled: false`, `crates/api/src/learning.rs:285-295`).
**Provenance is a per-Runtime value, not a singleton** — the
`write_origin` ContextVar pattern from
`hermes-agent/tools/skill_provenance.py:37-78` becomes a
`SkillStore`-instance field on the Rust side, so two runtimes in the
same process cannot leak `background_review` state into each other.
**The curator is host-driven via the `LearningHook` trait, not a
daemon** — the runtime never spawns a thread to call `on_idle`; the
host invokes it when its own event loop is idle, and the hook is
the only place LLM calls and FS mutations originate. **No `unwrap()`
in the learning loop's error paths** — every trait method returns
`anyhow::Result<()>`, every error is logged and the runtime
continues (`crates/api/src/learning.rs:90-128`, `docs/code-standards.md`
§2.3 "never silently swallow").

## 10. Test Strategy

1. **Nudge threshold firing (L2)** — `on_turn_complete` fires every turn; `NudgeConfig::memory_nudge_interval` and `skill_nudge_interval` gates fire at the right counts. See `docs/specs/learning-loop/02-background-review.md` and `crates/api/src/learning.rs:396-401`.
2. **Skill provenance enforcement (L1)** — `skill_manage(create)` marks a skill `Agent` **only** when `is_background_review()` is `true`; foreground creates are `User`. See `hermes-agent/tools/skill_manager_tool.py:971-976` and `docs/specs/learning-loop/01-skill-provenance-lifecycle.md`.
3. **Curator auto-transitions (L3)** — `Active → Stale → Archived` walk reproduces Hermes's three branches at `hermes-agent/agent/curator.py:255-310`. `prune_builtins: false` excludes bundled skills; `prune_builtins: true` with `["plan"]` in `protected_builtins` exempts `plan` on every path. Crash safety: kill mid-LLM-pass, restart, verify `.curator_state` was written before the LLM pass (`hermes-agent/agent/curator.py:1470-1481`).
4. **Session search FTS5 (L4)** — snippet + rank round-trip against a session log fixture; FTS5 schema mirrors `zeroclaw-memory/src/sqlite.rs:272-525`. See `docs/specs/learning-loop/04-session-search.md`.
5. **User profile save/load (L5)** — `sync_turn` writes deltas; `prefetch` returns the saved profile next turn; `on_session_end` flushes. `user_char_limit` enforced (default 1375, `hermes-agent/agent/agent_init.py:1123`).
6. **Cross-mechanism end-to-end** — turn → review fork fires → `skill_manage(create)` stamps `provenance: Agent` → `apply_automatic_transitions` sees the new skill as `Agent` → after 30 days of no use it transitions to `Stale` → after 90 days it moves to `.archive/`. Foreground-created skills in the same timeline are never touched.

## 11. Open Questions

- **Should `SkillProvenance` gain a 4th variant `Hub` for skills installed from a hub registry?** Currently collapsed into `Bundled` per `docs/decisions/ADR-03-SkillProvenance.md:117-120`. Hermes distinguishes them at `hermes-agent/tools/skill_usage.py:836-846`; Liteclaw collapses them in v1. A future hub would need a new ADR.
- **Should `NudgeConfig` be exposed per-Runtime (current) or per-session (would allow per-conversation cadence tuning)?** Per-Runtime matches Hermes (`hermes-agent/agent/agent_init.py:1110, 1230`). Defer until a host reports the need.
- **Should `LearningHook` gain an `on_turn_start` method to allow hooks to short-circuit a turn before it starts?** Hermes has no pre-turn hook; the current 2-method trait is minimal per `docs/decisions/ADR-02-LearningHook.md:78-82`. Adding `on_turn_start` is a breaking change requiring a new ADR.
