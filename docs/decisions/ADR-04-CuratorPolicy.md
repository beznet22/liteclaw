# ADR-04: Curator Default Policy

## Status

Accepted, 2026-06-12.

## Context

The curator is the periodic maintenance task that prunes
agent-generated skills. It runs on a host-driven cadence and
walks the skill library applying two transitions:

- `active` → `stale` after N days without use.
- `stale` → `archived` after M additional days (move to `.archive/`,
  never delete).

Hermes's defaults, taken from `hermes-agent/agent/curator.py:56-59`:

| Setting | Default | Source line |
| --- | --- | --- |
| `interval_hours` | 168 (7 days) | `curator.py:56` |
| `min_idle_hours` | 2 | `curator.py:57` |
| `stale_after_days` | 30 | `curator.py:58` |
| `archive_after_days` | 90 | `curator.py:59` |

Hermes also exposes `curator.prune_builtins` (default `True`) and a
`PROTECTED_BUILTIN_SKILLS = {"plan"}` allowlist
(`hermes-agent/tools/skill_usage.py:66-78`). When `prune_builtins` is
on, bundled skills become curation candidates — they archive after
the same inactivity period as agent-created skills, and a
suppression list keeps them archived across `hermes update`
re-seeds (`skill_usage.py:719-721`). The `PROTECTED_BUILTIN_SKILLS`
allowlist is a hard opt-out that always wins, regardless of
`prune_builtins` (`skill_usage.py:437`, `curator.py:365-369`).

The question: should Liteclaw default to `prune_builtins: true` and
ship a `protected_builtins` allowlist, or invert the default?

## Decision

Liteclaw's `CuratorConfig` (in `crates/liteclaw-api/src/learning.rs:200-220`)
ships with these defaults:

- `stale_after_days: 30`
- `archive_after_days: 90`
- `interval_hours: 168`
- `min_idle_hours: 2`
- `prune_builtins: true`
- `protected_builtins: Vec<String>` — default `["plan"]`

A bundled skill is **only** eligible for pruning if
`name ∈ config.protected_builtins` returns `false`. The check is a
simple set membership; hosts that want to extend the list append to
the Vec at config-load time.

## Rationale

- **Hermes's defaults are proven in production.** The
  30/90/168/2 numbers at `curator.py:56-59` have shipped in Hermes
  for months; the suppression-list workaround at
  `skill_usage.py:719-721` keeps the policy correct across updates.
  Copying the exact numbers gives Liteclaw a curator that behaves
  identically out of the box.
- **`prune_builtins: true` is the right default.** Per
  `curator.py:173-182`, the flag is ON by default because the real
  safety is the seed-on-first-sight pattern, not the flag itself
  ("built-ins only archive after a fresh inactivity window",
  `skill_usage.py:248-249`). Disabling by default would force every
  host that wants parity with Hermes to opt in.
- **The protected-builtins pattern is more explicit than a blanket
  "never touch bundled".** A hard-coded `is_protected_builtin(name)`
  check at `skill_usage.py:66-78` makes the invariant readable: the
  list is the source of truth, and any skill not on the list can
  be pruned if the flag is on. Hosts that want to protect
  additional skills append to the Vec.
- **Matches Hermes's `PROTECTED_BUILTIN_SKILLS` semantics.** The
  Hermes string is a set with one element; the Liteclaw Vec is the
  same shape, just typed for our config layer. Migration parity
  with `skill_usage.py:437` is exact.

## Alternatives Considered

| Alternative | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **Default `prune_builtins: false`** (bundled skills never pruned) | Safer-looking default; no surprise archival. | Breaks parity with Hermes. Hosts that want Hermes behavior must remember to set the flag. The flag is already the knob — defaulting to OFF adds a step the user can forget. | Rejected. |
| **Use a separate `protected_bundled_skills: Vec<String>` field alongside `prune_builtins`** | Distinguishes "bundled that may be pruned" from "bundled that is protected". | Redundant: `protected_builtins` already covers the only safety need. A second field doubles the config surface for no semantic gain; `curator.py:365-369` collapses both concepts into one list. | Rejected. |
| **Make `protected_builtins` a `BTreeSet<String>` instead of `Vec<String>`** | O(log n) membership, sorted display. | The set has one element in the default. Hosts that extend it to 5-10 skills don't care about the asymptotic difference. A Vec is what Hermes's tuple-typed constant effectively is. | Rejected (YAGNI). |

## Consequences

| Enables | Forecloses |
| --- | --- |
| Out-of-the-box parity with Hermes curator behavior. A host that imports Liteclaw gets the same pruning cadence and same protected-list semantics Hermes users have. | Hosts that want bundled skills never-curated must override the default (`prune_builtins: false`). This is a one-line config change. |
| Explicit, extensible protection. The default `["plan"]` matches Hermes; hosts add more names as needed. | Hosts that want a *different* default protected set (e.g. `["plan", "todo", "delegate"]`) must override the Vec at config-load time. |
| Suppression-list semantics: when `prune_builtins` is on, archiving a bundled skill adds it to a suppression list (host-side concern) so the next re-seed doesn't restore it. Matches `skill_usage.py:719-721`. | Hosts that don't implement suppression lists on their re-seed path will see archived bundled skills come back after the next update. This is a documented host responsibility, not a kernel concern. |
| Curator LLM review pass (when configured) respects the protected list exactly like Hermes (`curator.py:365-369`). | — |

## Citations

- `crates/liteclaw-api/src/learning.rs:200-220` — the `CuratorConfig`
  struct with the documented defaults (planned location).
- `hermes-agent/agent/curator.py:56-59` — the four default constants
  (`DEFAULT_INTERVAL_HOURS`, `DEFAULT_MIN_IDLE_HOURS`,
  `DEFAULT_STALE_AFTER_DAYS`, `DEFAULT_ARCHIVE_AFTER_DAYS`).
- `hermes-agent/agent/curator.py:173-182` — `get_prune_builtins()`,
  the config reader that defaults to `True`.
- `hermes-agent/agent/curator.py:365-369` — the LLM review prompt
  hard rule "DO NOT archive, delete, consolidate, move, or otherwise
  modify any skill named in the protected built-ins list".
- `hermes-agent/tools/skill_usage.py:66-78` — the
  `PROTECTED_BUILTIN_SKILLS` set and the `is_protected_builtin`
  check.
- `hermes-agent/tools/skill_usage.py:242-260` —
  `_prune_builtins_enabled`, the runtime config read.
- `hermes-agent/tools/skill_usage.py:719-721` — the suppression-list
  pattern that lets an archived bundled skill stay archived across
  re-seeds.
- `docs/build-plan.md` §3 L5 — the curator feature spec these
  defaults feed into.
