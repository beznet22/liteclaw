# Core — Context Files

> **Status**: Draft, awaiting review. Source: `crates/api/src/context.rs` (410 lines). ABI: `docs/abi/context.md` (248 lines). Architecture: `docs/architecture.md` §1, §3, §4.2. Standards: `docs/code-standards.md` §1, §2, §5.

---

## 1. Purpose

Context Files are workspace-level documents the agent should be aware
of on every turn — `AGENTS.md`, `SOUL.md`, `USER.md`, `BOOTSTRAP.md`,
`MEMORY.md`, `CLAUDE.md`, `.hermes.md`, `.cursorrules`. ZeroClaw
hardcodes the file list at
`zeroclaw-runtime/src/agent/system_prompt.rs:23,30-33,38-40` inside
`load_openclaw_bootstrap_files` (`:13-41`). Liteclaw makes this
pluggable via the `ContextProvider` trait
(`crates/api/src/context.rs:230-291`).

A host registers one or more `ContextProvider` impls. Per turn, the
runtime sorts providers by descending `priority()`
(`crates/api/src/context.rs:215-221`), calls `matches(&request)` to
filter, calls `provide_context(&request)` on those that match,
concatenates the returned `ContextBlock`s in priority order, fences
each with its own `fence_open` / `fence_close`, and injects the result
into the system prompt just before the LLM is called
(`docs/architecture.md` §4.2, lines 409-441). The sister spec,
`docs/specs/core/context-references.md` (pending), covers
`@file:` / `@git:` / `@url:` expansion.

---

## 2. Source of Truth

- `zeroclaw-runtime/src/agent/system_prompt.rs:11` — `BOOTSTRAP_MAX_CHARS = 20_000`.
- `zeroclaw-runtime/src/agent/system_prompt.rs:13-41` — `load_openclaw_bootstrap_files` (the hardcoded pattern this spec replaces).
- `zeroclaw-runtime/src/agent/system_prompt.rs:23,30-33,38-40` — the static file slice plus conditional `BOOTSTRAP.md` / `MEMORY.md` inserts.
- `zeroclaw-runtime/src/agent/system_prompt.rs:255-260,262-311` — workspace line and `## Project Context` section.
- `zeroclaw-runtime/src/agent/system_prompt.rs:379-421` — `inject_workspace_file` (truncation and missing-file pattern).
- `hermes-agent/website/docs/user-guide/features/context-files.md:13-20` — Hermes's supported file list.
- `hermes-agent/website/docs/user-guide/features/context-files.md:103-114` — Hermes's startup load flow.
- `hermes-agent/website/docs/user-guide/features/context-files.md:170-183` — Hermes's 20,000-char cap and truncation marker.
- `hermes-agent/website/docs/user-guide/features/context-files.md:147-168` — Hermes's prompt-injection scanner (out of scope; owned by the host).
- `crates/api/src/context.rs:85-108, 119-145, 158-187, 230-291, 309-312` — `ContextRequest`, `ContextSource`, `ContextBlock`, `ContextProvider`, object-safety test.
- `docs/abi/context.md:48-66, 193-199` — the one-page trait summary and fence policy.
- `docs/architecture.md:117-279, 409-441` — Kernel ABI and system prompt assembly.
- `docs/code-standards.md:21-49, 192-206, 288-301` — type safety, error logging, doc comments.
- `docs/decisions/ADR-05-HooksTraitShape.md` — the priority / default no-op / `Vec<Box<dyn Trait>>` convention mirrored here.

---

## 3. Kernel ABI Surface

Copied verbatim from `crates/api/src/context.rs`. No new types. No method bodies.

### 3.1 `pub trait ContextProvider: Send + Sync`

`crates/api/src/context.rs:230-291`:

```rust
pub trait ContextProvider: Send + Sync {
    fn priority(&self) -> i32 {
        0
    }

    fn name(&self) -> &str;

    fn matches(&self, _request: &ContextRequest) -> bool {
        true
    }

    async fn provide_context(
        &self,
        _request: &ContextRequest,
    ) -> anyhow::Result<Vec<ContextBlock>> {
        Ok(Vec::new())
    }
}
```

Object-safety verified at `crates/api/src/context.rs:309-312` via a
compile-time `let _: Box<dyn ContextProvider>;` test.

### 3.2 `pub struct ContextRequest`

`crates/api/src/context.rs:85-108`:

```rust
#[derive(Debug, Clone)]
pub struct ContextRequest {
    /// Raw text of the user's turn, before any reference expansion.
    pub user_message: String,
    /// Optional session identifier.
    pub session_id: Option<String>,
    /// The host's project root — usually the directory containing
    /// `AGENTS.md` / `.hermes.md` / `Cargo.toml`.
    pub workspace_root: Option<std::path::PathBuf>,
    /// The actual working directory the turn originated from. May differ
    /// from `workspace_root` in monorepos where the agent has `cd`'d into
    /// a sub-package.
    pub working_directory: Option<std::path::PathBuf>,
}
```

### 3.3 `pub enum ContextSource`

`crates/api/src/context.rs:119-145`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextSource {
    /// A file's contents were inlined.
    File,
    /// A `git diff` (or `git log -p`, or `git diff --staged`) was inlined.
    GitDiff,
    /// A URL was fetched and its content was inlined.
    Url,
    /// A workspace bootstrap file (e.g. `AGENTS.md`, `SOUL.md`,
    /// `MEMORY.md`, `BOOTSTRAP.md`) was inlined.
    Bootstrap,
    /// Host-defined source.
    Custom,
}
```

### 3.4 `pub struct ContextBlock`

`crates/api/src/context.rs:158-187`:

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextBlock {
    /// Where the content came from. Drives icon/label rendering and
    /// audit logging.
    pub source: ContextSource,
    /// Short label for the block — typically the file path (relative to
    /// `workspace_root`).
    pub title: String,
    /// The reference data itself. Already filtered, truncated, and
    /// security-scanned by the provider.
    pub content: String,
    /// Opening fence marker.
    pub fence_open: String,
    /// Closing fence marker.
    pub fence_close: String,
}
```

---

## 4. Execution Flow

Per-turn steps. Numbered to match the agent loop in `docs/architecture.md:362-407`.

1. **Registration** — `RuntimeBuilder::context_provider(...)` at build time. Kernel stores providers in a `Vec<Box<dyn ContextProvider>>` (`crates/api/src/context.rs:230-291`, `docs/abi/context.md:140-146`).
2. **Per-turn: priority sort** — descending `priority()` (`crates/api/src/context.rs:215-221`, `docs/abi/context.md:142-146`). Higher priority runs first; ties broken by registration order. A `0` provider never starves (`crates/api/src/context.rs:242-245`).
3. **Per-turn: filter** — call `provider.matches(&request)` (`crates/api/src/context.rs:263-265`). Default returns `true`; `false` skips the provider for this turn (`docs/abi/context.md:148-154`).
4. **Per-turn: build blocks** — for each provider whose `matches` returned `true`, call `provider.provide_context(&request).await` (`crates/api/src/context.rs:285-290`). Default returns `Ok(Vec::new())` (`:288-290`). A `BootstrapContextProvider` reads the slot list and returns one `ContextBlock` per file that exists, each tagged `ContextSource::Bootstrap` (`crates/api/src/context.rs:119-145`).
5. **Per-turn: concatenate** — concatenate all `ContextBlock`s in priority order (`crates/api/src/context.rs:215-221`, `docs/abi/context.md:161-163`); for each block write `fence_open`, `content`, `fence_close` verbatim (`crates/api/src/context.rs:181-186`, `docs/abi/context.md:164-171`).
6. **Per-turn: inject** — prepend the concatenated string to the system prompt, after the host's `system_prompt` and before tool instructions and recalled memory context (`docs/architecture.md:412-428`, `docs/abi/context.md:160-163`).
7. **Per-turn: cache** — if the request hasn't changed (same `user_message` prefix, same `workspace_root`), reuse the cached concatenation; otherwise re-evaluate from step 2.

---

## 5. State Machine

A `ContextProvider`'s per-turn lifecycle, plus the cache sub-state. `Logged` is terminal-for-this-turn: `tracing::warn!` is logged (`docs/code-standards.md:198-206`) and the turn continues with the other providers' blocks (`docs/abi/context.md:208-215`). `Skipped` and `Built` both return to `Idle`. Cache key is `(user_message, workspace_root)`; invalidates on request change, not file mtime (see §11).

```mermaid
stateDiagram-v2
    [*] --> Registered
    Registered --> Idle: builder.context_provider(p)

    Idle --> Matching: turn arrives, kernel calls matches(&req)
    Matching --> Building: matches() returns true
    Matching --> Skipped: matches() returns false

    Building --> Built: provide_context().await returns Ok(blocks)
    Building --> Logged: provide_context().await returns Err
    Logged --> Idle: tracing::warn! logged; turn continues

    Built --> Idle: blocks injected into system prompt
    Skipped --> Idle: provider excluded this turn

    state Cache {
        [*] --> CacheMiss
        CacheMiss --> Building: cache key changed
        Building --> Cached: blocks stored under (user_message, workspace_root)
        Cached --> CacheHit: identical request arrives
        CacheHit --> Building: request diverges
    }
```

---

## 6. Error Paths

The only fallible method on `ContextProvider` is `provide_context` (`crates/api/src/context.rs:285-290`); it returns `anyhow::Result<Vec<ContextBlock>>` (`:288`).

| Case | Kernel behavior |
|------|-----------------|
| `provide_context` returns `Err` | Log `tracing::warn!(error = %e, provider = %p.name(), "context provider failed")`; continue with empty blocks for that provider. Turn is **not** affected (`docs/code-standards.md:192-206`). |
| `workspace_root` is `None` | Provider returns `Ok(Vec::new())`. No error, no log, no blocks. (Provider guards `None` internally — see `crates/api/src/context.rs:99-107`.) |
| A bootstrap file does not exist | Provider skips the file; emits no block. No error, no log. Mirrors `inject_workspace_file` at `zeroclaw-runtime/src/agent/system_prompt.rs:416-419`. |
| A bootstrap file exceeds 20,000 chars | Provider truncates to 20,000 chars, appends `...`, tags the block. The cap is the recommended upper bound (`crates/api/src/context.rs:171-175`), defined as `BOOTSTRAP_MAX_CHARS` at `zeroclaw-runtime/src/agent/system_prompt.rs:11`. Char-boundary-safe truncation at `:396-410`. |
| A bootstrap file is unreadable | Log `tracing::warn!`, skip the file. Mirrors the `Err(_)` arm of `inject_workspace_file` at `zeroclaw-runtime/src/agent/system_prompt.rs:416-419`. |
| A block has empty `fence_open` and `fence_close` | Kernel wraps `content` in default fences `<context>...</context>` as a safety net. |
| Two providers share the same `name(&str)` | Registration-time `tracing::warn!`. Kernel does not deduplicate (`docs/abi/context.md:213`). |
| Cancellation while `provide_context` is in flight | Host checks its own cancellation token inside the future; trait does not pass one (`crates/api/src/context.rs:279-284`, `docs/code-standards.md:270-283`). |

**Note on `Err` semantics.** Log-and-continue is the policy for this spec. The alternate — propagate `Err` to the model (`docs/abi/context.md:201-206`, `docs/architecture.md:479-486`) — is reserved for the `@`-reference expansion path (sister spec) where a single failed URL fetch is operationally meaningful. Bootstrap files are best-effort: a missing `SOUL.md` should not abort the turn.

---

## 7. Concrete Examples

No `unwrap()` / `expect()` in production paths (`docs/code-standards.md:21-49`); every `read_to_string` is `Result`-checked.

### 7.1 The default `BootstrapContextProvider`

```rust
use std::path::PathBuf;
use liteclaw_api::context::{
    ContextBlock, ContextProvider, ContextRequest, ContextSource,
};

pub struct BootstrapContextProvider {
    workspace_root: PathBuf,
    files: Vec<&'static str>,
}

impl BootstrapContextProvider {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            workspace_root,
            files: vec!["AGENTS.md", "SOUL.md", "USER.md",
                        "BOOTSTRAP.md", "MEMORY.md"],
        }
    }
}

impl ContextProvider for BootstrapContextProvider {
    fn priority(&self) -> i32 { 100 }
    fn name(&self) -> &str { "bootstrap" }
    fn matches(&self, _req: &ContextRequest) -> bool { true }

    async fn provide_context(
        &self,
        _req: &ContextRequest,
    ) -> anyhow::Result<Vec<ContextBlock>> {
        let mut blocks = Vec::new();
        for file in &self.files {
            let path = self.workspace_root.join(file);
            let content = match tokio::fs::read_to_string(&path).await {
                Ok(c) => c,
                Err(_) => continue, // missing/unreadable: skip, no error
            };
            let truncated = if content.chars().count() > 20_000 {
                let end = content
                    .char_indices()
                    .nth(20_000)
                    .map(|(i, _)| i)
                    .unwrap_or(content.len());
                format!("{}...", &content[..end])
            } else {
                content
            };
            blocks.push(ContextBlock {
                source: ContextSource::Bootstrap,
                title: file.to_string(),
                content: truncated,
                fence_open: "<bootstrap>".to_string(),
                fence_close: "</bootstrap>".to_string(),
            });
        }
        Ok(blocks)
    }
}
```

The slot list is the host's call: the constructor takes `files: Vec<&'static str>` (see §11). The 20,000-char cap mirrors `BOOTSTRAP_MAX_CHARS` (`zeroclaw-runtime/src/agent/system_prompt.rs:11`).

### 7.2 A project-docs provider (host-specific)

```rust
pub struct ProjectDocsProvider { workspace_root: PathBuf }

impl ProjectDocsProvider {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self { workspace_root }
    }
}

impl ContextProvider for ProjectDocsProvider {
    fn priority(&self) -> i32 { 50 } // lower than bootstrap
    fn name(&self) -> &str { "project-docs" }
    fn matches(&self, req: &ContextRequest) -> bool {
        let m = req.user_message.to_lowercase();
        m.contains("the project") || m.contains("readme")
    }
    async fn provide_context(
        &self,
        _req: &ContextRequest,
    ) -> anyhow::Result<Vec<ContextBlock>> {
        // Read docs/README.md and any docs/*.md the host ships.
        // Emit one ContextBlock per file with <project-docs> fences.
        Ok(Vec::new())
    }
}
```

### 7.3 Registration

```rust
let runtime = Runtime::builder()
    .context_provider(BootstrapContextProvider::new(workspace_root.clone()))
    .context_provider(ProjectDocsProvider::new(workspace_root.clone()))
    .build()?;
```

The kernel sorts the two providers by `priority()` descending (`crates/api/src/context.rs:215-221`): `BootstrapContextProvider` (100) runs first, then `ProjectDocsProvider` (50).

### 7.4 The injected system prompt (what the LLM sees)

```text
[host's system_prompt]

<bootstrap>AGENTS.md content here</bootstrap>
<bootstrap>SOUL.md content here</bootstrap>
<bootstrap>USER.md content here</bootstrap>
<project-docs>docs/architecture.md content here</project-docs>

[tool instructions]
[memory context]
```

The ordering is: host `system_prompt` → all `ContextBlock`s in priority order → tool instructions → memory context (`docs/architecture.md:412-428`).

---

## 8. Cross-References

- **ABI source**: `crates/api/src/context.rs:230-291` (trait), `:85-108` (`ContextRequest`), `:119-145` (`ContextSource`), `:158-187` (`ContextBlock`).
- **ABI one-pager**: `docs/abi/context.md` (248 lines).
- **Sister spec**: `docs/specs/core/context-references.md` (pending) — `@file:` / `@git:` / `@url:` expansion using the same trait.
- **ADRs**: `ADR-05-HooksTraitShape.md` (priority convention); `ADR-02-LearningHook.md` (adjacent trait shape).
- **Upstream**: `zeroclaw-runtime/src/agent/system_prompt.rs:13-41` (hardcoded pattern), `:11` (20,000-char cap); `hermes-agent/website/docs/user-guide/features/context-files.md:13-20, 103-114` (Hermes's file list and load flow).
- **Architecture**: `docs/architecture.md` §1, §3, §4.2.
- **Standards**: `docs/code-standards.md` §1.1, §2.3, §5.1-5.3.

---

## 9. Liteclaw Adaptation

This spec preserves the **library-not-platform** principle
(`docs/architecture.md:9-23`) by treating the bootstrap file set as a
host choice, not a framework constant:

- `ContextProvider` is a trait, not a hardcoded list. ZeroClaw's static `["AGENTS.md", "SOUL.md", "TOOLS.md", "IDENTITY.md", "USER.md"]` array (`zeroclaw-runtime/src/agent/system_prompt.rs:23`) becomes a `Send + Sync` trait (`crates/api/src/context.rs:230-291`) whose default no-ops let a host ship zero, one, or many providers.
- The slot list is a **default** `BootstrapContextProvider`, not a hardcoded list inside the runtime; the runtime never reads `AGENTS.md` directly. Hosts pick what matters for their domain (markdown-only: `["AGENTS.md", "CLAUDE.md", "SOUL.md"]`; financial-services: add `["RISK.md", "COMPLIANCE.md"]`).
- Per-turn injection is the runtime's job; the priority sort (`crates/api/src/context.rs:215-221`) and concatenation (`docs/abi/context.md:161-163`) are deterministic and testable. No host code runs in the assembly step.
- The fence pattern is per-block, not per-provider (`crates/api/src/context.rs:181-186`); the kernel renders fences verbatim.
- The 20,000-char cap is a **safety net**, not a hard limit (`crates/api/src/context.rs:171-175`). Providers that need more return multiple blocks; the kernel does not re-truncate (`docs/abi/context.md:193-199`).
- No `unwrap()` in the providers (`docs/code-standards.md:21-49`); errors are logged, not swallowed (`docs/code-standards.md:192-206`). A failed provider emits `tracing::warn!` and the turn continues.

---

## 10. Test Strategy

Behavior-driven cases (`docs/code-standards.md:374-393`); no
`assert!(true)`. Inline `#[cfg(test)] mod tests` for tests 1-4; the
agent loop for tests 5-14.

1. `bootstrap_provider_reads_agents_md` — tempdir with `AGENTS.md = "# Test"`; `provide_context` returns one block with `title == "AGENTS.md"`, `source == ContextSource::Bootstrap`.
2. `bootstrap_provider_skips_missing_file` — tempdir with `AGENTS.md` only; missing `SOUL.md` produces no block and no error.
3. `bootstrap_provider_truncates_long_file` — 25,000-char `AGENTS.md`; block's `content.len() == 20_000 + 3` (the `...` marker).
4. `bootstrap_provider_always_matches` — `matches(&req)` returns `true` for empty `ContextRequest` and for `workspace_root: None`.
5. `project_docs_provider_only_matches_keyword` — `user_message: "the project structure"` → `true`; `"what's the weather"` → `false`.
6. `priority_sort_highest_first` — three providers with priorities `0`, `100`, `50`; kernel calls them `100 → 50 → 0`. Sort key: `std::cmp::Reverse(priority)` (`crates/api/src/context.rs:215-221`, `zeroclaw-runtime/src/hooks/runner.rs:37-41`).
7. `concatenation_in_priority_order` — `BootstrapContextProvider` (100) and `ProjectDocsProvider` (50); bootstrap blocks appear **before** project-docs block.
8. `fence_wrapping` — rendered string is exactly `fence_open + content + fence_close` per block (`crates/api/src/context.rs:181-186`).
9. `cache_hit_on_same_request` — counter provider; two turns with identical request; `provide_context` count increases by 1.
10. `cache_miss_on_different_request` — same setup; two turns with different `user_message`; count increases by 2.
11. `error_in_provider_does_not_fail_turn` — provider returns `Err(anyhow::anyhow!("boom"))`; second provider returns one block; turn completes with the second block and the first error surfaces as `tracing::warn!`.
12. `fence_safety_net` — block with empty `fence_open` / `fence_close`; rendered block is wrapped in `<context>...</context>` by the kernel.
13. `multiple_providers_chain` — three providers, each returning one block; injected section contains three fenced blocks in priority order.
14. `empty_provider_chain` — zero providers; system prompt is `host.system_prompt + tool_instructions + memory_context` with no `## Project Context` section appended.

---

## 11. Open Questions

Decisions taken; alternatives deferred. None block implementation.

- **`ContextRequest` carries `system_prompt: &str`?** No. Would leak host identity into provider logic and break the provider-owns-correctness contract (`docs/abi/context.md:193-199`).
- **Mtime vs request-based cache invalidation?** Request change. Cache key is `(user_message, workspace_root)`. Mtime-based is a future extension.
- **Configurable bootstrap slot list?** Yes. The `BootstrapContextProvider` constructor takes `files: Vec<&'static str>`. ZeroClaw's list lives at `zeroclaw-runtime/src/agent/system_prompt.rs:23,30-33,38-40`.
- **Sync or async `matches`?** Sync. Cheap predicate, no I/O (`crates/api/src/context.rs:263-265`). Async would break object safety for the common case.
- **Configurable 20,000-char cap?** No, hardcoded (`crates/api/src/context.rs:171-175`, `BOOTSTRAP_MAX_CHARS` at `zeroclaw-runtime/src/agent/system_prompt.rs:11`). Providers that need more split into multiple blocks.
- **Propagate `Err` to model vs log-and-continue?** Log-and-continue for bootstrap. The `Err`-propagates-to-model pattern (`docs/architecture.md:479-486`) is reserved for the `@`-reference expansion path (sister spec). Hosts that need strict propagation wrap their `ContextProvider` and convert `Ok(Vec::new())` into `Err` when the block count is zero.
- **Deduplicate providers by `name(&str)`?** No. Registration-time `tracing::warn!` and continue (`docs/abi/context.md:213`). Dedup would change observable behavior for hosts that intentionally register two providers with the same name (e.g. one for `AGENTS.md` and one for `AGENTS.md.local`).
