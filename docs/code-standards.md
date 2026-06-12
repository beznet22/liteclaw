# Liteclaw Code Standards

> **Status**: Mandatory. Every implementation in `crates/*` and every
> consumer-facing doc in `docs/specs/*` and `docs/abi/*` must conform.
>
> **Source of truth**:
> - `AGENTS.md` (Liteclaw workspace rules)
> - `zeroclaw/AGENTS.md` (the no-DRY rule, anti-patterns, stability tiers)
> - `zeroclaw/crates/zeroclaw-runtime/AGENTS.md` (transitional-holding guidance)
> - `docs/architecture.md` (the design rules these standards encode)

These standards are deliberately simple. They exist to prevent
production bugs, not to police style. If a rule is wrong, file an ADR
and change the rule; do not silently work around it.

---

## 1. Type Safety

### 1.1 No `unwrap()` or `expect()` in production paths

`unwrap()` and `expect()` panic on `Err` or `None`. Panics in production
paths are bugs that cannot be recovered from, logged, or traced. They are
forbidden.

**Exception**: `#[cfg(test)]` and test-only code may use `unwrap`/`expect`.
Production code (anything reachable from `pub` APIs without a `#[cfg(test)]`
gate) may not.

```rust
// FORBIDDEN — production path
let user = config.user.unwrap();

// REQUIRED — propagate the error
let user = config.user.ok_or_else(|| anyhow::anyhow!("missing user"))?;
```

```rust
// FORBIDDEN — production path
let value = map.get(&key).expect("key must exist");

// REQUIRED — document the invariant or propagate
let value = map.get(&key).ok_or_else(|| MissingKeyError(key.clone()))?;
```

The `expect("invariant: …")` form is **also forbidden in production paths**.
If the invariant is truly impossible, document it in a comment and use
`unreachable!()` with a custom error or a typed invariant. If the invariant
isn't impossible, propagate the error.

### 1.2 No `#[allow(dead_code)]` or `_var` prefixes

Dead code is a maintenance hazard: it suggests the code is needed when it
isn't, it adds compile time, and it confuses readers.

**Rules**:
- Unused public items must be **deleted**, **wired into behavior**, or
  tracked in a follow-up issue with a `// TODO(link-to-issue)` comment.
- Underscore-prefixed parameter names (`_foo`) are reserved for required
  but intentionally unused trait-method parameters (e.g. a default
  no-op hook).
- Underscore-prefixed local variables (`let _x = …`) are allowed for
  destructuring with unused fields.

```rust
// FORBIDDEN
#[allow(dead_code)]
fn unused_helper() { … }

// FORBIDDEN
fn real_function(_unused: &str) { … }   // not a trait method
```

### 1.3 No `as` casts that truncate or lose data

`as` is for lossy conversions. It silently truncates integers, drops
variants on enums, and changes signedness. Use `TryFrom`/`TryInto` with
proper error handling.

```rust
// FORBIDDEN — i64 → i32 truncates silently
let small: i32 = big_i64 as i32;

// REQUIRED
let small: i32 = i32::try_from(big_i64)
    .map_err(|_| anyhow::anyhow!("value out of range: {big_i64}"))?;
```

**Exception**: `as` is allowed for **widening** numeric conversions
(`i32 as i64`, `u8 as u32`) and for **explicit, documented** pointer-sized
casts in `#[repr(C)]` interop. Both must be commented with the reason.

### 1.4 All public fallible APIs return `Result`

Every public function that can fail returns `Result<T, E>`. No panics, no
sentinel values, no "this should never happen" returns.

- `anyhow::Result<T>` is the **default surface** — for glue code, host
  integration, and ad-hoc error paths.
- `thiserror` enums are for **structured errors** that callers need to
  match (e.g. `MemoryError::BackendUnavailable`).
- `Result<T, ()>` is forbidden — it forces callers to ignore the error.

```rust
// REQUIRED
pub fn recall(&self, query: &str, limit: usize) -> anyhow::Result<Vec<MemoryEntry>>;

// REQUIRED for structured errors
pub fn store(&self, entry: &MemoryEntry) -> Result<(), MemoryError>;
```

### 1.5 Trait objects must be object-safe

Every public trait must be usable as `Box<dyn Trait>`. Verify with a
compile-time test in the same file:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    fn _assert_object_safe() {
        let _: Box<dyn LearningHook>;
    }
}
```

**Rules for object safety**:
- No generic methods (all type parameters are on associated types or
  trait-level).
- No `Self` in return position (except in `Sized`-bounded return types,
  which are not object-safe).
- No `impl Trait` in argument position (use associated types or generic
  parameters — neither is object-safe; convert to associated types).
- `async fn` in traits works via Rust 2024 edition's native support
  (desugars to `-> impl Future + Send`); this is object-safe when the
  return type is `Send`-bounded at the trait level.

---

## 2. Error Handling

### 2.1 `anyhow` for the public surface; `thiserror` for structured errors

- **`anyhow::Result<T>`**: the default return type for fallible public
  APIs. Carries `anyhow::Error`, supports `.context()`, downcasting.
- **`thiserror`**: use when callers need to match on the error variant.
  Common cases: `MemoryError`, `ChannelError`, `ProviderError`,
  `ToolError`, `SecurityError`.

```rust
// DEFAULT — anyhow
pub async fn chat(&self, request: ChatRequest<'_>, model: &str)
    -> anyhow::Result<ChatResponse>;

// STRUCTURED — thiserror
#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("backend unavailable: {0}")]
    BackendUnavailable(String),
    #[error("key not found: {0}")]
    KeyNotFound(String),
    #[error("backend I/O failed: {0}")]
    Io(#[from] std::io::Error),
}
```

### 2.2 Tool execution failures are not panics

When a tool call fails, the runtime feeds the error back to the LLM as
a `ToolResult { success: false, error: Some(...) }` so the model can
self-correct. The runtime never panics on tool failure.

```rust
// REQUIRED
match self.tools.get(&name) {
    Some(tool) => match tool.execute(args).await {
        Ok(result) => result,
        Err(e) => ToolResult {
            success: false,
            output: String::new(),
            error: Some(e.to_string()),
        },
    },
    None => ToolResult {
        success: false,
        output: String::new(),
        error: Some(format!("unknown tool: {name}")),
    },
}
```

### 2.3 Errors are logged, not swallowed

Every `Result::Err` either propagates via `?`, is fed back to the model
(see §2.2), or is logged via `tracing::error!` / `tracing::warn!`. Bare
`let _ = …` for fallible operations is forbidden.

```rust
// FORBIDDEN — silently discards the error
let _ = self.memory.store(key, content, category, session_id).await;

// REQUIRED — log or propagate
if let Err(e) = self.memory.store(key, content, category, session_id).await {
    tracing::warn!(error = %e, key, "memory store failed");
}
```

---

## 3. Workspace and Crate Conventions

### 3.1 Workspace layout

- Root `Cargo.toml` is a **virtual workspace**. All member crates live
  under `crates/*`.
- Every external dependency is declared in root
  `[workspace.dependencies]` with a version pin.
- Member crates reference workspace deps with `{ workspace = true }`.
- No per-crate version overrides.

### 3.2 Crate isolation

- `liteclaw-api` has **zero network dependencies** — only
  `serde`, `tokio::sync`, `anyhow`, `thiserror`, `tracing`.
- `liteclaw` core depends on `liteclaw-api` + `reqwest` (rustls) +
  `tokio` (full) + `tokio_util` + `futures` + `axum` (feature-gated) +
  `rusqlite` (feature-gated) + `tracing`.
- No relative-path dependencies between crates.

### 3.3 Imports

- Use **explicit crate-relative paths** in public library API surfaces
  (`pub use crate::learning::LearningHook;`).
- No `use crate::*;` in public modules.
- Re-exports at the crate root for the surface that consumers use most.

### 3.4 TLS — `rustls` only, never `native-tls`

Cross-compile mandate. For `reqwest`, set `default-features = false` and
enable `rustls-tls` or `rustls-tls-webpki-roots`. For any future HTTP or
TLS crate, the same rule applies.

```toml
reqwest = { workspace = true, default-features = false, features = ["json", "rustls-tls"] }
```

### 3.5 No C dependencies

Avoid crates that require system libraries (OpenSSL, libsqlite3). Use
`bundled` features (`rusqlite = { version = "0.32", features = ["bundled"] }`)
so SQLite is statically linked.

---

## 4. Async and Concurrency

### 4.1 `liteclaw-api` uses only `tokio::sync`

The ABI crate may use `tokio::sync::mpsc`, `tokio::sync::Mutex`,
`tokio::sync::RwLock`, `tokio::sync::Notify`. It may **not** use the full
`tokio` runtime (`#[tokio::main]`, `tokio::spawn`, `tokio::time::sleep`).
The host picks the runtime.

### 4.2 `liteclaw` core uses full `tokio`

The core crate is allowed to `tokio::spawn` background tasks (e.g. for
the background-review fork, the curator scheduler). The host can suppress
these by configuring the relevant `*Config` to disabled.

### 4.3 Cancellation via `CancellationToken`

Use `tokio_util::sync::CancellationToken` for cooperative cancellation.
Check the token at every loop boundary, before every provider call, and
before every tool execution. On cancellation, the agent loop makes one
final toolless LLM call for a summary (graceful shutdown).

```rust
tokio::select! {
    _ = self.cancel_token.cancelled() => return Ok(ChatResponse { /* summary */ }),
    response = self.provider.chat(request, model, temp) => response,
}
```

---

## 5. Documentation Standards

### 5.1 Every public type has a doc comment

```rust
/// A `LearningHook` is the trait surface for self-improvement hooks that
/// fire after every conversation turn and during idle periods.
///
/// Hooks are optional. The default implementation is a no-op; the host
/// plugs in a concrete hook by calling `RuntimeBuilder::learning_hook(hook)`.
///
/// See `docs/features/self-improvement-learning-loop/overview.md` for the
/// parent feature spec and `docs/specs/learning-loop/` for per-mechanism
/// specs.
pub trait LearningHook: Send + Sync { … }
```

### 5.2 Every public function has a doc comment with an example

```rust
/// Recall memories matching a query, optionally scoped to a session and
/// time range.
///
/// # Example
///
/// ```no_run
/// use liteclaw_api::Memory;
///
/// # async fn doc(mem: Box<dyn Memory>, session_id: &str) -> anyhow::Result<()> {
/// let hits = mem.recall("user preferences", 5, Some(session_id), None, None).await?;
/// for hit in hits {
///     println!("{}: {}", hit.key, hit.content);
/// }
/// # Ok(())
/// # }
/// ```
async fn recall(
    &self,
    query: &str,
    limit: usize,
    session_id: Option<&str>,
    since: Option<&str>,
    until: Option<&str>,
) -> anyhow::Result<Vec<MemoryEntry>>;
```

### 5.3 Inline citations to source of truth

Every claim about ZeroClaw or Hermes behavior is followed by a
`file:line` citation. Format:

```text
The auto-transition state machine at `curator.py:296-308` moves an
`active` skill to `stale` after 30 days of no use and to `archived`
after 90 days.
```

Citations are mandatory in:
- Spec docs (`docs/specs/**/*.md`)
- ABI docs (`docs/abi/*.md`)
- ADRs (`docs/decisions/ADR-*.md`)

### 5.4 Architectural decisions go in ADRs

If a spec involves a non-obvious choice between alternatives (e.g.
"new `LearningHook` trait" vs. "extend `Memory`"), write an ADR in
`docs/decisions/ADR-NN-short-name.md` before committing to the choice.

**ADR structure** (per `docs/decisions/ADR-01-ExternalCrates.md`):

1. **Status** — `Proposed` | `Accepted` | `Deprecated` | `Superseded`
2. **Date**
3. **Context** — what forces are at play
4. **Decision** — what we chose
5. **Rationale** — why this choice
6. **Alternatives Considered** — with pros/cons
7. **Consequences** — what this enables and what it forecloses
8. **Citations** — file:line references

---

## 6. Testing

### 6.1 Tests live next to the code they test

Unit tests are inline as `#[cfg(test)] mod tests` within the source
file. Integration tests live at the workspace root in `tests/`.

### 6.2 No dummy tests

Every test validates a real-world scenario. Tests like
`assert!(true)` or `fn it_works()` are rejected in review.

**Required test categories** for every new trait or struct:

- Round-trip serialization (where applicable)
- Error propagation (every `Result::Err` case)
- Trait object dispatch (`Box<dyn Trait>`)
- Object safety (compile-time test, see §1.5)
- State machine transitions (every state, every transition, every guard)
- Iteration cap / budget enforcement
- Category / filter / scope behavior

### 6.3 Test error paths, not just happy paths

Verify that malformed input, unknown tool names, provider failures,
iteration limits, and cancellation produce the correct `Result::Err` or
fallback behavior. A feature with no error-path tests is incomplete.

### 6.4 Use `tempfile::tempdir()` for filesystem tests

The skill system, `SqliteMemory`, and the workspace dir all need
filesystem isolation. Use `tempfile::tempdir()` (already a workspace
dev-dependency) and clean up automatically.

---

## 7. Anti-Patterns

The following are **forbidden** in any `crates/*` source file or in
`docs/specs/*` examples. They are lifted from `zeroclaw/AGENTS.md` §
"Anti-Patterns".

1. **No heavy dependencies for minor convenience.** Adding a 200-dep
   crate to save 3 lines is rejected.
2. **No silently weakened security policy or access constraints.** Every
   change to `SecurityPolicy` is an ADR.
3. **No speculative config / feature flags "just in case".** Config keys
   without a concrete consumer are deleted.
4. **No mixed massive formatting-only changes with functional changes.**
5. **No modification of unrelated modules "while here".** One concern per
   PR.
6. **No bypass of failing checks without explicit explanation.**
7. **No hidden behavior-changing side effects in refactor commits.**
8. **No suppressing unused production code with `#[allow(dead_code)]` or
   `_var` prefixes** (see §1.2).
9. **No `unwrap()` / `expect()` in production paths** (see §1.1).
10. **No personal identity or sensitive information** in test data,
    examples, docs, or commits.

---

## 8. Cross-Compilation Mandates

| Target | Status | Notes |
|--------|--------|-------|
| Linux x86_64 | Tier 1 | Default build target |
| macOS x86_64 / aarch64 | Tier 1 | `rustls` only |
| Windows x86_64 | Tier 1 | `rustls` only |
| Android aarch64 | Tier 2 | `reqwest` needs `rustls_platform_verifier::android::init_hosted()` at startup |
| WASM (`wasm32-unknown-unknown`) | Tier 3 (liteclaw-api only by default) | Use `gloo-net` shim for HTTP, `console_log` for tracing |

`liteclaw-api` must build on **all three tiers** with no platform-conditional
code beyond `#![cfg(target_arch = "wasm32")]` for the few unavoidable cases
(used only by `liteclaw` core, not by `liteclaw-api`).

`liteclaw` core must build on **Tier 1 and Tier 2** with all features off.
`SqliteMemory` (the `sqlite` feature) is `bundled` so it has no system
dependency.

---

## 9. Commit Attribution

Per `AGENTS.md`:

```
Co-Authored-By: Antigravity <antigravity@google.com>
```

AI commits (made via the assistant) MUST include this trailer.

---

## 10. Cross-References

- `AGENTS.md` — workspace-level agent instructions
- `zeroclaw/AGENTS.md` — the upstream rules this standard adapts
- `docs/architecture.md` §1 (Design Philosophy), §3 (Kernel ABI),
  §5 (Object Safety), §6 (Error Handling), §7 (Cross-Compilation)
- `docs/decisions/ADR-01-ExternalCrates.md` — the ADR template
- `docs/library-docs.md` — consumer-facing entry point
- `docs/progress-tracker.md` — live status of every spec/ADR
