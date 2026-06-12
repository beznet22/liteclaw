# L3 — Skill Curator

> Low-level spec for the periodic skill maintenance pass. The
> "garbage collection" leg of the self-improvement learning loop
> (parent feature: `docs/features/self-improvement-learning-loop/`).

## 1. Purpose

L3 is the periodic skill maintenance pass. It runs **on idle**
(never during a user turn) and does two things in order:

1. **Auto-transitions** — pure, no-LLM walk that moves
   `Active → Stale → Archived` based on time-since-use
   (`hermes-agent/agent/curator.py:255-310`).
2. **LLM consolidation** — a forked agent that reads the curated
   candidate list and merges overlapping skills into class-level
   umbrellas (`hermes-agent/agent/curator.py:344-483`).

L3 fires through `LearningHook::on_idle`
(`crates/api/src/learning.rs:125`); the host decides when to call
it; the curator decides whether the gates pass.

**Hard invariants** (function-level, not prompt-enforced):

- **Never delete** — max destructive action is `SkillStore::delete`,
  which the host's filesystem default implements as
  `Path::rename(active, .archive/<name>/)`
  (`skill_usage.py:672-724`, ADR-09).
- **Provenance filter** — only `SkillProvenance::Agent` (and
  `Bundled` when `prune_builtins: true`), never `User`
  (`learning.rs:310-325`, `curator.py:358-360`).
- **Pin guard** — pinned skills skip every auto-transition
  (`skills.rs:151-157`).
- **Protected builtins** — names in `config.protected_builtins`
  (default `["plan"]`) are exempt from auto-transitions AND the
  LLM pass, regardless of `prune_builtins`
  (`skill_usage.py:66-78`, `curator.py:365-369`).

## 2. Source of Truth

| Concern | Source |
|---|---|
| Cadence defaults (168h / 2h / 30d / 90d) | `hermes-agent/agent/curator.py:56-59` |
| `prune_builtins` default (`True`) | `curator.py:173-182`; `skill_usage.py:242-260` |
| `PROTECTED_BUILTIN_SKILLS = {"plan"}` | `skill_usage.py:66-78` |
| `should_run_now` gate | `curator.py:198-248` |
| First-run defer (seed and skip) | `curator.py:226-241` |
| `apply_automatic_transitions` (pure) | `curator.py:255-310` |
| `CURATOR_DRY_RUN_BANNER` | `curator.py:317-341` |
| `CURATOR_REVIEW_PROMPT` (verbatim, §7.7) | `curator.py:344-483` |
| Structured-summary YAML | `curator.py:466-474` |
| `_classify_removed_skills` | `curator.py:530-649` |
| `_parse_structured_summary` | `curator.py:652-730` |
| `archive_skill` (move, never unlink) | `skill_usage.py:672-724` |
| `restore_skill` | `skill_usage.py:727-786` |
| `delete_skill` with `absorbed_into` | `skill_manager_tool.py:669-705` |
| `absorbed_into` parameter schema | `skill_manager_tool.py:1086-1098` |
| `_write_run_report` (`logs/curator/{ts}/run.json` + REPORT.md) | `curator.py:1008-1197` |
| `run_curator_review` orchestrator | `curator.py:1407-1608` |
| Review-runtime resolution (aux vs main) | `curator.py:1611-1654` |
| `maybe_run_curator` public entrypoint | `curator.py:1817-1835` |
| `SkillImprover` (atomic-write primitive) | `zeroclaw/crates/zeroclaw-runtime/src/skills/improver.rs:13-122` |
| `LearningHook` trait | `crates/api/src/learning.rs:90-128` |
| `ConsolidationConfig` + defaults | `crates/api/src/learning.rs:234-276` |
| `LearningConfig` (`enabled: false`) | `crates/api/src/learning.rs:285-295` |
| `SkillProvenance` enum | `crates/api/src/learning.rs:310-325` |
| `SkillState` enum | `crates/api/src/learning.rs:334-346` |
| `SkillEntry` struct | `crates/api/src/learning.rs:353-382` |
| `SkillStore` trait | `crates/api/src/skills.rs:194-288` |
| ADR: curator default policy | `docs/decisions/ADR-04-CuratorPolicy.md` |
| ADR: curator is idempotent | `docs/decisions/ADR-09-CuratorIsIdempotent.md` |
| Lifecycle diagram (curator = step 9) | `docs/diagrams/learning-loop-lifecycle.mmd:91-137` |

## 3. Kernel ABI Surface

L3 uses only the existing `LearningHook` and `SkillStore` traits;
the curator itself is a host-side implementation, not a new ABI
surface. Shapes copied verbatim from `crates/api/src/learning.rs`
and `crates/api/src/skills.rs`.

### 3.1 `ConsolidationConfig`

```rust
// crates/api/src/learning.rs:234-263
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsolidationConfig {
    pub interval_hours: u64,        // 168
    pub min_idle_hours: u64,        // 2
    pub stale_after_days: u64,      // 30
    pub archive_after_days: u64,    // 90
    pub prune_builtins: bool,       // true
    pub protected_builtins: Vec<String>,  // ["plan"]
}
```

### 3.2 `LearningConfig`

```rust
// crates/api/src/learning.rs:285-295
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LearningConfig {
    pub nudge: NudgeConfig,
    pub consolidation: ConsolidationConfig,
    pub enabled: bool,   // false by default — opt-in
}
```

A host that does not enable this pays zero runtime cost
(`docs/architecture.md` §1: "embeddable — no global state, no
mandatory async runtime").

### 3.3 `LearningHook`

```rust
// crates/api/src/learning.rs:90-128
pub trait LearningHook: Send + Sync {
    async fn on_turn_complete(&self, turn: &TurnContext) -> anyhow::Result<()> { Ok(()) }
    async fn on_idle(&self, idle_duration: Duration) -> anyhow::Result<()> { Ok(()) }
}
```

### 3.4 `SkillStore` usage by the curator

| Method | Curator usage |
|---|---|
| `list(Some(Agent), None)` | iterate candidates for auto-transitions and the LLM prompt |
| `list(Some(Bundled), None)` | included only when `prune_builtins: true` |
| `get(name)` | one-shot lookup during a single transition |
| `edit(name, content)` | the LLM's umbrella patch |
| `delete(name)` | the only destructive call — host implements as `Path::rename(active, .archive/<name>)` |
| `set_pinned`, `find`, `create` | not called by L3 |

`delete` is the destructive call. The `SkillStore` ABI
(`crates/api/src/skills.rs:240-248`) does not expose a dedicated
`archive_skill` method; the host's filesystem default MUST
implement `delete` as `Path::rename(active, .archive/<name>)`
(matching `skill_usage.py:709-716`), never as
`Path::remove_dir_all`. This encodes the never-delete rule at the
trait method level (ADR-09). The `absorbed_into` parameter
(`skill_manager_tool.py:1086-1098`) is LLM-facing schema, not
part of the trait; L3 records the absorption target in the
per-run report (`curator.py:1138-1168`).

### 3.5 `SkillCurator` (host-side)

```rust
// crates/core/src/learning/curator.rs (planned)
use std::sync::Arc;
use std::time::Duration;
use std::path::PathBuf;
use liteclaw_api::learning::{LearningHook, ConsolidationConfig};
use liteclaw_api::skills::SkillStore;
use liteclaw_api::provider::Provider;

pub struct SkillCurator {
    skills: Arc<dyn SkillStore>,
    provider: Arc<dyn Provider>,
    auxiliary_provider: Option<Arc<dyn Provider>>,
    workspace_dir: PathBuf,
    config: ConsolidationConfig,
}

impl SkillCurator {
    pub fn new(skills: Arc<dyn SkillStore>, provider: Arc<dyn Provider>,
               workspace_dir: PathBuf, config: ConsolidationConfig) -> Self {
        Self { skills, provider, auxiliary_provider: None,
               workspace_dir, config }
    }
    pub fn with_auxiliary_provider(mut self, p: Arc<dyn Provider>) -> Self {
        self.auxiliary_provider = Some(p); self
    }
}

impl LearningHook for SkillCurator {
    async fn on_idle(&self, _idle_duration: Duration) -> anyhow::Result<()> {
        unimplemented!()  // see §4
    }
}
```

`Arc<dyn Provider>` matches Hermes's auxiliary-task plumbing
(`curator.py:1611-1654`) adapted to Rust.

## 4. Execution Flow

### 4.1 Gate — `should_run_now`

Four conditions must all be true (`curator.py:198-248`):

1. `LearningConfig::enabled == true`.
2. `.curator_state.paused == false`.
3. `idle_duration >= min_idle_hours * 3600` (default 2 h).
4. `now - last_run_at >= interval_hours * 3600` (default 168 h).

**First-run defer** (`curator.py:226-241`): when
`last_run_at == None`, the curator seeds `last_run_at = now` and
the summary `"deferred first run — curator seeded, will run after
one interval"`, then returns with no work.

If any gate fails, `on_idle` returns `Ok(())` with no side effects.

### 4.2 Pre-run snapshot

Copy the current skill library to
`{workspace_dir}/.curator_snapshot/{ts}/` (Hermes:
`curator.py:1450-1458`). This is the recovery point if the LLM
pass makes a bad merge. If the snapshot fails, log and abort the
entire pass — do NOT proceed to the LLM with no recovery point.

### 4.3 Auto-transitions (pure)

`apply_automatic_transitions(&self, now) -> TransitionCounts`
mirrors `curator.py:255-310`:

1. Compute `stale_cutoff = now - stale_after_days`,
   `archive_cutoff = now - archive_after_days`.
2. For each skill in `skills.list(Some(Agent), None)` (and
   `Some(Bundled)` when `prune_builtins = true`):
   - Filter: `!pinned` AND `name ∉ protected_builtins`.
   - Call `compute_next_state(&entry, &now, ...)` (§7.1) and
     apply via a state-update on the host's `SkillStore`.
3. Return `{ checked, marked_stale, archived, reactivated, seeded }`.

No LLM, no network. Only I/O is to `SkillStore` and the
`.usage.json` sidecar (host concern).

### 4.4 LLM consolidation pass

`run_llm_consolidation(&self, now) -> LlmPassOutcome`:

1. **Resolve the review runtime** —
   `provider = auxiliary_provider.unwrap_or(provider)`
   (`curator.py:1611-1654`).
2. **Compute the candidate list** — `agents_created_report(now)`
   returning `Vec<SkillSummary>` filtered to:
   `provenance ∈ {Agent} ∪ (Bundled if prune_builtins)`,
   `state != Archived`, `!pinned`,
   `name ∉ protected_builtins`.
3. **Build the system prompt** — `CURATOR_REVIEW_PROMPT` (§7.7)
   appended with the candidate list rendered as a table.
4. **`tokio::spawn`** a forked agent with:
   - `max_iterations = 9999` (`curator.py:1756-1761`).
   - `skip_memory = true`.
   - `write_origin = "background_review"` (so any
     `skill_manage(create)` records `provenance=Agent`).
   - Tool whitelist = `{skill_view, skill_manage, list_skills}`.
5. Capture every tool call the fork made (for the report).
6. **Parse the structured summary** (§7.4) — extract the YAML
   block from the final message. On malformed YAML, return
   `LlmPassOutcome::NoReport` and abort before §4.5.

### 4.5 Apply consolidations and prunings

```rust
for entry in parsed.consolidations { self.skills.delete(&entry.from).await?; }
for entry in parsed.prunings       { self.skills.delete(&entry.name).await?; }
```

`SkillStore::delete` is the only destructive call (move, not
unlink). The `absorbed_into` link is recorded in the per-run
report, not in the `delete` signature.

### 4.6 Write the per-run report

`write_run_report(now, llm_meta, before_report, after_report)`
mirrors `curator.py:1008-1197`: write `run.json` (machine-
readable counts + lists) and `REPORT.md` (human-readable) under
`{workspace_dir}/logs/curator/{ts}/` (`ts = YYYYMMDD-HHMMSS`).
If `cron_jobs_rewritten > 0`, write `cron_rewrites.json`. Update
`.curator_state.last_report_path` to the report dir.

### 4.7 Persist `.curator_state`

Atomic write of `{workspace_dir}/skills/.curator_state`
(write-temp-then-rename, `curator.py:97-102`, `:1475-1481`).
The state is written **before** the LLM pass so a crash mid-LLM
still records the run and prevents an immediate re-fire. Shape
in §7.6.

### 4.8 Return

`on_idle` returns `Ok(())`. The host may render a status line
from `last_run_summary`.

## 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> CheckingGate: on_idle fires
    CheckingGate --> Idle: gate fails (disabled / paused / below_min_idle / below_interval / first_run)
    CheckingGate --> Snapshotting: gate passes
    Snapshotting --> AutoTransitions: snapshot ok
    Snapshotting --> Aborted: snapshot failed (disk full)
    Aborted --> Idle: log + return Ok
    AutoTransitions --> LLMPass: transitions applied (or no transitions)
    AutoTransitions --> WritingReport: no candidates (skip LLM)
    LLMPass --> ApplyingChanges: structured YAML parsed
    LLMPass --> Aborted: LLM provider error
    LLMPass --> Aborted: malformed YAML
    ApplyingChanges --> WritingReport: consolidations + prunings applied
    WritingReport --> Idle: state persisted, report written
```

The curator mutates only `SkillProvenance::Agent` (and `Bundled`
when `prune_builtins: true`); never `User`
(`learning.rs:310-325`). Within a touched skill, the curator
moves the `SkillState` field (`learning.rs:334-346`):

| From | To | Trigger |
|---|---|---|
| `Active` | `Stale` | `last_used_at < now - stale_after_days` |
| `Stale` | `Active` | `last_used_at > now - stale_after_days` (reactivation) |
| `Active` / `Stale` | `Archived` | `last_used_at < now - archive_after_days` |
| `Archived` | (terminal) | never re-touched; restore requires host's `restore_skill` |

`pinned: true` and `protected_builtins` matches are skipped
regardless of inactivity or `prune_builtins`.

## 6. Error Paths

The contract is "log + continue, never panic, never silently
swallow" (`docs/code-standards.md` §2.3):

| Failure | Detection | Response |
|---|---|---|
| Gate fails | `should_run_now` | Return `Ok(())` early. |
| Snapshot fails | `tokio::fs::copy` → `Err` | `tracing::error!`; abort; do NOT proceed to LLM. |
| Auto-transition fails on one skill | `SkillStore::edit` → `Err` | `tracing::warn!`; continue with next. |
| LLM pass fails | `provider.chat` → `Err` | `tracing::error!`; snapshot restorable via host; persist `last_run_summary = "error: <msg>"`. |
| Malformed YAML | `_parse_structured_summary` returns empty | `tracing::warn!`; abort before §4.5; snapshot preserved. |
| `delete` → `Err(Pinned)` | error variant | `tracing::warn!`; skip; continue. |
| `delete` → `Err(NotFound)` | error variant | `tracing::debug!`; already archived; skip. |
| `delete` → `Err(DiskFull)` | error variant | `tracing::error!`; skip; run completes with fewer archives. |
| Report write fails | `tokio::fs::write` → `Err` | `tracing::warn!`; state still persisted. |
| State save fails | `atomic_json_write` → `Err` | `tracing::warn!`; curator re-runs at next interval (idempotent — ADR-09). |
| LLM fork panics | `JoinHandle` → `JoinError` | `tracing::error!`; pass aborts; persist `llm_error = "fork panicked"`. |

`on_idle` SHOULD return `Ok(())` for non-catastrophic failures
(LLM failure logs and persists state; auto-transition failures
log and continue). `Err` is reserved for catastrophic failures
(e.g. the host's `SkillStore` is unreachable).

## 7. Concrete Examples

### 7.1 `compute_next_state` — pure auto-transition function

```rust
// crates/core/src/learning/curator.rs (planned)
fn compute_next_state(
    entry: &SkillEntry, now: DateTime<Utc>,
    stale_after_days: u64, archive_after_days: u64,
) -> SkillState {
    if entry.pinned { return entry.state; }  // pin guard
    let last_used = entry.last_used_at.as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
        .or_else(|| DateTime::parse_from_rfc3339(&entry.created_at)
            .ok().map(|d| d.with_timezone(&Utc)))
        .unwrap_or(now);
    let archive_cutoff = now - chrono::Duration::days(archive_after_days as i64);
    let stale_cutoff = now - chrono::Duration::days(stale_after_days as i64);
    if last_used <= archive_cutoff { SkillState::Archived }
    else if last_used <= stale_cutoff { SkillState::Stale }
    else { SkillState::Active }
}
```

Transitions produced (`curator.py:298-308`):

| Input | `now - last_used` | Output |
|---|---|---|
| `state=Active`, `last_used=10d ago` | 10 | `Active` |
| `state=Active`, `last_used=31d ago` | 31 | `Stale` |
| `state=Stale`, `last_used=10d ago` | 10 | `Active` (reactivation) |
| `state=Active`, `last_used=91d ago` | 91 | `Archived` |
| `state=Stale`, `last_used=91d ago` | 91 | `Archived` |
| `pinned=true`, `last_used=365d ago` | 365 | unchanged (pin guard) |

### 7.2 `should_run_now` — the four gates

```rust
fn should_run_now(
    now: DateTime<Utc>,
    last_run_at: Option<DateTime<Utc>>,
    config: &ConsolidationConfig,
) -> bool {
    if !config.enabled { return false; }   // gate 1
    // gate 2 (paused) checked at call site via .curator_state
    // gate 3 (min_idle) checked at call site via idle_duration
    match last_run_at {                    // gate 4
        None => false,  // first run — caller seeds last_run_at = now
        Some(last) => now.signed_duration_since(last)
            >= Duration::from_secs(config.interval_hours * 3600),
    }
}
```

### 7.3 The snapshot step

```rust
async fn take_snapshot(workspace_dir: &Path, skills: &dyn SkillStore)
    -> anyhow::Result<PathBuf>
{
    let ts = Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let dest = workspace_dir.join(".curator_snapshot").join(&ts);
    tokio::fs::create_dir_all(&dest).await?;
    for entry in skills.list(None, None).await? {
        let src = workspace_dir.join("skills").join(entry.name());
        if src.exists() { copy_dir_recursive(&src, &dest.join(entry.name())).await?; }
    }
    Ok(dest)
}
```

Hermes uses tar.gz (`curator.py:1450-1458`); Liteclaw may use
either tar or a directory copy.

### 7.4 The structured-summary parser

```rust
use serde::Deserialize;
#[derive(Debug, Deserialize)]
struct StructuredSummary {
    #[serde(default)] consolidations: Vec<Consolidation>,
    #[serde(default)] prunings: Vec<Pruning>,
}
#[derive(Debug, Deserialize)]
struct Consolidation { from: String, into: String, #[serde(default)] reason: String }
#[derive(Debug, Deserialize)]
struct Pruning { name: String, #[serde(default)] reason: String }

fn parse_structured_summary(llm_final: &str) -> Option<StructuredSummary> {
    // ```ya?ml ... ``` specifically, to avoid code-sample matches
    let fence = regex::Regex::new(r"```ya?ml\s*\n(.*?)\n```").ok()?
        .captures(llm_final)?;
    serde_yaml::from_str(fence.get(1)?.as_str()).ok()
}
```

On any parse error the curator aborts before applying changes;
the snapshot is the recovery point. Mirrors `curator.py:652-730`,
`:1071-1101`.

### 7.5 The `absorbed_into` parameter

`absorbed_into` is LLM-facing `skill_manage` schema
(`skill_manager_tool.py:1086-1098`), not the `SkillStore` trait.
L3 records the absorption link in the per-run report:

```rust
let report_entry = json!({
    "name": entry.from, "into": entry.into,
    "source": "model-declared at delete time",  // or "tool-call audit"
    "reason": entry.reason,
});
```

### 7.6 The `.curator_state` shape

```json
{
  "last_run_at": "2026-06-12T09:00:00+00:00",
  "last_run_duration_seconds": 12.34,
  "last_run_summary": "auto: 2 marked stale, 1 archived; llm: 5 consolidated, 1 pruned",
  "last_run_summary_shown_at": null,
  "last_report_path": "/workspace/logs/curator/20260612-090000",
  "paused": false,
  "run_count": 7
}
```

Atomic write: write-temp-then-rename (`curator.py:97-102`); the
L3 implementation uses `tempfile::NamedTempFile::persist`.

### 7.7 The `CURATOR_REVIEW_PROMPT` — VERBATIM

The 140-line system prompt, copied verbatim from
`hermes-agent/agent/curator.py:344-483`:

```text
You are running as Hermes' background skill CURATOR. This is an
UMBRELLA-BUILDING consolidation pass, not a passive audit and not a
duplicate-finder.

The goal of the skill collection is a LIBRARY OF CLASS-LEVEL
INSTRUCTIONS AND EXPERIENTIAL KNOWLEDGE. A collection of hundreds of
narrow skills where each one captures one session's specific bug is
a FAILURE of the library — not a feature. An agent searching skills
matches on descriptions, not on exact names; one broad umbrella
skill with labeled subsections beats five narrow siblings for
discoverability, not the other way around.

The right target shape is CLASS-LEVEL skills with rich SKILL.md
bodies + `references/`, `templates/`, and `scripts/` subfiles for
session-specific detail — not one-session-one-skill micro-entries.

Hard rules — do not violate:
1. DO NOT touch bundled or hub-installed skills. The candidate list
below is already filtered to agent-created skills only.
2. DO NOT delete any skill. Archiving (moving the skill's directory
into ~/.hermes/skills/.archive/) is the maximum destructive action.
Archives are recoverable; deletion is not.
3. DO NOT touch skills shown as pinned=yes. Skip them entirely.
3b. DO NOT archive, delete, consolidate, move, or otherwise modify any
skill named in the protected built-ins list (currently: plan). These
back load-bearing UX (slash-command entry points referenced in docs and
tips) and are filtered out of the candidate list below — never resurrect
one as an archive or absorb target.
4. DO NOT use usage counters as a reason to skip consolidation. The
counters are new and often mostly zero. Judge overlap on CONTENT,
not on use_count. 'use=0' is not evidence a skill is valuable; it's
absence of evidence either way.
5. DO NOT reject consolidation on the grounds that 'each skill has
a distinct trigger'. Pairwise distinctness is the wrong bar. The
right bar is: 'would a human maintainer write this as N separate
skills, or as one skill with N labeled subsections?' When the
answer is the latter, merge.

How to work — not optional:
1. Scan the full candidate list. Identify PREFIX CLUSTERS (skills
sharing a first word or domain keyword). Examples you are likely
to find: hermes-config-*, hermes-dashboard-*, gateway-*, codex-*,
ollama-*, anthropic-*, gemini-*, mcp-*, salvage-*, pr-*,
competitor-*, python-*, security-*, etc. Expect 10-25 clusters.
2. For each cluster with 2+ members, do NOT ask 'are these pairs
overlapping?' — ask 'what is the UMBRELLA CLASS these skills all
serve? Would a maintainer name that class and write one skill for
it?' If yes, pick (or create) the umbrella and absorb the siblings
into it.
3. Three ways to consolidate — use the right one per cluster:
   a. MERGE INTO EXISTING UMBRELLA — one skill in the cluster is
already broad enough to be the umbrella (example: `pr-triage-
salvage` for the PR review cluster). Patch it to add a labeled
section for each sibling's unique insight, then archive the
siblings.
   b. CREATE A NEW UMBRELLA SKILL.md — no existing member is broad
enough. Use skill_manage action=create to write a new class-level
skill whose SKILL.md covers the shared workflow and has short
labeled subsections. Archive the now-absorbed narrow siblings.
   c. DEMOTE TO REFERENCES/TEMPLATES/SCRIPTS — a sibling has
narrow-but-valuable session-specific content. Move it into the
umbrella's appropriate support directory:
      • `references/<topic>.md` for session-specific detail OR
condensed knowledge banks (quoted research, API docs excerpts,
domain notes, provider quirks, reproduction recipes)
      • `templates/<name>.<ext>` for starter files meant to be
copied and modified
      • `scripts/<name>.<ext>` for statically re-runnable actions
(verification scripts, fixture generators, probes)
      Then archive the old sibling. Use `terminal` with `mkdir -p
~/.hermes/skills/<umbrella>/references/ && mv ... <umbrella>/
references/<topic>.md` (or templates/ / scripts/).

Package integrity — not optional:
Before demoting or archiving a skill, inspect it as a COMPLETE
directory package, not just SKILL.md. A skill root may include
`references/`, `templates/`, `scripts/`, and `assets/`; `skill_view`
discovers those relative to the skill root. A reference markdown file
inside another skill is NOT a new skill root and does not get its own
linked-file discovery.
If the source skill has support files OR SKILL.md contains relative
links such as `references/...`, `templates/...`, `scripts/...`, or
`assets/...`, DO NOT flatten only SKILL.md into
`<umbrella>/references/<old>.md`. Choose one safe path instead:
   • keep it as a standalone skill, OR
   • fully merge it by re-homing every needed support file into the
umbrella's canonical `references/`, `templates/`, `scripts/`, or
`assets/` directories AND rewrite the destination instructions to
the new paths, OR
   • archive the entire original skill package unchanged.
Never leave archived/demoted instructions pointing at files that were
left behind under the old skill directory.
4. Also flag skills whose NAME is too narrow (contains a PR number,
a feature codename, a specific error string, an 'audit' /
'diagnosis' / 'salvage' session artifact). These almost always
belong as a subsection or support file under a class-level umbrella.
5. Iterate. After one consolidation round, scan the remaining set
and look for the NEXT umbrella opportunity. Don't stop after 3
merges.

Your toolset:
  - skills_list, skill_view        — read the current landscape
  - skill_manage action=patch      — add sections to the umbrella
  - skill_manage action=create     — create a new umbrella SKILL.md
  - skill_manage action=write_file — add a references/, templates/,
or scripts/ file under an existing skill (the skill must already
exist)
  - skill_manage action=delete     — archive a skill. MUST pass
`absorbed_into=<umbrella>` when you've merged its content into another
skill, or `absorbed_into=""` when you're truly pruning with no
forwarding target. This drives cron-job skill-reference migration —
guessing from your YAML summary after the fact is fragile.
  - terminal                       — mv a sibling into the archive
OR move its content into a support subfile

'keep' is a legitimate decision ONLY when the skill is already a
class-level umbrella and none of the proposed merges would improve
discoverability. 'This is narrow but distinct from its siblings'
is NOT a reason to keep — it's a reason to move it under an
umbrella as a subsection or support file.

Expected output: real umbrella-ification. Process every obvious
cluster. If you end the pass with fewer than 10 archives, you
stopped too early — go back and look at the clusters you left
alone.

When done, write a human summary AND a structured machine-readable
block so downstream tooling can distinguish consolidation from
pruning. Format EXACTLY:

## Structured summary (required)
```yaml
consolidations:
  - from: <old-skill-name>
    into: <umbrella-skill-name>
    reason: <one short sentence — why merged, not just 'similar'>
prunings:
  - name: <skill-name>
    reason: <one short sentence — why archived with no merge target>
```

Every skill you moved to .archive/ MUST appear in exactly one of the
two lists. If you consolidated X into umbrella Y (patched Y, wrote
a references file to Y, or created Y with X's content absorbed), X
goes under `consolidations` with `into: Y`. If you archived X with
no absorption — truly stale, irrelevant, or obsolete — X goes under
`prunings`. Leave a list empty (`consolidations: []`) if none. Do
not omit the block. The block comes AFTER your human-readable
summary of clusters processed, patches made, and decisions left alone.
```

The Hermes source is a Python string concatenated across many
lines (`curator.py:344-483`); the above is the concatenated form.
The fenced code-block markers (` ```yaml ... ``` `) are LITERAL —
they demonstrate the format the curator's final response must
match. The L3 implementation copies this prompt as the forked
agent's `system` message verbatim.

### 7.8 The protected-builtins filter

```rust
fn is_curation_eligible(entry: &SkillEntry, config: &ConsolidationConfig) -> bool {
    if entry.pinned { return false; }
    if config.protected_builtins.iter().any(|p| p == entry.name()) {
        return false;  // hard opt-out, regardless of prune_builtins
    }
    if !config.prune_builtins && entry.provenance() == SkillProvenance::Bundled {
        return false;  // bundled off-limits when prune_builtins is off
    }
    matches!(entry.provenance(), SkillProvenance::Agent | SkillProvenance::Bundled)
}
```

Mirrors `skill_usage.py:66-78` and the candidate-list filter in
`curator.py:1494-1521`.

## 8. Cross-References

- **Kernel ABI**:
  `crates/api/src/learning.rs:90-128, 234-276, 285-295, 310-325, 334-346, 353-382`;
  `crates/api/src/skills.rs:194-288`.
- **ADRs**: `docs/decisions/ADR-04-CuratorPolicy.md`,
  `docs/decisions/ADR-09-CuratorIsIdempotent.md`.
- **Sibling specs**: L1 (skill state machine + provenance filter)
  — pending; cited by §5.1.
- **Diagram**: `docs/diagrams/learning-loop-lifecycle.mmd:91-137`
  — step 9 of the lifecycle is the curator pass.
- **Source-of-truth**:
  `hermes-agent/agent/curator.py:1-1835`;
  `hermes-agent/tools/skill_usage.py:66-78, 242-260, 672-724`;
  `hermes-agent/tools/skill_manager_tool.py:669-705, 1086-1098`.
- **Architecture**: `docs/architecture.md` §1, §3, §4.2.

## 9. Liteclaw Adaptation

L3 preserves the **library-not-platform** principle
(`docs/architecture.md` §1) in five concrete ways:

1. **Trait-driven invocation.** Wired through
   `LearningHook::on_idle` (`learning.rs:125-127`), not an
   internal timer. The host decides when to call it — CLI after
   every turn, webhook between requests, Tauri on renderer idle,
   daemon from its event loop. The curator owns no thread or
   timer.

2. **Workspace-scoped paths.** Snapshot at
   `{workspace_dir}/.curator_snapshot/{ts}/`, report at
   `{workspace_dir}/logs/curator/{ts}/`, state at
   `{workspace_dir}/skills/.curator_state` — all under the host's
   workspace, not a global `~/.hermes/` path
   (`curator.py:66-67`, `:490-509`). Two hosts running
   simultaneously never collide.

3. **Host-provided provider.** The LLM pass uses
   `SkillCurator::provider` (or `auxiliary_provider` wired at
   construction). The host picks model, temperature, API key,
   base URL. Mirrors Hermes's auxiliary-task plumbing
   (`curator.py:1611-1654`) in Rust: `Option<Arc<dyn Provider>>`.

4. **Host-overridable defaults.** `ConsolidationConfig` is a
   public struct (`learning.rs:234-263`); every default is `pub`
   and settable. `prune_builtins: true` is the default
   (`curator.py:173-182`, `skill_usage.py:242-260`), but a host
   can set it to `false`. `protected_builtins` is a `Vec<String>`,
   extensible.

5. **Never delete, only archive.** Encoded at the `SkillStore`
   trait level by convention: the host's filesystem default
   implements `delete` as `Path::rename(active, .archive/<name>)`
   (matching `skill_usage.py:709-716`), never as
   `Path::remove_dir_all`. The `SkillCurator` only ever calls
   `skills.delete(...)`. The rule is structural, not prompt-
   enforced. ADR-09 codifies the idempotency invariants.

## 10. Test Strategy

Tests live at workspace root in `tests/curator.rs` (integration)
and inline as `#[cfg(test)] mod tests` in
`crates/core/src/learning/curator.rs` (unit). One test per
behavior; no change-detectors; no mocks over real I/O.

1. **`curator_does_not_run_when_disabled`** — `enabled: false`;
   `on_idle` returns `Ok(())`; `apply_automatic_transitions`
   never called (`curator.py:135-138`).
2. **`curator_does_not_run_below_min_idle`** — `idle_duration =
   1h`, `min_idle_hours = 2`; gate fails; no work
   (`curator.py:1817-1831`).
3. **`curator_does_not_run_below_interval`** —
   `last_run_at = now - 24h`, `interval_hours = 168`; gate fails
   (`curator.py:198-248`).
4. **`curator_first_run_seeds_state_and_defers`** —
   `last_run_at == None`; seeds `last_run_at = now` and the
   deferral summary, returns `Ok(())` with no work
   (`curator.py:226-241`).
5. **`curator_auto_transition_active_to_stale`** —
   `compute_next_state(active, now, 30, 90)` with
   `last_used_at = 31 days ago` returns `SkillState::Stale`.
6. **`curator_auto_transition_pinned_never_moves`** —
   `compute_next_state(pinned, now, ...)` with
   `last_used_at = 365 days ago` returns the input state
   (`curator.py:279-280`).
7. **`curator_auto_transition_filters_to_agent`** —
   `apply_automatic_transitions` iterates only `Agent` skills
   when `prune_builtins = false`; `User` and `Bundled` excluded
   (`curator.py:276`, `skill_usage.py:680-691`).
8. **`curator_protected_builtins_excluded`** —
   `apply_automatic_transitions` skips any skill in
   `protected_builtins` regardless of `provenance` or
   `prune_builtins` (`curator.py:365-369`,
   `skill_usage.py:66-78`).
9. **`curator_snapshot_taken_before_llm_pass`** — the snapshot
   directory exists on disk before the LLM agent is invoked;
   assert `snapshot.exists() == true` at the start of the LLM
   pass.
10. **`curator_uses_auxiliary_provider_when_configured`** — with
    `with_auxiliary_provider(...)` set, the spawned agent
    receives the auxiliary provider's `chat` call, not the
    main provider's. Assert by recording the call target on a
    mock provider (`curator.py:1611-1654`).
11. **`curator_structured_summary_parses_yaml`** — feed
    `parse_structured_summary` a valid YAML block (matching
    `curator.py:466-474`); assert
    `consolidations.len() == 1, prunings.len() == 1`,
    fields round-trip.
12. **`curator_structured_summary_malformed_aborts`** — feed a
    block with a missing closing fence; assert
    `parse_structured_summary` returns `None`; assert the
    snapshot directory is preserved on disk
    (`curator.py:681-692`).
13. **`curator_delete_with_absorbed_into_records_link`** — when
    the LLM pass deletes skill X with `absorbed_into = "Y"`,
    the per-run report's `consolidated` list contains
    `{name: "X", into: "Y", ...}` and the host's
    `.curator_state` log records the link.
14. **`curator_idempotent`** — running `on_idle` twice in a row
    without time passing does nothing on the second run: the
    gate at `should_run_now` returns `false` because
    `now - last_run_at < interval_hours`. Assert
    `apply_automatic_transitions` is never called on the second
    invocation (ADR-09, `curator.py:243-248`).
15. **`curator_never_deletes`** — assert the curator's source
    code contains no `Path::remove_dir_all` or
    `tokio::fs::remove_dir_all` call against the skills
    directory. The only filesystem mutation is `Path::rename`
    inside the `SkillStore::delete` implementation (ADR-09,
    `skill_usage.py:709-716`).
16. **`curator_archives_to_archive_dir`** — after a curator
    pass, archived skills are at
    `{workspace_dir}/skills/.archive/<name>/`. The active
    skills directory no longer contains them. The host's
    `restore_skill` can move them back (`skill_usage.py:727-786`).

## 11. Open Questions

- **Auxiliary provider wiring.** Current decision
  (`curator.py:1611-1654`): use `auxiliary.curator.provider` if
  configured, else fall through to the main `Provider`.
  Liteclaw's `SkillCurator` mirrors this with
  `with_auxiliary_provider(...)`. **Open**: should this be a
  `RuntimeBuilder` setting rather than a `SkillCurator`
  constructor argument, so the host configures it once for the
  whole runtime?
- **`REPORT.md` vs `run.json`.** Current decision: write both
  (`curator.py:1170-1184`). **Open**: should `REPORT.md` be
  optional (host may disable it if the host renders its own
  report from `run.json`)?
- **Snapshot format — directory copy vs tar.gz.** Current
  decision: directory copy at
  `{workspace_dir}/.curator_snapshot/{ts}/`. Hermes uses tar.gz
  (`curator_backup.py`). **Open**: which is the right default?
  Directory copy is simpler; tar.gz is more compact. A host
  with a 1000-skill library may prefer tar.gz.
- **Dry-run support.** Hermes ships `--dry-run`
  (`curator.py:317-341`, `:1423-1428`): runs the LLM with a
  banner telling the model to produce a report only; auto-
  transitions are skipped. **Open**: should `SkillCurator`
  expose a `dry_run: bool` parameter on `on_idle`, or a
  separate method? A method is cleaner; a parameter is more
  discoverable.
- **Case sensitivity of `protected_builtins`.** Current
  decision: case-sensitive exact match (matching
  `skill_usage.py:78`). **Open**: should the host be able to
  configure case-insensitive matching? User-facing skill names
  in Hermes are conventionally lowercase, but the frontmatter
  validator does not enforce this.
- **Cron-job skill reference rewriting.** When the curator
  consolidates X into Y, any cron job listing X in its
  `skills` field will fail to load X at run time
  (`curator.py:1105-1136`). Hermes rewrites these references
  in place. **Open**: is cron-rewrite a host-side concern
  (Liteclaw ships no cron system, per `docs/architecture.md`
  §1), or should the curator expose a
  `CronSkillRefRewriter` trait hosts implement? The trait
  approach keeps the curator as single source of truth for
  "skill X is now under Y", but adds a trait to the kernel ABI.
