# Core/Skills — On-Demand Skill Documents
> **Status**: Draft. Doc-first; no code lands until this spec is reviewed.

## § 1. Purpose

A **skill** is a unit of on-demand knowledge: a `SKILL.md` markdown
file (YAML frontmatter + body) plus optional support files
(`references/`, `templates/`, `scripts/`, `assets/`). The agent loads
skills on demand via `skill_view`, edits them via `skill_manage`, and
the runtime maintains provenance (`User` / `Agent` / `Bundled`) and
state (`Active` / `Stale` / `Archived`) through the L1 spec. Skills
follow agentskills.io — a one-line description plus a markdown body —
and live under the host's workspace dir, not a global
`~/.hermes/skills/`.

This spec covers: the `Skill` and `SkillStore` kernel-ABI traits; the
`SkillFrontmatter` shape and on-disk layout; the tool surface; the
provenance-aware gating (pin guards, the `Bundled` read-time
classifier, the never-delete curator contract); and the L1
integration (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md`).

## § 2. Source of Truth

| # | File | Grounding |
|---|------|-----------|
| 1 | `zeroclaw/crates/zeroclaw-runtime/src/skills/{mod,frontmatter,service,improver,document,constants}.rs` | Canonical `Skill` (mod:55-70,82-106), `SkillFrontmatter` (fm:19-101), `SkillsService` (svc:24-200), `SkillImprover` (imp:13-122,88-117), `SkillDocument` (doc:11-58,115-121,222-252), constants (cst:14-17) |
| 2 | `crates/api/src/skills.rs` (`73-288`) | `SkillFrontmatter`, `Skill`, `SkillStore` |
| 3 | `crates/api/src/learning.rs` (`310-382`) | `SkillProvenance`, `SkillState`, `SkillEntry` |
| 4 | `hermes-agent/tools/skill_manager_tool.py` (`22-268`, `137-161`, `178-189`, `217-253`, `233-247`, `246-247`, `256-268`, `542-572`, `558-565`, `685-687`, `894-984`) | Layout, validation, pin guard, edit/create actions |
| 5 | `hermes-agent/tools/skill_provenance.py` (`37-78`, also `:42-45, :48-54`) | `_write_origin` ContextVar |
| 6 | `hermes-agent/tools/skill_usage.py` (`53-78`, `181-239`, `415-454`, `587-608`, `622-630`, `648-651`, `836-846`) | State constants, classifiers, `mark_agent_created`, `provenance()` |
| 7 | `hermes-agent/agent/curator.py` (`255-310`, `271-272`, `282-287`, `302-308`) | `apply_automatic_transitions` |
| 8 | `hermes-agent/AGENTS.md` §"Skill authoring standards" item 1 | `description` ≤ 60 chars |
| 9 | `hermes-agent/website/docs/developer-guide/creating-skills.md` (`25-94`, also `:78-93, :281`) | SKILL.md format, section order |
| 10 | `docs/specs/learning-loop/01-skill-provenance-lifecycle.md` (full) | L1 spec |
| 11 | `docs/decisions/ADR-03-SkillProvenance.md` (full) | 3-variant enum, `Bundled` read-time |
| 12 | `docs/decisions/ADR-09-CuratorIsIdempotent.md` (full) | Never-delete rule |
| 13 | `docs/code-standards.md` §1, §2, §5 | Type safety, error handling, doc rules |

## § 3. Kernel ABI Surface

Verbatim, no method bodies, no new types. All signatures copied from
`crates/api/src/skills.rs` and `crates/api/src/learning.rs`.

### 3.1 `SkillFrontmatter` — `crates/api/src/skills.rs:73-108`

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

### 3.2 `Skill` — `crates/api/src/skills.rs:126-176`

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

### 3.3 `SkillStore` — `crates/api/src/skills.rs:194-288`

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

### 3.4 `SkillProvenance` — `crates/api/src/learning.rs:310-325`

```rust
pub enum SkillProvenance {
    User,
    Agent,
    Bundled,
}
```

### 3.5 `SkillState` — `crates/api/src/learning.rs:334-346`

```rust
pub enum SkillState {
    Active,
    Stale,
    Archived,
}
```

### 3.6 `SkillEntry` — `crates/api/src/learning.rs:353-382`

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

`create` records `provenance` at create-time
(`crates/api/src/skills.rs:199-207`); `get` returns `Ok(None)` when
absent (`:221-227`); `delete` MUST refuse pinned skills (`:240-247`);
`set_content`'s `&mut self` enforces exclusive mutation (`:172-174`)
and crash-safe atomic write (`:162-167`,
`zeroclaw/crates/zeroclaw-runtime/src/skills/improver.rs:88-117`).
Required frontmatter fields are enforced at create-time (`:67-72`);
the 60-char `description` rule is an authoring guideline only
(`hermes-agent/AGENTS.md` §"Skill authoring standards" item 1), the
API allows up to 1024 chars
(`hermes-agent/tools/skill_manager_tool.py:112`, `:246-247`). `User` /
`Agent` are stored at create-time; `Bundled` is **derived at read time**
from filesystem location
(`docs/decisions/ADR-03-SkillProvenance.md` lines 56-62); Hermes's
`"hub"` collapses into `Bundled` (ADR-03 lines 119-120). Pin is
orthogonal to state (`crates/api/src/learning.rs:262`).

## § 4. Execution Flow
### 4.1 Filesystem layout```text
{workspace}/skills/
├── .usage.json                # Per-skill counters (bump_view / bump_use)
├── .curator_state             # Curator scheduler state (L3)
├── .archive/                  # Archived (recoverable) skills
├── my-skill/
│   ├── SKILL.md               # YAML frontmatter + markdown body
│   ├── references/            # Support files (read-only)
│   ├── templates/             # Reusable templates
│   ├── scripts/               # Executable scripts (gated by `kind`)
│   └── assets/                # Images, data files
└── category-name/another-skill/SKILL.md
```
Mirrors `hermes-agent/tools/skill_manager_tool.py:22-33` (subdirs),
`zeroclaw/crates/zeroclaw-runtime/src/skills/constants.rs:14-17`
(`SKILL_SCAFFOLD_SUBDIRS`). The root is **host-provided** — no global
`~/.hermes/skills/` (`docs/architecture.md` §1 lines 9-23).

### 4.2 Skill create (by user)

1. Host registers `SkillManageTool` on the runtime via
   `RuntimeBuilder::tool(...)`. The tool is host-registered, not
   auto-registered (per §9).
2. Agent calls `skill_manage(action="create", name="my-skill",
   category="dev", content=...)`.
3. Tool validates the name: regex `^[a-z0-9][a-z0-9._-]*$`, ≤ 64
   chars (`hermes-agent/tools/skill_manager_tool.py:111-112`, `:168`,
   `:178-189`); validates the frontmatter (`name` + `description`
   present, per `:217-253`).
4. Tool calls `SkillStore::create(name, category, content,
   SkillProvenance::User)` (`crates/api/src/skills.rs:213-219`). The
   default `FilesystemSkillStore` creates the directory and writes
   `SKILL.md` atomically (temp file → validate → rename, per
   `zeroclaw/crates/zeroclaw-runtime/src/skills/improver.rs:88-117`).
5. Tool returns `ToolResult { success: true, output: "created
   my-skill" }`.

### 4.3 Skill view

1. Agent calls `skill_view(skill_name="my-skill")`.
2. Tool calls `SkillStore::get(name)` (`crates/api/src/skills.rs:227`)
   and bumps `.usage.json` (`hermes-agent/tools/skill_usage.py:587-608`).
3. Tool returns the `SKILL.md` content. The runtime injects
   `[Skill directory: /abs/path]` for `${HERMES_SKILL_DIR}` resolution
   (`hermes-agent/website/docs/developer-guide/creating-skills.md:281`).

### 4.4 Skill edit, delete, and curator pass

- **Edit** (`skill_manage(action="edit", ...)`): pin does NOT block
  edit (`crates/api/src/skills.rs:282-286`,
  `hermes-agent/tools/skill_manager_tool.py:137-161`); tool validates
  the new content and calls `SkillStore::edit(name, content)`
  (`:238`), atomic write + audit trail per `improver.rs:88-117`. If
  the write origin is `"background_review"`, mark provenance `Agent`
  before `create` — L1 spec §4.2 lines 184-197 covers the L2 handoff
  (`hermes-agent/tools/skill_provenance.py:42-45`).
- **Delete** (`skill_manage(action="delete", name, absorbed_into=...)`):
  pin guard returns `ToolResult { error: "pinned; cannot delete" }`
  on `pinned: true` (`:137-161`); else `SkillStore::delete(name)`
  (`:248`) moves the skill to `.archive/{name}-{ts}/` — never deletes,
  per ADR-09 (`docs/decisions/ADR-09-CuratorIsIdempotent.md`). The
  `absorbed_into` link is recorded in the archive sidecar.
- **Curator pass** (L3): walks the library, applies auto-transitions
  per L1 (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md`
  §4.1 lines 168-182), then runs the LLM consolidation pass calling
  `skill_manage(action="delete", absorbed_into=...)` per
  consolidation. The pin guard blocks destructive mutations on
  protected skills (`crates/api/src/learning.rs:262`).

## § 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> Active : create
    Active --> Active : used within stale_after_days
    Active --> Stale : idle > 30d, NOT pinned
    Stale --> Active : used within stale_after_days
    Stale --> Archived : idle > 90d, NOT pinned
    Active --> Archived : idle > 90d, NOT pinned
    Archived --> Archived : terminal (recover only via L3 restore)

    note right of Archived
        Curator never deletes (ADR-09);
        max action is archive. Pinned
        is orthogonal — pinned skills
        are exempt from every transition
        above regardless of idle time.
    end note
```

**Provenance axis** (parallel, set at create, immutable thereafter):

```mermaid
stateDiagram-v2
    [*] --> User    : foreground skill_manage(create)
    [*] --> Agent   : background_review fork creates
    [*] --> Bundled : skill dir is under bundled-root (read-time)
    User  --> User
    Agent --> Agent
    Bundled --> Bundled
```

Cutoffs: `stale_after_days = 30`, `archive_after_days = 90`
(`ConsolidationConfig::default()` at `crates/api/src/learning.rs:265-276`).
Both host-overridable.

## § 6. Error Paths

| Call | Failure | Returns |
|------|---------|---------|
| `SkillStore::create` | Duplicate `name` | `Err(Conflict)` |
| `SkillStore::create` | Frontmatter missing `name` / `description` | `Err(FrontmatterInvalid)` |
| `SkillStore::get` | No skill with that name | `Ok(None)` — **not** `Err` |
| `SkillStore::edit` | Skill does not exist | `Err(NotFound)` |
| `SkillStore::delete` | Skill is pinned | `Err(Pinned)` |
| `SkillStore::delete` | Skill does not exist | `Err(NotFound)` (idempotent per ADR-09) |
| `Skill::set_content` | Atomic write fails | `Err(anyhow)`; previous content preserved |
| `SkillStore::set_pinned` | Skill does not exist | `Err(NotFound)` |
| Frontmatter parse | Malformed YAML | `Err(FrontmatterInvalid)` |
| Content > 100,000 chars | Exceeds `MAX_SKILL_CONTENT_CHARS` | `Err(ContentTooLarge)` |
| `absorbed_into` target missing | No such skill | `Err(NotFound)` |

Citations: create-duplicate and create-frontmatter
(`hermes-agent/tools/skill_manager_tool.py:217-253`); get-not-found
(`crates/api/src/skills.rs:221-227`); delete-pinned
(`crates/api/src/skills.rs:240-247`,
`hermes-agent/tools/skill_manager_tool.py:137-161`); set-content-fail
preserves prior content (`crates/api/src/skills.rs:169-171`,
`improver.rs:88-117`); content-size cap
(`hermes-agent/tools/skill_manager_tool.py:164`, `:256-268`); on
`Err(Pinned)` the user must `unpin` first (`:685-687`). Errors live
in a `SkillError` `thiserror` enum in
`crates/core/src/skills/errors.rs` (planned), per
`docs/code-standards.md` §1.4 (lines 93-110).

## § 7. Concrete Examples

### 7.1 The full SKILL.md format

```markdown
---
name: my-skill
description: One-sentence description (≤60 chars per AGENTS.md; 1024 char API limit)
version: 1.0.0
category: software-development
tags: [rust, testing]
platforms: [linux, macos]
---

## Overview
Brief description of what this skill does and when to use it.

## Prerequisites
- Required tools, config, or setup steps.

## Procedure
Step-by-step instructions with tool references in backticks.

## Pitfalls
Known issues, edge cases, things to avoid.

## Verification
How to confirm the skill completed successfully.
```

Section order matches
`hermes-agent/website/docs/developer-guide/creating-skills.md:78-93`
and `hermes-agent/AGENTS.md` §"Skill authoring standards" items 3
(`platforms:` OS-gating) and 5 (section order).

### 7.2 Frontmatter parser

`SkillDocument`
(`zeroclaw/crates/zeroclaw-runtime/src/skills/document.rs:11-58`)
splits on `---\n...\n---\n`, parses flat `key: value` lines
(block-scalar support for `description`), and rejects missing
`name` / `description` with `DocumentParseError::MissingRequiredField`
(`document.rs:115-121`). Round-trip is lossless
(`document.rs:222-252`).

### 7.3 Atomic write pattern

```rust
let temp_path = skill_dir.join(".SKILL.md.tmp");
tokio::fs::write(&temp_path, final_content.as_bytes()).await?;
let written = tokio::fs::read_to_string(&temp_path).await?;
validate_skill_content(&written)?;
tokio::fs::rename(&temp_path, &skill_path).await?;  // atomic on Unix
```

Mirrors `SkillImprover::improve_skill` at
`zeroclaw/crates/zeroclaw-runtime/src/skills/improver.rs:88-117`. The
`temp → validate → rename` order is load-bearing: a failed write
leaves the original `SKILL.md` intact (`crates/api/src/skills.rs:169-171`,
`hermes-agent/tools/skill_manager_tool.py:558-565`).

### 7.4 Bundled skill at app start — read-time classification

```rust
let skills_dir = workspace.join("skills");
let app_bundle_dir = app_root.join("bundled_skills");
if path.starts_with(&app_bundle_dir) {
    provenance = SkillProvenance::Bundled;
}
```

Classifier runs per `Skill::provenance()` call
(`crates/api/src/skills.rs:143`); no persisted `Bundled` field, so
re-seeding the bundle overwrites the on-disk skill without touching a
stale flag (`docs/decisions/ADR-03-SkillProvenance.md` lines 67-87).
## § 8. Cross-References
- **ABI**: `crates/api/src/skills.rs:73-288`,
  `crates/api/src/learning.rs:310-382`.
- **Specs**: L1 = `01-skill-provenance-lifecycle.md` (data model +
  state machine); L2 = `02-background-review.md` (writer that emits
  `SkillProvenance::Agent`); L3 = `03-skill-curator.md` (governance
  loop). All in `docs/specs/learning-loop/`.
- **ADRs**: `ADR-03-SkillProvenance.md` (3-variant enum),
  `ADR-04-CuratorPolicy.md` (`prune_builtins` + `protected_builtins`),
  `ADR-09-CuratorIsIdempotent.md` (never-delete).
- **Source**:
  `zeroclaw/crates/zeroclaw-runtime/src/skills/{mod,frontmatter,service,improver,document,constants}.rs`,
  `hermes-agent/tools/skill_manager_tool.py:1-1125`,
  `hermes-agent/tools/skill_usage.py:1-100, 415-454, 836-846`,
  `hermes-agent/tools/skill_provenance.py:1-78`,
  `hermes-agent/agent/curator.py:255-310`,
  `hermes-agent/website/docs/developer-guide/creating-skills.md:25-94`.
- **Architecture**: `docs/architecture.md` §1 (library-not-platform),
  §3 (kernel ABI).

## § 9. Liteclaw Adaptation

Core/Skills preserves the library-not-platform principle of
`docs/architecture.md` §1 in seven concrete ways:

1. **`SkillStore` is a trait** (`crates/api/src/skills.rs:194-288`).
   Host picks the storage backend (filesystem default, database,
   in-memory, or remote registry).
2. **`Skill` is a per-skill handle** (`crates/api/src/skills.rs:110-125`),
   not a stateless view. The handle owns cached metadata so subsequent
   reads are free.
3. **Skills live in the host's workspace dir**, not a global
   `~/.hermes/skills/`. Multiple `Runtime` instances embed
   independently with isolated skill libraries.
4. **Pin guard is enforced by the default impl, not a global rule** —
   hosts can override the guard or implement their own per-store pin
   policy.
5. **`skill_manage` and `skill_view` are host-registered tools**, not
   auto-registered. A host that doesn't want skill editing simply
   doesn't register the tool; the kernel pays zero footprint
   (`docs/code-standards.md` §1.1 lines 20-49).
6. **`Bundled` is runtime-derived, not stored**
   (`docs/decisions/ADR-03-SkillProvenance.md` lines 56-62). App
   updates re-seed bundled skills without conflict.
7. **Provenance and state enums are closed**
   (`crates/api/src/learning.rs:310-346`). Hosts that pattern-match
   get a closed set the compiler verifies, not free-form strings
   (`docs/decisions/ADR-03-SkillProvenance.md` lines 80-83).
## § 10. Test Strategy

Integration tests at `tests/test_skill_lifecycle.rs`; pure-function
unit tests stay inline as `#[cfg(test)] mod tests` in the source file.
1. **`skill_create_by_user`** — `create(..., User)`; `list(None, None)` includes it with `provenance = User`.
2. **`skill_create_by_background_review`** — `create(..., Agent)` sets `created_by: "agent"`; the skill appears in `list(Some(SkillProvenance::Agent), None)` (`hermes-agent/tools/skill_usage.py:622-630`).
3. **`skill_atomic_write_preserves_on_failure`** — `tokio::fs::write` fails mid-write; the original `SKILL.md` is unchanged (`zeroclaw/crates/zeroclaw-runtime/src/skills/improver.rs:88-117`).
4. **`skill_pinned_blocks_delete` / `skill_pinned_allows_edit`** — `delete("pinned")` returns `Err(Pinned)`; the same pinned skill accepts `edit(..., new_body)` successfully (`crates/api/src/skills.rs:282-286`, `hermes-agent/tools/skill_manager_tool.py:137-161`).
5. **`skill_frontmatter_invalid`** — malformed YAML returns `Err(FrontmatterInvalid)` (`hermes-agent/tools/skill_manager_tool.py:233-247`).
6. **`skill_content_too_large`** — 100,001-char content returns `Err(ContentTooLarge)` (`hermes-agent/tools/skill_manager_tool.py:256-268`).
7. **`skill_absorbed_into_records_link`** — `delete(name, absorbed_into=Some(umbrella))` records the link in the archive sidecar; the umbrella skill receives a `references/{name}.md` pointer on curator consolidation.
8. **`skill_find_by_keyword`** — `find("rust")` returns skills whose `name` or `description` matches (`crates/api/src/skills.rs:268-275`).
9. **`skill_list_filters_by_provenance_and_state`** — `list(Some(User), Some(Active))` returns only `User`+`Active` skills (`crates/api/src/skills.rs:262-266`).
10. **`skill_bump_view_increments_counter`** — `SkillEntry::usage_count` increments on each `skill_view` call (`hermes-agent/tools/skill_usage.py:587-596`).
11. **`skill_auto_transition_active_to_stale`** — L1 spec, §10 test 6.
12. **`skill_curator_picks_up_agent_skills_only`** — L3 spec; the curator filter excludes `User` / `Bundled` and any name in `ConsolidationConfig::protected_builtins` (`crates/api/src/learning.rs:262-263`).
13. **`skill_bundled_at_app_start`** — a skill in the bundled-root dir classifies as `Bundled` even when its `.usage.json` has no `created_by` field (`docs/decisions/ADR-03-SkillProvenance.md` lines 56-62).
14. **`skill_set_pinned_persists`** — `set_pinned("my-skill", true)`; a subsequent `delete` returns `Err(Pinned)` (`crates/api/src/skills.rs:287`).
15. **`skill_concurrent_create_same_name`** — two `create` calls with the same name: exactly one returns `Ok(_)`, the other returns `Err(SkillError::Conflict)` (`crates/api/src/skills.rs:213-219`).
16. **`skill_traits_are_object_safe`** — `let _: Box<dyn Skill>` and `let _: Box<dyn SkillStore>` typecheck (`docs/code-standards.md` §1.5 lines 112-138).
17. **`skill_frontmatter_round_trips_serde`** — `SkillFrontmatter` round-trips through `serde_json` with `None` optionals omitted (`crates/api/src/skills.rs:73-108`).
## § 11. Open Questions

1. **Should `SkillFrontmatter::description` enforce a 60-char limit at the API level, or just the 1024-char limit?** Current decision: 1024-char API limit; 60-char is an authoring guideline (`hermes-agent/tools/skill_manager_tool.py:112`, `hermes-agent/AGENTS.md` §"Skill authoring standards" item 1).
2. **Should `SkillStore::find` use FTS5 (filesystem backend) or substring match?** Current decision: substring match for v1; FTS5 is a future extension (`crates/api/src/skills.rs:268-275`).
3. **Should the `skill_manage` `patch` action support fuzzy matching (Hermes does, per `hermes-agent/tools/skill_manager_tool.py:575-666`) or exact match?** Current decision: fuzzy match, porting Hermes's pattern.
4. **Should the skill library support git-versioned storage (commits, branches)?** Current decision: out of scope for v1; host can layer git on top of `SkillStore`.
5. **Should `SkillTool`** (the in-skill tool definition, per `zeroclaw/crates/zeroclaw-runtime/src/skills/mod.rs:82-106`) **be part of Liteclaw's skill spec?** Current decision: no — that is a ZeroClaw-specific feature; Liteclaw skills are pure markdown per agentskills.io. A future Liteclaw extension may add `skill_tools: Vec<SkillTool>` if a host needs it.
