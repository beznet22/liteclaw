# ADR-03: Skill Provenance Model

## Status

Accepted, 2026-06-12.

## Context

A Liteclaw skill has three possible sources:

1. **User-authored** — created by a human via the host's UI or CLI
   (`skill_manage action="create"` with a human author).
2. **Agent-generated** — created by the agent during a turn, typically
   under a "background review" write origin so the curator can later
   decide whether to keep it.
3. **Bundled with the app** — seeded from the host's bundled
   `skills/` directory on install or `hermes update`-equivalent
   re-seed.

The curator (L5) must only auto-prune agent-generated skills. Bundled
skills are versioned with the host and re-seed on update; user-authored
skills are owned by the user. Conflating the three would either
over-prune (losing user work) or under-prune (defeating the curator).

Hermes's solution is two-part (`hermes-agent/tools/skill_provenance.py:37-78`
and `hermes-agent/tools/skill_usage.py:181-239`):

- **Write-time:** a `ContextVar` named `_write_origin` carries
  `"foreground"` (the default) or `"background_review"`. Skills
  created under `background_review` are tagged `created_by: "agent"`.
- **Read-time:** the bundled manifest (`~/.hermes/skills/.bundled_manifest`)
  and the hub lock file (`~/.hermes/skills/.hub/lock.json`) are
  checked at classification time. A skill is `bundled` iff its name
  appears in the bundled manifest; a skill is `hub` iff its name
  appears in the lock file; everything else is `agent`. The
  `provenance(name)` function at `skill_usage.py:836-846` is the
  single point of truth.

ZeroClaw has no equivalent — skills are an unversioned filesystem
layout with no per-skill provenance field.

The question: how does Liteclaw model provenance?

## Decision

A 3-variant enum in `crates/liteclaw-api/src/learning.rs:140-150`:

```rust
pub enum SkillProvenance {
    User,
    Agent,
    Bundled,
}
```

`Bundled` is **derived at read time** from the filesystem location of
the skill relative to the host's bundled skills root, not stored as
a per-skill field. The `Memory` trait's skill-index API gets a
`provenance(name: &str) -> SkillProvenance` accessor that consults
the bundled manifest (or, for hosts that don't ship one, a
`bundled_roots: &[PathBuf]` config) and classifies on demand.

`User` and `Agent` are stored as a per-skill field
(`created_by: Provenance`) on the `Skill` record written by
`skill_manage`. They are written at creation time, not derived.

## Rationale

- **Storing `Bundled` per-skill would conflict with re-seeding.**
  Bundled skills get rewritten on host update; the re-seed path
  (`tools/skill_usage.py:181-201` reading `.bundled_manifest`) cannot
  preserve per-skill fields. A bundled skill that the curator
  archived would be silently restored to `Bundled`-true on the next
  `update`, defeating the prune. Hermes's read-time classifier
  pattern is the proven solution.
- **Runtime classification gives correctness.** `skill_usage.py:836-846`
  shows Hermes's `provenance(name)` is a single function call; the
  bundled manifest is the source of truth. Liteclaw copies the shape
  exactly — single function, one source of truth per axis.
- **The 3-variant enum gives type-level clarity.** Hosts and
  consumers that pattern-match on provenance get a closed set of
  variants the compiler can verify, instead of free-form strings
  that drift at the call site.
- **Separating stored (`User` / `Agent`) from derived (`Bundled`)
  fields matches the no-DRY rule.** Stored fields are written at
  creation; derived fields are resolved from the filesystem on
  demand. No two sources of truth for "is this bundled".

## Alternatives Considered

| Alternative | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **Store provenance as a per-skill field on every record (User / Agent / Bundled stored equally)** | Simplest model: one field, written at creation. | Re-seeding bundled skills on host update would re-stamp `Bundled = true` on a skill the curator had archived. The suppression list at `skill_usage.py:719-721` exists in Hermes only to work around this; we would inherit the workaround and its bugs. | Rejected. |
| **Use a 2-variant enum (Agent / NonAgent) where NonAgent collapses User and Bundled** | Smaller enum, fewer branches. | The curator's eligibility logic is `Agent only` — User and Bundled behave identically, yes, but downstream code that wants to surface "this is a user-authored skill you should not auto-modify" needs the User/Bundled distinction for UX messaging. | Rejected. |
| **Drop the enum, use a free-form `created_by: String` field** | Maximum flexibility. | Loses compile-time checking on the three cases. Hermes's `created_by: "agent"` string is the same shape; the enum adds zero runtime cost and catches typos at the call site. | Rejected. |

## Consequences

| Enables | Forecloses |
| --- | --- |
| Clean re-seeding: the bundled manifest is the only source of truth for `Bundled`; a re-seed overwrites the on-disk skill without touching the (non-existent) `Bundled` field. | Hosts that want a custom provenance axis (e.g. `OrgBundled`, `PartnerBundled`) need to extend the enum, not just write a string. |
| Correct curator eligibility: `provenance(name) == Agent` is the only condition; bundled skills are correctly excluded by derivation, not by a fragile stored flag. | — |
| Per-skill fields only carry the data that is per-skill (creator origin). The no-DRY rule is satisfied — no two sources of truth for "is this bundled". | — |
| `User` skills are surfaced to the host UI as "yours" without a separate field — the enum variant is the message. | — |

## Citations

- `crates/liteclaw-api/src/learning.rs:140-150` — the `SkillProvenance`
  enum (planned location).
- `hermes-agent/tools/skill_provenance.py:37-78` — the
  `_write_origin` ContextVar pattern (`background_review` vs
  `foreground`).
- `hermes-agent/tools/skill_usage.py:181-201` —
  `_read_bundled_manifest_names`, the read-time bundled classifier.
- `hermes-agent/tools/skill_usage.py:204-239` —
  `_read_hub_installed_names`, the read-time hub classifier.
- `hermes-agent/tools/skill_usage.py:836-846` — the `provenance(name)`
  function that returns `"hub" | "bundled" | "agent"`. Note: Hermes
  distinguishes `hub` from `bundled`; Liteclaw collapses them into
  `Bundled` because we do not have a hub concept in v1.
- `hermes-agent/tools/skill_usage.py:719-721` — the suppression-list
  workaround that exists *because* Hermes uses a per-skill `bundled`
  flag. We avoid the workaround by deriving at read time.
- `docs/build-plan.md` §3 L5 — the curator feature that consumes
  `provenance(name) == Agent`.
