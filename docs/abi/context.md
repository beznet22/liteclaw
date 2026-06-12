# Kernel ABI — `ContextProvider`

> Source trait: `crates/api/src/context.rs` (410 lines)
> Module: `liteclaw_api::context`
> Stability: Tier 1 ABI

## 1. Purpose

The `ContextProvider` trait is the per-turn context injection
extension point for the Liteclaw kernel. Before each LLM call, the
runtime calls every registered provider once, collects the returned
[`ContextBlock`]s, and concatenates them under a single
project-context heading appended to the system prompt. A host
implements `ContextProvider` to inject bootstrap files, `@file:` /
`@diff` / `@url:` expansions, or any other workspace-derived
context; the kernel handles ordering, fencing, and serialization.
The trait replaces ZeroClaw's hardcoded
`load_openclaw_bootstrap_files`
(`zeroclaw/crates/zeroclaw-runtime/src/agent/system_prompt.rs:13-120`,
a static `&[&str]` of bootstrap filenames), making the file set
host-configurable.

## 2. Source of Truth

ZeroClaw's hardcoded bootstrap loader at
`zeroclaw/crates/zeroclaw-runtime/src/agent/system_prompt.rs:13-41,23`
(static `AGENTS.md`, `SOUL.md`, `TOOLS.md`, `IDENTITY.md`, `USER.md`
plus conditional `BOOTSTRAP.md` / `MEMORY.md`); 20 000-char cap at
`:11`. Hermes's `@`-reference regex at
`hermes-agent/agent/context_references.py:17-19` and expansion at
`:206-233`; bootstrap slots at
`hermes-agent/website/docs/user-guide/features/context-files.md:9-23,13-20`;
fence pattern at
`hermes-agent/agent/context_references.py:267,310`. Hook-runner
shape adopted at `zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs:18-41`
and `hooks/traits.rs:22-79,27-29`. Liteclaw rules:
`docs/architecture.md` §3, §4.2, §5; `docs/code-standards.md` §1.1,
§1.5, §2.2, §4.1.

## 3. Kernel ABI Surface

One trait, three supporting types. No free functions, no
constructors, no enums beyond `ContextSource`.

### 3.1 `pub trait ContextProvider: Send + Sync`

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

Object safety verified at compile time
(`crates/api/src/context.rs:309-312`); three of the four methods
have default no-op implementations.

### 3.2 `pub struct ContextRequest`

```rust
#[derive(Debug, Clone)]
pub struct ContextRequest {
    /// Raw text of the user's turn, before any reference expansion.
    pub user_message: String,
    /// Optional session identifier.
    pub session_id: Option<String>,
    /// The host's project root.
    pub workspace_root: Option<std::path::PathBuf>,
    /// The actual working directory the turn originated from.
    pub working_directory: Option<std::path::PathBuf>,
}
```

Carries just enough for a provider to decide whether to fire
(`matches`) and what to read or expand (`provide_context`)
(`crates/api/src/context.rs:55-84`).

### 3.3 `pub enum ContextSource`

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

Maps 1:1 to Hermes's `@`-reference kinds
(`hermes-agent/agent/context_references.py:17-19`) and the bootstrap
slots at
`hermes-agent/website/docs/user-guide/features/context-files.md:13-20`,
plus a `Custom` escape hatch (`crates/api/src/context.rs:112-145`).

### 3.4 `pub struct ContextBlock`

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextBlock {
    pub source: ContextSource,
    pub title: String,
    pub content: String,
    pub fence_open: String,
    pub fence_close: String,
}
```

A single chunk of context. `content` is already filtered, truncated,
and security-scanned by the provider — the kernel does no further
transformation. The 20 000-char cap from
`zeroclaw/crates/zeroclaw-runtime/src/agent/system_prompt.rs:11` is
the recommended upper bound (`crates/api/src/context.rs:171-175`).

## 4. Execution Flow

The kernel calls `ContextProvider` methods in this order each turn:

1. **Registration** — the host builds a `Vec<Box<dyn ContextProvider>>`
   and passes it to the runtime builder. The kernel sorts in
   **descending** `priority` order (ties broken by registration),
   the same key used by
   `zeroclaw/crates/zeroclaw-runtime/src/hooks/runner.rs:37-41`. A
   `priority` of `0` slots in next to other `0` providers and never
   starves (`crates/api/src/context.rs:242-245`).
2. **Per-turn `matches()` check** — for each provider, in sorted
   order, the kernel calls `provider.matches(&request)`. A `@file:`
   expander returns `false` when `user_message` has no `@` marker
   (fast-path at
   `hermes-agent/agent/context_references.py:62-102`); a `Bootstrap`
   loader returns `false` when `workspace_root` is `None`
   (`crates/api/src/context.rs:257-262`). `false` skips the
   provider.

3. **`provide_context()` invocation** — for every provider where
   `matches()` returned `true`, the kernel calls
   `provider.provide_context(&request).await`. The method is
   `async fn`, desugars to `-> impl Future + Send` under Rust 2024
   (`docs/code-standards.md` §1.5).

4. **Block concatenation** — all returned blocks concatenate in
   sorted order under a `# Project Context` heading on the system prompt.

5. **Fence injection** — for each block, the kernel writes
   `fence_open`, `content`, `fence_close` verbatim (default
   ```` ``` ```` for both, matching
   `hermes-agent/agent/context_references.py:267,310`). The kernel
   does not validate, balance, or escape fences. Execution is
   synchronous: all `provide_context` futures resolve before the LLM
   call (`docs/architecture.md` §4.2; `crates/api/src/context.rs:223-229`).

## 5. Provider Composition

Multiple providers chain blocks through **priority ordering**, not
nesting; the kernel concatenates all returned blocks into a single
flat list with no parent/child or provider-to-provider communication
(`crates/api/src/context.rs:215-221`).

```rust
let providers: Vec<Box<dyn ContextProvider>> = vec![
    Box::new(SecurityScannerProvider::new()),    // priority 100
    Box::new(BootstrapFileProvider::new()),      // priority 50
    Box::new(AtReferenceExpander::new()),        // priority 0
];
```

Sorts to `[SecurityScanner, BootstrapFile, AtReference]` and
concatenates in that order. The 20 000-char cap is per-file, not
per-provider
(`zeroclaw/crates/zeroclaw-runtime/src/agent/system_prompt.rs:11`).

**Malformed fences.** `fence_open` / `fence_close` are `String`
fields with no schema, no length cap, no balance check; the kernel
renders them verbatim (`docs/code-standards.md` §2.2 — provider owns
correctness). Default convention is matching markdown
triple-backticks; deviating providers should include a recovery
instruction in `content`. **Empty results.** `Ok(vec![])` is a legal
no-op; `Err(...)` aborts the turn (see §6).

## 6. Error Paths

The only fallible method is `ContextProvider::provide_context`, which
returns `anyhow::Result<Vec<ContextBlock>>`. The kernel propagates
`Result::Err` to the model the same way a failed tool call is fed
back (`docs/code-standards.md` §2.2).

| `Result::Err` source | Kernel behavior |
|---|---|
| Non-fatal read (transient I/O, network timeout) | Abort the turn, feed the error as a synthetic tool-result, let the model self-correct. |
| Security scanner blocked a sensitive path | Surface verbatim. Reference: `_ensure_reference_path_allowed` at `hermes-agent/agent/context_references.py:350-368`. |
| `matches()` out-of-range | Compile-time enforced (`bool`); no runtime error path. |
| Two providers sharing `name(&str)` | Registration-time `tracing` warning; the kernel does not deduplicate. |
| Empty / unbalanced fence | Provider bug; kernel does not validate. |
| Malformed `@` markers in `user_message` | Provider-side; `_expand_reference` at `hermes-agent/agent/context_references.py:230-233` returns a warning, not an error. |

`provide_context` is `async` but takes no `CancellationToken`
(`docs/code-standards.md` §4.1: `liteclaw-api` exposes `tokio::sync`
only, not `tokio_util`). Hosts needing cooperative cancellation
must check their own token inside the returned future
(`crates/api/src/context.rs:279-284`).

## 7. Cross-References

- `docs/architecture.md` §3, §4.2, §5 — kernel ABI, system prompt assembly, object safety.
- `docs/code-standards.md` §1.1, §1.5, §2.2, §4.1 — type safety, object safety, error handling, async contract.
- `docs/library-docs.md` — consumer-facing entry point for registering a `ContextProvider`.
- `docs/specs/context-provider/`, `docs/features/context-provider/`, `docs/decisions/ADR-NN-context-provider.md` — pending per-mechanism specs, feature spec, and ADR.
- `docs/abi/{provider,channel,tool,memory}.md` — sibling ABI one-pagers.
- `crates/api/src/context.rs:13-49` — module-level source-of-truth citations.

## 8. Liteclaw Adaptation

`docs/architecture.md` §1 commits Liteclaw to a minimal, embeddable
agent runtime library: a trait-based kernel ABI, a runtime kernel,
and concrete defaults. The `ContextProvider` trait satisfies that
contract by replacing ZeroClaw's hardcoded
`load_openclaw_bootstrap_files`
(`zeroclaw/crates/zeroclaw-runtime/src/agent/system_prompt.rs:13-41`,
a static `["AGENTS.md", "SOUL.md", "TOOLS.md", "IDENTITY.md",
"USER.md"]` array plus conditional `BOOTSTRAP.md` / `MEMORY.md`
reads) with a single `Send + Sync` trait whose default no-ops let a
host ship zero, one, or many providers. Priority composition mirrors
ZeroClaw's `HookHandler` / `HookRunner` shape
(`zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:22-79`).
ZeroClaw treats the bootstrap file set as a property of the OpenClaw
framework; Liteclaw treats it as a host choice, with the trait as
the seam.
