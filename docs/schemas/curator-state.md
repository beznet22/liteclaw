# `.curator_state` Schema — L3 Curator Persisted State

> **Status**: Draft. Doc-first; no schema lands until reviewed.
> **Layer**: Cross-cutting schema. Pinned against L3
> (`docs/specs/learning-loop/03-skill-curator.md`) and ADR-09.

## § 1. Purpose

The `.curator_state` file is persisted under the workspace dir (per
`hermes-agent/agent/curator.py:66-67`). It tracks the curator's last
run, run count, paused state, and per-run statistics. On `Runtime`
startup, the state is loaded; on each `on_idle` hook, the state is
checked and updated. The state is JSON for human readability and
forward-compat (new fields can be added without a migration).

The file is the source of truth for two of the four gates in
`should_run_now` (`hermes-agent/agent/curator.py:198-248`):
`.curator_state.paused` (gate 2) and `last_run_at` (gate 4, which
reads `now - last_run_at >= interval_hours * 3600`).

The file is **written before the LLM pass** (ADR-09 invariant 2) so a
crash mid-LLM still records the run and prevents an immediate
re-fire. It is the lightweight half of the two-layer recovery model
in `docs/decisions/ADR-09-CuratorIsIdempotent.md`; the snapshot at
`{workspace}/.curator_snapshot/{ts}/` is the heavy half.

## § 2. Schema Definition

The Rust struct (Liteclaw-flavored, derived from Hermes's
`_default_state` at `hermes-agent/agent/curator.py:70-79`):

```rust
pub struct CuratorState {
    pub schema_version: u32,               // currently 1; bump on breaking changes
    pub last_run_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_run_summary: Option<LastRunSummary>,
    pub run_count: u64,                    // total successful runs
    pub paused: bool,                      // host can pause the curator
    pub next_run_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub struct LastRunSummary {
    pub run_at: chrono::DateTime<chrono::Utc>,
    pub consolidations_applied: u32,       // count of consolidations in the last run
    pub prunings_applied: u32,             // count of prunings in the last run
    pub skills_archived: u32,              // count of skills moved to .archive/
    pub auto_transitions: u32,             // count of active→stale→archived transitions
    pub duration_ms: u64,                  // wall-clock duration
    pub report_path: Option<std::path::PathBuf>,  // path to logs/curator/{ts}/run.json
}
```

Field notes:

- `schema_version` — bump on breaking JSON changes only. Additive
  fields are forward-compat (unknown keys are preserved by
  `load_state` backfill at `hermes-agent/agent/curator.py:88-91`).
- `last_run_at` — wall-clock UTC of the most recent successful pass.
  Drives gate 4 of `should_run_now`
  (`hermes-agent/agent/curator.py:243-248`).
- `last_run_summary` — per-run statistics block; `None` before the
  first run. Fields mirror the per-run report
  (`hermes-agent/agent/curator.py:1138-1168`). The Hermes float
  `last_run_duration_seconds` becomes integer `duration_ms` to
  avoid float round-trip drift.
- `run_count` — increments by 1 per successful run; survives crashes
  because state is written pre-LLM (ADR-09 invariant 2).
- `paused` — toggled by the host (Hermes `hermes curator
  pause/resume`; Liteclaw `Runtime` builder). When `true`,
  `should_run_now` returns `false`
  (`hermes-agent/agent/curator.py:221-222`).
- `next_run_at` — convenience projection, not a gate. Equals
  `last_run_at + interval_hours` when set, else `None`.

`auto_transitions` is the sum of `Active → Stale` and
`Stale → Archived` transitions applied by the pure step at
`hermes-agent/agent/curator.py:255-310`. `skills_archived` counts
both prunings and consolidations moved into `.archive/` (ADR-09
never-delete; move is `Path::rename`, never `Path::unlink`).

## § 3. On-Disk Format

Path: `{workspace}/skills/.curator_state` (next to the `.usage.json`
sidecar, per `hermes-agent/agent/curator.py:66-67`).

JSON shape (per `hermes-agent/agent/curator.py:70-79`):

```json
{
  "schema_version": 1,
  "last_run_at": "2026-06-05T10:30:00Z",
  "last_run_summary": {
    "run_at": "2026-06-05T10:30:00Z",
    "consolidations_applied": 2,
    "prunings_applied": 5,
    "skills_archived": 5,
    "auto_transitions": 12,
    "duration_ms": 34567,
    "report_path": "/workspace/skills/logs/curator/2026-06-05T10-30-00Z/run.json"
  },
  "run_count": 12,
  "paused": false,
  "next_run_at": "2026-06-12T10:30:00Z"
}
```

Initial state (before the first run, per
`hermes-agent/agent/curator.py:70-79`):

```json
{
  "schema_version": 1,
  "last_run_at": null,
  "last_run_summary": null,
  "run_count": 0,
  "paused": false,
  "next_run_at": null
}
```

The on-disk write is **atomic** (write-temp-then-rename,
`hermes-agent/agent/curator.py:97-102`). Hermes uses
`atomic_json_write(..., indent=2, sort_keys=True)`; Liteclaw mirrors
this with `tempfile::NamedTempFile::persist` (per L3 spec §7.6).

The file is **forward-compatible**: `load_state` filters incoming
keys against the default set, preserving only known keys plus any
underscore-prefixed keys
(`hermes-agent/agent/curator.py:88-91`). New fields in a later
Liteclaw release do not break an older host reading the state;
older hosts drop the unknown field, newer hosts backfill to
`None` / `0` on first read.

## § 4. Validation

- `schema_version` — must equal 1 (current). A higher value
  triggers a migration (out of scope for v1; the curator returns
  `Err(SchemaMismatch)`).
- `last_run_at` / `next_run_at` — RFC 3339 strings or `null`.
  Parsed via `_parse_iso` at
  `hermes-agent/agent/curator.py:189-195`.
- `paused` — boolean.
- `run_count` — non-negative integer.
- `last_run_summary` — optional. If `Some`, all sub-fields must be
  present and valid (`run_at` is RFC 3339, counts are non-negative
  `u32`, `duration_ms` is non-negative `u64`, `report_path` is a
  string or `null`).
- On `Runtime::Drop`, the state is saved one last time so the
  in-memory state matches the on-disk state.

Validation failures are **non-fatal** per
`docs/code-standards.md` §2.3: the curator logs via `tracing::warn!`
and proceeds with the default state
(`hermes-agent/agent/curator.py:92-94` is the upstream pattern:
`except (OSError, json.JSONDecodeError) → return _default_state()`).

## § 5. Examples

### 5.1 Initial state (before the first run)

```json
{
  "schema_version": 1,
  "last_run_at": null,
  "last_run_summary": null,
  "run_count": 0,
  "paused": false,
  "next_run_at": null
}
```

Returned by `_default_state()` at
`hermes-agent/agent/curator.py:70-79` when no state file exists
yet, or when `load_state` catches `OSError` or `json.JSONDecodeError`
(`hermes-agent/agent/curator.py:92-94`).

### 5.2 After the first successful run

12 auto-transitions, 0 consolidations, 0 prunings:

```json
{
  "schema_version": 1,
  "last_run_at": "2026-06-05T10:30:00Z",
  "last_run_summary": {
    "run_at": "2026-06-05T10:30:00Z",
    "consolidations_applied": 0,
    "prunings_applied": 0,
    "skills_archived": 0,
    "auto_transitions": 12,
    "duration_ms": 1500,
    "report_path": null
  },
  "run_count": 1,
  "paused": false,
  "next_run_at": "2026-06-12T10:30:00Z"
}
```

`auto_transitions: 12` reflects pure `apply_automatic_transitions`
output (no LLM fork when there are no agent-created candidates,
per L3 spec §4.4). `report_path: null` means the report write
itself failed; the on-disk report is best-effort
(`hermes-agent/agent/curator.py:1023-1029`).

### 5.3 After a run with a curator pause

```json
{
  "schema_version": 1,
  "last_run_at": "2026-06-05T10:30:00Z",
  "last_run_summary": {
    "run_at": "2026-06-05T10:30:00Z",
    "consolidations_applied": 0,
    "prunings_applied": 0,
    "skills_archived": 0,
    "auto_transitions": 0,
    "duration_ms": 1500,
    "report_path": null
  },
  "run_count": 1,
  "paused": true,
  "next_run_at": null
}
```

`paused: true` was toggled after the run via the host CLI (Hermes
`hermes curator pause`, Liteclaw `Runtime` builder). `is_paused()`
reads this field directly
(`hermes-agent/agent/curator.py:111-112`) and `should_run_now`
short-circuits to `false` at
`hermes-agent/agent/curator.py:221-222`. `next_run_at: null`
because the curator is paused — no next-run ETA when gated off.

## § 6. Cross-References

- **Spec**: `docs/specs/learning-loop/03-skill-curator.md` (the L3
  spec, the state lifecycle, `should_run_now` gates §4.1,
  `_write_run_report` reference at §4.6).
- **ADR**: `docs/decisions/ADR-09-CuratorIsIdempotent.md` (the
  idempotency contract; the four invariants; the "write
  `.curator_state` before the LLM pass" invariant 2).
- **Source**: `hermes-agent/agent/curator.py:66-102` (upstream
  state shape: `_state_file`, `_default_state`, `load_state`,
  `save_state`).
- **Source**: `hermes-agent/agent/curator.py:198-248`
  (`should_run_now` gates that read `last_run_at` and `paused`).
- **Source**: `hermes-agent/agent/curator.py:1008-1197` (the run
  report that fills `last_run_summary`).
- **Standards**: `docs/code-standards.md` §1.4 (public APIs return
  `Result`), §2.3 (errors logged, not swallowed — applies to
  state-save failures at `hermes-agent/agent/curator.py:97-102`).
