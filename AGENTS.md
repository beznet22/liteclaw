# Agent Instructions

## Package Manager
Use **cargo** to manage dependencies and build targets:
* Build: `cargo build`
* Test: `cargo test`
* Add crate: `cargo add <crate> --package <package-name>` (always use `cargo add` to fetch the latest version)
* Create crate: `cargo new --lib --vcs none crates/<name>` (always use `--vcs none` to prevent nested git repositories)

## Commit Attribution
AI commits MUST include:
```
Co-Authored-By: Antigravity <antigravity@google.com>
```

## File-Scoped Commands
| Task | Command |
|------|---------|
| Build | `cargo build --package <package>` |
| Test | `cargo test --package <package>` |
| Check | `cargo check --package <package>` |
| Clippy | `cargo clippy --package <package>` |
| Format | `cargo fmt --all` |

## Type Safety
Enforce full type safety at all times:
* **No `unwrap()` or `expect()`** in production paths. Propagate errors via `?` or document the invariant that makes panic impossible.
* **No `#[allow(dead_code)]`** or `_var` prefixes to silence the compiler. Delete unused code, wire it in, or open a follow-up issue.
* **No `as` casts** that truncate or lose data. Use `TryFrom`/`TryInto` with proper error handling.
* **All public APIs return `Result`** for fallible operations. Use `anyhow::Result` as the default surface; use `thiserror` for structured error types where callers need to match variants.
* **Trait objects must be object-safe**. Verify with `let _: Box<dyn Trait>;` compile tests.

## Reference Codebase
Before implementing any trait, type, module, or pattern, **read the relevant production code from the ZeroClaw codebase** at `zeroclaw/` in this workspace. Do not reinvent the wheel.

| Liteclaw module | Read first |
|-----------------|------------|
| Provider trait & types | `zeroclaw/crates/zeroclaw-api/src/model_provider.rs` |
| Channel trait & types | `zeroclaw/crates/zeroclaw-api/src/channel.rs` |
| Tool trait & types | `zeroclaw/crates/zeroclaw-api/src/tool.rs` |
| Memory trait & types | `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs` |
| Runtime adapter | `zeroclaw/crates/zeroclaw-api/src/runtime_traits.rs` |
| Agent loop | `zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs` |
| OpenAI-compatible provider | `zeroclaw/crates/zeroclaw-providers/src/compatible.rs` |
| Tool dispatch | `zeroclaw/crates/zeroclaw-runtime/src/agent/dispatcher.rs` |

Adapt patterns to Liteclaw's minimal scope — strip what isn't needed, but preserve the structural decisions (error handling, type shapes, method signatures) from proven production code.

## Testing (TDD)
Enforce test-driven development. Write tests **before or alongside** implementation, never as an afterthought.

* **Integration tests live at workspace root** in `tests/` (e.g. `tests/test_component.rs`, `tests/test_integration.rs`). Unit tests stay inline as `#[cfg(test)] mod tests` within the source file.
* **Read ZeroClaw tests first**. Before writing any test, read the corresponding test code from the ZeroClaw codebase to understand real-world scenarios:

| Test area | Read first |
|-----------|------------|
| Agent loop & tool dispatch | `zeroclaw/crates/zeroclaw-runtime/src/agent/tests.rs` |
| Channel trait & messages | `zeroclaw/crates/zeroclaw-api/src/channel.rs` (inline tests) |
| Memory trait & entries | `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs` (inline tests) |
| Runtime adapter | `zeroclaw/crates/zeroclaw-api/src/runtime_traits.rs` (inline tests) |
| Component tests | `zeroclaw/tests/test_component.rs` |
| Architecture invariants | `zeroclaw/tests/test_architecture.rs` |

* **No dummy tests**. Every test must validate a real-world scenario: round-trip serialization, error propagation, trait object dispatch, iteration cap enforcement, category filtering, etc. Tests like `assert!(true)` or `fn it_works()` are rejected.
* **Test error paths**, not just happy paths. Verify that malformed input, unknown tool names, provider failures, and iteration limits produce the correct `Result::Err` or fallback behavior.

## Key Conventions
* **Workspace layout**: Root `Cargo.toml` is a virtual workspace. All crates live under `crates/*`.
* **Crate isolation**: Avoid relative path dependencies outside the workspace.
* **Imports**: Use explicit crate-relative paths or re-exports in public library API surfaces.
* **TLS/SSL Cross-Compilation**: Strictly enforce `rustls` instead of `native-tls` to support cross-compilation (e.g. Android ARM64). For crates like `reqwest`, always set `default-features = false` and enable the `rustls` or `rustls-tls` feature.

## Documentation
The project is in the **documentation phase**. No code lands until every spec is reviewed and approved. The doc tree is the single source of truth for design decisions; ADRs (`docs/decisions/ADR-*.md`) record the choices, and `docs/architecture.md` is the canonical trait/runtime surface.

### Required Reading Order
Read in this order. Each doc depends on the ones before it.

| # | Doc | Purpose |
|---|-----|---------|
| 1 | `docs/project-overview.md` | Vision, mission, boundaries, non-goals, success criteria, reading order |
| 2 | `docs/architecture.md` | System map: workspace layout, trait surface, runtime kernel, defaults, security policy, cross-compile |
| 3 | `docs/library-docs.md` | Consumer-facing entry point: how to embed Liteclaw, plug in adapters, drive the runtime |
| 4 | `docs/build-plan.md` | 9-phase implementation roadmap with deliverables, dependencies, exit criteria, risk register |
| 5 | `docs/code-standards.md` | Engineering rules: type safety, error handling, object safety, doc-comment standards, inline-citation rule |
| 6 | `docs/progress-tracker.md` | Live status of every spec, ADR, ABI trait, schema, and diagram |
| 7 | `docs/features/<feature>/overview.md` | Per-feature overview (when those land per `docs/build-plan.md` §3) |
| 8 | `docs/abi/*.md` | Per-module kernel ABI surface (Provider, Channel, Tool, Memory, LearningHook, HookHandler, ContextProvider) |
| 9 | `docs/specs/<feature>/*.md` | Per-mechanism deep specs with full execution flow, state machines, error paths |
| 10 | `docs/decisions/ADR-*.md` | Architectural decisions: context, decision, rationale, alternatives, consequences, citations |
| 11 | `docs/diagrams/*.md` | Mermaid sequence/state/call-graph diagrams |
| 12 | `docs/schemas/*.md` | Cross-cutting schemas (memory entries, skill frontmatter, turn context, curator state, user profile) |
| 13 | `docs/guides/*.md` | Host-integration patterns (CLI, Tauri, server, WASM, mobile, scheduler, voice, browser) |
| 14 | `docs/query_layer.md` | `Memory` query API reference (recall, store, FTS5, `MemoryCategory` semantics) |
| 15 | `docs/research/*.md` | Source-of-truth research notes (one per upstream feature investigated) |

### Documentation Conventions
Every doc, spec, ADR, and code comment in the project follows these rules. The full text is in `docs/code-standards.md` §5; this is the index.

| Rule | Source |
|------|--------|
| Every public type has a doc comment | `docs/code-standards.md` §5.1 |
| Every public function has a doc comment with an example | `docs/code-standards.md` §5.2 |
| Every claim about ZeroClaw or Hermes cites `file:line` inline | `docs/code-standards.md` §5.3 |
| Every non-obvious architectural choice gets an ADR before code lands | `docs/code-standards.md` §5.4 |
| Spec docs follow the 11-section template (Purpose → Open Questions) | `docs/build-plan.md` §7 |
| Host-specific concerns land in `docs/guides/`, never in `docs/specs/` | `docs/project-overview.md` §7 |
| No code lands until the corresponding spec is reviewed and approved | `docs/build-plan.md` §9 |

### Docs File Map
One-line summary of every doc file. Status flags are in `docs/progress-tracker.md`.

| Path | Purpose |
|------|---------|
| `docs/project-overview.md` | Vision, mission, boundaries, non-goals, success criteria, reading order |
| `docs/architecture.md` | The system map: workspace layout, kernel ABI, runtime kernel, defaults, security, cross-compile |
| `docs/library-docs.md` | Consumer-facing entry point: 4 traits, Runtime builder, session/streaming/tool/channel patterns, examples, tests |
| `docs/build-plan.md` | 9-phase roadmap: deliverables, dependencies, exit criteria, feature matrix, risk register |
| `docs/code-standards.md` | Engineering rules (Type Safety, Error Handling, Object Safety, TLS, Doc Standards, Citations, ADRs) |
| `docs/progress-tracker.md` | Live status: 134 items across 22 tables, one row per spec/ADR/trait/schema/diagram |
| `docs/query_layer.md` | `Memory` query API reference: trait, execution flow, FTS5, per-backend behavior, error paths |
| `docs/abi/<module>.md` | Per-module kernel ABI summary (one-page each) |
| `docs/specs/<feature>/*.md` | Per-mechanism deep specs with full execution flow |
| `docs/features/<feature>/overview.md` | Per-feature parent overview |
| `docs/decisions/ADR-*.md` | Architectural decision records (one per non-obvious choice) |
| `docs/diagrams/*.md` | Mermaid sequence/state/call-graph diagrams |
| `docs/schemas/*.md` | Cross-cutting schemas |
| `docs/guides/*.md` | Host-integration patterns (host/mobile/desktop/web/CLI/platform concerns) |
| `docs/research/*.md` | Source-of-truth research notes |
| `hermes-agent/` | Reference host integration (read alongside, not as part of `docs/`) |
| `zeroclaw/` | Architectural ancestor (read alongside, not as part of `docs/`) |
| `my_research/` | Historical research notes, preserved read-only |

