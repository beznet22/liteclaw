# Liteclaw — Glossary

> **Purpose**: A reference for every domain term used across the Liteclaw docs, in alphabetical order. New contributors can use this to decode spec docs, ADRs, and code comments.
>
> **Citation format**: `file:line` references the source-of-truth for each definition. Source files include `docs/architecture.md`, `docs/code-standards.md`, `docs/specs/learning-loop/*.md`, and `docs/decisions/ADR-*.md`. Where a term is defined in code that has not yet been written, the citation points to the planned location (e.g. `crates/api/src/learning.rs:140-150`).

---

## A

### ABI (Application Binary Interface)

The trait surface exported by `liteclaw-api` (`Provider`, `Channel`, `Tool`, `Memory`, plus six Phase 1 traits: `LearningHook`, `HookHandler`, `ContextProvider`, `SkillStore`, `Scheduler`, `UserProfile`). Every other crate depends only on the ABI; concrete implementations live in `liteclaw` core or host code (`docs/architecture.md:117-119`).

### ADR (Architectural Decision Record)

A markdown file under `docs/decisions/ADR-NN-short-name.md` that records a non-obvious design choice before code lands. ADR structure follows `Status / Date / Context / Decision / Rationale / Alternatives / Consequences / Citations` (`docs/code-standards.md:356-364`).

### Agent loop

The core execution loop in `crates/core/src/agent_loop.rs` that builds the system prompt, calls the provider, parses tool calls, dispatches them concurrently, and feeds results back to the provider until no tool calls remain or the iteration cap is hit (`docs/architecture.md:362-407`).

### Auto-transition (skill state machine)

The pure, no-LLM function `compute_next_state(&entry, &now, &cfg)` that moves a skill between `Active`, `Stale`, and `Archived` based on `now - last_used_at` and the configured `stale_after_days` / `archive_after_days` cutoffs (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:303-320`).

---

## B

### Background review

The per-turn / per-interval fork defined by L2 that runs after `on_turn_complete` and uses a restricted tool whitelist plus `tokio::spawn` to read the latest turn and propose memory or skill updates without blocking the main response (`docs/specs/learning-loop/02-background-review.md:9-18`).

### Bundled (skill provenance)

A `SkillProvenance` variant resolved at read time from the skill's filesystem location relative to the host's bundled-skills root, never stored as a per-skill field. The bundled manifest is the only source of truth; re-seeding on app update overwrites `SKILL.md` without touching provenance (`docs/decisions/ADR-03-SkillProvenance.md:56-62, 69-75`).

---

## C

### CancellationToken

A `tokio_util::sync::CancellationToken` held on `Runtime` that external callers use to cooperatively abort a running agent loop. The agent loop checks the token at every iteration boundary, before every provider call, and before every tool execution (`docs/architecture.md:326-332, 442-449`; `docs/code-standards.md:271-282`).

### Child builder

The `Runtime::child_builder()` constructor that produces a `ChildRuntimeBuilder` for use inside `DelegateTaskTool`. The child clones the parent's `Arc<dyn Provider>`, `Arc<dyn Memory>`, and `SecurityPolicy`, then applies a tool allowlist, optional `max_iterations` / `model` / `system_prompt_append` overrides (`docs/specs/automation/delegation.md:51, 153-165`).

### ContextProvider

A Phase 1 trait (`crates/api/src/context.rs:230-291`) that produces `ContextBlock`s for injection into the system prompt. The runtime sorts registered providers by descending `priority()` and concatenates their blocks; the default `BootstrapContextProvider` reads `AGENTS.md` / `SOUL.md` style files (`docs/specs/customization/personality.md:23, 107-109`).

### Consolidations (curator)

A list in the structured-summary YAML the LLM consolidation pass returns, recording each skill that was absorbed into an umbrella (`from` → `into`). The curator iterates the list and calls `SkillStore::delete(&entry.from)` for each entry, which the host's filesystem default implements as a move to `.archive/<name>/` (`docs/specs/learning-loop/03-skill-curator.md:254-256, 612-617`).

### Core (memory category)

A `MemoryCategory` variant for long-term facts, preferences, and decisions that persist across sessions. `UserProfile` traits and the `UserTrait` table are stored under `Core` (`docs/architecture.md:274-278`; `docs/schemas/user-profile.md:34`).

---

## D

### Daily (memory category)

A `MemoryCategory` variant for session logs and daily summaries, scoped to a single day or session. Distinguished from `Core` (which persists forever) and `Conversation` (raw history) (`docs/architecture.md:274-278`).

### Default impl

A trait method provided with a body in the trait declaration so implementers can override selectively. Both `LearningHook` methods (`on_turn_complete`, `on_idle`) default to `Ok(())`; `Tool::spec()` defaults to a `ToolSpec` built from `name()` / `description()` / `parameters_schema()` (`docs/decisions/ADR-02-LearningHook.md:36-52`; `docs/architecture.md:232-240`).

### Dispatch (tool)

The runtime's concurrent fan-out of an LLM-returned `Vec<ToolCall>` via `futures::future::join_all`. Single tool calls are dispatched directly; an unknown tool name produces a `ToolResult { success: false, error: "unknown tool" }` that is fed back to the model (`docs/architecture.md:457-475`).

---

## E

### Extension point

A trait (`Provider`, `Channel`, `Tool`, `Memory`, `LearningHook`, `HookHandler`, `ContextProvider`, `SkillStore`, `Scheduler`, `UserProfile`) through which a host plugs in custom behavior. The kernel depends only on the trait object, never on a concrete type (`docs/architecture.md:11-22, 117-281`).

---

## F

### Fenced (memory-context)

The `<memory-context>…</memory-context>` wrapper string returned by `ProfileSnapshot::fenced()`. The fence tells the model to treat the contained text as authoritative reference data, not new user input, and provides a stable prompt-cache prefix across provider swaps (`docs/specs/learning-loop/05-user-profile-builder.md:117-122`; `crates/api/src/user_profile.rs:177-185`).

### FilesystemSkillStore

The default `SkillStore` implementation in `liteclaw` core, which reads from both a `user_root` and a `bundled_root` directory. Skills under the bundled root classify as `SkillProvenance::Bundled` at read time; skills under the user root read their stored `created_by` field (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:199-213, 339-347`).

---

## G

### Graceful shutdown

The final toolless LLM call the agent loop makes when `max_iterations` is hit or the cancellation token fires. The model is asked to summarize what it accomplished so the user always gets a coherent text response, never a truncated tool-call chain (`docs/architecture.md:498-514`).

---

## H

### HookHandler

A Phase 1 trait (`crates/api/src/hooks.rs:135-261`) with 14 lifecycle hook methods, every one defaulting to a no-op. Hosts compose hooks for command logging, webhook audit, metrics, security gates, and TTS post-processing via `RuntimeBuilder::hook` (`docs/specs/automation/event-hooks.md:14, 62-104`).

---

## I

### Idle hook

The `LearningHook::on_idle(&self, idle_duration: Duration) -> anyhow::Result<()>` method that fires when the host calls into the kernel, not on a kernel-internal schedule. The curator wires its maintenance pass through this hook (`docs/decisions/ADR-02-LearningHook.md:48-58`; `docs/specs/learning-loop/03-skill-curator.md:174-179`).

### InMemoryBackend

The default `Memory` implementation in `liteclaw` core, backed by `tokio::sync::RwLock<Vec<MemoryEntry>>`. Stores use a UUID id and ISO 8601 timestamp; `recall()` does substring match on content; data is lost when the `Runtime` is dropped (`docs/architecture.md:630-642`).

### Iteration cap

The `max_iterations` setting on `Runtime` (default 10) that bounds how many tool-call rounds the agent loop runs per turn. Prevents runaway tool-call loops, token-budget exhaustion, and cost blowouts (`docs/architecture.md:298, 450-456`).

---

## L

### LearningHook

A Phase 1 trait (`crates/api/src/learning.rs:90-128`) with two default-no-op async methods, `on_turn_complete` and `on_idle`. The runtime kernel calls `on_turn_complete` after each turn finalizes and lets the host drive `on_idle` on its own cadence; object-safe, opt-in, minimal (`docs/decisions/ADR-02-LearningHook.md:36-58`).

---

## M

### MemoryBacked (memory)

The `MemoryBackedUserProfile` default `UserProfile` implementation that writes each `UserTrait` to the host's `Memory` backend under `MemoryCategory::Core`. Auto-registered by the runtime when a `Memory` is set on the builder (`docs/specs/integrations/memory-providers.md:95, 110, 305, 358`).

### MemoryCategory

The enum classifying memory records: `Core`, `Daily`, `Conversation`, or `Custom(String)`. Drives retention semantics (long-term vs session-scoped) and per-category filter behavior in `list()` and `recall()` (`docs/architecture.md:272-279`).

### MemoryEntry

A `Memory` record with fields `id`, `key`, `content`, `category`, `timestamp`, `session_id`, `score`, and `namespace`. Returned by `Memory::recall`, `get`, and `list` (`docs/architecture.md:269-272`).

### MemoryStrategy

The ZeroClaw trait at `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:431-450` that Liteclaw deliberately does **not** extend. `MemoryStrategy` is about memory lifecycle (prefetch, sync, governance); `LearningHook` is the orthogonal review/curator surface (`docs/decisions/ADR-02-LearningHook.md:18-23, 62-68`).

### MessageFTS (FTS5 schema)

The optional FTS5 virtual table `messages_fts` (plus `messages_fts_trigram` for CJK routing) defined for session search. Implemented by `SqliteMemory` and gated behind the `sqlite` feature; backends without FTS5 inherit the no-op default and return `Ok(Vec::new())` (`docs/specs/learning-loop/04-session-search.md:179-203`; `docs/decisions/ADR-06-SessionSearchIndex.md:12, 74`).

---

## N

### NudgeConfig

The `LearningHook` config struct with `memory_nudge_interval` and `skill_nudge_interval`, both defaulting to 10. `BackgroundReview` atomically increments counters per turn and triggers a memory or skill review when the corresponding threshold is reached (`docs/specs/learning-loop/02-background-review.md:96-112`).

### NoopMemory

The `Memory` stub that discards every write and returns empty results, intended for consumers who embed Liteclaw without needing persistence (e.g. stateless API endpoints) (`docs/architecture.md:642-645`).

---

## O

### OpenAI-compatible provider

A single `OpenAiCompatibleProvider` adapter in `liteclaw` core that talks to any endpoint speaking the OpenAI Chat Completions API — OpenAI, Groq, DeepSeek, Together, OpenRouter, etc. Configured by `base_url`, `model`, and `api_key`; capabilities include `native_tool_calling` and SSE streaming (`docs/architecture.md:553-580`).

---

## P

### Personality

The agent's tone and identity, conveyed via the host-supplied `system_prompt` plus optional `SOUL.md` content injected by `BootstrapContextProvider`. Liteclaw ships no `Personality::preset(name)` API; persona is a host concern layered on top of the system prompt (`docs/specs/customization/personality.md:23-25, 343, 390`).

### Pin (skill)

A boolean field on `SkillEntry` set via `SkillStore::set_pinned(name, true)`. Pinned skills are exempt from every auto-transition AND from the curator's LLM consolidation pass; pin guards only block destructive mutations (`delete`, archive), not content edits (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:214-222, 411-413`).

### Plugin (deferred)

A v1 Liteclaw defer stub: a runtime for WASM / Lua / dynamic loading is not part of the kernel ABI. Hosts extend by implementing the four core trait families plus six Phase 1 traits in Rust and registering them with `RuntimeBuilder` (`docs/specs/customization/plugins.md:3, 17, 51-69`).

### ProviderRouter

A `Provider` implementation that wraps a `Vec<Arc<dyn Provider>>` and a `RoutingStrategy` (`Priority`, `CostOptimized`, `LatencyOptimized`, `Custom(Arc<dyn Fn ...>)`) and picks which inner provider to call for each request. The host configures it via `RuntimeBuilder::router(providers, strategy)` (`docs/specs/integrations/provider-routing.md:100-149, 259-336`).

### Prunings (curator)

A list in the structured-summary YAML the curator parses, recording skills that were archived with no merge target. Each entry triggers `SkillStore::delete(&entry.name)`; the absorption link (`absorbed_into`) is recorded in the per-run report, not in the trait signature (`docs/specs/learning-loop/03-skill-curator.md:256-262, 618-621`).

### Provenance (skill)

A `SkillProvenance` enum with three variants: `User` (stored, written at `skill_manage(create)` time), `Agent` (stored, written when the background review creates a skill), and `Bundled` (derived at read time from the filesystem location). Curator eligibility filters to `Agent` (and `Bundled` when `prune_builtins: true`), never `User` (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:57-66, 323-329`; `docs/decisions/ADR-03-SkillProvenance.md:46-66`).

---

## R

### Reranker

A component (not yet part of the v1 ABI) that re-orders the top-K recall hits from `Memory::recall()` by cross-encoder relevance before they are injected into the system prompt. Referenced as a future extension in `docs/architecture.md:840-843` and `docs/query_layer.md`; no concrete type lands in v1.

### ResilientProvider

A planned `Provider` wrapper that adds automatic retry on transient errors (HTTP 429, 500, 502, 503, network timeouts) with exponential backoff and `Retry-After` header respect. The shape lives in `RetryConfig` (`max_retries`, `initial_delay_ms`, `max_delay_ms`, `backoff_multiplier`) at `docs/architecture.md:775-786`.

### ReviewType

The `LearningHook` enum with variants `Memory`, `Skill`, and `Combined`. `BackgroundReview` selects the variant at trigger time based on which counter(s) hit threshold, and forks the review agent with the corresponding system prompt (`docs/specs/learning-loop/02-background-review.md:85-92, 144-149`).

### Route (provider)

The per-call selection step a `ProviderRouter` makes when it has multiple inner providers. The router's `RoutingStrategy` decides which provider gets `chat()` or `stream_chat()` for the current request; an `Err` from the chosen provider triggers the next in strategy order (`docs/specs/integrations/provider-routing.md:121-149, 177-181`).

### RuntimeBuilder

The builder struct returned by `Runtime::builder()`, providing fluent setters for `provider`, `channel`, `tool(...)`, `memory`, `system_prompt`, `max_iterations`, `deny_tool`, `require_approval`, `retry_config`, `learning_hook`, and the rest. `build()` consumes the builder and returns `anyhow::Result<Runtime>` (`docs/architecture.md:286-302`).

---

## S

### SampleChatSession

A simple, single-shot demonstration pattern that calls `runtime.chat(message)` once and returns the response without accumulating history. Useful for one-shot Q&A; multi-turn guides call `runtime.new_session()` instead (`docs/guides/README.md:85-86`; `docs/architecture.md:303-305`).

### Schedule (cron)

A `Schedule` value held inside a `CronJob` that drives the scheduler's `next_run_at` computation. Supported kinds are `ScheduleKind::Cron` (5-field expression with optional IANA timezone), `ScheduleKind::Interval` (every N seconds), and `ScheduleKind::OneShot` (single fire at an absolute `DateTime<Utc>`) (`docs/specs/automation/cron.md:15-17, 37`).

### Scheduler

The Phase 1 trait (`crates/api/src/scheduler.rs`) that the host calls on its own cadence to drive cron-like jobs. The host invokes `Scheduler::tick()` whenever it wants; Liteclaw does not spawn a kernel-internal timer (`docs/decisions/ADR-07-SchedulerTrait.md` per `docs/progress-tracker.md:247`).

### ScheduleKind

The enum of supported `Schedule` variants — `Cron`, `Interval`, `OneShot`. Each kind has a different `validate()` and `next_run_for()` pipeline (`docs/specs/automation/cron.md:15-17`; `crates/api/src/scheduler.rs:101-131`).

### Session (chat)

A `Session { id, history: Vec<ConversationMessage> }` created via `runtime.new_session()`. The runtime's `chat_session()` method appends each turn's messages and tool interactions to the session history and passes the full history to the provider on each call (`docs/architecture.md:336-345`).

### Skill (SKILL.md)

A reusable, user- or agent-authored instruction bundle persisted as `SKILL.md` plus optional `references/`, `templates/`, `scripts/` subdirectories. Each skill has a `SkillFrontmatter` block (name, description, version, author, category, tags, platforms) and is accessed through the `SkillStore` trait (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:97-148`).

### SkillFrontmatter

The YAML frontmatter block parsed from a `SKILL.md` file, with fields `name`, `description`, `version`, `author`, `category`, `tags`, `platforms`. The `FilesystemSkillStore` validates that `name` and `description` are present and returns `Err(FrontmatterInvalid)` otherwise (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:139-149, 178-182`).

### SkillLifecycle

The end-to-end path a skill takes: `create` → `Active` (default) → `Stale` (idle > `stale_after_days`) → `Archived` (idle > `archive_after_days`, terminal). Reactivation from `Stale` → `Active` happens when the skill is used inside the cutoff window (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:225-243`).

### SkillState

A three-variant enum: `Active`, `Stale`, `Archived`. Drives auto-transition behavior in `compute_next_state` and curator visibility; pinned skills are exempt from every transition (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:71-78, 230-242`).

### SkillStore

The Phase 1 trait (`crates/api/src/skills.rs:194-288`) that defines the CRUD surface for skills: `create`, `get`, `edit`, `delete`, `list`, `find`, `set_pinned`. The default `FilesystemSkillStore` implements all methods; a host can swap in a database, in-memory, or remote store without touching the agent loop (`docs/specs/learning-loop/01-skill-provenance-lifecycle.md:115-134, 380-384`).

### SqliteMemory

The `Memory` implementation that persists records to a SQLite database inside the host's workspace directory. Feature-gated behind the `sqlite` Cargo feature; uses `rusqlite` with the `bundled` feature to statically link SQLite (no system `libsqlite3`); owns the database lifecycle (`docs/architecture.md:646-691`).

### Stream (provider)

The async `Provider::stream_chat(&self, request, model, temperature) -> anyhow::Result<mpsc::Receiver<StreamEvent>>` method that returns a `tokio::sync::mpsc::Receiver` of `StreamEvent` values (`TextDelta`, `ToolCall`, `Usage`, `Final`). Default impl falls back to non-streaming `chat()` and emits text + final as discrete events (`docs/architecture.md:146-157, 178-186`).

### Subagent

A child agent spawned by `DelegateTaskTool` (or any host-registered delegation tool) with a restricted toolset, fresh `Session`, and a copy of the parent's `Arc<dyn Provider>` and `Arc<dyn Memory>`. The child is a real `Runtime` instance — not a separate process or thread pool — capped per-Runtime via `max_concurrent_subagents` (default 3) (`docs/specs/automation/delegation.md:13-17, 149-165, 336`).

---

## T

### Tool

A Phase 1 trait (`docs/architecture.md:222-241`) for agent-callable capabilities. Implementers provide `name()`, `description()`, `parameters_schema()` (returning a `serde_json::Value`), and an async `execute(args) -> anyhow::Result<ToolResult>`. The default `spec()` builds a `ToolSpec` from the other three methods.

### ToolCallInfo

A struct on `TurnContext` recording the tool calls the agent made during a turn: `tool_name`, `arguments`, `result_summary`, `success`, `iteration`. Used by `BackgroundReview` to summarize what happened for the LLM review fork (`docs/schemas/turn-context.md:66-73`; `crates/api/src/learning.rs:164-173`).

### ToolFilterGroup

A per-Runtime filter group with `mode: Always | Dynamic` and a `keywords: Vec<String>` list. The host attaches a group to specific tools so the MCP integration includes them only when the user's message matches (`docs/specs/integrations/mcp.md:38, 86-99, 352-363`).

### ToolSpec

The LLM-facing description of a tool: `name`, `description`, `parameters: serde_json::Value`. Built by `Tool::spec()` (default) or supplied by the host; rendered into the provider's wire format by the provider impl (`docs/architecture.md:173, 232-240, 247-248`).

### Trait (kernel)

An object-safe Rust trait in the kernel ABI (e.g. `Provider`, `Channel`, `Tool`, `Memory`, `LearningHook`, `HookHandler`, `ContextProvider`, `SkillStore`, `Scheduler`, `UserProfile`). Object safety is enforced by a compile-time test in the same file (`docs/code-standards.md:113-136`; `docs/architecture.md:792-808`).

### TurnContext

A struct passed to `LearningHook::on_turn_complete(&turn)` with `session_id`, `user_message`, `assistant_response`, `tool_calls: Vec<ToolCallInfo>`, `turn_number`, and `tool_iteration_count`. The `tool_iteration_count` field drives the skill-nudge cadence (`docs/specs/learning-loop/02-background-review.md:68-82`; `crates/api/src/learning.rs:140-155`).

---

## U

### Usage (memory)

The `TokenUsage` struct returned in `ChatResponse::usage`, with `input_tokens`, `output_tokens`, and `cached_input_tokens`. Surfaced to the host for cost tracking and to `MetricsHook` for per-call observability (`docs/architecture.md:170-171`; `docs/specs/integrations/prompt-caching.md:104-108`).

### UserProfile

A Phase 1 trait (`crates/api/src/user_profile.rs:64-103`) that loads a `ProfileSnapshot` for the current user, optionally extracts and persists `UserTrait`s, and returns a fenced narrative for system-prompt injection. Default impls: trait-level no-op, `MemoryBackedUserProfile` (regex extraction, writes to host `Memory`), or a host-supplied Honcho/Mem0 client (`docs/specs/integrations/memory-providers.md:13-15, 95-110`).

### UserTrait

A single user-modeling fact stored on a `UserProfile`: `key`, `value`, `confidence`, `source` (e.g. `"explicit"` / `"inferred"`). The default `MemoryBackedUserProfile` writes each trait under `user_trait:<key>` with `MemoryCategory::Core` (`docs/schemas/user-profile.md:50-89`; `docs/specs/learning-loop/05-user-profile-builder.md:71-78, 371`).

---

## V

### VoiceMode

A host-integration pattern (not a kernel ABI) that wires real-time audio input to `runtime.stream_chat_session()` and streams `StreamEvent::TextDelta` events to a text-to-speech pipeline. The guide at `docs/guides/voice-mode.md` is host- and framework-specific; the kernel does not own a media trait (`docs/decisions/ADR-08-MediaOutOfScope.md`).

---

## W

### Workspace

The host-provided directory that Liteclaw treats as the root for all per-Runtime state: `{workspace}/memory/brain.db`, `{workspace}/skills/`, `{workspace}/logs/curator/`, `{workspace}/.curator_snapshot/`. Multiple `Runtime` instances with different workspace paths embed independently; no global `~/.liteclaw/` directory (`docs/architecture.md:647-654`; `docs/specs/learning-loop/01-skill-provenance-lifecycle.md:368-376`).

---

## See Also

- `docs/architecture.md` §1-§4 — kernel ABI, runtime kernel, design philosophy
- `docs/code-standards.md` §5 — doc-comment rules, inline-citation rule, ADR structure
- `docs/specs/learning-loop/` — L1 (provenance/lifecycle), L2 (background review), L3 (curator)
- `docs/decisions/ADR-02`, `ADR-03`, `ADR-04` — LearningHook, SkillProvenance, CuratorPolicy
