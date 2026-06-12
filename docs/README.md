# Liteclaw Documentation

> **Reading position**: entry point. Every other doc in `docs/` is a
> specialization of something the project overview introduces.

---

## 1. Welcome

Liteclaw is an embeddable AI agent runtime library for Rust. It exists to
give every host application — CLI, mobile, desktop, web, server, Tauri,
WASM, embedded — the **agent loop** as a library call, not a platform
dependency. The host owns the process, the event loop, the UI, the
configuration loader, and the platform adapters. Liteclaw owns only the
trait-based kernel ABI and the runtime that orchestrates it
(`docs/project-overview.md:14-15`).

What makes it different: **library, not platform**. Liteclaw does not ship
a CLI, a daemon, a server, a TUI, a web UI, or a config file format
(`docs/project-overview.md:70-72`). The trait surface is a micro-kernel;
the runtime depends only on `Box<dyn Trait>` and `Arc<dyn Trait>`, never on
concrete types (`docs/project-overview.md:49-50`). A consumer should be
able to `cargo add liteclaw`, write thirty lines of builder code, and have
a working agent — without forking Liteclaw, without patching a daemon,
without inheriting someone else's CLI (`docs/project-overview.md:17-20`).

This `docs/` directory is the canonical source of truth for every
design decision, trait shape, default implementation, and host-integration
pattern. The ADRs (`docs/decisions/ADR-*.md`) record the choices;
`docs/architecture.md` is the canonical trait/runtime surface
(`AGENTS.md:74`). The full reading order is in `docs/project-overview.md:222-268`.

---

## 2. Skeleton docs (Phase 0)

The seven docs every contributor reads first. Each depends on the ones
before it.

| # | Doc | Purpose |
|---|-----|---------|
| 1 | `docs/project-overview.md` | Vision, mission, boundaries, non-goals, success criteria, reading order |
| 2 | `docs/architecture.md` | System map: workspace layout, trait surface, runtime kernel, defaults, security, cross-compile |
| 3 | `docs/library-docs.md` | Consumer-facing entry point: 4 traits, Runtime builder, session/streaming/tool/channel patterns, examples |
| 4 | `docs/build-plan.md` | 9-phase implementation roadmap: deliverables, dependencies, exit criteria, risk register |
| 5 | `docs/code-standards.md` | Engineering rules: type safety, error handling, object safety, doc-comment standards, inline-citation rule |
| 6 | `docs/progress-tracker.md` | Live status dashboard: 134 items across 22 tables, one row per spec/ADR/trait/schema/diagram |
| 7 | `docs/query_layer.md` | `Memory` query API reference: trait, execution flow, FTS5, per-backend behavior, error paths |

Plus, at the workspace root (not in `docs/`):

| Doc | Purpose |
|-----|---------|
| `AGENTS.md` | Workspace-level agent instructions: package manager, commit attribution, file-scoped commands, type-safety rules, reference codebase map, TDD rules, doc conventions |

Source: `docs/progress-tracker.md:31-49`, `AGENTS.md:77-95`.

---

## 3. Architectural decision records (Phase 1)

Nine ADRs. Every non-obvious architectural choice gets an ADR before code
lands (`docs/code-standards.md` §5.4).

| # | ADR | Decision |
|---|-----|----------|
| 1 | `docs/decisions/ADR-01-ExternalCrates.md` | External crate selection (pre-existing) |
| 2 | `docs/decisions/ADR-02-LearningHook.md` | New `LearningHook` trait, not extending `Memory` |
| 3 | `docs/decisions/ADR-03-SkillProvenance.md` | 3-variant `SkillProvenance` enum; `Bundled` derived at read time |
| 4 | `docs/decisions/ADR-04-CuratorPolicy.md` | Default `prune_builtins: true` + `protected_builtins` allow-list |
| 5 | `docs/decisions/ADR-05-HooksTraitShape.md` | 14-hook `HookHandler` (single trait, not 14 traits) |
| 6 | `docs/decisions/ADR-06-SessionSearchIndex.md` | New `messages_fts` virtual FTS5 table |
| 7 | `docs/decisions/ADR-07-SchedulerTrait.md` | Host-driven `Scheduler` (kernel owns the trait, host owns the timer) |
| 8 | `docs/decisions/ADR-08-MediaOutOfScope.md` | Voice/TTS/Browser are host concerns, not kernel concerns |
| 9 | `docs/decisions/ADR-09-CuratorIsIdempotent.md` | Curator never deletes; only archives |

Source: `docs/progress-tracker.md:62-69`, `docs/build-plan.md:74-75`.

---

## 4. Kernel ABI trait files (Phase 1)

Six new trait files in `crates/api/src/`. The ABI every later phase plugs
into (`docs/build-plan.md:68-75`).

| Trait file | Exposes |
|------------|---------|
| `crates/api/src/learning.rs` | `LearningHook`, `TurnContext`, `SkillProvenance`, `SkillState`, `SkillEntry`, `NudgeConfig`, `ConsolidationConfig`, `LearningConfig`, `ReviewType` |
| `crates/api/src/skills.rs` | `Skill`, `SkillStore`, `SkillFrontmatter` |
| `crates/api/src/context.rs` | `ContextProvider` |
| `crates/api/src/scheduler.rs` | `Scheduler` |
| `crates/api/src/hooks.rs` | `HookHandler`, `HookRunner` |
| `crates/api/src/user_profile.rs` | `UserProfile` |

Plus three ABI summary docs (one-page each):

| ABI doc | Covers |
|---------|--------|
| `docs/abi/learning.md` | `LearningHook` methods, `TurnContext` fields, learning config types |
| `docs/abi/hooks.md` | 14 hooks, `HookRunner` dispatch, error propagation |
| `docs/abi/context.md` | `ContextProvider` ordering, priority semantics, conflict resolution |

Object-safety is verified by `let _: Box<dyn Trait>;` compile tests for
every trait (`docs/build-plan.md:80`, `AGENTS.md:31`).

Source: `docs/progress-tracker.md:51-72`.

---

## 5. Spec docs (Phases 2-7)

Twenty-seven spec docs grouped by Hermes category. Each spec follows the
11-section template (Purpose → Open Questions) from `docs/build-plan.md` §7.

### 5.1 Core (6 specs, `docs/specs/core/`)

| Spec | Mechanism |
|------|-----------|
| `docs/specs/core/tools.md` | Tools & Toolsets — registration, dispatch, security policy |
| `docs/specs/core/skills.md` | Skills system — load, parse, inject into turn context |
| `docs/specs/core/memory.md` | Persistent memory — categories, recall, FTS5 search |
| `docs/specs/core/context-files.md` | Context files — workspace file injection |
| `docs/specs/core/context-references.md` | Context references — `@file` and `#file` syntax |
| `docs/specs/core/checkpoints.md` | Checkpoints — session snapshot/restore |

### 5.2 Automation (5 specs, `docs/specs/automation/`)

| Spec | Mechanism |
|------|-----------|
| `docs/specs/automation/cron.md` | Scheduled tasks — `Scheduler` trait integration |
| `docs/specs/automation/delegation.md` | Subagent delegation — parent/child turn handoff |
| `docs/specs/automation/code-execution.md` | Code execution sandbox — host-supplied sandbox |
| `docs/specs/automation/event-hooks.md` | Event hooks — 14-hook surface from ADR-05 |
| `docs/specs/automation/batch-processing.md` | Batch processing — bulk memory operations |

### 5.3 Media & Web (1 spec, `docs/specs/media/`)

| Spec | Mechanism |
|------|-----------|
| `docs/specs/media/vision.md` | Vision & image paste — `Provider` capability flag |

### 5.4 Integrations (6 specs, `docs/specs/integrations/`)

| Spec | Mechanism |
|------|-----------|
| `docs/specs/integrations/mcp.md` | Model Context Protocol client |
| `docs/specs/integrations/provider-routing.md` | Multi-provider routing rules |
| `docs/specs/integrations/fallback-providers.md` | Fallback chain on provider failure |
| `docs/specs/integrations/credential-pools.md` | Credential pool rotation |
| `docs/specs/integrations/prompt-caching.md` | Prompt cache invariants (Liteclaw has no long-lived conversation; host owns cache keying) |
| `docs/specs/integrations/memory-providers.md` | Custom `Memory` backends |

### 5.5 Customization (1 spec + 2 defer stubs, `docs/specs/customization/`)

| Spec | Status |
|------|--------|
| `docs/specs/customization/personality.md` | Personality & SOUL.md |
| `docs/specs/customization/skins.md` | Skins & themes — defer stub |
| `docs/specs/customization/plugins.md` | Plugins — defer stub |

### 5.6 Self-improvement learning loop (1 overview + 5 sub-mechanism specs)

| Doc | Mechanism |
|-----|-----------|
| `docs/features/self-improvement-learning-loop/overview.md` | Parent overview: L1-L5 wired together |
| `docs/specs/learning-loop/01-skill-provenance-lifecycle.md` | L1 — skill provenance & lifecycle |
| `docs/specs/learning-loop/02-background-review.md` | L2 — background review of new skills |
| `docs/specs/learning-loop/03-skill-curator.md` | L3 — skill curator (idempotent, ADR-09) |
| `docs/specs/learning-loop/04-session-search.md` | L4 — session search (FTS5, ADR-06) |
| `docs/specs/learning-loop/05-user-profile-builder.md` | L5 — user profile builder |

Source: `docs/build-plan.md:87-149`, `docs/progress-tracker.md:74-`.

---

## 6. Host-integration guides (Phase 5+)

Host concerns land in `docs/guides/`, never in `docs/specs/`
(`docs/project-overview.md:124-138`). Seven guides.

| Guide | Pattern |
|-------|---------|
| `docs/guides/README.md` | This index |
| `docs/guides/api-server.md` | OpenAI-compatible HTTP endpoint (axum) |
| `docs/guides/acp.md` | ACP-compatible editor integration |
| `docs/guides/voice-mode.md` | mic → STT → Liteclaw → TTS → speaker |
| `docs/guides/browser-automation.md` | `playwright-rs` wrapped in a `Tool` |
| `docs/guides/image-generation.md` | image-gen API wrapped in a `Tool` |
| `docs/guides/voice-tts.md` | 10 TTS providers + `Tool` pattern + post-response hook |

Source: `docs/build-plan.md:123-145`.

---

## 7. Schemas (Phase 9)

Six cross-cutting schemas. The canonical field-by-field shape of every
data structure that crosses a trait boundary.

| Schema | Defines |
|--------|---------|
| `docs/schemas/memory.md` | `MemoryEntry`, `MemoryCategory`, SQLite schema |
| `docs/schemas/skill.md` | `SkillEntry`, `SkillFrontmatter`, `.usage.json` |
| `docs/schemas/turn-context.md` | `TurnContext`, `ToolCallInfo` |
| `docs/schemas/review-result.md` | `ReviewAction`, `ReviewSummary`, `CuratorSummary` |
| `docs/schemas/curator-state.md` | `.curator_state` JSON (idempotency anchor) |
| `docs/schemas/user-profile.md` | `UserTrait`, `ProfileSnapshot`, `fenced()` |

---

## 8. Diagrams

Two Mermaid diagrams, both in `docs/diagrams/`.

| Diagram | Purpose |
|---------|---------|
| `docs/diagrams/learning-loop-lifecycle.mmd` | Per-turn / per-idle learning loop lifecycle (L1-L5) |
| `docs/diagrams/trait-composition.mmd` | Trait class diagram — `Provider`, `Channel`, `Tool`, `Memory`, `LearningHook`, `HookHandler`, `ContextProvider`, `Scheduler`, `UserProfile` |

Source: `docs/progress-tracker.md:70`.

---

## 9. External reference codebases

Three reference trees live alongside `docs/`. They are read alongside, not
as part of, this doc tree.

| Path | Role | Read first |
|------|------|------------|
| `hermes-agent/` | Reference host integration | `hermes-agent/website/docs/developer-guide/architecture.md` |
| `zeroclaw/` | Architectural ancestor | `zeroclaw/crates/zeroclaw-api/src/{provider,channel,tool,memory_traits,observability_traits,runtime_traits,peripherals_traits}.rs` |
| `my_research/` | Historical research notes | Preserved read-only; consult for context on prior investigation passes |

Source: `docs/project-overview.md:258-267`, `AGENTS.md:33-46`.

---

## 10. The 9-phase build plan

Liteclaw is delivered in nine phases. Each phase has binary exit criteria:
"almost done" is rejected (`docs/build-plan.md:13-17`).

| Phase | Scope |
|-------|-------|
| 0 | Skeleton docs (7 docs, all done) |
| 0.5 | `AGENTS.md` Documentation section (done) |
| 1 | Cross-cutting kernel ABI (6 trait files, 3 ABI docs, 8 ADRs, 1 diagram) |
| 2 | Self-improvement learning loop (1 overview + 5 sub-mechanisms) |
| 3 | Core (6 features: tools, skills, memory, context files/references, checkpoints) |
| 4 | Automation (5 features: cron, delegation, code-execution, event-hooks, batch) |
| 5 | Integrations (6 specs) + 2 host guides (api-server, acp) |
| 6 | Media & Web (1 in-kernel spec: vision) + 4 host guides (voice-mode, browser, image-gen, voice-tts) |
| 7 | Customization (1 spec + 2 defer stubs) |

Full phase structure, dependencies, exit criteria, feature matrix, and
risk register: `docs/build-plan.md:32-180`.

Current status: see `docs/progress-tracker.md`.

---

## 11. Cross-reference verification

A `docs/cross-references.md` is planned but not yet authored. It will
enumerate every `file:line` citation across the doc tree, verify that
each cited anchor still exists, and surface broken links. Once landed,
it is the authoritative report for citation hygiene.

For the current per-file status, see `docs/progress-tracker.md`.

---

## 12. Contributing

The project is in the **documentation phase**. No code lands until every
spec is reviewed and approved (`AGENTS.md:74`,
`docs/build-plan.md:9-11`). Phase exit criteria are binary gates
(`docs/build-plan.md:13-17`).

Before writing a new spec, read:

1. `docs/project-overview.md` (vision, boundaries, style rules at §11)
2. `docs/code-standards.md` (type safety, error handling, object safety, doc-comment rules, inline-citation rule at §5.3)
3. The corresponding `docs/specs/<feature>/*.md` template at
   `docs/build-plan.md` §7
4. The matching Hermes source-of-truth research note in
   `docs/research/*.md` (if it exists)

Before writing a host-integration pattern, place it in `docs/guides/`,
not `docs/specs/` (`docs/project-overview.md:124-138`).

Before opening a PR, run:

| Task | Command |
|------|---------|
| Build | `cargo build --package <package>` |
| Test | `cargo test --package <package>` |
| Check | `cargo check --package <package>` |
| Clippy | `cargo clippy --package <package>` |
| Format | `cargo fmt --all` |

(`AGENTS.md:17-22`.)
