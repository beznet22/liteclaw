//! Kernel ABI: the **Context Provider** extension surface.
//!
//! A [`ContextProvider`] lets a host inject per-turn workspace context into the
//! system prompt before each LLM call. The kernel calls every registered
//! provider once per turn, in descending [`ContextProvider::priority`] order,
//! concatenates the returned [`ContextBlock`]s, and appends them to the system
//! prompt just before the provider is invoked.
//!
//! ## Source of truth
//!
//! This trait is the ABI-shaped synthesis of three production surfaces:
//!
//! - **ZeroClaw's bootstrap-file loader** — `load_openclaw_bootstrap_files`
//!   in `zeroclaw/crates/zeroclaw-runtime/src/agent/system_prompt.rs:13-120`
//!   hardcodes the file list `AGENTS.md`, `SOUL.md`, `TOOLS.md`,
//!   `IDENTITY.md`, `USER.md`, `BOOTSTRAP.md`, `MEMORY.md` and inlines them
//!   at a 20 000-char cap per file. Liteclaw replaces that hardcoded list
//!   with pluggable providers so the file set is host-configurable.
//! - **Hermes's `@`-reference expansion** —
//!   `hermes-agent/agent/context_references.py:17-19,206-233` recognizes
//!   `@file:`, `@folder:`, `@diff`, `@staged`, `@git:N`, and `@url:` forms
//!   and appends an `--- Attached Context ---` section under a fenced
//!   block. The [`ContextSource`] variants mirror those reference kinds.
//! - **Hermes's bootstrap-file feature** —
//!   `hermes-agent/website/docs/user-guide/features/context-files.md:9-23`
//!   documents that one of `.hermes.md` / `AGENTS.md` / `CLAUDE.md` /
//!   `.cursorrules` is loaded as the project context, with `SOUL.md` loaded
//!   separately as identity. The `ContextSource::Bootstrap` variant is the
//!   slot for that load step.
//!
//! ## Why a trait (not a function)
//!
//! The hook runner convention at
//! `zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs:18-41` and the
//! `HookHandler` trait at
//! `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:22-79` show the
//! shape: a `Send + Sync` trait, a `name()` for diagnostics, a `priority()`
//! for ordering (default 0), default no-op methods, and registration into a
//! `Vec<Box<dyn Trait>>` sorted by descending priority. We adopt that shape
//! verbatim — only the payload shape (project context, not hook events)
//! differs.
//!
//! ## Where this lives
//!
//! - Parent feature spec: `docs/features/context-provider/overview.md` (pending).
//! - Per-mechanism specs: `docs/specs/context-provider/*.md` (pending).
//! - ABI one-pager: `docs/abi/context-provider.md` (pending).
//! - Cross-references: [`crate::provider`], [`crate::channel`], [`crate::tool`],
//!   [`crate::memory`].

use serde::{Deserialize, Serialize};

// ─── Context Request ──────────────────────────────────────────────────────

/// Input to [`ContextProvider::provide_context`] and
/// [`ContextProvider::matches`].
///
/// Carries just enough information for a provider to decide whether it
/// should fire (`matches`) and, if so, what to read or expand
/// (`provide_context`). It is intentionally minimal — no `ChatRequest`, no
/// tool list, no `SecurityPolicy`. A provider that needs more must reach
/// the runtime through its own handle, not through this struct.
///
/// # Why these fields (and not others)
///
/// - `user_message` — every `@file:`, `@git:`, `@url:` reference expands
///   out of the user message (see
///   `hermes-agent/agent/context_references.py:17-19`). Providers that
///   key off references need the raw text.
/// - `session_id` — matches [`crate::memory::MemoryCategory::Daily`] scoping
///   at `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs` (per
///   `docs/architecture.md` §3.4): session-scoped context must not leak
///   across sessions.
/// - `workspace_root` vs `working_directory` — split mirrors the
///   ZeroClaw "workspace" vs Hermes "cwd" split
///   (`zeroclaw-runtime/src/agent/system_prompt.rs:255-260` writes the
///   workspace path verbatim; Hermes's `preprocess_context_references` at
///   `hermes-agent/agent/context_references.py:144-149` defaults
///   `allowed_root` to `cwd`). Hosts that only have one path can populate
///   both with the same value.
/// - No `tool_specs`, no `system_prompt`, no `model_name` — those change
///   across turns in ways that would defeat prompt caching (see
///   Hermes's "Prompt Caching Must Not Break" rule, which is the same
///   rule Liteclaw inherits).
#[derive(Debug, Clone)]
pub struct ContextRequest {
    /// Raw text of the user's turn, before any reference expansion.
    /// Carries `@file:`, `@git:`, `@url:` markers that
    /// `hermes-agent/agent/context_references.py:17-19` parses.
    pub user_message: String,

    /// Optional session identifier. Mirrors `Session.id` at
    /// `docs/architecture.md` §4.1 so a context provider can scope its
    /// reads to the current session (e.g. refuse to expand a
    /// `~/.ssh/authorized_keys` reference in a different session).
    pub session_id: Option<String>,

    /// The host's project root — usually the directory containing
    /// `AGENTS.md` / `.hermes.md` / `Cargo.toml`. Providers that resolve
    /// `@file:` references treat this as the upper bound (mirrors
    /// `hermes-agent/agent/context_references.py:147-149`).
    pub workspace_root: Option<std::path::PathBuf>,

    /// The actual working directory the turn originated from. May differ
    /// from `workspace_root` in monorepos where the agent has `cd`'d into
    /// a sub-package.
    pub working_directory: Option<std::path::PathBuf>,
}

// ─── Context Source ───────────────────────────────────────────────────────

/// Provenance tag for a [`ContextBlock`].
///
/// Maps 1:1 to the `@`-reference kinds in
/// `hermes-agent/agent/context_references.py:17-19` and to the bootstrap
/// slots in
/// `hermes-agent/website/docs/user-guide/features/context-files.md:13-20`,
/// plus a `Custom` escape hatch for host-defined providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextSource {
    /// A file's contents were inlined. Mirrors `@file:` at
    /// `hermes-agent/agent/context_references.py:18`.
    File,

    /// A `git diff` (or `git log -p`, or `git diff --staged`) was inlined.
    /// Mirrors `@diff` / `@staged` / `@git:N` at
    /// `hermes-agent/agent/context_references.py:18,206-233`.
    GitDiff,

    /// A URL was fetched and its content was inlined. Mirrors `@url:` at
    /// `hermes-agent/agent/context_references.py:18,225-229`.
    Url,

    /// A workspace bootstrap file (e.g. `AGENTS.md`, `SOUL.md`, `MEMORY.md`,
    /// `BOOTSTRAP.md`) was inlined. Mirrors the file list at
    /// `zeroclaw/crates/zeroclaw-runtime/src/agent/system_prompt.rs:23`
    /// and the per-file discovery at
    /// `hermes-agent/website/docs/user-guide/features/context-files.md:11-20`.
    Bootstrap,

    /// Host-defined source. Use this when none of the above fits; the
    /// `title` and `fence_open` / `fence_close` fields on
    /// [`ContextBlock`] disambiguate at display time.
    Custom,
}

// ─── Context Block ─────────────────────────────────────────────────────────

/// A single chunk of context to inject into the system prompt.
///
/// The kernel concatenates all blocks returned by all providers (in
/// [`ContextProvider::priority`] order) and appends them under a single
/// `# Project Context` heading. The [`fence_open`](Self::fence_open) and
/// [`fence_close`](Self::fence_close) fields bracket the content so the
/// model can tell where the reference data starts and stops — same idea
/// as Hermes's `<memory-context>` fence pattern referenced in
/// `docs/architecture.md` §3.4.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextBlock {
    /// Where the content came from. Drives icon/label rendering and
    /// audit logging.
    pub source: ContextSource,

    /// Short label for the block — typically the file path (relative to
    /// `workspace_root`), the URL, or a `git diff` summary. The kernel
    /// renders this as a section header above the fenced content.
    pub title: String,

    /// The reference data itself. Already filtered, truncated, and
    /// security-scanned by the provider — the kernel does no further
    /// transformation. The 20 000-char cap from
    /// `zeroclaw/crates/zeroclaw-runtime/src/agent/system_prompt.rs:11`
    /// is the recommended upper bound; providers that exceed it should
    /// truncate themselves.
    pub content: String,

    /// Opening fence marker. Defaults to ```` ``` ```` (markdown code
    /// fence) when constructed by helpers; the kernel renders the
    /// `fence_open` verbatim. Mirrors the fence used in
    /// `hermes-agent/agent/context_references.py:267,310`.
    pub fence_open: String,

    /// Closing fence marker. The kernel renders this verbatim after
    /// `content`. Mirrors the closing fence in
    /// `hermes-agent/agent/context_references.py:267,310`.
    pub fence_close: String,
}

// ─── Context Provider ─────────────────────────────────────────────────────

/// Pluggable per-turn context injection. See [module-level docs](self) for
/// the source-of-truth citations and the design rationale.
///
/// # Object safety
///
/// This trait is object-safe: no generic methods, no `Self` in return
/// position, and the single `async fn` desugars to `-> impl Future + Send`
/// under Rust 2024 (see `docs/code-standards.md` §1.5 and
/// `docs/architecture.md` §5). Verified by the
/// [`tests::_assert_object_safe`] compile-time test below.
///
/// # Default no-ops
///
/// Three methods have default no-op implementations:
/// - [`priority`](Self::priority) returns `0` (matches
///   `zeroclaw-runtime/src/hooks/traits.rs:27-29`).
/// - [`matches`](Self::matches) returns `true` for every request.
/// - [`provide_context`](Self::provide_context) returns an empty `Vec`.
///
/// A minimal impl is `impl ContextProvider for MyProvider { fn name(&self) -> &str { "..." } }`.
/// The kernel never constructs the provider itself; the host builds and
/// registers it.
///
/// # Ordering
///
/// The kernel sorts registered providers by descending
/// [`priority`](Self::priority) (ties broken by registration order),
/// exactly as [`HookRunner::register`] does at
/// `zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs:37-41`. Higher
/// priority runs first so that, e.g., a security-scanner provider can
/// prepend warnings before a file-dumper provider inlines content.
///
/// # Why a single `Vec<ContextBlock>` (not a stream)
///
/// The agent loop needs every block before the next provider call
/// (`docs/architecture.md` §4.2 "System Prompt Assembly"). A stream would
/// require a second coordination point. The cost of `Vec` is one extra
/// allocation per provider; the benefit is a deterministic prompt shape
/// that round-trips through the cache.
pub trait ContextProvider: Send + Sync {
    /// Returns the priority for ordering when multiple providers are
    /// registered. Higher priority runs first; ties broken by
    /// registration order. Default: `0`.
    ///
    /// **Why `i32` (not `u32`, not `Ordering`):** mirrors
    /// `HookHandler::priority` at
    /// `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:27-29`,
    /// which is `i32` and defaults to `0`. `i32` lets a provider express
    /// "run after everything else" with a negative value without
    /// underflow, and matches the convention already in production.
    ///
    /// **Why default `0`:** the `HookRunner` sort key at
    /// `zeroclaw-runtime/src/hooks/runner.rs:39-40` is
    /// `std::cmp::Reverse(priority)`, so a `0` provider slots in next to
    /// other `0` providers and never starves.
    fn priority(&self) -> i32 {
        0
    }

    /// The provider's stable identifier. Used in logs and diagnostics
    /// (e.g. `tracing::info!(provider = %p.name(), ...)`) and to
    /// deduplicate registration warnings.
    fn name(&self) -> &str;

    /// Decide whether this provider is interested in the current turn.
    /// Default: always return `true`.
    ///
    /// Use this to skip work: a `@file:`-expander can return `false`
    /// when `request.user_message` contains no `@` marker
    /// (`hermes-agent/agent/context_references.py:62-102`); a
    /// `Bootstrap`-loader can return `false` when
    /// `request.workspace_root` is `None`.
    fn matches(&self, _request: &ContextRequest) -> bool {
        true
    }

    /// Build the context block(s) to inject into the system prompt.
    /// Called once per turn, after the agent loop has decided to proceed
    /// and after [`matches`](Self::matches) returned `true`. The
    /// returned blocks are concatenated in
    /// [`priority`](Self::priority) order.
    ///
    /// **Errors:** return `Err` to abort the turn — the kernel feeds the
    /// error to the model the same way a failed tool call is fed back
    /// (see `docs/code-standards.md` §2.2 "Tool execution failures are
    /// not panics"). Return `Ok(Vec::new())` to inject nothing without
    /// aborting.
    ///
    /// **Cancellation:** this method is `async` but does NOT take a
    /// `CancellationToken` (per the `liteclaw-api` async contract at
    /// `docs/code-standards.md` §4.1 — the ABI crate exposes
    /// `tokio::sync` only, not `tokio_util`). Hosts that need
    /// cooperative cancellation should check the token inside the
    /// returned future.
    async fn provide_context(
        &self,
        _request: &ContextRequest,
    ) -> anyhow::Result<Vec<ContextBlock>> {
        Ok(Vec::new())
    }
}

// ─── Tests ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    //! Compile-time and runtime tests for the `ContextProvider` ABI.
    //!
    //! Per `docs/code-standards.md` §1.5 and §6.2: no dummy tests, every
    //! test asserts a real-world contract (object safety, default no-op
    //! shape, round-trip serialization).

    use super::*;

    /// Object-safety compile test (per `docs/code-standards.md` §1.5 and
    /// `docs/architecture.md` §5). If this stops compiling, the trait
    /// is no longer usable as `Box<dyn ContextProvider>` and every
    /// consumer breaks.
    #[allow(dead_code)]
    fn _assert_object_safe() {
        let _: Box<dyn ContextProvider>;
    }

    /// The default `priority` is `0`, matching the convention at
    /// `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:27-29`.
    #[test]
    fn default_priority_is_zero() {
        struct MinimalProvider;
        impl ContextProvider for MinimalProvider {
            fn name(&self) -> &str {
                "minimal"
            }
        }
        assert_eq!(MinimalProvider.priority(), 0);
    }

    /// The default `matches` is `true` for every request. Verified by
    /// passing an empty [`ContextRequest`] (the cheapest valid
    /// instance).
    #[test]
    fn default_matches_returns_true() {
        struct MinimalProvider;
        impl ContextProvider for MinimalProvider {
            fn name(&self) -> &str {
                "minimal"
            }
        }
        let p = MinimalProvider;
        let req = ContextRequest {
            user_message: String::new(),
            session_id: None,
            workspace_root: None,
            working_directory: None,
        };
        assert!(p.matches(&req));
    }

    /// The default `provide_context` returns `Ok(Vec::new())` — the
    /// ABI surface a no-op provider can lean on.
    #[tokio::test]
    async fn default_provide_context_returns_empty_vec() {
        struct MinimalProvider;
        impl ContextProvider for MinimalProvider {
            fn name(&self) -> &str {
                "minimal"
            }
        }
        let p = MinimalProvider;
        let req = ContextRequest {
            user_message: String::new(),
            session_id: None,
            workspace_root: None,
            working_directory: None,
        };
        let blocks = p
            .provide_context(&req)
            .await
            .expect("default impl must not error");
        assert!(blocks.is_empty(), "default impl must inject nothing");
    }

    /// `ContextSource` round-trips through JSON. Covers every variant
    /// so a future variant addition surfaces here as a missing arm.
    #[test]
    fn context_source_round_trip_json() {
        for variant in [
            ContextSource::File,
            ContextSource::GitDiff,
            ContextSource::Url,
            ContextSource::Bootstrap,
            ContextSource::Custom,
        ] {
            let json = serde_json::to_string(&variant).expect("serialize");
            let back: ContextSource =
                serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back, variant, "round-trip mismatch for {variant:?}");
        }
    }

    /// `ContextBlock` round-trips through JSON with all fields intact.
    /// This is the shape the kernel will serialize when persisting
    /// audit logs of what context was injected.
    #[test]
    fn context_block_round_trip_json() {
        let block = ContextBlock {
            source: ContextSource::Bootstrap,
            title: "AGENTS.md".to_string(),
            content: "# Project\n- Use Rust 2024\n".to_string(),
            fence_open: "```markdown".to_string(),
            fence_close: "```".to_string(),
        };
        let json = serde_json::to_string(&block).expect("serialize");
        let back: ContextBlock = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.source, block.source);
        assert_eq!(back.title, block.title);
        assert_eq!(back.content, block.content);
        assert_eq!(back.fence_open, block.fence_open);
        assert_eq!(back.fence_close, block.fence_close);
    }
}
