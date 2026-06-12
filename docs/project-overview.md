# Liteclaw Project Overview

> **Reading position**: 1 of 10. Start here. Every other doc in `docs/` is a
> specialization of something this document introduces.

---

## 1. Vision

Liteclaw is the smallest, most embeddable AI agent runtime library for Rust.
It exists to give every host application — CLI, mobile, desktop, web, server,
Tauri, WASM, embedded — the **agent loop** as a library call, not a platform
dependency. The host owns the process, the event loop, the user interface,
the configuration loader, and the platform adapters. Liteclaw owns only the
trait-based kernel ABI and the runtime that orchestrates it.

A consumer should be able to `cargo add liteclaw`, write thirty lines of
builder code, and have a working agent — without forking Liteclaw, without
patching a daemon, without inheriting someone else's CLI. The kernel is
replaceable trait-by-trait; the defaults exist to unblock, not to constrain.

---

## 2. Mission

Provide an embeddable, trait-driven, minimal agent runtime that:

1. **Defines a stable kernel ABI** (`liteclaw-api`) — four trait families
   (`Provider`, `Channel`, `Tool`, `Memory`) plus the lifecycle hook surface.
   No implementations live in the ABI crate. Every other crate depends on it
   only.
2. **Ships a working default runtime** (`liteclaw`) — an `OpenAiCompatible`
   provider, `Cli` and `Webhook` channels, `Echo` / `Shell` / `HttpRequest` /
   `Memory*` tools, in-memory + SQLite storage, and a security policy. The
   defaults exist so a consumer can run a real agent with zero external code.
3. **Makes the host the platform** — the host drives the event loop, decides
   which tools to register, owns the user interface, picks the persistence
   backend. Liteclaw never spawns a daemon, never writes a config file, never
   binds a port unless the host tells it to.
4. **Stays minimal** — the trait surface grows only when a recurring
   consumer need cannot be met by the existing surface. Additions are
   additive, not retroactive.

---

## 3. What Liteclaw Is

- An **embeddable Rust library** for AI agent runtimes.
- A **trait-driven micro-kernel** — the runtime depends only on
  `Box<dyn Trait>` and `Arc<dyn Trait>`, never on concrete types.
- A **provider-agnostic** runtime — any LLM that speaks OpenAI Chat
  Completions works out of the box; custom providers are one `impl Provider`
  away.
- A **channel-agnostic** runtime — messaging platforms are traits, not
  baked-in classes.
- A **memory-pluggable** runtime — in-memory for stateless hosts, SQLite
  for embedded devices with persistent storage, custom backends for
  enterprise hosts.
- A **tool-pluggable** runtime — host-registered capabilities the agent can
  invoke.
- A **cross-compile-friendly** runtime — Linux, macOS, Windows,
  Android aarch64, WASM (where applicable).
- A **secure-by-default** runtime — tool calls are explicit registrations;
  iteration caps prevent runaway loops; the host chooses the security policy.

---

## 4. What Liteclaw Is Not

- **Not a platform** — Liteclaw does not ship a CLI, a daemon, a server, a
  TUI, a web UI, or a config file format. The host builds those.
- **Not a singleton** — every `Runtime` is self-contained. Two `Runtime`
  instances in the same process are independent.
- **Not a mandatory async runtime** — `liteclaw-api` uses only
  `tokio::sync` primitives (channels, locks). `liteclaw` core uses full
  `tokio`, but consumers can run the agent loop inside any async runtime
  that speaks futures.
- **Not a voice/TTS/image platform** — those are host concerns.
- **Not a database** — `SqliteMemory` is a convenience backend; the
  `Memory` trait is the API surface.
- **Not a UI framework** — the host picks the UI toolkit. `CliChannel` is
  a default, not a recommendation.
- **Not an LLM SDK** — Liteclaw talks to LLM providers, it does not
  reimplement the wire protocol.
- **Not a plugin runtime** — Liteclaw's micro-kernel is a trait surface,
  not a sandboxed plugin model. Plugin models (WASM, etc.) are a
  separate, deferred workstream.

---

## 5. Target Consumers

| Consumer class | Embedding shape | Example |
|----------------|-----------------|---------|
| **CLI tools** | Static binary, `CliChannel` default, single-session | `lite` CLI, `mistral-cli`, internal dev tools |
| **Tauri / desktop apps** | `liteclaw` linked into the Tauri binary, `Channel` impl forwards to in-app UI | Tauri chat app, IDE plugin |
| **Mobile (iOS/Android)** | `liteclaw-api` linked, in-memory or SQLite memory, custom `Channel` for push notifications | On-device assistant |
| **WASM / web** | `liteclaw-api` linked, in-memory memory, no shell tools, custom `Channel` for the DOM | Browser assistant, VS Code extension |
| **Servers / microservices** | `liteclaw` linked, `WebhookChannel` or custom `Channel`, SQLite/Postgres memory | Customer-support bot, internal API |
| **Embedded / firmware** | `liteclaw-api` linked, noop memory, custom `Provider` for on-device inference | Industrial controller, IoT gateway |
| **Libraries / frameworks** | Re-exports the trait surface, ships custom defaults | A Rust web framework's `Agent` extension |

---

## 6. Core Philosophy

Liteclaw's priorities are **ordered, not weighted**. When two principles
conflict, the higher-priority principle wins.

| # | Principle | What it forbids |
|---|-----------|-----------------|
| 1 | **Embeddable** | Global state, mandatory async runtime, CLI assumptions, hard-coded paths |
| 2 | **Trait-driven** | Concrete-type dependencies, hidden dispatch, `unsafe` escape hatches |
| 3 | **Minimal** | Speculative APIs, "just in case" config keys, feature flags without a consumer |
| 4 | **Secure by default** | Implicit tool allow-lists, unbounded iteration, silent credential logging |

The full priority list, the per-trait surface, and the design rules that
follow from these principles are in `docs/architecture.md` §1.

---

## 7. Non-Goals

1. **Liteclaw will not own a UI.** CLI, TUI, web, mobile UI — all host concerns.
2. **Liteclaw will not own an event loop.** The host drives the loop. Liteclaw
   may expose `Runtime::run_maintenance(idle)` for the host to call, but the
   timer, the task scheduler, and the cancellation signal are the host's.
3. **Liteclaw will not own configuration loading.** `RuntimeBuilder` accepts
   already-parsed config. The host decides the format (YAML, TOML, env vars).
4. **Liteclaw will not own a daemon process.** No `liteclawd`. No PID file.
   No signal handling.
5. **Liteclaw will not own a deployment story.** No Docker images, no
   k8s manifests, no installer. The host builds the binary; the host
   deploys it.
6. **Liteclaw will not own a plugin runtime.** WASM, Lua, dynamic loading —
   all deferred to a future workstream if consumer demand materializes.
7. **Liteclaw will not own platform-specific media.** Microphone access,
   TTS engines, image generation, browser automation — all host concerns.

---

## 8. Success Criteria

Liteclaw is successful when **all** of the following hold:

1. **A consumer can embed and run a working agent in 30 lines of code** —
   with the `OpenAiCompatible` provider, `CliChannel`, `EchoTool`, and
   `InMemoryBackend`, no external dependencies beyond Liteclaw itself.
2. **A consumer can swap any of the four trait families** — `Provider`,
   `Channel`, `Tool`, `Memory` — without modifying Liteclaw code.
3. **A consumer can run multiple independent `Runtime` instances** in the
   same process with no shared mutable state.
4. **A consumer can cross-compile to all three tiers** (Tier 1: Linux x86_64,
   macOS, Windows; Tier 2: Android aarch64; Tier 3: WASM where applicable)
   by enabling only the cargo features they need.
5. **A consumer can opt into every feature** the Hermes agent advertises
   (self-improvement learning loop, subagent delegation, scheduling, event
   hooks, etc.) by plugging in a `liteclaw-*` companion crate or rolling
   their own using the trait surface.
6. **The full agent loop is observable end-to-end** via the `tracing` spans
   the runtime emits — the host picks the subscriber.

---

## 9. liteclaw Boundaries

| Liteclaw owns | Host owns |
|---------------|-----------|
| Trait-based kernel ABI (`liteclaw-api`) | Process lifecycle, signal handling |
| Runtime orchestrator (`Runtime` struct, `chat_session`, `run`) | Event loop, scheduler, timer |
| Agent loop (turn logic, tool dispatch, history accumulation) | UI (CLI, TUI, web, mobile, IDE) |
| Security policy (deny/allow/approval) | User identity, auth, rate limiting |
| Provider abstraction + default OpenAI-compatible impl | API key storage, OAuth flows |
| Channel abstraction + `Cli` + `Webhook` defaults | Platform adapters (Discord, Slack, Telegram, …) |
| Tool abstraction + `Echo` / `Shell` / `HttpRequest` / `Memory*` defaults | Domain-specific tools |
| Memory abstraction + `InMemory` / `Noop` / `Sqlite` defaults | Storage choice (Redis, Postgres, Qdrant, …) |
| Tracing spans + structured events | Subscriber choice (`tracing_subscriber::fmt`, OTLP, file) |
| Object-safety, no-DRY, no-unwrap, doc-comment standards | Code style of the host's own crates |

---

## 10. Consumers Provide

To run a Liteclaw-based application, the host must supply:

1. **A `Runtime` builder configuration** — provider, channel, tools, memory,
   system prompt, max iterations, security policy.
2. **An event loop driver** — `runtime.run()` for a single-channel loop, or
   per-call `runtime.chat_session(&mut session, msg)` for integration with an
   existing event loop.
3. **A `Channel` implementation** for the user's transport — the host
   decides which messaging platforms to support and how to authenticate.
4. **A tool registry** — `RuntimeBuilder::tool(...)` for each capability the
   agent can invoke. Tools are host-defined; Liteclaw ships only defaults.
5. **A `Memory` backend** — the host picks `InMemoryBackend` for stateless
   hosts, `SqliteMemory` for embedded devices, or a custom backend for
   enterprise deployments.
6. **A tracing subscriber** — `tracing_subscriber::fmt::init()` for
   development, OTLP for production, `tracing-wasm` for WASM. Liteclaw
   emits spans; the host decides where they go.
7. **A workspace directory** (if using `SqliteMemory` or the skill system) —
   the host picks where Liteclaw writes its persistent state.

---

## 11. Style

Docs are written in a **terse, code-first** style:

- **Show, don't tell.** Every abstract claim is followed by a Rust snippet
  or a concrete example.
- **Cite, don't paraphrase.** Every claim about ZeroClaw or Hermes behavior
  is followed by a `file:line` citation.
- **No marketing.** The word "powerful" is banned. So is "seamless",
  "effortless", "blazing-fast", "next-generation". If a feature is good, the
  code speaks for itself.
- **Tables over prose** for inventories, status, and cross-references.
- **Bullet points over sentences** for lists, decision criteria, and
  constraints.
- **One sentence per line** in Mermaid diagrams and sequence blocks.

---

## 12. Required Reading Order

Read the docs in this order. Each doc depends on the ones before it.

1. **`docs/project-overview.md`** (this document) — vision, mission, boundaries.
2. **`docs/architecture.md`** — the system map: workspace layout, trait
   surface, runtime kernel, defaults, security policy, cross-compile.
3. **`docs/library-docs.md`** — the consumer-facing entry point: how to
   embed Liteclaw, plug in adapters, drive the runtime.
4. **`docs/build-plan.md`** — the implementation roadmap: which spec lands
   in which phase, exit criteria, risk register.
5. **`docs/code-standards.md`** — the engineering rules: type safety, error
   handling, object safety, doc-comment standards, inline-citation rule.
6. **`docs/progress-tracker.md`** — the live status of every spec, ADR,
   and trait in the project.
7. **`docs/features/<feature>/overview.md`** — for each feature the host
   uses. See `docs/build-plan.md` §"Feature matrix" for the current list.
8. **`docs/abi/*.md`** — low-level details of each kernel ABI module
   (`learning`, `hooks`, `context`, `memory`, `provider`, `channel`, `tool`).
9. **`docs/specs/<feature>/*.md`** — per-mechanism deep specs, with full
   execution flow, state machines, and error paths.
10. **`docs/decisions/ADR-*.md`** — architectural decisions, alternatives
    considered, consequences.
11. **`docs/diagrams/*.md`** — visual maps: Mermaid sequence diagrams,
    state diagrams, call graphs.
12. **`docs/schemas/*.md`** — cross-cutting schemas (memory entries, skill
    frontmatter, turn context, curator state, user profile).
13. **`docs/guides/*.md`** — host-integration patterns: API server, ACP,
    CLI, Tauri, mobile, web, scheduler, voice/TTS, browser automation.
14. **`docs/query_layer.md`** — the `Memory` query API reference (recall,
    store, FTS5, `MemoryCategory` semantics).
15. **`docs/research/*.md`** — source-of-truth research notes (one per
    upstream feature investigated).

**External references (read alongside, not as part of `docs/`)**:

- `hermes-agent/` — the reference host integration. See
  `hermes-agent/website/docs/developer-guide/architecture.md` and
  `hermes-agent/website/docs/developer-guide/programmatic-integration.md`.
- `zeroclaw/` — the architectural ancestor. See
  `zeroclaw/docs/book/src/architecture/overview.md` and
  `zeroclaw/crates/zeroclaw-api/src/{provider,channel,tool,memory_traits,observability_traits,runtime_traits,peripherals_traits}.rs`.
- `my_research/` — historical research notes preserved from earlier
  investigation passes. Treated as read-only historical material.
