# ADR-09: Curator Is Idempotent

## Status

Accepted, 2026-06-12.

## Context

The curator is the L5 periodic maintenance task that walks the
skill library and applies two state transitions:
`active → stale → archived`. The run is structured as a single
`run_curator_review` call at
`hermes-agent/agent/curator.py:1407-1608` that:

1. Applies automatic state transitions (pure, no LLM).
2. If agent-created candidates exist, spawns a forked AIAgent
   that runs the LLM review prompt.
3. Updates `.curator_state` with `last_run_at` and a summary.
4. Invokes an `on_summary` callback with a user-visible message.

The default cadence is 168 hours (7 days)
(`curator.py:56`). A run that crashes mid-execution — LLM
timeout, disk full, OOM, host restart — leaves the library in a
partially-mutated state. The user (or a host-side cron tick) may
re-run the curator within minutes of the crash. The question:
what invariants must the curator preserve across re-runs?

There is also a hard rule that the curator must never delete a
skill — only archive it. This rule appears twice in Hermes:

- `hermes-agent/agent/curator.py:358-378`: the LLM review prompt
  has "DO NOT delete any skill. Archiving (moving the skill's
  directory into `~/.hermes/skills/.archive/`) is the maximum
  destructive action."
- `hermes-agent/tools/skill_usage.py:672-724`: the
  `archive_skill(name)` function does a `Path.rename` from the
  active skills dir to the archive dir, never a `Path.unlink`.

## Decision

The curator is **idempotent**. Four invariants:

1. **Never deletes; only archives.** All state transitions move
   skills to `~/.hermes/skills/.archive/<name>/` (or
   `host_skills_root/.archive/<name>/`); the original directory
   is never unlinked. Re-running the curator on a partially
   archived library does nothing harmful to already-archived
   skills.
2. **Writes `.curator_state` before the LLM pass.** The state
   file at `~/.hermes/skills/.curator_state` is written
   atomically (write-temp-then-rename) *before* the LLM
   review fork is spawned. If the LLM pass crashes, the state
   file records "this run is in progress" so a re-run can
   detect and resume.
3. **Takes a snapshot of the skill library before the LLM
   pass.** A tar.gz snapshot (per
   `hermes-agent/agent/curator_backup.py`, the `curator.backup`
   config block) is written to
   `~/.hermes/skills/.backups/<timestamp>.tar.gz` before the
   LLM pass starts. If the LLM pass mutates a skill in a way
   the user wants to revert, the snapshot is the recovery path.
4. **On a re-run, resumes from the persisted state.** The
   curator's first action is to read `.curator_state`; if the
   previous run was interrupted mid-LLM-pass, the curator
   finishes the LLM pass against the persisted candidate list
   and does not re-apply the automatic transitions that
   already completed.

## Rationale

- **Idempotency is required for crash-safety.** A curator that
  is not idempotent would require a host-side retry-coordination
  layer (e.g. file locks, in-process mutexes) to be safe to
  re-run. The kernel cannot impose those on every host. Making
  the curator itself idempotent removes the host-side burden.
- **"Never delete, only archive" is a hard rule.** The rule
  appears in two places in Hermes (`curator.py:358-378` and
  `skill_usage.py:672-724`) and is enforced at the function
  level by `archive_skill` (which does `Path.rename`, not
  `Path.unlink`). Liteclaw matches this exactly: the maximum
  destructive action is `Path::rename(active_dir, archive_dir)`.
- **Persisted state + pre-run snapshot = two layers of
  recovery.** The state file lets a re-run resume; the snapshot
  lets a user (or the kernel) revert a destructive LLM decision.
  Both are needed: the state file alone can't undo a bad merge
  that the LLM pass already committed; the snapshot alone can't
  prevent a duplicate LLM pass on re-run.
- **Idempotency enables manual re-runs.** The CLI command
  `hermes curator run` (with or without `--dry-run`) is the
  user-facing manual override. A user who wants to trigger
  curation outside the 7-day cadence can do so safely because
  the curator is idempotent — re-running it does not double-apply
  transitions.

## Alternatives Considered

| Alternative | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **No idempotency** — the curator is a one-shot run; a crash leaves the library in whatever state the run reached. | Simplest implementation. | A crash mid-run leaves the library in a partially-mutated state. Re-running the curator after a crash could double-apply transitions (e.g. archive a skill that was already archived and renamed into `.archive/`, causing a path collision). Forces the host to add retry coordination. | Rejected. |
| **Delete on prune** — the curator unlinks stale skills after the archive window. | Disk space is reclaimed. | Violates the "never delete" hard rule (`curator.py:358-378`). Loses user work. Removes the ability to recover a "deleted" skill via `hermes curator restore`. | Rejected. |
| **Single-layer recovery** (either state file OR snapshot, not both) | Half the disk overhead. | State-file-only can't revert a bad LLM decision. Snapshot-only can't prevent duplicate LLM passes on re-run. The two layers cover orthogonal failure modes. | Rejected. |
| **Make `archive_skill` a `Path::unlink` with a 30-day soft-delete grace period** | Reclaims disk after 30 days. | A "soft delete" is still a delete from the user's perspective — the skill is gone, and the user has 30 days to notice. The Hermes rule is explicit: archive, never delete. | Rejected. |

## Consequences

| Enables | Forecloses |
| --- | --- |
| Safe re-runs: the user can invoke `hermes curator run` (or the Liteclaw equivalent) at any time, with or without `--dry-run`, without coordinating with the background cadence. | Curators that want to be one-shot (run exactly once, then exit) need a different code path; idempotency adds the persisted-state and snapshot steps to every run. |
| Crash-safety: a curator that crashes mid-LLM-pass can be resumed by the next tick. | The `.curator_state` and snapshot are disk overhead per run. For a 1000-skill library, the snapshot is ~10-50 MB tar.gz; documented as a host-tuning knob. |
| Manual recovery: a user who disagrees with a curator decision can `hermes curator rollback` to the most recent snapshot. | Rollback is per-snapshot, not per-decision; a user who wants to revert a single merge must restore from the snapshot and re-apply the non-curator changes manually. |
| The "never delete" rule is encoded at the function level (`archive_skill` does `rename`, not `unlink`). Future curator work cannot violate the rule without rewriting the function. | — |

## Citations

- `hermes-agent/agent/curator.py:358-378` — the LLM review prompt
  hard rules, including the "DO NOT delete any skill" rule.
- `hermes-agent/agent/curator.py:1407-1608` — the
  `run_curator_review` function and the synchronous-vs-daemon
  thread execution model.
- `hermes-agent/agent/curator_backup.py` — the snapshot logic
  that produces the `.backups/<timestamp>.tar.gz` file before
  the LLM pass.
- `hermes-agent/tools/skill_usage.py:672-724` — the
  `archive_skill` function that does `Path.rename` (not
  `Path.unlink`), enforcing the never-delete rule at the
  function level.
- `hermes-agent/agent/curator.py:62-94` — the
  `.curator_state` schema and atomic write helpers
  (`atomic_json_write`).
- `docs/specs/learning-loop/03-skill-curator.md` — the
  per-feature curator spec (planned; this ADR codifies the
  idempotency invariants that spec will reference).
- `docs/build-plan.md` §3 L5 — the curator feature spec
  this ADR constrains.
