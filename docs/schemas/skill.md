# Skill Schema — `SkillEntry`, `SkillFrontmatter`, `.usage.json`

> **Status**: Draft. Doc-first; no schema change lands until this is reviewed.
> **Layer**: Cross-cutting schema. Pinned against the Phase 1 ABI in
> `crates/api/src/learning.rs` and `crates/api/src/skills.rs`.

## § 1. Purpose

The skill library is the on-disk directory of `SKILL.md` files plus
the `.usage.json` telemetry sidecar. This schema pins the exact
on-disk and on-the-wire shape of two related records:

1. **`SkillEntry`** — the in-memory record the curator and learning
   hook operate on. Lives in the kernel ABI at
   `crates/api/src/learning.rs:353-382`.
2. **`SkillFrontmatter`** — the YAML frontmatter block at the head of
   every `SKILL.md`. Lives at `crates/api/src/skills.rs:73-108`.
3. **`.usage.json`** — the per-skill telemetry sidecar. Shape mirrors
   Hermes's record format at `hermes-agent/tools/skill_usage.py:460-473`.

This doc complements `docs/specs/core/skills.md` (which covers the
`Skill` / `SkillStore` trait surface and the on-disk layout) and
`docs/specs/learning-loop/01-skill-provenance-lifecycle.md` (which
covers the data model and state machine). Where this schema diverges
from those specs, the struct definition in the Phase 1 ABI wins;
specs are updated to match on the next revision pass.

## § 2. Schema Definition

### 2.1 `SkillEntry` — `crates/api/src/learning.rs:353-382`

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

`provenance: SkillProvenance` is one of `User | Agent | Bundled`
(`crates/api/src/learning.rs:310-325`). `Bundled` is **derived at
read time** from filesystem location
(`docs/decisions/ADR-03-SkillProvenance.md`); a persisted `Bundled`
field is forbidden because re-seeding the bundle would desync a
stored bit (`hermes-agent/tools/skill_usage.py:181-201`).

`state: SkillState` is one of `Active | Stale | Archived`
(`crates/api/src/learning.rs:334-346`). Transitions are governed by
`ConsolidationConfig::default()` at
`crates/api/src/learning.rs:265-276` (`stale_after_days = 30`,
`archive_after_days = 90`) and bypassed for `pinned: true` skills.

`usage_count: u64` is the cumulative `skill_view` counter
(`hermes-agent/tools/skill_usage.py:587-596`,
`crates/api/src/learning.rs:375-377`). The `use_count` and
`view_count` split in Hermes's `.usage.json` collapses to one field
on the Rust side; an L2 consumer demanding the split will add a
second field rather than overloading `usage_count` (L1 spec §11
question 1).

### 2.2 `SkillFrontmatter` — `crates/api/src/skills.rs:73-108`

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

`name` and `description` are required by the open Agent Skills spec
(agentskills.io) and by the Hermes loader
(`hermes-agent/tools/skill_usage.py:394-412`). `description` is
expected ≤60 chars per Hermes's authoring standard
(`hermes-agent/AGENTS.md` §"Skill authoring standards" item 1); the
hard API limit is 1024 chars
(`hermes-agent/tools/skill_manager_tool.py:112`, `:246-247`).
`platforms: Vec<String>` is OS-gating (e.g. `["linux"]`,
`["macos", "linux"]`); empty = all OSes, audited against actual
script imports per `hermes-agent/AGENTS.md` §"Skill authoring
standards" item 3. The struct is **flat** (no nested `metadata:`
block) so the hand-rolled YAML parser covers every field without a
full YAML dependency (`crates/api/src/skills.rs:62-66`).

### 2.3 `.usage.json` sidecar

Per-skill record. Shape mirrors
`hermes-agent/tools/skill_usage.py:460-473` (`_empty_record`); the
Liteclaw mapping substitutes `provenance` for the
`created_by: "user" | "agent"` string used by Hermes. The
`Bundled` value is **never** persisted — bundled skills carry
`provenance: null` in the sidecar and the classifier at
`hermes-agent/tools/skill_usage.py:836-846` derives `Bundled` from
the bundled manifest.

```json
{
  "my-skill": {
    "provenance": "agent",
    "state": "active",
    "pinned": false,
    "use_count": 3,
    "view_count": 1,
    "patch_count": 0,
    "created_at": "2026-06-01T00:00:00Z",
    "last_used_at": "2026-06-10T00:00:00Z",
    "last_viewed_at": null,
    "last_patched_at": null,
    "archived_at": null
  }
}
```

The sidecar is read and written atomically: temp file → JSON dump
→ `os.replace` (`:496-517`). Reads coerce non-dict values to a
fresh empty record (`:488-493`) and backfill any missing keys
(`:525-529`).

## § 3. On-Disk Layout

Per `docs/specs/core/skills.md` §4.1 and
`hermes-agent/tools/skill_manager_tool.py:22-33`:

```text
{workspace}/skills/
├── .usage.json                                # telemetry sidecar (per-skill records)
├── .curator_state                             # curator scheduler state (managed by L3)
├── .archive/                                  # archived (recoverable) skills
│   └── old-skill/                             # moved here on archive (ADR-09 never-delete)
└── my-skill/
    ├── SKILL.md                               # YAML frontmatter + markdown body
    ├── references/                            # support files (read-only)
    ├── templates/                             # reusable templates
    ├── scripts/                               # executable scripts (gated by `kind`)
    └── assets/                                # images, data files
```

The root is host-provided — no global `~/.hermes/skills/`
(`docs/architecture.md` §1 lines 9-23, L1 spec §9 item 1). Support
subdirs mirror `hermes-agent/tools/skill_manager_tool.py:171` and
`zeroclaw/crates/zeroclaw-runtime/src/skills/constants.rs:14-17`.

## § 4. Validation

- **`name`**: must match `^[a-z0-9][a-z0-9._-]*$` and be ≤ 64
  chars. Regex from `hermes-agent/tools/skill_manager_tool.py:168`
  (`VALID_NAME_RE`); length cap from `:111` (`MAX_NAME_LENGTH`).
  The validate function lives at `:178-189` and emits a string
  error on failure.
- **`description`**: ≤ 1024 chars hard limit
  (`hermes-agent/tools/skill_manager_tool.py:112`, `:246-247`).
  The 60-char guideline is an authoring convention
  (`hermes-agent/AGENTS.md` §"Skill authoring standards" item 1),
  not an API constraint.
- **`category`**: optional string. If present, must be a single
  directory-safe segment (no `/` or `\`, ≤ 64 chars, matches
  `VALID_NAME_RE`) per `hermes-agent/tools/skill_manager_tool.py:192-214`.
- **`tags`**: array of strings; each tag ≤ 64 chars (Liteclaw
  convention; the spec is silent on the per-tag ceiling but the
  `name` cap is the de-facto limit).
- **`platforms`**: array of OS identifiers from
  `["linux", "macos", "windows", "freebsd", "android", "ios"]`.
  Empty = all OSes. Audit against actual script imports per
  `hermes-agent/AGENTS.md` §"Skill authoring standards" item 3.
- **`provenance`**: must be one of `"user"`, `"agent"`, or
  `null`. `"bundled"` is **never** written; it is derived at
  read time (`docs/decisions/ADR-03-SkillProvenance.md`).
- **`state`**: must be one of `"active"`, `"stale"`,
  `"archived"`. The set mirrors
  `hermes-agent/tools/skill_usage.py:53-56` and is the
  `_VALID_STATES` set the loader pattern-matches on.
- **`pinned`**: boolean. `true` exempts the skill from every
  auto-transition and the LLM consolidation pass
  (`hermes-agent/tools/skill_usage.py:648-651`); pin does NOT
  block `edit` or `set_content`
  (`hermes-agent/tools/skill_manager_tool.py:137-161`).
- **`created_at`**, **`last_used_at`**, **`last_viewed_at`**,
  **`last_patched_at`**, **`archived_at`**: RFC 3339 strings or
  `null`. Written via the `_now_iso()` helper at
  `hermes-agent/tools/skill_usage.py` (used in
  `_empty_record:460-473`).
- **`use_count`**, **`view_count`**, **`patch_count`**: non-
  negative integers. Default `0` in `_empty_record`
  (`hermes-agent/tools/skill_usage.py:462-468`).

## § 5. Examples

### 5.1 User-authored skill

A skill created in the foreground by `skill_manage(action="create")`:

```json
{
  "my-skill": {
    "provenance": null,
    "state": "active",
    "pinned": false,
    "use_count": 5,
    "view_count": 2,
    "patch_count": 0,
    "created_at": "2026-06-01T00:00:00Z",
    "last_used_at": "2026-06-12T10:30:00Z",
    "last_viewed_at": "2026-06-11T15:00:00Z",
    "last_patched_at": null,
    "archived_at": null
  }
}
```

`provenance: null` (rather than `"user"`) is the Liteclaw convention
for "stored provenance absent" — the curator infers `User` for any
non-bundled skill with no explicit `Agent` marker.

### 5.2 Background-review-created skill

A skill created by the L2 background-review fork:

```json
{
  "new-skill": {
    "provenance": "agent",
    "state": "active",
    "pinned": false,
    "use_count": 0,
    "view_count": 0,
    "patch_count": 1,
    "created_at": "2026-06-12T10:30:00Z",
    "last_used_at": null,
    "last_viewed_at": null,
    "last_patched_at": "2026-06-12T10:30:00Z",
    "archived_at": null
  }
}
```

`provenance: "agent"` is written by `mark_agent_created` at
`hermes-agent/tools/skill_usage.py:622-630`, fired by the
background-review sentinel at
`hermes-agent/tools/skill_provenance.py:42-45`. Curation-eligible
per the `is_curation_eligible` check at
`hermes-agent/tools/skill_usage.py:415-454`.

### 5.3 Full `SKILL.md` with frontmatter

```markdown
---
name: my-skill
description: One-sentence description (≤1024 chars; the 60-char guideline is an authoring convention)
version: 1.0.0
author: alice@example.com
category: software-development
tags: [rust, testing]
platforms: [linux, macos]
---

## Overview
...
```

Section order follows
`hermes-agent/website/docs/developer-guide/creating-skills.md:78-93`
and `hermes-agent/AGENTS.md` §"Skill authoring standards" items 3
(`platforms:` gating) and 5 (section order).

## § 6. Cross-References

- **ABI**: `crates/api/src/learning.rs:310-382` — `SkillProvenance`,
  `SkillState`, `SkillEntry`.
- **ABI**: `crates/api/src/skills.rs:73-288` — `SkillFrontmatter`,
  `Skill` trait, `SkillStore` trait.
- **Spec**: `docs/specs/core/skills.md` — the Core skills spec
  (trait surface, on-disk layout, state machine, test strategy).
- **Spec**: `docs/specs/learning-loop/01-skill-provenance-lifecycle.md` —
  the L1 data-model spec (provenance, state machine, error paths).
- **ADR**: `docs/decisions/ADR-03-SkillProvenance.md` — 3-variant
  enum with `Bundled` derived at read time.
- **ADR**: `docs/decisions/ADR-04-CuratorPolicy.md` — `prune_builtins:
  true` default and `protected_builtins: ["plan"]`.
- **ADR**: `docs/decisions/ADR-09-CuratorIsIdempotent.md` —
  never-delete rule; max destructive action is archive.
- **Source**: `hermes-agent/tools/skill_usage.py:460-473` — the
  upstream `.usage.json` empty-record shape.
- **Source**: `hermes-agent/tools/skill_manager_tool.py:111-189` —
  `MAX_NAME_LENGTH`, `VALID_NAME_RE`, and the
  `_validate_name` / `_validate_category` helpers.
- **Source**: `hermes-agent/tools/skill_provenance.py:37-78` —
  write-origin ContextVar that routes background-review
  `create` calls to `SkillProvenance::Agent`.
- **Source**: `zeroclaw/crates/zeroclaw-runtime/src/skills/{mod,frontmatter,service,improver}.rs`
  — ZeroClaw's upstream `Skill` and `SkillFrontmatter` structs.
