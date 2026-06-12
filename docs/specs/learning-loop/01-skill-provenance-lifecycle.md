# L1 — Skill Provenance & Lifecycle

> **Status**: Draft. Doc-first; no code lands until this spec is reviewed.
> **Layer**: L1 (data model). Consumed by L2 and L3.

## § 1. Purpose

L1 is the **data-model layer** of the self-improvement learning loop. It
defines three things:

1. **Where a skill came from** — [`SkillProvenance`]
   (`crates/api/src/learning.rs:310-325`).
2. **Its lifecycle state** — [`SkillState`]
   (`crates/api/src/learning.rs:334-346`).
3. **Its persisted record** — [`SkillEntry`]
   (`crates/api/src/learning.rs:353-382`), the [`Skill`] handle, and
   the [`SkillStore`] CRUD surface (`crates/api/src/skills.rs:126-176`,
   `:194-288`).

L2 (background review) decides when a skill becomes `Agent`-provenance;
L3 (curator) decides when it transitions `Active → Stale → Archived`.
Both consume L1; L1 owns no transition logic that depends on either.
`Skill` / `SkillStore` are the **primary surface** the agent loop
calls; `SkillProvenance` / `SkillState` are the **type-level
vocabulary** every consumer pattern-matches on. L1 is per-`Runtime`
and pluggable; no global skill state in the kernel (see §9).

## § 2. Source of Truth

| # | File | Lines | Grounding |
|---|------|-------|-----------|
| 1 | `hermes-agent/tools/skill_provenance.py` | `1-78` | `write_origin` ContextVar |
| 2 | `hermes-agent/tools/skill_usage.py` | `53-78` | State constants; `PROTECTED_BUILTIN_SKILLS = {"plan"}` |
| 3 | `hermes-agent/tools/skill_usage.py` | `181-239` | Read-time classifiers (`is_hub_installed`, `is_bundled`) |
| 4 | `hermes-agent/tools/skill_usage.py` | `415-454` | `is_curation_eligible`; `created_by == "agent"` check |
| 5 | `hermes-agent/tools/skill_usage.py` | `622-630` | `mark_agent_created` |
| 6 | `hermes-agent/tools/skill_usage.py` | `836-846` | `provenance()` classifier |
| 7 | `hermes-agent/tools/skill_manager_tool.py` | `971-976` | Provenance enforcement at skill creation |
| 8 | `hermes-agent/agent/curator.py` | `255-310` | `apply_automatic_transitions` state machine |
| 9 | `zeroclaw/crates/zeroclaw-runtime/src/skills/mod.rs` | `55-70` | ZeroClaw `Skill` struct (no provenance field) |
| 10 | `zeroclaw/crates/zeroclaw-runtime/src/skills/frontmatter.rs` | `19-31` | ZeroClaw `SkillFrontmatter` (no provenance field) |
| 11 | `crates/api/src/learning.rs` | `310-382` | `SkillProvenance`, `SkillState`, `SkillEntry` |
| 12 | `crates/api/src/skills.rs` | `73-288` | `Skill`, `SkillStore`, `SkillFrontmatter` |
| 13 | `docs/decisions/ADR-03-SkillProvenance.md` | full | 3-variant enum + read-time `Bundled` |
| 14 | `docs/decisions/ADR-04-CuratorPolicy.md` | full | `prune_builtins: true` + `protected_builtins: ["plan"]` |
| 15 | `docs/decisions/ADR-09-CuratorIsIdempotent.md` | full | Never-delete rule; max action is archive |
| 16 | `docs/code-standards.md` | §1, §2, §5 | Type safety, error handling, doc-comment rules |
| 17 | `docs/architecture.md` | §1, §3 | Library-not-platform; kernel ABI surface |

## § 3. Kernel ABI Surface

Verbatim, no method bodies, no new types.

### 3.1 `SkillProvenance` — `crates/api/src/learning.rs:310-325`

```rust
pub enum SkillProvenance {
    /// Authored by the user (foreground `skill_manage(create)` calls).
    User,
    /// Authored by the agent in a background-review fork.
    Agent,
    /// Seeded from the bundled repo. **Derived at read time** from
    /// `.bundled_manifest`, never stored.
    Bundled,
}
```

### 3.2 `SkillState` — `crates/api/src/learning.rs:334-346`

```rust
pub enum SkillState {
    /// Default. Skill is in active rotation and may be loaded.
    Active,
    /// Skill has been unused for `> stale_after_days`.
    Stale,
    /// Skill has been unused for `> archive_after_days`.
    Archived,
}
```

### 3.3 `SkillEntry` — `crates/api/src/learning.rs:353-382`

```rust
pub struct SkillEntry {
    pub name: String,
    pub category: Option<String>,
    pub content: String,
    pub provenance: SkillProvenance,
    pub state: SkillState,
    pub pinned: bool,
    pub created_at: String,
    pub usage_count: u64,
    pub last_used_at: Option<String>,
}
```

### 3.4 `Skill` trait — `crates/api/src/skills.rs:126-176`

```rust
pub trait Skill: Send + Sync {
    fn name(&self) -> &str;
    fn category(&self) -> Option<&str>;
    fn description(&self) -> &str;
    fn provenance(&self) -> SkillProvenance;
    fn state(&self) -> SkillState;
    fn pinned(&self) -> bool;
    fn content(&self) -> &str;
    async fn set_content(&mut self, content: String) -> anyhow::Result<()>;
}
```

### 3.5 `SkillStore` trait — `crates/api/src/skills.rs:194-288`

```rust
#[async_trait::async_trait]
pub trait SkillStore: Send + Sync {
    async fn create(
        &self,
        name: &str,
        category: Option<&str>,
        content: &str,
        provenance: SkillProvenance,
    ) -> anyhow::Result<String>;
    async fn get(&self, name: &str) -> anyhow::Result<Option<Box<dyn Skill>>>;
    async fn edit(&self, name: &str, content: &str) -> anyhow::Result<()>;
    async fn delete(&self, name: &str) -> anyhow::Result<()>;
    async fn list(
        &self,
        provenance: Option<SkillProvenance>,
        state: Option<SkillState>,
    ) -> anyhow::Result<Vec<Box<dyn Skill>>>;
    async fn find(&self, query: &str) -> anyhow::Result<Vec<Box<dyn Skill>>>;
    async fn set_pinned(&self, name: &str, pinned: bool) -> anyhow::Result<()>;
}
```

### 3.6 `SkillFrontmatter` — `crates/api/src/skills.rs:73-108`

```rust
pub struct SkillFrontmatter {
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub category: Option<String>,
    pub tags: Vec<String>,
    pub platforms: Vec<String>,
}
```

### 3.7 `provenance()` classifier contract

The `Skill::provenance(&self) -> SkillProvenance` method
(`crates/api/src/skills.rs:143`) is the runtime accessor. It mirrors
Hermes's `provenance(skill_name)` function
(`hermes-agent/tools/skill_usage.py:836-846`), with one collapse: Liteclaw
folds Hermes's `"hub"` into `Bundled` (per ADR-03, lines 119-120 — no
v1 hub concept). The contract:

- `User` and `Agent` are **stored** as a per-skill field — written at
  `SkillStore::create` time (`crates/api/src/skills.rs:213-219`,
  `:199-207`), read back by the handle.
- `Bundled` is **derived at read time** from filesystem location relative
  to the host's bundled-skills root (ADR-03 §Decision lines 56-62,
  §Rationale 69-75). A persisted `Bundled` field would break the
  re-seed path (`hermes-agent/tools/skill_usage.py:181-201`).

## § 4. Execution Flow

### 4.1 Skill creation by user

1. The host's UI / CLI invokes the `skill_manage` tool with
   `action="create"`. The write origin is **`foreground`** (the
   ContextVar default per `hermes-agent/tools/skill_provenance.py:37-40`).
2. The tool calls
   `SkillStore::create(name, category, content, SkillProvenance::User)`
   (`crates/api/src/skills.rs:213-219`).
3. `FilesystemSkillStore` validates frontmatter (presence of `name` and
   `description`, per `crates/api/src/skills.rs:209-212`), writes
   `SKILL.md` atomically, persists `created_by: "user"` to
   `.usage.json`. Step 5 of `skill_manager_tool.py:971-976` is
   **skipped** (`is_background_review()` is false).

### 4.2 Skill creation by background review

1. The background-review fork sets the write origin to
   `"background_review"` (`hermes-agent/tools/skill_provenance.py:42-45`,
   via `set_current_write_origin` at `:48-54`).
2. The `skill_manage` tool checks `is_background_review()`
   (`hermes-agent/tools/skill_manager_tool.py:973-976`) and routes
   provenance to `SkillProvenance::Agent`.
3. The tool calls
   `SkillStore::create(name, category, content, SkillProvenance::Agent)`.
4. The store writes `created_by: "agent"` to `.usage.json` (mirroring
   `mark_agent_created` at `hermes-agent/tools/skill_usage.py:622-630`),
   making the skill eligible per `is_curation_eligible`
   (`hermes-agent/tools/skill_usage.py:431-446`).

### 4.3 Bundled skill at app start

1. On startup the host points `FilesystemSkillStore` at the bundled-
   skills root (e.g. `app_bundle/skills/`) **in addition to** the user
   workspace.
2. `SkillStore::list` walks both roots and derives provenance from
   filesystem location: bundle-root → `Bundled`, user-root → look at
   stored `created_by` (`User` or `Agent`).
3. Derivation matches Hermes's `is_bundled` check
   (`hermes-agent/tools/skill_usage.py:426-428`) reading
   `.bundled_manifest` (`:181-201`).
4. Re-seeding on app update overwrites SKILL.md without touching
   `created_by` — the `Bundled` flag never goes stale (ADR-03
   §Rationale lines 69-75).

### 4.4 Pin toggling

1. The host calls `SkillStore::set_pinned(name, true)`
   (`crates/api/src/skills.rs:287`); the store writes `pinned: true`
   to `.usage.json` (mirrors `hermes-agent/tools/skill_usage.py:648-651`).
2. The skill becomes exempt from every auto-transition (per §5) and
   from the L3 LLM consolidation pass. `SkillStore::edit` and
   `Skill::set_content` continue to succeed — the pin guard at
   `hermes-agent/tools/skill_manager_tool.py:137-161` only blocks
   **destructive** mutations (`delete`, archive).

## § 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> Active : create
    Active --> Stale : idle > 30d (stale_after_days)
    Stale --> Active : used within 30d
    Active --> Archived : idle > 90d (archive_after_days)
    Stale --> Archived : idle > 90d
    Archived --> Archived : terminal (no auto-exit)

    note right of Archived
        Reachable only via SkillStore-level restore
        (host-owned, L3 spec). Curator never deletes
        per ADR-09 §Decision. Pinned is orthogonal
        to state — pinned skills are exempt from
        every transition above.
    end note
```

**Provenance axis** (parallel, runtime-derived):

```mermaid
stateDiagram-v2
    [*] --> User    : foreground skill_manage(create)
    [*] --> Agent   : background_review fork creates
    [*] --> Bundled : skill dir is under bundled-root (read-time)
```

Transition cutoffs are the defaults in `ConsolidationConfig::default()`
(`crates/api/src/learning.rs:265-276`): `stale_after_days = 30`,
`archive_after_days = 90`. Both are host-overridable.

## § 6. Error Paths

| Call | Failure case | Returns | Caller action |
|------|--------------|---------|---------------|
| `SkillStore::create` | Duplicate `name` | `Err(anyhow!("Conflict: skill '{name}' already exists"))` | Propagate; model picks a unique name (`skill_manager_tool.py:217-253`). |
| `SkillStore::create` | Frontmatter missing `name` or `description` | `Err(FrontmatterInvalid { reason })` | Propagate; model rewrites frontmatter. |
| `SkillStore::get` | No skill with that name | `Ok(None)` — **not** `Err` | Match `None`; surface "skill not found" (`crates/api/src/skills.rs:221-227`). |
| `SkillStore::edit` | Skill does not exist | `Err(NotFound)` | Propagate; model should call `create`. |
| `SkillStore::delete` | Skill is pinned | `Err(Pinned)` | Propagate verbatim; user must `unpin` first (`hermes-agent/tools/skill_manager_tool.py:685-687`). |
| `SkillStore::delete` | Skill does not exist | `Err(NotFound)` | Log at INFO; idempotent per ADR-09. |
| `Skill::set_content` | Skill state is `Archived` | `Err(Archived)` (defensive) | Propagate. Curator must restore before editing. ADR-09. |
| `Skill::set_content` | Atomic write fails | `Err(anyhow)`; previous content preserved | Propagate (`crates/api/src/skills.rs:169-171`). |
| `SkillStore::set_pinned` | Skill does not exist | `Err(NotFound)` | Propagate; model should `get` first. |
| `compute_next_state` | (Pure function — infallible) | `SkillState` | N/A. |
| Frontmatter parse | Malformed YAML | `Err(FrontmatterInvalid { reason: String })` | Propagate (`skill_manager_tool.py:233-247`). |

The `Pinned`, `NotFound`, `Conflict`, `Archived`, `FrontmatterInvalid`
variants live in a `SkillError` `thiserror` enum in
`crates/core/src/learning/errors.rs` (planned), per
`docs/code-standards.md` §1.4 (lines 93-110).

## § 7. Concrete Examples

### 7.1 User creates a skill from the foreground

```rust
let path = store.create("my-skill", Some("dev"),
    "---\nname: my-skill\ndescription: Toy.\n---\nBody.",
    SkillProvenance::User).await?;
assert_eq!(path, "/workspace/skills/dev/my-skill");
```

### 7.2 Background-review fork creates an Agent skill

```rust
async fn create_in_review<S: SkillStore>(store: &S, name: &str, body: String) -> anyhow::Result<String> {
    // write_origin ContextVar is set by the runtime before this scope
    // (see hermes-agent/tools/skill_provenance.py:48-54).
    store.create(name, None, &body, SkillProvenance::Agent).await
}
```

### 7.3 The pure state-transition function

```rust
pub fn compute_next_state(
    entry: &SkillEntry,
    now: &DateTime<Utc>,
    cfg: &ConsolidationConfig,
) -> SkillState {
    if entry.pinned { return entry.state; }
    let parse = |s: &str| DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Utc));
    let anchor = entry.last_used_at.as_deref().and_then(parse)
        .or_else(|| parse(&entry.created_at))
        .unwrap_or(*now);
    let idle = now.signed_duration_since(anchor).num_days().max(0) as u64;
    match (entry.state, idle) {
        (_, d) if d > cfg.archive_after_days => SkillState::Archived,
        (SkillState::Active, d) if d > cfg.stale_after_days => SkillState::Stale,
        (SkillState::Stale, d) if d <= cfg.stale_after_days => SkillState::Active,
        (s, _) => s,
    }
}
```
### 7.4 Curator lists Agent-provenance skills only

```rust
let candidates = store.list(Some(SkillProvenance::Agent), None).await?;
for skill in &candidates {
    debug_assert_eq!(skill.provenance(), SkillProvenance::Agent);
}
```

### 7.5 Pin a skill

```rust
store.set_pinned("important-skill", true).await?;
let s = store.get("important-skill").await?.expect("just pinned");
assert!(s.pinned());
```

### 7.6 Bundled classification at app start

```rust
// FilesystemSkillStore reads from both roots; bundled-root classifier is read-time.
let store = FilesystemSkillStore::builder()
    .user_root("/workspace/skills").bundled_root("/app/bundle/skills").build()?;
let plan = store.get("plan").await?.expect("bundled");
assert_eq!(plan.provenance(), SkillProvenance::Bundled);
```

## § 8. Cross-References

- **ABI**: `crates/api/src/learning.rs:310-382`,
  `crates/api/src/skills.rs:73-288`.
- **ADRs**: ADR-03, ADR-04, ADR-09 (all `docs/decisions/`).
- **Specs**: L2 (background review) consumes `SkillProvenance::Agent`
  writes; L3 (curator) consumes `state` and `provenance` via
  `SkillStore::list`. Both in `docs/specs/learning-loop/`, planned.
- **Diagram**: `docs/diagrams/learning-loop-lifecycle.mmd` (planned).
- **Source**: `hermes-agent/tools/skill_provenance.py:1-78`,
  `hermes-agent/tools/skill_usage.py:53-78`, `:181-239`, `:415-454`,
  `:622-630`, `:836-846`,
  `hermes-agent/tools/skill_manager_tool.py:971-976`,
  `hermes-agent/agent/curator.py:255-310`.
- **Architecture**: `docs/architecture.md` §1 lines 9-23, §3 lines
  117-119, line 642 (`NoopMemory`).

## § 9. Liteclaw Adaptation

L1 preserves the **library-not-platform** principle of
`docs/architecture.md` §1 (lines 9-23) in five concrete ways:

1. **Provenance is per-`Runtime`, not singleton.** Hermes's
   `~/.hermes/skills/.usage.json` is process-global
   (`hermes-agent/tools/skill_usage.py:85-86`). Liteclaw moves the
   sidecar inside the host-provided workspace dir — multiple `Runtime`
   instances embed independently. No `static`, no `lazy_static`, no
   `OnceCell`.
2. **`Bundled` is runtime-derived, not stored** (ADR-03 §Rationale
   lines 69-75). App updates re-seed bundled skills without conflict
   because there is no second source of truth.
3. **`SkillStore` is pluggable** (`crates/api/src/skills.rs:194-288`).
   The default `FilesystemSkillStore` covers the embedded case; a host
   can swap in a database, an in-memory store (analogous to
   `NoopMemory` at `docs/architecture.md` line 642), or a remote
   registry without touching the agent loop.
4. **`prune_builtins: true` is the *default*, but host-overridable**
   (ADR-04 §Decision lines 41-54). The host constructs
   `ConsolidationConfig` and hands it to the runtime builder.
5. **No `unwrap()` / `expect()` in the state machine.**
   `compute_next_state` (§7.3) parses timestamps defensively. Every
   `SkillStore` method returns `anyhow::Result`, per
   `docs/code-standards.md` §1.1 (lines 20-49) and §1.4 (lines 93-110).

## § 10. Test Strategy

Numbered tests; each is a function name + what it asserts. Integration
tests at `tests/test_skill_provenance_lifecycle.rs`; pure-function unit
tests inline in `crates/core/src/learning/state.rs`.

1. **`provenance_user_creates_skill_with_user_provenance`** —
   `store.create(..., SkillProvenance::User)` writes `created_by: "user"`;
   the skill is NOT in the curator's `Agent`-filter list from
   `store.list(Some(SkillProvenance::Agent), None)`.
2. **`provenance_agent_marks_skill_as_agent_provenance`** — under a
   background-review fork, `store.create(..., Agent)` sets
   `created_by: "agent"` (`hermes-agent/tools/skill_usage.py:622-630`).
3. **`provenance_bundled_derived_at_read_time`** — a skill in the
   bundled-root dir classifies as `Bundled` even when its
   `.usage.json` has no `created_by` (ADR-03 lines 56-62).
4. **`pin_blocks_delete`** — `store.delete("pinned-skill")` returns
   `Err(SkillError::Pinned)` (`hermes-agent/tools/skill_manager_tool.py:685-687`).
5. **`pin_does_not_block_edit`** — `store.edit("pinned-skill", ...)`
   succeeds; pin only guards destructive transitions
   (`crates/api/src/skills.rs:282-286`).
6. **`auto_transition_active_to_stale`** — `compute_next_state` with
   `last_used_at = now - 31 days`, `state = Active`,
   `stale_after_days = 30` returns `Stale`.
7. **`auto_transition_stale_to_archived`** — `compute_next_state`
   with `last_used_at = now - 91 days`, `archive_after_days = 90`
   returns `Archived`.
8. **`auto_transition_pinned_never_moves`** — `pinned = true`,
   `last_used_at = now - 365 days` returns the input state unchanged
   (`curator.py:279-280`).
9. **`auto_transition_stale_reactivates_on_use`** — `state = Stale`,
   `last_used_at = now - 1 day` returns `Active` (`curator.py:305-308`).
10. **`curator_list_filters_to_agent_provenance_only`** —
    `store.list(Some(SkillProvenance::Agent), None)` excludes every
    `User` / `Bundled` skill and every protected built-in. `"plan"`
    (default in `ConsolidationConfig::default().protected_builtins`,
    `crates/api/src/learning.rs:273`) never appears regardless of
    `prune_builtins`.
11. **`concurrent_create_same_name_one_conflict`** — two parallel
    `store.create(name, ..., User)` calls: exactly one returns `Ok(_)`,
    the other returns `Err(SkillError::Conflict)`.12. **`frontmatter_invalid_returns_err`** — `store.create(name, cat,
    "---\nname: x\n---\nbody", User)` returns `Err(FrontmatterInvalid)`
    (`hermes-agent/tools/skill_manager_tool.py:242-245`); in parallel,
    `store.get("does-not-exist")` returns `Ok(None)`, not `Err`
    (`crates/api/src/skills.rs:221-227`).

## § 11. Open Questions

1. **Collapse `use_count` and `view_count`?** Hermes's `.usage.json`
   separates `use_count` (`hermes-agent/tools/skill_usage.py:599-608`)
   from `view_count` (`:587-596`). `SkillEntry::usage_count`
   (`crates/api/src/learning.rs:376-377`) exposes one field. Keep
   `usage_count = use_count`; add `view_count` only when an L2
   consumer demands it.
2. **`compute_next_state`: method on `SkillState` or free function?**
   §7.3 shows a free function. A method (`entry.state.next(...)`) is
   more discoverable but couples pure logic to one of its inputs.
   Keep free for now.
