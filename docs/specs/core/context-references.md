# Core / Context References — Low-Level Spec

> **Status**: Draft, ready for review.
> **Module**: `liteclaw::context_references`
> **Sister spec**: `docs/specs/core/context-files.md` (pending)
> **ABI one-pager**: `docs/abi/context.md`
> **Source trait**: `crates/api/src/context.rs`

## 1. Purpose

Context References are `@`-prefixed strings the runtime expands into
inline content **before** the user message reaches the LLM, so the
model can answer about the referenced content without a tool call.

| Syntax | What happens |
|--------|--------------|
| `@file:path/to/file` | Read a file from the workspace and inline its content. Mirrors `@file:` at `hermes-agent/agent/context_references.py:18,236-267`. |
| `@git:ref:path` | Read a file at a git ref via `git show {ref}:{path}`. Sugar: `@git:branch:path` rewrites to `refs/heads/branch:path`. Mirrors `@git:` at `:18,222-224,287-310`. |
| `@url:https://example.com` | Fetch a URL via `reqwest` and inline the response body. Mirrors `@url:` at `:18,225-229,313-334`. |

The original `@reference` is replaced with a fenced block; expansion
happens **once per turn**, **synchronously on the hot path** (per
`docs/architecture.md` §4.2), and **before** the LLM call. This is a
per-MESSAGE expansion, distinct from Core/Context Files
(`docs/specs/core/context-files.md`, pending), which is a per-TURN
expansion that uses the same `ContextProvider` trait at
`crates/api/src/context.rs:230-291`.

**ZeroClaw does not have this feature.** ZeroClaw's
`load_openclaw_bootstrap_files` inlines bootstrap filenames into the
**system prompt**, not the user message
(`zeroclaw-runtime/src/agent/system_prompt.rs:13-120`). The `@`-prefix
expansion is a Hermes-only pattern
(`hermes-agent/agent/context_references.py:1-551`); Liteclaw ports
Hermes's pattern, not ZeroClaw's.

## 2. Source of Truth

Reference implementation: `hermes-agent/agent/context_references.py:1-551`.
Key call sites: `:16-19` regex; `:40-48` dataclass; `:62-102` parser;
`:105-129` sync entry; `:132-203` async entry; `:144-149` fast-path
(`allowed_root` defaults to `cwd`); `:167-181` 50% hard / 25% soft
token gates; `:206-233` dispatcher; `:236-267` file expansion;
`:270-284` folder (out of scope for L5); `:287-310` git
(`subprocess.run([...], cwd=cwd, timeout=30)`); `:313-334` URL
fetch; `:337-347` path resolution; `:350-368` sensitive-path block;
`:428-435` binary detection; `:512-524` binary label block;
`:537-551` extension → language tag; `:267,310` fence pattern.
User-facing docs at
`hermes-agent/website/docs/user-guide/features/context-references.md`
(line-range at `:17-18,57-63`; size limits at `:67-74`; security at
`:77-97`).

Liteclaw ABI: `crates/api/src/context.rs:120-145` (ContextSource
enum), `:158-187` (ContextBlock struct), `:230-291` (ContextProvider
trait). Rules: `docs/code-standards.md` §1, §2, §5. Architecture:
`docs/architecture.md` §1, §3, §4.2.

## 3. Kernel ABI Surface

L5 reuses `ContextSource` and `ContextBlock` from
`crates/api/src/context.rs`. NO new types beyond
`ContextSource::File` / `ContextSource::GitDiff` / `ContextSource::Url`.
NO new trait method on `ContextProvider`.

### 3.1 Reused types (verbatim from `crates/api/src/context.rs`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextSource {
    File,        // mirrors @file: at hermes-agent/agent/context_references.py:18
    GitDiff,     // mirrors @diff/@staged/@git:N at :18,206-233
    Url,         // mirrors @url: at :18,225-229
    Bootstrap,   // reserved for Core/Context Files
    Custom,      // reserved for host-defined providers
}
```

(`crates/api/src/context.rs:120-145`)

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

(`crates/api/src/context.rs:158-187`)

### 3.2 L5 extension: `Runtime::expand_context_references`

The L5 method is a runtime-level method on `Runtime`, not a
`ContextProvider` impl — a single-pass regex parse-and-substitute is
a function, not a stateful provider.

```rust
impl Runtime {
    /// Expand `@file:`, `@git:ref:path`, and `@url:` references in
    /// `message` before it is sent to the LLM. The original
    /// `@reference` is replaced with a fenced block whose
    /// `fence_open` / `fence_close` follow the fence pattern at
    /// `hermes-agent/agent/context_references.py:267,310`.
    ///
    /// Synchronous on the hot path; async I/O runs via
    /// `tokio::task::block_in_place` + `Handle::block_on`. On
    /// per-reference failure the reference becomes a fenced
    /// error block (§6); the surrounding message is preserved.
    /// `Result::Err` is reserved for system-level failures (no
    /// workspace root, regex compile failure).
    pub fn expand_context_references(&self, message: &str) -> Result<String>;
}
```

The method is **opt-in**: a host that does not call it sees the
literal `@reference` text in the LLM-bound message.

## 4. Execution Flow

1. **Pre-LLM hook** — runtime calls
   `runtime.expand_context_references(&user_message)` BEFORE the LLM
   call. Mirrors `preprocess_context_references` at
   `hermes-agent/agent/context_references.py:105-129`.
2. **Parse** — `parse_context_references(&message)` returns
   `Vec<Reference>`, mirroring the `ContextReference` dataclass at
   `hermes-agent/agent/context_references.py:40-48`.
3. **Resolve each reference**:
   - `File`: `tokio::fs::read_to_string(workspace_root.join(path))`.
     Truncate to 20 000 chars + `...\n[truncated: true]` if longer. The
     20 000-char cap is the per-block cap from
     `crates/api/src/context.rs:171-175` and
     `zeroclaw-runtime/src/agent/system_prompt.rs:11`.
   - `GitDiff`: `git show {ref}:{path}` via
     `std::process::Command::new("git")`. Mirrors
     `subprocess.run(["git", "show", ...], cwd=cwd, timeout=30)` at
     `hermes-agent/agent/context_references.py:287-310`. Truncate
     similarly.
   - `Url`: `reqwest::get(url).await?.text().await?` with a 10 s
     timeout (shorter than Hermes's 30 s git timeout since URLs are
     user-network). Truncate similarly.
4. **Build blocks** — for each resolved reference, build a
   `ContextBlock`:
   ```rust
   ContextBlock {
       source: ContextSource::File,  // or GitDiff or Url
       title: "@file:src/main.rs".to_string(),
       content: resolved_content,
       fence_open: "<file src=\"src/main.rs\">".to_string(),
       fence_close: "</file>".to_string(),
   }
   ```
5. **Substitute** — for each `Reference` in left-to-right order,
   replace `r.raw` with `fence_open + content + fence_close`. Mirrors
   `_remove_reference_tokens` at
   `hermes-agent/agent/context_references.py:188-193,415-425`.
6. **Path safety** — resolved path must be under `workspace_root`;
   outside paths become fenced error blocks. Mirrors `_resolve_path`
   at `hermes-agent/agent/context_references.py:147-149,337-347`.
7. **Send to LLM** — the expanded message is what the model sees.

## 5. State Machine

The expansion is one-shot and synchronous — no external state
machine. The internal lifecycle of a single `Reference`:

| State | Trigger | Transition |
|-------|---------|------------|
| `Parsed` | regex matched; `raw` / `kind` / `target` set. | → `Resolving` |
| `Resolving` | kind-specific fetcher running (`tokio::fs::read_to_string` / `Command::output` / `reqwest::get`). | → `Resolved` on `Ok(content)`; → `Failed` on `Err` |
| `Resolved` | `content` in hand; `fence_open + content + fence_close` substituted into the message. | Terminal (success) |
| `Failed` | fetcher returned `Err` (missing file, path outside workspace, bad git ref, URL timeout, binary). | → `Resolved` with the fenced error placeholder (§6) |

The lifecycle is **single-pass** — the substituted message is NOT
re-parsed. Recursive references (`@file:other.md` inside the expanded
content of another reference) are not re-expanded. Mirrors Hermes's
parse-once behavior at `hermes-agent/agent/context_references.py:62-102`.

## 6. Error Paths

Every per-reference failure becomes a fenced error block inside the
returned `String`; the surrounding message is preserved verbatim.

| Condition | Fenced error block | Source |
|-----------|--------------------|--------|
| File missing | `<file src="...">[NOT FOUND]</file>` | `hermes-agent/agent/context_references.py:244-247` |
| Path escapes `workspace_root` | `<file src="...">[PATH OUTSIDE WORKSPACE]</file>` | `:342-347` |
| Git ref invalid | `<git ref="...":path="...">[INVALID REF]</git>` | `:303-306` |
| URL timeout (>10 s) | `<url href="...">[TIMEOUT]</url>` | L5-specific |
| URL 4xx/5xx | `<url href="...">[HTTP {status}]</url>` | L5-specific |
| File is binary (null bytes in first 8 KiB) | `<file src="...">[BINARY FILE]</file>` | `:248-256,428-435` |
| File > 20 000 chars | content truncated + `...\n[truncated: true]` | `crates/api/src/context.rs:171-175` |
| > 20 references in one message | first 20 expanded; rest left as literal `@reference` | L5-specific cap |
| Recursive reference inside expanded content | not re-expanded (single-pass) | `:62-102` |

System-level errors that DO propagate as `Err`:

| Condition | Behavior |
|-----------|----------|
| `workspace_root` is `None` and a reference needs it | `Err(ExpandError::NoWorkspaceRoot)` |
| Regex compile failure | `Err(ExpandError::Regex)` — invariant violation |

## 7. Concrete Examples

### 7.1 The parser

```rust
use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefKind { File, Git, Url }

#[derive(Debug, Clone)]
pub struct Reference { pub raw: String, pub kind: RefKind, pub target: String }

pub fn parse_context_references(message: &str) -> Vec<Reference> {
    let re = Regex::new(r"@(file|git|url):([^\s]+)").unwrap();
    re.captures_iter(message).map(|cap| Reference {
        raw: cap[0].to_string(),
        kind: match &cap[1] { "file" => RefKind::File, "git" => RefKind::Git, "url" => RefKind::Url, _ => unreachable!() },
        target: cap[2].to_string(),
    }).collect()
}
```

`@` is Hermes's prefix at `:17-19`; `([^\s]+)` matches Hermes's `\S+`
value group at `:18`. Trailing punctuation is stripped by the
resolver (mirroring `_strip_trailing_punctuation` at `:20,371-380`).

### 7.2 File expansion

```rust
async fn expand_file(workspace_root: &Path, path: &str) -> Result<String> {
    let resolved = workspace_root.join(path).canonicalize()
        .with_context(|| format!("canonicalize {path}"))?;
    if !resolved.starts_with(workspace_root) {
        anyhow::bail!("path is outside the allowed workspace");
    }
    let content = tokio::fs::read_to_string(&resolved).await
        .with_context(|| format!("read {}", resolved.display()))?;
    if content.len() > 20_000 {
        Ok(format!("{}...\n[truncated: true]", &content[..20_000]))
    } else { Ok(content) }
}
```

### 7.3 Git expansion

```rust
fn expand_git(repo_root: &Path, ref_: &str, path: &str) -> Result<String> {
    let output = std::process::Command::new("git")
        .args(["show", &format!("{ref_}:{path}")])
        .current_dir(repo_root)
        .output()
        .with_context(|| format!("git show {ref_}:{path}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("git command failed: {stderr}");
    }
    let content = String::from_utf8(output.stdout)
        .context("git output is not valid UTF-8")?;
    if content.len() > 20_000 {
        Ok(format!("{}...\n[truncated: true]", &content[..20_000]))
    } else { Ok(content) }
}
```

`ref_` is rewritten before the call: a `branch:path` shorthand is
prefixed with `refs/heads/` (§11 question 4).

### 7.4 URL expansion

```rust
async fn expand_url(url: &str) -> Result<String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() { anyhow::bail!("HTTP {}", resp.status()); }
    let content = resp.text().await?;
    if content.len() > 20_000 {
        Ok(format!("{}...\n[truncated: true]", &content[..20_000]))
    } else { Ok(content) }
}
```### 7.5 The full expansion + before/after

```rust
use liteclaw_api::context::{ContextBlock, ContextSource};

impl Runtime {
    pub fn expand_context_references(&self, message: &str) -> Result<String> {
        let references = parse_context_references(message);
        let mut expanded = message.to_string();
        for r in references.iter().take(20) {
            let block = match r.kind {
                RefKind::File => {
                    let content = tokio::task::block_in_place(|| {
                        tokio::runtime::Handle::current()
                            .block_on(expand_file(&self.workspace_root, &r.target))
                    })?;
                    ContextBlock {
                        source: ContextSource::File,
                        title: r.raw.clone(),
                        content,
                        fence_open: format!("<file src=\"{}\">", r.target),
                        fence_close: "</file>".to_string(),
                    }
                }
                RefKind::Git => {
                    let (ref_, path) = parse_git_ref(&r.target)?;
                    let content = expand_git(&self.workspace_root, ref_, path)?;
                    ContextBlock {
                        source: ContextSource::GitDiff,
                        title: r.raw.clone(),
                        content,
                        fence_open: format!("<git ref=\"{}\":path=\"{}\">", ref_, path),
                        fence_close: "</git>".to_string(),
                    }
                }
                RefKind::Url => {
                    let content = tokio::task::block_in_place(|| {
                        tokio::runtime::Handle::current()
                            .block_on(expand_url(&r.target))
                    })?;
                    ContextBlock {
                        source: ContextSource::Url,
                        title: r.raw.clone(),
                        content,
                        fence_open: format!("<url href=\"{}\">", r.target),
                        fence_close: "</url>".to_string(),
                    }
                }
            };
            let rendered = format!("{}\n{}\n{}",
                block.fence_open, block.content, block.fence_close);
            expanded = expanded.replace(&r.raw, &rendered);
        }
        Ok(expanded)
    }
}
```

Before/after for the input `"What does @file:src/main.rs do?"`:

```text
BEFORE: "What does @file:src/main.rs do?"

AFTER:  "What does
         <file src="src/main.rs">
         fn main() { println!("hello, world"); }
         </file>
         do?"
```

The `@file:src/main.rs` token is gone; the fenced content sits in its
place; the surrounding text is preserved verbatim.

## 8. Cross-References

- ABI source: `crates/api/src/context.rs:120-145` (ContextSource),
  `:158-187` (ContextBlock), `:230-291` (ContextProvider trait —
  reused shape, not extended for L5).
- ABI doc: `docs/abi/context.md`.
- Sister spec: `docs/specs/core/context-files.md` (pending).
- Reference implementation: `hermes-agent/agent/context_references.py:1-551`.
- Reference docs:
  `hermes-agent/website/docs/user-guide/features/context-references.md`.
- Architecture: `docs/architecture.md` §1, §3, §4.2.
- Code standards: `docs/code-standards.md` §1, §2, §5.

## 9. Liteclaw Adaptation

This spec preserves the **library, not platform** principle
(`docs/architecture.md` §1) in six concrete ways:

- **Opt-in expansion.** Default is no expansion; a host that does not
  call `runtime.expand_context_references` sees the literal
  `@reference` text.
- **Runtime method, not host hook.** A function on `Runtime`, not a
  `ContextProvider` impl. A host wanting provider-shape can wrap the
  function inside a `ContextProvider` impl.
- **Local functions, not a fetcher trait.** File/git/url fetchers are
  local functions, not a `Fetcher` trait. A host needing a custom
  fetcher (e.g. S3) can replace the runtime. Trade-off: no per-host
  extension point for a custom protocol, in exchange for zero new
  types in the ABI.
- **Path safety by default.** Paths outside `workspace_root` are
  rejected with an error placeholder block
  (`hermes-agent/agent/context_references.py:147-149`).
- **Safety caps, not policies.** The 20 000-char per-block cap
  (`crates/api/src/context.rs:171-175`), the 10 s URL timeout, and the
  20-references-per-message cap are safety nets; the host can override
  each one.
- **Single-pass parse.** One regex pass; the substituted message is
  not re-parsed. Mirrors Hermes at `:62-102`.

The expansion is intentionally **not** a `ContextProvider` impl. That
trait (`crates/api/src/context.rs:230-291`) is the right shape for
**per-turn** stateful context (bootstrap files, memory recall)
injected into the **system prompt**; this is a **per-message**
stateless pass over the **user message**. Conflating them would force
the trait to carry per-message fields and lose its
"registration, priority, one call per turn" shape
(`crates/api/src/context.rs:223-229`).

## 10. Test Strategy

Per `docs/code-standards.md` §6.2, §6.3: no dummy tests; every test
validates a real-world contract; error paths tested alongside happy
paths.

1. `parse_finds_file_reference` — `@file:src/main.rs` → `Reference { kind: File, target: "src/main.rs" }`.
2. `parse_finds_git_reference` — `@git:main:src/lib.rs` → `Reference { kind: Git, target: "main:src/lib.rs" }`.
3. `parse_finds_url_reference` — `@https://example.com` → `Reference { kind: Url, target: "https://example.com" }`.
4. `parse_ignores_email_addresses` — `user@example.com` is NOT parsed (no `file:` / `git:` / `url:` kind). Mirrors Hermes's `(?<![\w/])` lookbehind at `hermes-agent/agent/context_references.py:18`.
5. `parse_handles_multiple_references` — 3 references in one message return 3 `Reference`s in left-to-right order.
6. `expand_file_inline_content` — `@file:test.txt` → fenced block with file content; `fence_open` / `fence_close` follow `crates/api/src/context.rs:181-186` and `hermes-agent/agent/context_references.py:267`.
7. `expand_git_inline_content` — `@git:main:test.txt` → fenced block with `git show main:test.txt` output.
8. `expand_url_inline_content` — `@https://example.com` → fenced block with response body.
9. `expand_truncates_long_file` — 25 000-char file truncated to 20 000 + `...\n[truncated: true]`. Cap from `crates/api/src/context.rs:171-175`.
10. `expand_rejects_path_outside_workspace` — `@file:../../etc/passwd` → `<file src="../../etc/passwd">[PATH OUTSIDE WORKSPACE]</file>`. Mirrors `_resolve_path` at `hermes-agent/agent/context_references.py:337-347`.
11. `expand_handles_missing_file` — `@file:nonexistent.md` → `<file src="nonexistent.md">[NOT FOUND]</file>`. Mirrors `path.exists()` at `:244-247`.
12. `expand_handles_url_timeout` — slow URL (>10 s) → `<url href="...">[TIMEOUT]</url>`. L5-specific.
13. `expand_handles_url_404` — 404 URL → `<url href="...">[HTTP 404]</url>`.
14. `expand_handles_binary_file` — file with null byte in first 8 KiB → `<file src="...">[BINARY FILE]</file>`. Mirrors `_is_binary_file` at `hermes-agent/agent/context_references.py:428-435`.
15. `expand_caps_at_20_references` — 30 references → only first 20 expanded; rest are literal `@reference` text. L5-specific cap.
16. `expand_does_not_recurse` — `@file:other.md` inside an expanded block is NOT re-expanded. Mirrors parse-once at `hermes-agent/agent/context_references.py:62-102`.
17. `expand_message_with_no_references_returns_unchanged` — message with no `@` returned as-is. Mirrors fast-path at `:141-142`.
18. `expand_preserves_message_around_references` — text before / after `@reference` preserved verbatim.
19. `expand_url_uses_rustls` — `reqwest::Client` built with `default_features = false` + `rustls-tls`; no `native-tls` symbols. Per `docs/code-standards.md` §3.4.
20. `expand_git_uses_local_repo` — `git show` runs in `workspace_root`, not in `std::env::current_dir()`. Mirrors `cwd=cwd` at `hermes-agent/agent/context_references.py:294-301`.

## 11. Open Questions

1. **Runtime method vs. `ContextProvider` impl.** Decision: runtime
   method (§3.2) — stateless, per-message, runs on user message; a
   `ContextProvider` would lose its per-turn-registration shape
   (`crates/api/src/context.rs:223-229`).
2. **Folder expansion (`@folder:`).** Hermes supports `@folder:path`
   at `hermes-agent/agent/context_references.py:18,270-284`.
   Decision: no L5; `ContextSource::File` covers single files. Future
   `ContextSource::Folder` if needed.
3. **URL response caching.** Hermes re-fetches every call
   (`hermes-agent/agent/context_references.py:325-334`). Decision: no
   L5-level cache; hosts layer an HTTP cache on the `reqwest::Client`
   builder.
4. **`@git:branch:path` sugar.** Hermes's `@git:` runs `git log -p`
   (commit history) at
   `hermes-agent/agent/context_references.py:222-224`; L5's mode is
   `git show {ref}:{path}` (file at a ref). Decision: `branch` is
   sugar for `refs/heads/branch`, so `@git:main:src/lib.rs` becomes
   `git show refs/heads/main:src/lib.rs`.
5. **Total expanded size cap.** Hermes enforces 50% of context length
   at `hermes-agent/agent/context_references.py:167-181`. Decision: no
   L5-level total cap; the 20-reference cap (test 15) is the only
   message-level cap.
6. **Pre-LLM pre-fetch.** URLs fetched synchronously via
   `tokio::task::block_in_place`. Alternative: pre-fetch during the
   previous turn's idle window. Decision: synchronous fetch;
   pre-fetch is a future extension in the `ContextProvider`
   `provide_context` async path
   (`crates/api/src/context.rs:285-290`).
7. **Sister spec status.** `docs/specs/core/context-files.md` is
   listed in the required reading order at `AGENTS.md` but has not
   been written. This spec assumes the per-message vs. per-turn
   contrast described in §1; if the sister spec diverges, this spec
   will need a follow-up revision.
