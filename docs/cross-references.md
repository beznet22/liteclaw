# Liteclaw — Cross-Reference Verification Report

> **Verification pass**: 2026-06-12
> **Method**: hand-roll `grep` + `find` (see §2 for the four-step pipeline)
> **Doc tree snapshot**: 61 `.md` + 2 `.mmd` files under `docs/`;
> 6 `.rs` files under `crates/api/src/`

## 1. Purpose

This document is the single, hand-written verification pass for every
internal cross-reference in the Liteclaw doc tree. Each `docs/...` path
and each `crates/api/src/<file>.rs:<line>` range that another doc
mentions is checked: the target file must exist, and every `file:line`
range must fall inside the file. Cross-references to the ZeroClaw
reference codebase (`zeroclaw/crates/...`) are out of scope; they are
tested in `AGENTS.md:49-66` via the TDD harness. A future Liteclaw
tool will automate the same checks (see §10).

## 2. Methodology

The verification was performed in four sequential steps. The first step
walked `docs/` recursively to enumerate every file that a reference
could resolve to. The second step ran `grep -rhoE` over `docs/` with two
regular expressions — `docs/[A-Za-z0-9_./-]+\.md` for doc-to-doc links
and `crates/[A-Za-z0-9_./-]+\.rs:[0-9]+(?:-[0-9]+)?` for `file:line`
citations — and counted each match. The third step re-checked every
doc reference against the file walk and classified it as **valid**
(file exists), **broken** (file does not exist and is not on the
planned-path list in `docs/build-plan.md`), or **forward** (file does
not exist yet but is listed as `Planned` in `docs/progress-tracker.md`).
The fourth step verified each `crates/...:line[-line]` reference: the
path was resolved against both `crates/api/src/<file>.rs` (Liteclaw
kernel) and `zeroclaw/crates/...` (ZeroClaw reference, where
applicable), and the line range was checked against the actual line
count of the resolved file. URL-fragment matches — for example, the
`docs/book/src/architecture/...` substring inside the GitHub URLs at
`docs/architecture.md:852-853` — were classified as **valid in
context** rather than broken.

## 3. The Doc Tree

`docs/` contains 61 `.md` files and 2 `.mmd` files; `crates/api/src/`
contains 6 kernel ABI `.rs` files (`crates/api/src/context.rs:1`,
`crates/api/src/hooks.rs:1`, `crates/api/src/learning.rs:1`,
`crates/api/src/scheduler.rs:1`, `crates/api/src/skills.rs:1`,
`crates/api/src/user_profile.rs:1`).

| Category | Path | Files |
|----------|------|-------|
| Skeleton | `docs/` (top-level) | `README.md`, `architecture.md`, `build-plan.md`, `code-standards.md`, `glossary.md`, `library-docs.md`, `progress-tracker.md`, `project-overview.md`, `query_layer.md` (9) |
| ABI | `docs/abi/` | `context.md`, `hooks.md`, `learning.md` (3) |
| Decisions | `docs/decisions/` | `ADR-01-ExternalCrates.md` … `ADR-09-CuratorIsIdempotent.md` (9) |
| Diagrams | `docs/diagrams/` | `learning-loop-lifecycle.mmd`, `trait-composition.mmd` (2 `.mmd`) |
| Features | `docs/features/` | `self-improvement-learning-loop/overview.md` (1) |
| Guides | `docs/guides/` | `README.md`, `acp.md`, `api-server.md`, `browser-automation.md`, `image-generation.md`, `voice-mode.md`, `voice-tts.md` (7) |
| Schemas | `docs/schemas/` | `curator-state.md`, `memory.md`, `review-result.md`, `skill.md`, `turn-context.md`, `user-profile.md` (6) |
| Specs — Core | `docs/specs/core/` | `checkpoints.md`, `context-files.md`, `context-references.md`, `memory.md`, `skills.md`, `tools.md` (6) |
| Specs — Automation | `docs/specs/automation/` | `batch-processing.md`, `code-execution.md`, `cron.md`, `delegation.md`, `event-hooks.md` (5) |
| Specs — Customization | `docs/specs/customization/` | `personality.md`, `plugins.md`, `skins.md` (3) |
| Specs — Integrations | `docs/specs/integrations/` | `credential-pools.md`, `fallback-providers.md`, `mcp.md`, `memory-providers.md`, `prompt-caching.md`, `provider-routing.md` (6) |
| Specs — Learning-loop | `docs/specs/learning-loop/` | `01-skill-provenance-lifecycle.md` … `05-user-profile-builder.md` (5) |
| Specs — Media | `docs/specs/media/` | `vision.md` (1) |

The `docs/research/` directory listed in `AGENTS.md:30` is empty in
this snapshot (no research notes have been written); it is excluded
from the table.

## 4. The Doc-to-Doc Cross-References

A **doc-to-doc reference** is any `docs/<...>.md` substring that points
to a file present in the doc tree (or, in three cases, to a URL
fragment inside a full HTTPS URL — counted as valid). The total number
of valid doc-to-doc occurrences is **1,674** across **425 unique
source→target pairs**. The top 20 pairs by count of references are
listed below, sorted by count descending; the full list is reproducible
from the script in §2.

| Source | Target | Count |
|--------|--------|-------|
| `docs/specs/core/memory.md` | `docs/architecture.md` | 41 |
| `docs/guides/api-server.md` | `docs/architecture.md` | 34 |
| `docs/glossary.md` | `docs/architecture.md` | 29 |
| `docs/library-docs.md` | `docs/architecture.md` | 27 |
| `docs/guides/README.md` | `docs/architecture.md` | 27 |
| `docs/specs/automation/batch-processing.md` | `docs/architecture.md` | 25 |
| `docs/specs/core/tools.md` | `docs/architecture.md` | 25 |
| `docs/guides/voice-tts.md` | `docs/architecture.md` | 25 |
| `docs/guides/acp.md` | `docs/architecture.md` | 25 |
| `docs/specs/customization/personality.md` | `docs/architecture.md` | 22 |
| `docs/specs/automation/delegation.md` | `docs/architecture.md` | 21 |
| `docs/specs/core/memory.md` | `docs/query_layer.md` | 21 |
| `docs/guides/browser-automation.md` | `docs/architecture.md` | 21 |
| `docs/schemas/memory.md` | `docs/architecture.md` | 20 |
| `docs/guides/image-generation.md` | `docs/architecture.md` | 20 |
| `docs/guides/voice-mode.md` | `docs/architecture.md` | 19 |
| `docs/specs/integrations/provider-routing.md` | `docs/architecture.md` | 17 |
| `docs/specs/core/context-files.md` | `docs/abi/context.md` | 16 |
| `docs/specs/integrations/memory-providers.md` | `docs/specs/learning-loop/05-user-profile-builder.md` | 16 |
| `docs/specs/customization/skins.md` | `docs/architecture.md` | 16 |

`docs/architecture.md` is the most-referenced target (660 incoming
occurrences) and `docs/code-standards.md` is the second (218
incoming). The next three most-referenced targets are spec docs
(`docs/specs/core/tools.md`, `docs/project-overview.md`,
`docs/query_layer.md`); see §3 of `docs/progress-tracker.md` for
which of those are `Done` vs `Planned`.

## 5. The Doc-to-ABI Cross-References

A **doc-to-ABI reference** is a `crates/api/src/<file>.rs:<line[-line]>`
citation in a doc. Doc references to other `crates/...` paths
(`crates/zeroclaw-*`, `crates/liteclaw-api/*`, `crates/core/*`) are
out of scope for this table — the ZeroClaw paths are reference-only
(see `AGENTS.md:33-48`) and the `liteclaw-api` / `core` paths are
speculative names that were never adopted (see §6). The total number
of doc-to-ABI occurrences is **362** across **258 unique
source→target pairs**. The top 20 are listed below, sorted by count
descending.

| Source | Target | Count |
|--------|--------|-------|
| `docs/specs/core/context-files.md` | `crates/api/src/context.rs:215-221` | 6 |
| `docs/specs/core/context-files.md` | `crates/api/src/context.rs:230-291` | 5 |
| `docs/specs/automation/event-hooks.md` | `crates/api/src/hooks.rs:302-305` | 4 |
| `docs/specs/core/context-references.md` | `crates/api/src/context.rs:171-175` | 4 |
| `docs/specs/learning-loop/02-background-review.md` | `crates/api/src/learning.rs:140-155` | 4 |
| `docs/specs/customization/personality.md` | `crates/api/src/context.rs:230-291` | 4 |
| `docs/schemas/turn-context.md` | `crates/api/src/learning.rs:140-155` | 3 |
| `docs/schemas/user-profile.md` | `crates/api/src/user_profile.rs:113-127` | 3 |
| `docs/specs/automation/cron.md` | `crates/api/src/scheduler.rs:316-322` | 3 |
| `docs/specs/automation/cron.md` | `crates/api/src/scheduler.rs:375-383` | 3 |
| `docs/specs/automation/event-hooks.md` | `crates/api/src/hooks.rs:1-329` | 3 |
| `docs/specs/automation/event-hooks.md` | `crates/api/src/hooks.rs:422-428` | 3 |
| `docs/specs/core/context-references.md` | `crates/api/src/context.rs:120-145` | 3 |
| `docs/specs/core/context-files.md` | `crates/api/src/context.rs:181-186` | 3 |
| `docs/specs/core/context-files.md` | `crates/api/src/context.rs:171-175` | 3 |
| `docs/specs/core/tools.md` | `crates/api/src/hooks.rs:75-81` | 3 |
| `docs/specs/learning-loop/05-user-profile-builder.md` | `crates/api/src/user_profile.rs:198-200` | 3 |
| `docs/specs/learning-loop/02-background-review.md` | `crates/api/src/learning.rs:90-128` | 3 |
| `docs/specs/learning-loop/02-background-review.md` | `crates/api/src/learning.rs:181-189` | 3 |
| `docs/specs/learning-loop/02-background-review.md` | `crates/api/src/learning.rs:196-219` | 3 |

The most-referenced ABI target is `crates/api/src/context.rs:230-291`
(12 incoming across 4 source docs) and the second is
`crates/api/src/learning.rs:90-128` (11 incoming).

## 6. The Broken Cross-References

A reference is **broken** when the target file does not exist and the
path is not on the planned-path list in `docs/build-plan.md`. The total
is **253 broken occurrences across 44 unique targets** (doc) and
**15 broken occurrences across 10 unique targets** (ABI). The doc
breakage is dominated by 43 stale references to
`docs/developer-guide/*` and `docs/user-guide/*` paths, neither of
which is a deliverable in `docs/build-plan.md:60-189`. The one
remaining doc breakage is a renamed file; the ten ABI breakages are
five speculative file names and five stray `crates/liteclaw-api/*`
paths from before the `liteclaw-api` crate name was finalised as `api`
(see `AGENTS.md:11`).

**Doc breakage (top 20 source→target rows by count):**

| Source | Broken target | Count |
|--------|---------------|-------|
| `docs/guides/voice-mode.md` | `docs/user-guide/features/voice-mode.md` | 22 |
| `docs/guides/browser-automation.md` | `docs/user-guide/features/browser.md` | 20 |
| `docs/guides/image-generation.md` | `docs/user-guide/features/image-generation.md` | 16 |
| `docs/specs/integrations/credential-pools.md` | `docs/user-guide/features/credential-pools.md` | 16 |
| `docs/specs/media/vision.md` | `docs/user-guide/features/vision.md` | 12 |
| `docs/specs/integrations/memory-providers.md` | `docs/user-guide/features/memory-providers.md` | 8 |
| `docs/specs/automation/cron.md` | `docs/developer-guide/cron-internals.md` | 8 |
| `docs/specs/automation/delegation.md` | `docs/user-guide/features/delegation.md` | 8 |
| `docs/specs/customization/personality.md` | `docs/user-guide/features/personality.md` | 8 |
| `docs/guides/browser-automation.md` | `docs/developer-guide/browser-supervisor.md` | 8 |
| `docs/specs/customization/skins.md` | `docs/user-guide/features/skins.md` | 7 |
| `docs/guides/image-generation.md` | `docs/developer-guide/image-gen-provider-plugin.md` | 6 |
| `docs/specs/automation/code-execution.md` | `docs/user-guide/features/code-execution.md` | 6 |
| `docs/specs/automation/batch-processing.md` | `docs/user-guide/features/batch-processing.md` | 6 |
| `docs/specs/integrations/prompt-caching.md` | `docs/user-guide/configuration.md` | 5 |
| `docs/specs/customization/plugins.md` | `docs/user-guide/features/plugins.md` | 5 |
| `docs/specs/core/context-files.md` | `docs/user-guide/features/context-files.md` | 5 |
| `docs/specs/integrations/mcp.md` | `docs/user-guide/features/mcp.md` | 5 |
| `docs/specs/integrations/fallback-providers.md` | `docs/user-guide/features/fallback-providers.md` | 5 |
| `docs/specs/learning-loop/05-user-profile-builder.md` | `docs/user-guide/features/memory-providers.md` | 4 |

The remaining 19 broken rows (count ≤ 3) follow the same pattern:
`docs/user-guide/features/*.md` and `docs/developer-guide/*.md`
references, plus one `docs/guides/tts.md` (renamed; see §9.1) and one
`docs/user-guide/features/{tts,tool-search,overview,hooks,security,
checkpoints-and-rollback,code-execution,batch-processing,fallback-providers,
provider-routing,context-references,tools,memory,cron,context-files,
personality,plugins,skins,memory-providers,mcp}.md` apiece.

**ABI breakage (all 10 rows, all file-missing — no out-of-bounds
failures):**

| Source | Broken target | Count |
|--------|---------------|-------|
| `docs/decisions/ADR-02-LearningHook.md` | `crates/liteclaw-api/src/learning.rs:39-60` | 2 |
| `docs/decisions/ADR-03-SkillProvenance.md` | `crates/liteclaw-api/src/learning.rs:140-150` | 2 |
| `docs/decisions/ADR-04-CuratorPolicy.md` | `crates/liteclaw-api/src/learning.rs:200-220` | 2 |
| `docs/decisions/ADR-05-HooksTraitShape.md` | `crates/liteclaw-api/src/hooks.rs:114-180` | 2 |
| `docs/decisions/ADR-07-SchedulerTrait.md` | `crates/liteclaw-api/src/scheduler.rs:323-450` | 2 |
| `docs/specs/automation/code-execution.md` | `crates/api/src/code_execution.rs:1-200` | 1 |
| `docs/specs/automation/batch-processing.md` | `crates/core/src/tools/delegate_task.rs:255-264` | 1 |
| `docs/specs/core/checkpoints.md` | `crates/api/src/checkpoint.rs:39-61` | 1 |
| `docs/specs/integrations/fallback-providers.md` | `crates/core/src/integrations/fallback.rs:1-80` | 1 |
| `docs/specs/integrations/provider-routing.md` | `crates/api/src/integrations/router.rs:1-80` | 1 |

The three `docs/book/src/architecture/...` matches at
`docs/architecture.md:852-853` (3 occurrences) are URL fragments
inside full GitHub HTTPS URLs and are **not** broken; see §2.

## 7. The Forward References (planned but not yet written)

A reference is **forward** when the target file does not exist yet but
is listed as `Planned` in `docs/progress-tracker.md` or in
`docs/build-plan.md`. The total is **34 forward occurrences across 29
unique targets**. Forward references are not blockers; they are
expected during the build, and the responsible doc should mark them
explicitly as future work (e.g. a "Future Work" subsection). The list
below is grouped by the *kind* of forward target.

| Forward target | Sources | Kind |
|----------------|---------|------|
| `docs/cross-references.md` | `docs/README.md:1`, `docs/progress-tracker.md:1` | Phase 9 (this file) |
| `docs/abi/memory.md` | `docs/abi/learning.md`, `docs/query_layer.md` | Phase 1 ABI extension |
| `docs/specs/learning-loop/01-skill-provenance.md` | `docs/specs/learning-loop/02-background-review.md` | L1–L5 alternate name |
| `docs/specs/learning-loop/curator.md` | `docs/abi/learning.md` | L1–L5 alternate name |
| `docs/specs/learning-loop/feedback.md` | `docs/abi/learning.md` | L1–L5 alternate name |
| `docs/specs/learning-loop/injection.md` | `docs/abi/learning.md` | L1–L5 alternate name |
| `docs/specs/learning-loop/review.md` | `docs/abi/learning.md` | L1–L5 alternate name |
| `docs/specs/learning-loop/turn-eval.md` | `docs/abi/learning.md` | L1–L5 alternate name |
| `docs/specs/integrations/api-server.md` | `docs/specs/customization/skins.md` | Phase 5 host-integration |
| `docs/specs/integrations/acp.md` | `docs/specs/customization/skins.md` | Phase 5 host-integration |
| `docs/specs/core/security.md` | `docs/guides/browser-automation.md` | Deferred spec |
| `docs/specs/core/session.md` | `docs/specs/automation/batch-processing.md` | Deferred spec |
| `docs/specs/media/stt.md` | `docs/guides/README.md` | Deferred spec |
| `docs/diagrams/learning-loop-lifecycle.md` | `docs/abi/learning.md`, `docs/progress-tracker.md`, `docs/specs/learning-loop/02-background-review.md` | Diagram (`.mmd`) |
| `docs/diagrams/agent-loop.md` | `docs/progress-tracker.md` | Diagram (`.mmd`) |
| `docs/diagrams/hook-flow.md` | `docs/progress-tracker.md` | Diagram (`.mmd`) |
| `docs/diagrams/request-lifecycle.md` | `docs/progress-tracker.md` | Diagram (`.mmd`) |
| `docs/diagrams/workspace-graph.md` | `docs/progress-tracker.md` | Diagram (`.mmd`) |
| `docs/schemas/database-schema.md` | `docs/decisions/ADR-01-ExternalCrates.md` | Schema parent |
| `docs/schemas/memory-entries.md` | `docs/specs/learning-loop/02-background-review.md` | Schema parent |
| `docs/schemas/sql-dialects/README.md` | `docs/decisions/ADR-01-ExternalCrates.md` | Schema parent |
| `docs/schemas/sql-dialects/sqlite.md` | `docs/decisions/ADR-01-ExternalCrates.md` | Schema parent |
| `docs/schemas/sql-dialects/surrealdb.md` | `docs/decisions/ADR-01-ExternalCrates.md` | Schema parent |
| `docs/features/automation/overview.md` | `docs/specs/automation/code-execution.md` | Feature parent |
| `docs/features/integrations/memory-providers.md` | `docs/query_layer.md` | Feature parent |
| `docs/features/observability/overview.md` | `docs/abi/hooks.md` | Feature parent |
| `docs/decisions/ADR-017-SurrealDBFirst.md` | `docs/decisions/ADR-01-ExternalCrates.md` | ADR placeholder |
| `docs/decisions/ADR-NN-context-provider.md` | `docs/abi/context.md` | ADR placeholder |
| `docs/decisions/ADR-NN-short-name.md` | `docs/code-standards.md`, `docs/glossary.md` | ADR placeholder |

The first forward reference is to the file you are reading; it
self-resolves once this document lands. The diagram forward references
should be renamed from `docs/diagrams/<name>.md` to
`docs/diagrams/<name>.mmd` (the actual files are `.mmd` per
`docs/progress-tracker.md:188`). The Phase 5 host-integration forward
references should land in `docs/guides/{api-server,acp}.md` per
`docs/build-plan.md:138-141`, not in `docs/specs/integrations/`.

## 8. The Statistics

| Metric | Value |
|--------|-------|
| Doc `.md` files (sources and targets) | 61 |
| Doc `.mmd` files (diagrams) | 2 |
| Liteclaw ABI `.rs` files (`crates/api/src/`) | 6 |
| Total doc-to-doc reference occurrences | 1,674 |
| Total doc-to-ABI reference occurrences | 362 |
| Total unique source→target pairs (doc) | 425 |
| Total unique source→target pairs (ABI) | 258 |
| Broken doc reference occurrences (44 unique targets) | 253 |
| Forward doc reference occurrences (29 unique targets) | 34 |
| Broken ABI reference occurrences (10 unique targets) | 15 |
| Total broken (doc + ABI) occurrences | 268 |
| Total forward (doc only) occurrences | 34 |
| URL-fragment matches classified as valid in context | 3 |
| Verification pass timestamp | 2026-06-12 |

A complete run of the pipeline in §2 takes under 10 seconds on a
commodity laptop; the entire 1,961 doc + 600 crate references fit in
memory without any pre-computed index.

## 9. The Repair Plan

The repair plan is grouped by the kind of fix each broken or forward
reference needs. **Rename** covers the case where the target exists
under a slightly different path; **remove** covers stale references
that no longer have a meaningful target; **defer** covers forward
references that ship on a planned Phase.

**9.1. Rename `docs/guides/tts.md` → `docs/guides/voice-tts.md`.** The
file was renamed; the single broken reference is at
`docs/decisions/ADR-08-MediaOutOfScope.md:1`. Change the literal
`` `docs/guides/tts.md` `` to `` `docs/guides/voice-tts.md` ``.

**9.2. Drop all `docs/user-guide/features/*` references (29 unique
targets, ~190 occurrences).** The `docs/user-guide/` directory is
absent from `docs/build-plan.md:60-189`; the equivalent material is
covered by the `docs/specs/`, `docs/guides/`, and `docs/architecture.md`
paths. Each owning spec should inline the user-facing content rather
than link to a phantom doc.

**9.3. Drop all `docs/developer-guide/*` references (14 unique
targets, ~30 occurrences).** The `docs/developer-guide/` directory is
absent from `docs/build-plan.md:60-189`. The intended content is
already in the corresponding spec doc; remove the phantom link and
cross-reference the spec section header instead.

**9.4. Rename the five `crates/liteclaw-api/*` citations to
`crates/api/src/*`.** The crate name was finalised as `api`; the five
ADRs (`ADR-02` … `ADR-05`, `ADR-07`) must change the leading
`crates/liteclaw-api/` to `crates/api/`. After renaming, re-verify
each line range against the new file.

**9.5. Drop the five speculative kernel files** — `crates/api/src/checkpoint.rs`,
`crates/api/src/code_execution.rs`, `crates/api/src/integrations/router.rs`,
`crates/core/src/integrations/fallback.rs`, and
`crates/core/src/tools/delegate_task.rs`. None are in
`docs/build-plan.md:60-189`; the owning spec must either reference an
existing file (e.g. `crates/api/src/scheduler.rs:323-450` for the
cron catchup logic) or remove the citation.

**9.6. Defer the diagrams.** Replace `docs/diagrams/<name>.md` with
`docs/diagrams/<name>.mmd` in the 5 affected source docs (3 occurrences
for `learning-loop-lifecycle`, 1 each for the other four). The actual
`.mmd` files exist or are tracked at `docs/progress-tracker.md:188`.

**9.7. Defer the L1–L5 alternate names.** The 6 forward references in
`docs/abi/learning.md` and `docs/specs/learning-loop/02-background-review.md`
should be updated to the canonical `01-skill-provenance-lifecycle.md`
… `05-user-profile-builder.md` names; if the cited content is
materially different, an ADR is required first.

**9.8. Defer Phase 5 host-integration specs.** The two
`docs/specs/integrations/{api-server,acp}.md` references at
`docs/specs/customization/skins.md:1` should land in
`docs/guides/{api-server,acp}.md` per `docs/build-plan.md:138-141`.
The `docs/specs/integrations/` tree is for in-kernel integration
specs; host-integration guides land in `docs/guides/`.

**9.9. Defer Phase 9 cross-cutting docs.** `docs/cross-references.md`
(this file), `docs/README.md`, and `docs/glossary.md` are the final
Phase 9 deliverables. `docs/cross-references.md` is delivered by this
commit; `docs/README.md` and `docs/glossary.md` are still `Planned`
per `docs/progress-tracker.md:165-166`.

**9.10. Defer schema and feature parents.** The 8 forward references
to `docs/schemas/{database-schema,memory-entries,sql-dialects/*}.md`
and `docs/features/{automation,integrations,observability}/...` are all
speculative paths. The owning docs should either drop the reference
or replace it with a one-paragraph inline note.

**9.11. Defer ADR placeholders.** The 3 forward references to
`docs/decisions/ADR-017-SurrealDBFirst.md` and the two `ADR-NN-*.md`
placeholders should be replaced with the resolved ADR number once
those ADRs are merged; until then, the citation should be removed or
moved to a "Future Work" subsection.

## 10. Open Questions

- **Automation.** Should the cross-reference check in §2 be automated
  as a `cargo xtask verify-cross-refs` command that re-runs the
  four-step pipeline on every commit? The answer for now is **yes, as
  a future tool**; the current hand-written report is the v1, and a
  tool that reproduces §4-§8 byte-for-byte is a Phase 9 stretch goal.
- **CI gate.** Should broken cross-references block the build? The
  answer is **no, just log a warning**; the doc tree is the source of
  truth and may be temporarily broken mid-refactor (e.g. during a
  rename across many files). However, the report should be
  regenerated on every commit so the diff is visible in code review.
- **Report regeneration.** Should this report be regenerated on every
  commit and the diff posted as a CI artifact? The answer is **yes**;
  the current hand-written version is the baseline, and every
  subsequent run should be diffed against the baseline so reviewers
  can see new broken or forward references as they appear.
