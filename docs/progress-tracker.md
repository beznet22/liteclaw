# Liteclaw: Progress Tracker

> **Last updated**: 2026-06-12
> **Current phase**: Phase 0 (skeleton docs)
> **Status vocabulary**: `Planned` | `In Progress` | `Done` | `Deferred`

---

## 1. Purpose

This document is the live status dashboard for every spec, ADR, ABI trait,
schema, and diagram in the Liteclaw project. It tracks work items across
all nine phases of the build plan and surfaces a single observable status
per item. Every commit that lands a spec, ADR, schema, or diagram updates
this file. Status values: `Planned` (in scope, not started), `In Progress`
(research or writing underway), `Done` (reviewed and merged), `Deferred`
(out of scope for the current version).

---

## 2. Source of Truth

- `docs/build-plan.md`: the phase structure
- `docs/architecture.md`: the trait surface being tracked
- `docs/project-overview.md`: the doc tree structure

---

## 3. Phase Status

### Phase 0: Skeleton docs (7/7 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | Project overview | `docs/project-overview.md` | Done |
| 2 | Architecture | `docs/architecture.md` | Done |
| 3 | Library docs | `docs/library-docs.md` | Done |
| 4 | Build plan | `docs/build-plan.md` | Done |
| 5 | Code standards | `docs/code-standards.md` | Done |
| 6 | Progress tracker | `docs/progress-tracker.md` | Done |
| 7 | Query layer | `docs/query_layer.md` | Done |

Source: `docs/build-plan.md` §0.
### Phase 0.5: `AGENTS.md` update (1/1 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | `AGENTS.md` workspace rules | `AGENTS.md` | Done |
### Phase 1: Cross-cutting kernel ABI (18/19 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | `LearningHook` + types trait file | `crates/api/src/learning.rs` | Done |
| 2 | `Skill` + `SkillStore` trait file | `crates/api/src/skills.rs` | Done |
| 3 | `ContextProvider` trait file | `crates/api/src/context.rs` | Done |
| 4 | `Scheduler` trait file | `crates/api/src/scheduler.rs` | Done |
| 5 | `HookHandler` + `HookRunner` trait file | `crates/api/src/hooks.rs` | Done |
| 6 | `UserProfile` trait file | `crates/api/src/user_profile.rs` | Done |
| 7 | ABI doc: learning | `docs/abi/learning.md` | Done |
| 8 | ABI doc: hooks | `docs/abi/hooks.md` | Done |
| 9 | ABI doc: context | `docs/abi/context.md` | Done |
| 10 | ADR-02: LearningHook | `docs/decisions/ADR-02-LearningHook.md` | Done |
| 11 | ADR-03: SkillProvenance | `docs/decisions/ADR-03-SkillProvenance.md` | Done |
| 12 | ADR-04: CuratorPolicy | `docs/decisions/ADR-04-CuratorPolicy.md` | Done |
| 13 | ADR-05: HooksTraitShape | `docs/decisions/ADR-05-HooksTraitShape.md` | Done |
| 14 | ADR-06: SessionSearchIndex | `docs/decisions/ADR-06-SessionSearchIndex.md` | Done |
| 15 | ADR-07: SchedulerTrait | `docs/decisions/ADR-07-SchedulerTrait.md` | Done |
| 16 | ADR-08: MediaOutOfScope | `docs/decisions/ADR-08-MediaOutOfScope.md` | Done |
| 17 | ADR-09: CuratorIsIdempotent | `docs/decisions/ADR-09-CuratorIsIdempotent.md` | Done |
| 18 | Learning-loop-lifecycle diagram | `docs/diagrams/learning-loop-lifecycle.mmd` | Done |
| 19 | `Memory` trait extension (`search_sessions`) | `crates/api/src/memory.rs` | Planned |

Source: `docs/architecture.md:117`. `crates/api/src/memory.rs` is the existing `Memory` trait; Phase 1 only added an optional `search_sessions` method per `ADR-06`. Implementation deferred to Phase 2 (L4 session search).
### Phase 2: Self-Improvement Learning Loop (6/6 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | Learning-loop overview | `docs/features/self-improvement-learning-loop/overview.md` | Done |
| 2 | L1 Skill provenance & lifecycle | `docs/specs/learning-loop/01-skill-provenance-lifecycle.md` | Done |
| 3 | L2 Background review | `docs/specs/learning-loop/02-background-review.md` | Done |
| 4 | L3 Skill curator | `docs/specs/learning-loop/03-skill-curator.md` | Done |
| 5 | L4 Session search | `docs/specs/learning-loop/04-session-search.md` | Done |
| 6 | L5 User profile builder | `docs/specs/learning-loop/05-user-profile-builder.md` | Done |
### Phase 3: Core (0/6 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | Tools & toolsets | `docs/specs/core/tools.md` | Done |
| 2 | Skills system | `docs/specs/core/skills.md` | Done |
| 3 | Persistent memory | `docs/specs/core/memory.md` | Done |
| 4 | Context files | `docs/specs/core/context-files.md` | Done |
| 5 | Context references | `docs/specs/core/context-references.md` | Done |
| 6 | Checkpoints & rollback | `docs/specs/core/checkpoints.md` | Done |
### Phase 4: Automation (5/5 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | Scheduled tasks (cron) | `docs/specs/automation/cron.md` | Done |
| 2 | Subagent delegation | `docs/specs/automation/delegation.md` | Done |
| 3 | Code execution sandbox | `docs/specs/automation/code-execution.md` | Done |
| 4 | Event hooks | `docs/specs/automation/event-hooks.md` | Done |
| 5 | Batch processing | `docs/specs/automation/batch-processing.md` | Done |
### Phase 5: Integrations (8/8 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | MCP integration | `docs/specs/integrations/mcp.md` | Done |
| 2 | Provider routing | `docs/specs/integrations/provider-routing.md` | Done |
| 3 | Fallback providers | `docs/specs/integrations/fallback-providers.md` | Done |
| 4 | Credential pools | `docs/specs/integrations/credential-pools.md` | Done |
| 5 | Memory providers | `docs/specs/integrations/memory-providers.md` | Done |
| 6 | API server (host guide) | `docs/guides/api-server.md` | Done |
| 7 | IDE integration / ACP (host guide) | `docs/guides/acp.md` | Done |
| 8 | Prompt caching | `docs/specs/integrations/prompt-caching.md` | Done |
### Phase 6: Media & Web (5/5 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | Vision & image paste (in-kernel) | `docs/specs/media/vision.md` | Done |
| 2 | Voice mode (host guide) | `docs/guides/voice-mode.md` | Done |
| 3 | Browser automation (host guide) | `docs/guides/browser-automation.md` | Done |
| 4 | Image generation (host guide) | `docs/guides/image-generation.md` | Done |
| 5 | Voice & TTS (host guide) | `docs/guides/voice-tts.md` | Done |
### Phase 7: Customization (3/3 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | Personality & `SOUL.md` | `docs/specs/customization/personality.md` | Done |
| 2 | Skins & themes (defer stub) | `docs/specs/customization/skins.md` | Done |
| 3 | Plugins (defer stub) | `docs/specs/customization/plugins.md` | Done |
### Phase 8: Guides consolidation (1/1 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | Guide index | `docs/guides/README.md` | Done |

The existing `docs/guides/README.md:1` is a placeholder, not a consolidated index.
### Phase 9: Schemas + final pass (10/10 done)

| # | Item | Path | Status |
|---|------|------|--------|
| 1 | Memory schema doc | `docs/schemas/memory.md` | Done |
| 2 | Skill schema doc | `docs/schemas/skill.md` | Done |
| 3 | TurnContext schema doc | `docs/schemas/turn-context.md` | Done |
| 4 | ReviewResult schema doc | `docs/schemas/review-result.md` | Done |
| 5 | CuratorState schema doc | `docs/schemas/curator-state.md` | Done |
| 6 | UserProfile schema doc | `docs/schemas/user-profile.md` | Done |
| 7 | Trait-composition diagram | `docs/diagrams/trait-composition.mmd` | Done |
| 8 | Top-level doc index | `docs/README.md` | Done |
| 9 | Glossary | `docs/glossary.md` | Done |
| 10 | Cross-reference verification | `docs/cross-references.md` | Done |
---
## 4. Spec Docs (per feature)

All spec paths follow the `docs/specs/<feature>/<mechanism>.md` convention established in `docs/project-overview.md:244`. Every row is `Planned` because the `docs/specs/` tree is empty.
### Core (6 specs)

| Path | Title | Status | Phase | Reviewer |
|------|-------|--------|-------|----------|
| `docs/specs/core/tools.md` | Tools & toolsets | Done | 3 | unassigned |
| `docs/specs/core/skills.md` | Skills system | Done | 3 | unassigned |
| `docs/specs/core/memory.md` | Persistent memory | Done | 3 | unassigned |
| `docs/specs/core/context-files.md` | Context file discovery | Done | 3 | unassigned |
| `docs/specs/core/context-references.md` | `@`-reference expansion | Done | 3 | unassigned |
| `docs/specs/core/checkpoints.md` | Checkpoints & rollback | Done | 3 | unassigned |
### Automation (5 specs)

| Path | Title | Status | Phase | Reviewer |
|------|-------|--------|-------|----------|
| `docs/specs/automation/cron.md` | Scheduled tasks (cron) | Done | 4 | unassigned |
| `docs/specs/automation/delegation.md` | Subagent delegation | Done | 4 | unassigned |
| `docs/specs/automation/code-execution.md` | Code execution sandbox | Done | 4 | unassigned |
| `docs/specs/automation/event-hooks.md` | Event hooks | Done | 4 | unassigned |
| `docs/specs/automation/batch-processing.md` | Batch processing | Done | 4 | unassigned |
### Media & Web (1 in-kernel + 4 host guides)

| Path | Title | Status | Phase | Reviewer |
|------|-------|--------|-------|----------|
| `docs/specs/media/vision.md` | Vision & image paste (in-kernel) | Done | 6 | unassigned |
| `docs/guides/voice-mode.md` | Voice mode (host guide) | Done | 6 | unassigned |
| `docs/guides/browser-automation.md` | Browser automation (host guide) | Done | 6 | unassigned |
| `docs/guides/image-generation.md` | Image generation (host guide) | Done | 6 | unassigned |
| `docs/guides/voice-tts.md` | Voice & TTS (host guide) | Done | 6 | unassigned |
### Integrations (8 specs — 6 in-kernel + 2 host guides)

| Path | Title | Status | Phase | Reviewer |
|------|-------|--------|-------|----------|
| `docs/specs/integrations/mcp.md` | MCP integration | Done | 5 | unassigned |
| `docs/specs/integrations/provider-routing.md` | Provider routing | Done | 5 | unassigned |
| `docs/specs/integrations/fallback-providers.md` | Fallback providers | Done | 5 | unassigned |
| `docs/specs/integrations/credential-pools.md` | Credential pools | Done | 5 | unassigned |
| `docs/specs/integrations/memory-providers.md` | Memory providers | Done | 5 | unassigned |
| `docs/specs/integrations/prompt-caching.md` | Prompt caching | Done | 5 | unassigned |
| `docs/guides/api-server.md` | API server (host guide) | Done | 5 | unassigned |
| `docs/guides/acp.md` | IDE integration / ACP (host guide) | Done | 5 | unassigned |
### Customization (1 spec + 2 defer stubs)

| Path | Title | Status | Phase | Reviewer |
|------|-------|--------|-------|----------|
| `docs/specs/customization/personality.md` | Personality & `SOUL.md` | Done | 7 | unassigned |
| `docs/specs/customization/skins.md` | Skins & themes (defer stub) | Done | 7 | unassigned |
| `docs/specs/customization/plugins.md` | Plugins (defer stub) | Done | 7 | unassigned |
### Learning Loop (6 specs)

| Path | Title | Status | Phase | Reviewer |
|------|-------|--------|-------|----------|
| `docs/features/self-improvement-learning-loop/overview.md` | Learning loop overview (parent feature) | Done | 2 | unassigned |
| `docs/specs/learning-loop/01-skill-provenance-lifecycle.md` | L1 Skill provenance & lifecycle | Done | 2 | unassigned |
| `docs/specs/learning-loop/02-background-review.md` | L2 Background review | Done | 2 | unassigned |
| `docs/specs/learning-loop/03-skill-curator.md` | L3 Skill curator | Done | 2 | unassigned |
| `docs/specs/learning-loop/04-session-search.md` | L4 Session search | Done | 2 | unassigned |
| `docs/specs/learning-loop/05-user-profile-builder.md` | L5 User profile builder | Done | 2 | unassigned |

**Section total: 33 spec docs tracked, 6 Done (all of Phase 2).**

---
## 5. ABI Traits

The four existing traits are defined in prose in `docs/architecture.md` §3.1–3.4 and verified object-safe at `docs/architecture.md:800`. The seven new traits shipped in Phase 1; their trait files exist in `crates/api/src/`.

| Trait | Defined in | Status | Object-safe? | Default impl |
|-------|------------|--------|--------------|--------------|
| `Provider` | `docs/architecture.md:121` | Done | Yes | Yes (see `docs/architecture.md:147`) |
| `Channel` | `docs/architecture.md:193` | Done | Yes | Yes (5 of 10 methods, see `docs/architecture.md:198`) |
| `Tool` | `docs/architecture.md:226` | Done | Yes | Yes (`spec()`, see `docs/architecture.md:233`) |
| `Memory` | `docs/architecture.md:255` | Done | Yes | No (all methods required) |
| `LearningHook` | `crates/api/src/learning.rs` | Done | Yes | Yes (both methods, see `crates/api/src/learning.rs`) |
| `Skill` | `crates/api/src/skills.rs` | Done | Yes | No (all methods required) |
| `SkillStore` | `crates/api/src/skills.rs` | Done | Yes | No (all methods required) |
| `ContextProvider` | `crates/api/src/context.rs` | Done | Yes | Yes (3 of 4 methods, see `crates/api/src/context.rs`) |
| `Scheduler` | `crates/api/src/scheduler.rs` | Done | Yes | Yes (1 of 6 methods — `tick()`, see `crates/api/src/scheduler.rs`) |
| `HookHandler` | `crates/api/src/hooks.rs` | Done | Yes | Yes (all 14 hook methods, see `crates/api/src/hooks.rs`) |
| `HookRunner` | `crates/api/src/hooks.rs` | Done | n/a (struct) | n/a |
| `UserProfile` | `crates/api/src/user_profile.rs` | Done | Yes | Yes (all 3 methods, see `crates/api/src/user_profile.rs`) |

---
## 6. ADRs

| ADR # | Title | Status | Date | Subject |
|-------|-------|--------|------|---------|
| ADR-01 | External Crate Selection | Accepted | 2026-06-09 | External dependencies (`docs/decisions/ADR-01-ExternalCrates.md:1`) |
| ADR-02 | LearningHook | Accepted | 2026-06-12 | New `LearningHook` trait, not extending `Memory` (`docs/decisions/ADR-02-LearningHook.md`) |
| ADR-03 | SkillProvenance | Accepted | 2026-06-12 | 3-variant enum; `Bundled` derived at read time (`docs/decisions/ADR-03-SkillProvenance.md`) |
| ADR-04 | CuratorPolicy | Accepted | 2026-06-12 | Default `prune_builtins: true` + `PROTECTED_BUILTIN_SKILLS` (`docs/decisions/ADR-04-CuratorPolicy.md`) |
| ADR-05 | HooksTraitShape | Accepted | 2026-06-12 | 14-hook `HookHandler`, Liteclaw-flavored (`docs/decisions/ADR-05-HooksTraitShape.md`) |
| ADR-06 | SessionSearchIndex | Accepted | 2026-06-12 | New `messages_fts` virtual table (`docs/decisions/ADR-06-SessionSearchIndex.md`) |
| ADR-07 | SchedulerTrait | Accepted | 2026-06-12 | Host-driven `Scheduler`, not internal tokio task (`docs/decisions/ADR-07-SchedulerTrait.md`) |
| ADR-08 | MediaOutOfScope | Accepted | 2026-06-12 | Voice/TTS/ImageGen/Browser are host concerns (`docs/decisions/ADR-08-MediaOutOfScope.md`) |
| ADR-09 | CuratorIsIdempotent | Accepted | 2026-06-12 | Never delete, only archive (`docs/decisions/ADR-09-CuratorIsIdempotent.md`) |

**Anomaly**: `docs/decisions/ADR-01-ExternalCrates.md:1` carries the internal title "ADR-015" but the filename uses "ADR-01". The filename is the project's source of truth per `docs/project-overview.md:245`; the internal title is a historical artifact to be reconciled.
---
## 7. Schemas

| Schema | Path | Status | Source |
|--------|------|--------|--------|
| `Memory` | `docs/schemas/memory.md` | Done | `docs/architecture.md:255` |
| `Skill` | `docs/schemas/skill.md` | Done | Phase 1 (Skill trait) |
| `TurnContext` | `docs/schemas/turn-context.md` | Done | Phase 2 (learning loop) |
| `ReviewResult` | `docs/schemas/review-result.md` | Done | Phase 2 (background review) |
| `CuratorState` | `docs/schemas/curator-state.md` | Done | Phase 2 (curator pass) |
| `UserProfile` | `docs/schemas/user-profile.md` | Done | Phase 1 (UserProfile trait) |

**Progress: 6/6**

---
## 8. Diagrams

The `docs/diagrams/` directory is empty. All rows are `Planned`.

| Diagram | Path | Type | Status |
|---------|------|------|--------|
| Learning-loop-lifecycle | `docs/diagrams/learning-loop-lifecycle.md` | sequence | Planned |
| Request-lifecycle | `docs/diagrams/request-lifecycle.md` | sequence | Planned |
| Agent-loop sequence | `docs/diagrams/agent-loop.md` | sequence | Planned |
| Workspace dependency graph | `docs/diagrams/workspace-graph.md` | call-graph | Planned |
| Hook dispatch flow | `docs/diagrams/hook-flow.md` | state | Planned |

**Progress: 0/5**

**Note**: `docs/architecture.md:81` and `docs/architecture.md:367` embed Mermaid blocks directly. Those are not standalone files and are not tracked here; they remain in-place in the architecture doc.
---
## 9. Last Update + What's Next

| Field | Value |
|-------|-------|
| **Last updated** | 2026-06-12 |
| **Current phase** | Phase 2 (Self-Improvement Learning Loop) — complete |
| **Phase 0 progress** | 7/7 Done |
| **Phase 0.5 progress** | 1/1 Done |
| **Phase 1 progress** | 18/19 Done (Memory trait `search_sessions()` extension deferred; spec is in L4) |
| **Phase 2 progress** | 6/6 Done |
| **Phase 3 progress** | 6/6 Done |
| **Phase 4 progress** | 5/5 Done |
| **Phase 5 progress** | 8/8 Done (6 in-kernel specs + 2 host guides) |
| **Phase 6 progress** | 5/5 Done (1 in-kernel spec + 4 host guides) |
| **Phase 7 progress** | 3/3 Done (1 in-kernel spec + 2 defer stubs) |
| **Phase 8 progress** | 1/1 Done (guides/README.md) |
| **Phase 9 progress** | 10/10 Done (6 schemas + 1 diagram + top-level README + glossary + cross-reference verification) |
| **Next milestone** | All 9 build-plan phases complete. No further phases; project is documentation-complete and ready for review. |
| **What's blocked** | Nothing yet |

**What's open** (cross-references to `docs/build-plan.md` §11):

- `docs/library-docs.md` is now 505 lines (was 4-line stub as of start of Phase 0).
- `docs/build-plan.md` is now 349 lines (was 0 bytes as of start of Phase 0).
- `ADR-01` internal title reads "ADR-015" (`docs/decisions/ADR-01-ExternalCrates.md:1`) while the filename is `ADR-01`; numbering needs reconciliation.
- `UserProfile` trait and `UserTrait`/`ProfileSnapshot` types all live in `crates/api/src/user_profile.rs`; the §7 Schemas entry for `UserProfile` will be a separate JSON-shape spec.
- `crates/api/src/` now exists; 6 new trait files have been written (learning, skills, context, scheduler, hooks, user_profile).
- `docs/features/<feature>/overview.md` paths in `docs/project-overview.md:240` are not yet realised; `docs/features/` directory does not exist.
- ADR-05 hook count: upstream `HookHandler` has 15 methods (9 void + 6 modifying), not 14 as stated in the original spec. Decision in ADR-05 documents the Liteclaw version (12 void + 2 modifying = 14 hooks).
- ADR-03 collapses Hermes's `"hub" | "bundled" | "agent"` 3-string provenance into Liteclaw's `User | Agent | Bundled` 3-variant enum. If a `Hub` variant is needed for forward compatibility, file a follow-up ADR.
- `Memory` trait `search_sessions()` extension: per ADR-06, this is an OPTIONAL method on the existing `Memory` trait (default returns empty). Implementation deferred to Phase 2 (L4 session search).
