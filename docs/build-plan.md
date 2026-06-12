# Liteclaw — Build Plan

> **Reading position**: 4 of 10. See `docs/project-overview.md` §12.
> Every spec lands **before** any code. Phase exit criteria are binary
> gates; "almost done" is not a status.

## 1. Purpose

This is the multi-phase plan for turning the Liteclaw vision
(`docs/project-overview.md` §1-3) and architecture (`docs/architecture.md` §1-3)
into a fully-specified, reviewed, and approved set of traits, defaults,
specs, ADRs, schemas, and guides. The plan defines the order in which
documentation lands and, only after every spec is reviewed and approved
by a second pair of eyes, the order in which code lands. Phase exit
criteria are binary gates: a phase is **Not Started**, **In Progress**,
**Ready for Review**, **Approved**, or **Implemented**
(`docs/progress-tracker.md`). "Almost done" is rejected.

## 2. Source of Truth

Every phase cites the `file:line` ranges that informed it.

| Source | Path | Used for |
|--------|------|----------|
| Vision, boundaries, reading order, style | `docs/project-overview.md:6-118,206-268` | Scope of every phase; doc cross-references |
| Workspace layout, kernel ABI, runtime, defaults, object-safety rule | `docs/architecture.md:25-113,115-280,282-691,792-807` | Phase 1 trait surface; Phase 3-4 runtime integration |
| Type-safety, reference codebase, TDD testing | `AGENTS.md:25-66` | Phase 1+ exit criteria (no `unwrap`, object-safety tests, tests alongside impl) |
| Feature inventory | `hermes-agent/website/docs/user-guide/features/overview.md:15-51` | §4 matrix: 32 features |
| ADR format | `docs/decisions/ADR-01-ExternalCrates.md:1-21` | §5 ADR template |
| Hermes curator, cron, delegation, skills, plugins | `hermes-agent/AGENTS.md` (Curator, Cron, Delegation, Skills, Plugins sections) | Phase 2 L3 spec; Phase 4 cron/delegation; Phase 7 plugins defer rationale |

## 3. The 9 Phases

### Phase 0 — Skeleton docs

- **Goal**: complete the 6 top-level docs that scaffold everything else.
- **Deliverables**: `docs/project-overview.md`, `docs/code-standards.md`,
  `docs/library-docs.md`, `docs/build-plan.md` (this doc),
  `docs/progress-tracker.md`, `docs/query_layer.md` (rewrite, aligned
  with the `Memory` trait at `docs/architecture.md:250-280`).
- **Dependencies**: none.
- **Exit criteria**: every skeleton doc is authored (no stubs, no "TBD");
  the 6 docs cross-reference each other consistently; `docs/query_layer.md`
  matches the `Memory` trait surface exactly; `docs/progress-tracker.md`
  enumerates every spec, ADR, and trait with a status from §1.
- **Risk**: the 6 docs drift apart. Mitigation:
  `docs/progress-tracker.md` is the single source of "what exists" and
  is updated at every phase exit.

### Phase 0.5 — AGENTS.md update

- **Goal**: add a Documentation section to `AGENTS.md` listing the 6
  skeleton docs in reading order.
- **Deliverables**: `AGENTS.md` (new "Documentation" section mirroring
  `docs/project-overview.md:222-268`).
- **Dependencies**: Phase 0.
- **Exit criteria**: every doc file is referenced by absolute path;
  reading order matches `docs/project-overview.md:222-268` byte-for-byte;
  no existing rule in `AGENTS.md` is removed or weakened.
- **Risk**: an AI agent skips the new section. Mitigation: short
  (≤ 12 lines) and the first non-heading content in the file.

### Phase 1 — Cross-cutting kernel ABI

- **Goal**: define the new trait surface for the learning loop, hooks,
  context, scheduler, skills, and user profile. The ABI every later
  phase plugs into.
- **Deliverables**:
  - `crates/api/src/learning.rs` — `LearningHook`, `TurnContext`,
    `SkillProvenance`, `SkillState`, `SkillEntry`, `NudgeConfig`,
    `ConsolidationConfig`, `LearningConfig`, `ReviewType`
  - `crates/api/src/{skills,context,scheduler,hooks,user_profile}.rs` —
    `Skill`/`SkillStore`, `ContextProvider`, `Scheduler`,
    `HookHandler`/`HookRunner`, `UserProfile`
  - `docs/abi/{learning,hooks,context}.md`; ADRs ADR-02-ADR-09
  - `docs/diagrams/learning-loop-lifecycle.mmd`
- **Dependencies**: Phase 0 + Phase 0.5.
- **Exit criteria**: every trait has a `let _: Box<dyn Trait>;`
  compile-time test (`docs/architecture.md:792-807`); every method has
  a doc comment with a usage example (`AGENTS.md:25-32`,
  `docs/code-standards.md`); every claim in `docs/abi/*.md` cites a
  `file:line` source; every spec has a "Liteclaw Adaptation" section
  naming the ZeroClaw/Hermes pattern it strips or preserves
  (`AGENTS.md:33-48`); the lifecycle diagram is end-to-end readable.
- **Risk**: ABI churn forcing trait re-designs. See §6 row 2.

### Phase 2 — Self-Improvement Learning Loop (5 sub-mechanisms)

- **Goal**: full low-level spec for the 5 sub-mechanisms, grounded in
  the Hermes curator and skill-lifecycle patterns
  (`hermes-agent/AGENTS.md`, Curator + Skills sections).
- **Deliverables**: `docs/features/self-improvement-learning-loop/overview.md`
  plus `docs/specs/learning-loop/{01-skill-provenance-lifecycle,
  02-background-review, 03-skill-curator, 04-session-search,
  05-user-profile-builder}.md` (L1-L5).
- **Dependencies**: Phase 1 (`LearningHook`, `SkillStore`, `UserProfile`).
- **Exit criteria**: each spec has all 11 sections (Purpose, Source of
  Truth, Kernel ABI Surface, Execution Flow, State Machine, Error Paths,
  Concrete Examples, Cross-References, Liteclaw Adaptation, Test
  Strategy, Open Questions). A spec missing any section is **Not
  Started** even if the others are full.- **Risk**: spec drift between Liteclaw and Hermes. See §6 row 1.

### Phase 3 — Core (6 features)

- **Goal**: full low-level spec for Tools, Skills, Memory, Context Files,
  Context References, Checkpoints. The features every Liteclaw consumer
  touches.
- **Deliverables**: `docs/specs/core/{tools,skills,memory,context-files,context-references,checkpoints}.md`.
- **Dependencies**: Phase 1 (`SkillStore`, `ContextProvider`).
- **Exit criteria**: same 11-section structure as Phase 2.

### Phase 4 — Automation (5 features)

- **Goal**: spec for cron, subagent delegation, code execution, event
  hooks, batch processing. Cron and delegation are the most loaded
  (`hermes-agent/AGENTS.md`, Cron + Delegation).
- **Deliverables**: `docs/specs/automation/{cron,delegation,code-execution,event-hooks,batch-processing}.md`.
- **Dependencies**: Phase 1 (`Scheduler`); Phase 3 (tools, hooks).
- **Exit criteria**: same 11-section structure; the `Scheduler` trait from
  Phase 1 is referenced by name; the Liteclaw Adaptation section names
  the Hermes hard-interrupt + catchup window rules.

### Phase 5 — Integrations (8 features)
- **Goal**: spec for MCP, provider routing, fallback providers, credential
  pools, prompt caching, memory providers, plus two host-integration
  guides (API server, ACP).
- **Deliverables**: `docs/specs/integrations/{mcp,provider-routing,fallback-providers,credential-pools,prompt-caching,memory-providers}.md`
  plus `docs/guides/{api-server,acp}.md` (host integration).
- **Dependencies**: Phase 1 (`Provider`, `Memory`); Phase 3 (memory spec).
- **Exit criteria**: same 11-section structure; the prompt-caching spec
  includes a "Cache Invariants" subsection naming which rules from
  `hermes-agent/AGENTS.md` "Prompt Caching Must Not Break" Liteclaw
  preserves vs. which do not apply (Liteclaw has no long-lived
  conversation; the host's session management owns cache keying).
### Phase 6 — Media & Web (5 features)

- **Goal**: spec for vision (the only in-kernel feature) and
  host-integration guides for voice mode, browser automation, image
  generation, voice/TTS.
- **Deliverables**: `docs/specs/media/vision.md` (in-kernel: the
  `Provider` capability flag at `docs/architecture.md:171`) plus
  `docs/guides/{voice-mode,browser-automation,image-generation,voice-tts}.md`.- **Dependencies**: Phase 1 (`Provider`); Phase 5 (provider routing,
  fallback providers).
- **Exit criteria**: 11-section structure for the vision spec; the four
  host-integration guides follow the §7 template.

### Phase 7 — Customization (3 features)

- **Goal**: spec for personality/SOUL.md, plus defer-stubs for skins and
  plugins with a written rationale.
- **Deliverables**: `docs/specs/customization/personality.md` (full spec);
  `docs/specs/customization/skins.md` (defer-stub, rationale
  `docs/architecture.md:833-845`); `docs/specs/customization/plugins.md`
  (defer-stub, rationale `docs/project-overview.md:135-137` non-goal #6).
- **Dependencies**: Phase 1 (system-prompt assembly, hooks).
- **Exit criteria**: personality spec is full (11 sections). Defer-stubs
  include a "Why Deferred" section, a "Liteclaw Boundary" paragraph,
  and a "Future Trigger" sentence naming the consumer demand that would
  reopen the defer.

### Phase 8 — Guides consolidation

- **Goal**: index every host-integration guide produced in Phases 5-6.
- **Deliverables**: `docs/guides/README.md` (updated index).
- **Dependencies**: Phases 5, 6, 7.
- **Exit criteria**: every guide from any prior phase is linked from
  `docs/guides/README.md` with a one-line summary; no dangling
  references; cross-links to the relevant kernel spec exist.

### Phase 9 — Schemas + final pass

- **Goal**: cross-cutting schemas plus sub-mechanism sequence diagrams.
- **Deliverables**: `docs/schemas/{memory,skill,turn-context,review-result,curator-state,user-profile}.md`
  plus `docs/diagrams/` (one sequence diagram per L1-L5 sub-mechanism,
  plus one per automation feature).
- **Dependencies**: Phases 1-8.
- **Exit criteria**: every schema doc and every diagram is referenced
  by at least one spec from Phases 2-7; `docs/progress-tracker.md`
  lists every artifact as **Approved**.

## 4. Feature Matrix

| # | Feature | Category | Status | Phase |
|---|---------|----------|--------|-------|
| 1 | Tools & Toolsets | Core | Planned | 3 |
| 2 | Skills System | Core | Planned | 3 |
| 3 | Persistent Memory | Core | Planned | 3 |
| 4 | Context Files | Core | Planned | 3 |
| 5 | Context References | Core | Planned | 3 |
| 6 | Checkpoints | Core | Planned | 3 |
| 7 | Scheduled Tasks (Cron) | Automation | Planned | 4 |
| 8 | Subagent Delegation | Automation | Planned | 4 |
| 9 | Code Execution | Automation | Planned | 4 |
| 10 | Event Hooks | Automation | Planned | 4 |
| 11 | Batch Processing | Automation | Planned | 4 |
| 12 | Voice Mode | Media & Web | Planned | 6 |
| 13 | Browser Automation | Media & Web | Planned | 6 |
| 14 | Vision & Image Paste | Media & Web | Planned | 6 |
| 15 | Image Generation | Media & Web | Planned | 6 |
| 16 | Voice & TTS | Media & Web | Planned | 6 |
| 17 | MCP Integration | Integrations | Planned | 5 |
| 18 | Provider Routing | Integrations | Planned | 5 |
| 19 | Fallback Providers | Integrations | Planned | 5 |
| 20 | Credential Pools | Integrations | Planned | 5 |
| 21 | Prompt Caching | Integrations | Planned | 5 |
| 22 | Memory Providers | Integrations | Planned | 5 |
| 23 | API Server | Integrations | Planned | 5 |
| 24 | IDE Integration (ACP) | Integrations | Planned | 5 |
| 25 | Personality & SOUL.md | Customization | Planned | 7 |
| 26 | Skins & Themes | Customization | Planned (defer-stub) | 7 |
| 27 | Plugins | Customization | Planned (defer-stub) | 7 |
| 28 | Skill Provenance & Lifecycle | Learning Loop | Planned | 2 |
| 29 | Background Review | Learning Loop | Planned | 2 |
| 30 | Skill Curator | Learning Loop | Planned | 2 |
| 31 | Session Search | Learning Loop | Planned | 2 |
| 32 | User Profile Builder | Learning Loop | Planned | 2 |

Status legend: `Planned` = not yet authored; `In Progress` = draft in
review; `Done` = spec authored, reviewed, approved, and the artifact
listed in `docs/progress-tracker.md` as **Approved**. All 32 features
are `Planned` in this version of the plan; none are `Done` until Phase 9
exits.

## 5. Per-Phase ADR Triggers

| Phase | ADR | Topic |
|-------|-----|-------|
| 0 | — | ADR-01 already exists: external-crate selection |
| 0.5 | — | Doc-naming convention is captured in `docs/project-overview.md` |
| 1 | ADR-02 | Object-safety verification pattern (`docs/architecture.md:792-807`) |
| 1 | ADR-03 | Hook semantics (sync vs async, error propagation, ordering) |
| 1 | ADR-04 | `LearningHook` composition model (stack vs chain vs priority) |
| 1 | ADR-05 | `ContextProvider` invalidation rules (when does the host reload?) |
| 1 | ADR-06 | `Scheduler` tick ownership (host-driven vs kernel-driven) |
| 1 | ADR-07 | `SkillStore` storage backend (file tree vs SQLite) |
| 1 | ADR-08 | `UserProfile` privacy posture (what is captured, what is not) |
| 1 | ADR-09 | Trait naming convention (`Foo` trait + `FooConfig` struct) |
| 2 | ADR-10 | Curator archive format and rollback semantics |
| 2 | ADR-11 | Session-search index (FTS5 vs simple substring) |
| 3 | ADR-12 | Checkpoint storage model (SQLite vs file tree) |
| 4 | ADR-13 | Cron hard-interrupt window (Hermes: 3 min) |
| 4 | ADR-14 | Delegation spawn-depth + concurrency caps |
| 5 | ADR-16 | MCP transport selection (stdio vs HTTP, per-server) |
| 5 | ADR-17 | Prompt-caching keying (per-conversation prefix) |
| 7 | ADR-18 | Personality frontmatter schema (`agentskills.io` compatible?) |

ADRs are written **before** the corresponding code lands. A phase is not
**Approved** until every ADR in that phase's row has been merged.

---

## 6. Risk Register

| # | Risk | Impact | Mitigation |
|---|------|--------|------------|
| 1 | Spec drift between Liteclaw and Hermes | High | Every spec includes a "Source of Truth" section with `file:line` citations into `hermes-agent/`; reviewer spot-checks 3 citations per spec |
| 2 | ABI churn forcing trait re-designs | High | Phase 1 is the only phase that introduces new traits; later phases that need a new method on an existing trait must justify it in an ADR; breakage of an approved Phase 1 trait requires ADR amendment + spec re-review |
| 3 | FTS5 in SQLite feature-gate conflicts | Medium | `SqliteMemory` is feature-gated (`docs/architecture.md:646-691`); FTS5 is a future extension, not v1; a later spec that needs FTS5 must add a new cargo feature and update `docs/architecture.md` |
| 4 | Test suite grows faster than features | Medium | Each spec's "Test Strategy" section names scenarios but tests are not written or executed until the corresponding code phase begins |
| 5 | Host-integration patterns diverging across platforms | Medium | `docs/guides/README.md` (Phase 8) is the single index; every guide follows the 6-section template (When to Use, Consumer Responsibilities, Embedding Sketch, Failure Modes, References, Test Strategy) |

## 7. Definition of Done

A feature is **Done** when **all** of the following hold:

1. **Spec authored** — `docs/specs/<area>/<feature>.md` (or
   `docs/abi/<trait>.md` for Phase 1) exists with all 11 sections.
2. **ADR authored** — every architectural decision is captured in a
   numbered ADR, following `docs/decisions/ADR-01-ExternalCrates.md:1-21`.
3. **Test strategy documented** — the "Test Strategy" section names
   scenarios (round-trip serialization, error propagation, trait-object
   dispatch, iteration-cap enforcement, category filtering) per
   `AGENTS.md:49-66`. Tests are not required in the doc phase.
4. **Cross-references resolve** — every link to another doc, ADR, or
   schema resolves to an existing file at the expected `file:line`
   target. Broken links are blockers.
5. **Reviewed by a second pair of eyes** — a non-author signs off in
   `docs/progress-tracker.md`. The reviewer checks: (a) every
   `file:line` citation resolves, (b) every section is present, (c) the
   Liteclaw Adaptation section names what was stripped from the
   upstream pattern, (d) at least one "Open Question" is raised if the
   spec is incomplete.
6. **Listed as Approved** in `docs/progress-tracker.md`.

For host-integration guides (Phases 5-6), "Test Strategy" is replaced by
"Host Consumer Responsibilities" naming what the host application must
supply.

## 8. Out of Scope

Explicitly **not** part of the Liteclaw kernel ABI; deferred to a future
workstream or to the host application (`docs/project-overview.md:122-137`
non-goals):

- **WASM plugin system** — `docs/project-overview.md:135-137`,
  `AGENTS.md:33-48`. A future workstream may add a `liteclaw-plugin`
  companion crate if consumer demand materializes.
- **Voice/TTS, browser automation, image generation as Liteclaw features**
  — host concerns (`docs/project-overview.md:78`, non-goal #7).
- **Skin/theme system** — host UI concern. Liteclaw emits no CLI output
  beyond the `tracing` subscriber the host wires up. The Phase 7 skins
  defer-stub is a placeholder; no Liteclaw code lands.
- **Daemon, CLI, deployment** — host concern. The default `CliChannel`
  (`docs/architecture.md:581-588`) is a reference consumer, not a
  Liteclaw product.

## 9. Cadence

Each phase is one or more **sessions**. A session is two passes:

1. **Research pass** — read every cited source end-to-end; update
   `docs/progress-tracker.md` to reflect what was learned.
2. **Write pass** — author the phase's deliverables in a single commit
   (or a small set if the phase is large, e.g. Phase 2's 5 sub-mechanism
   specs).

No code is written in any phase. Code only lands after **every** spec
is **Approved** in `docs/progress-tracker.md` and the user explicitly
approves moving to implementation. Phases are sequential; no phase begins
until the prior phase's exit criteria are met and a second pair of eyes
has signed off. Calendar duration is intentionally unspecified — a phase
is gated on review, not on a date.
## 10. Cross-References

- `docs/project-overview.md:222-268` — reading order.
- `docs/architecture.md` — system map; Phase 1 ABI extends it.
- `docs/code-standards.md` — engineering rules; the "Liteclaw Adaptation"
  section in every spec follows its citation rules.
- `docs/progress-tracker.md` — live status, updated at every phase exit.
- `docs/decisions/ADR-01-ExternalCrates.md:1-21` — ADR template that
  ADR-02 through ADR-18 follow.
- `AGENTS.md:25-66` — workspace rules (type safety, reference codebase,
  testing).
- `hermes-agent/AGENTS.md` — Hermes-side reference for curator, cron,
  delegation, skills, plugins; "Liteclaw Adaptation" sections contrast
  against these.

## 11. Open Questions

- **L4 session-search index backend** — `SessionSearch` (Phase 2) must
  decide FTS5 (requires the `sqlite` feature from
  `docs/architecture.md:715-731`) vs. simple substring. Affects Phase 1's
  `SkillStore` trait design; flagged for ADR-07.
- **Prompt-caching spec scope** — Hermes caches per-conversation prefixes;
  Liteclaw has no long-lived conversation, so the spec must define
  whether the host or the kernel owns the cache key. Deferred to
  Phase 5 ADR-17.
- **Checkpoint rollback model** — Phase 3 must decide between
  content-addressed snapshots (git-style) and full tree copies. No
  upstream Hermes pattern to mirror; flagged for spec review.