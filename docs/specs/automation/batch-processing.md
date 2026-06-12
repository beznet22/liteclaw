# Automation / Batch Processing

> **Spec status:** canonical reference for `runtime.chat_batch()`
> and `runtime.chat_batch_with_config()`. The host calls
> `chat_batch()` with a `Vec<BatchItem>`, the runtime runs the agent
> loop on every item in parallel under a `tokio::sync::Semaphore`
> cap, and returns a `Vec<BatchResult>` in input order. Each item
> runs in an isolated `Session`; one item's failure does not affect
> the others. This is the Liteclaw port of Hermes's `batch_runner.py`
> (`hermes-agent/batch_runner.py:1-1145`).

## 1. Purpose

Batch processing lets a host run the agent loop on a large list of
prompts concurrently, with each prompt in its own isolated session,
and aggregate the results into a structured output. The use case is
generating training data (ShareGPT-format trajectories, see
`hermes-agent/website/docs/user-guide/features/batch-processing.md:103-151`)
or running bulk evaluations
(`hermes-agent/website/docs/user-guide/features/batch-processing.md:204-218`).
The runtime exposes `chat_batch()` which takes a `Vec<BatchItem>`,
runs them with bounded concurrency, and returns a `Vec<BatchResult>`.
The host controls the concurrency limit; the default is the number
of CPU cores resolved via `std::thread::available_parallelism()`
(`my_research/batch-processing.md:184-188`).

| Concern | Behavior |
|---------|----------|
| Concurrency | `tokio::sync::Semaphore` with host-supplied permits |
| Sessions | Each `BatchItem` gets a fresh `Session` (unique UUID) |
| Result order | Output aligns 1:1 with input `Vec<BatchItem>` |
| Per-item failure | Captured as `BatchResult { success: false, error }`; others continue |
| Cancellation | `runtime.cancel()` propagates via `CancellationToken` to every in-flight item |
| Provider | Shared `Arc<dyn Provider>`; rate limits and pools apply globally |
| Memory | Shared `Arc<dyn Memory>`; per-item writes are visible to later items |

`chat_batch` is the **fan-out** counterpart to `chat_session`. Where
`chat_session` accumulates history across turns in a single session
(`docs/architecture.md:336-345`), `chat_batch` runs N independent
sessions in parallel with no shared history. The semantics are
deliberately different from `DelegateTaskTool`
(`docs/specs/automation/delegation.md:11-31`): delegation is
**turn-scoped** (parent blocks on a single child), `chat_batch` is
**job-scoped** (host awaits the whole batch).

## 2. Source of Truth

- `hermes-agent/batch_runner.py:1-1145` — reference implementation: `BatchRunner` class at `:527-1144`, per-prompt worker at `:244-397`, checkpoint load/save at `:688-730`, resume-by-content at `:732-808`, run loop at `:810-1144`.
- `hermes-agent/website/docs/user-guide/features/batch-processing.md:7-230` — user-facing semantics, JSONL dataset format, output schema, checkpoint behavior.
- `zeroclaw/crates/zeroclaw-runtime/src/agent/tool_execution.rs:280-302` — `execute_tools_concurrent` uses `futures_util::future::join_all` to fan out tool dispatch in a single agent turn.
- `zeroclaw/crates/zeroclaw-runtime/src/agent/agent.rs:1857-1861` — second parallel-dispatch pattern: build a `Vec<Future>`, then `futures_util::future::join_all(futs).await`.
- `my_research/batch-processing.md:1-293` — prior Liteclaw research; API surface at `:33-87`, isolation guarantees at `:135-150`, concurrency control at `:171-188`, test plan at `:235-281`.
- `docs/architecture.md:7-13` — library-not-platform principle; `:286-360` — `Runtime` + `RuntimeBuilder`; `:336-345` — `Session`; `:362-407` — agent loop; `:442-448` — `CancellationToken` check points; `:457-475` — concurrent tool dispatch contract; `:764-786` — provider retry/backoff.
- `docs/code-standards.md:18-49` — type-safety rules (no `unwrap`/`expect` in production paths); `:172-189` — tool errors are structured `ToolResult` failures; `:192-206` — errors are logged, not swallowed; `:277-282` — `CancellationToken` check pattern.

## 3. Kernel ABI Surface

The ABI is the runtime-level method `chat_batch` plus the supporting
types `BatchItem`, `BatchResult`, and `BatchConfig`. They live in
`crates/core/src/runtime.rs` — **not** in `crates/api/src/` because
`chat_batch` is a runtime method, not a trait
(`docs/architecture.md:117-119` restricts the ABI crate to traits).
`ToolCallInfo` and `TokenUsage` are re-used from the existing
`liteclaw_api` types at `docs/architecture.md:165-170`.
`MAX_CONCURRENT_BATCH_CAP` is a `pub const usize = 1000` in
`crates/core/src/runtime.rs`.

```rust
#[derive(Debug, Clone)]
pub struct BatchItem {
    pub id: String,
    pub prompt: String,
    pub system_prompt: Option<String>,
    pub tool_allowlist: Option<Vec<String>>,
    pub model: Option<String>,
    pub max_iterations: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct BatchResult {
    pub id: String,
    pub response: String,
    pub tool_calls: Vec<ToolCallInfo>,
    pub usage: TokenUsage,
    pub duration_ms: u64,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BatchConfig {
    pub max_concurrent: Option<usize>,
    pub fail_fast: bool,
    pub checkpoint_every: Option<usize>,
    pub checkpoint_path: Option<std::path::PathBuf>,
    pub per_item_timeout: Option<std::time::Duration>,
}

impl Runtime {
    pub async fn chat_batch(
        &self,
        items: Vec<BatchItem>,
        max_concurrent: Option<usize>,
    ) -> Vec<BatchResult>;

    pub async fn chat_batch_with_config(
        &self,
        items: Vec<BatchItem>,
        config: BatchConfig,
    ) -> anyhow::Result<Vec<BatchResult>>;
}
```

`BatchItem::id` is `String`, not `&str`, so the host can build the
input `Vec` without lifetime annotations. The `Option<…>` fields on
`BatchItem` and `BatchConfig::max_concurrent` override the runtime's
defaults when `Some`; `None` inherits. `BatchResult::response`
contains the graceful-shutdown summary if `max_iterations` was hit
(`docs/architecture.md:498-514`).

## 4. Execution Flow

Numbered steps. The full implementation is in §7.1.

1. **Batch submission.** Host calls
   `runtime.chat_batch(items, max_concurrent=Some(4))` (or
   `chat_batch_with_config(items, BatchConfig { .. })`). Empty
   `items` returns `Vec::new()` immediately with no work.

2. **Concurrency setup.** Resolve the effective concurrency limit
   from `max_concurrent.or(config.max_concurrent).or(runtime.max_concurrent_batch)`,
   clamp to `1..=MAX_CONCURRENT_BATCH_CAP`, then build
   `Arc::new(Semaphore::new(limit))`.

3. **Per-item task spawn.** For each `BatchItem`, build a `tokio::spawn` future that acquires a semaphore permit, creates a fresh `Session { id: format!("batch-{item.id}-{}", Uuid::new_v4()), history: Vec::new() }`, resolves the effective `system_prompt` / `model` / `max_iterations` / `tools` from item overrides or runtime defaults (filtering `tool_allowlist` against `SecurityPolicy::denied_tools`, logging unknown names), calls `self.chat_session(&mut session, &item.prompt)` with the resolved overrides (`docs/architecture.md:362-407`), and wraps the outcome in a `BatchResult`.

4. **Bounded concurrency.** Use
   `futures::stream::iter(items).map(|item| async move { ... })
   .buffer_unordered(limit).collect()` so that at most `limit` items
   are in-flight at once. `buffer_unordered` is preferred over
   `join_all` for the batch case: it does not require all inputs
   upfront in a single `Vec<Future>` and it produces results in
   completion order, then re-sorted to input order. The pattern is
   adapted from the parallel tool-dispatch contract at
   `docs/architecture.md:457-475` and the ZeroClaw pattern at
   `zeroclaw/crates/zeroclaw-runtime/src/agent/tool_execution.rs:280-302`.

5. **Result aggregation.** Re-order the stream's output by
   `BatchResult.id` index so the returned `Vec<BatchResult>` aligns
   1:1 with the input `Vec<BatchItem>`. The host can iterate
   `results.iter().zip(items.iter())` safely.

6. **Checkpoint (optional).** If `config.checkpoint_every = Some(n)`
   and `config.checkpoint_path = Some(path)`, after every `n`
   completed items, serialize the partial `Vec<BatchResult>` to
   `path` via `tempfile::NamedTempFile` + atomic rename. A host
   that crashes mid-batch can load the file on the next call and
   filter out already-completed `id`s (see §7.4 for the resume
   pattern). Mirrors `hermes-agent/batch_runner.py:715-730` and
   `:822-853`.

7. **Fail-fast (optional).** If `config.fail_fast == true`, on the
   first per-item `Err`, signal the batch's `CancellationToken` so
   pending items are skipped and in-flight items are cancelled at
   their next agent-loop boundary
   (`docs/architecture.md:442-448`). In-flight items still return
   `BatchResult` entries (with `success: false, error: Some("cancelled")`).

8. **Cancellation.** The host's
   `runtime.cancel_token` (`docs/architecture.md:349-360`) propagates
   to every in-flight item: each spawned future wraps
   `self.chat_session` in
   `tokio::select! { _ = token.cancelled() => ..., result = chat => ... }`
   so cancellation is observed at the next provider call or tool
   dispatch. The graceful-shutdown path
   (`docs/architecture.md:498-514`) still runs for the cancelled
   item so the host receives a summary, not a torn message.

## 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Running: items received, semaphore built
    Running --> Checkpointing: every n items completed
    Checkpointing --> Running: checkpoint write returned
    Running --> Cancelled: fail_fast on first error
    Running --> Cancelled: runtime.cancel_token fired
    Running --> Failed: chat_batch_with_config returned Err (config)
    Running --> Completed: all items returned
    Cancelled --> Completed: in-flight items drained
    Failed --> [*]
    Completed --> Idle: results returned to host
    Cancelled --> Idle: partial results returned
```

Per-item inner state machine (runs inside one `buffer_unordered` slot):

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Acquired: semaphore permit acquired
    Acquired --> Running: session created, chat_session called
    Running --> Completed: chat_session returned Ok(summary)
    Running --> Failed: chat_session returned Err
    Running --> Cancelled: cancel_token fired during chat_session
    Completed --> [*]
    Failed --> [*]
    Cancelled --> [*]
```

`Pending → Acquired` blocks on `semaphore.acquire().await`. `Acquired
→ Running` is the synchronous setup of session + tool filter. The
agent loop itself uses the existing single-turn state machine
(`docs/architecture.md:362-407`). `Failed` captures every error
case: provider error, tool error, max-iterations hit, context-overflow
retry exhausted, per-item timeout. `Cancelled` is reached when the
parent `cancel_token` (or batch-level fail-fast token) fires. The
checkpoint write is a **side-channel** — it does not block
`buffer_unordered`; if the write fails, the batch logs
`tracing::warn!(error, "checkpoint write failed")` and continues
(`docs/code-standards.md:192-206`).

## 6. Error Paths

Every error is logged, not swallowed
(`docs/code-standards.md:192-206`). Per-item errors are returned in
the `BatchResult`; batch-level errors are returned as
`anyhow::Result`.

| Condition | Outcome |
|-----------|---------|
| `items.is_empty()` | `chat_batch` returns `Vec::new()`; `chat_batch_with_config` returns `Ok(Vec::new())`. No semaphore, no tasks. |
| `max_concurrent == Some(0)` | `chat_batch_with_config` returns `Err(anyhow!("max_concurrent must be >= 1"))`. `chat_batch` treats `Some(0)` as the runtime default. |
| `max_concurrent > 1000` | Silently capped at `MAX_CONCURRENT_BATCH_CAP` (1000); `tracing::warn!(requested, capped_to: 1000, "max_concurrent capped")`. |
| `items[i].prompt.is_empty()` | Per-item `BatchResult { success: false, error: Some("empty prompt") }`. Other items continue. |
| Per-item `chat_session` returns `Err` | `BatchResult { success: false, error: Some(e.to_string()), response: String::new(), tool_calls: vec![], usage: TokenUsage::default(), duration_ms: <elapsed> }`. |
| Per-item `max_iterations` hit | `BatchResult { success: false, error: Some("max_iterations") }`; `response` still contains the graceful-shutdown summary (`docs/architecture.md:498-514`). |
| Per-item `chat_session` panics | Caught via `AssertUnwindSafe + catch_unwind` (§7.1); recorded as `BatchResult { success: false, error: Some("panic recovered") }`. |
| Per-item `Duration` timeout exceeded | `tokio::select!` resolves to the cancellation branch; `BatchResult { success: false, error: Some("timeout") }`. |
| Provider 429 (rate limited) | Exponential backoff with 1s → 2s → 4s → 3 retries (configurable via `RetryConfig`, `docs/architecture.md:764-786`); if all retries fail, per-item `Err`. |
| Provider non-retryable 4xx | Immediate per-item `Err`; no retry (`docs/architecture.md:770-774`). |
| `fail_fast == true` and first error | Batch-level `CancellationToken` fires; pending items get `success: false, error: Some("skipped: fail_fast")`; in-flight items continue to completion. |
| `cancel_token` fires mid-batch | Every in-flight item gets `success: false, error: Some("cancelled")`; pending items never start. `chat_batch` returns the partial `Vec<BatchResult>`. |
| `checkpoint_path` write fails | `tracing::warn!(error, path, "checkpoint write failed")`; batch continues. |
| `checkpoint_path` load fails on resume | `chat_batch_with_config` returns `Err(anyhow!("checkpoint corrupt: {e}"))`; host decides whether to start fresh (delete file) or abort. |
| `checkpoint_path` JSON parse fails | Same as corrupt load: `Err(anyhow!("checkpoint corrupt: invalid JSON"))`. |
| Duplicate `BatchItem.id` in input | Allowed; the resume pattern uses content matching, not id uniqueness. |
| `provider.chat` context-overflow | `docs/architecture.md:481-487`: prune + retry once; if the retry also fails, per-item `Err` with `error: Some("context overflow unrecoverable")`. |

All `Err` from the per-item path is captured into `BatchResult` —
the function itself does not return `Result<Vec<BatchResult>, _>`
in the simple `chat_batch` overload, only in
`chat_batch_with_config` where config-level errors (invalid
`max_concurrent`, corrupt checkpoint) can occur before items start.

## 7. Concrete Examples

### 7.1 The `chat_batch_with_config` body

Type-safe per `docs/code-standards.md:18-49`; errors logged per
`docs/code-standards.md:192-206`; tool failures are structured per
`docs/code-standards.md:172-189`. Pattern adapted from
`zeroclaw/crates/zeroclaw-runtime/src/agent/tool_execution.rs:280-302`
and `zeroclaw/crates/zeroclaw-runtime/src/agent/agent.rs:1857-1861`.

```rust
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use futures::stream::StreamExt;

const MAX_CONCURRENT_BATCH_CAP: usize = 1000;

pub async fn chat_batch_with_config(
    &self, items: Vec<BatchItem>, config: BatchConfig,
) -> anyhow::Result<Vec<BatchResult>> {
    if items.is_empty() { return Ok(Vec::new()); }
    let limit = resolve_limit(config.max_concurrent.or(self.max_concurrent_batch))?;

    let semaphore = Arc::new(Semaphore::new(limit));
    let batch_token = self.cancel_token.child_token();
    let ff_token = CancellationToken::new();
    let started = Instant::now();
    let mut results: Vec<Option<BatchResult>> = (0..items.len()).map(|_| None).collect();
    let mut stream = futures::stream::iter(items.into_iter().enumerate())
        .map(|(idx, item)| {
            let sem = Arc::clone(&semaphore);
            let batch_tok = batch_token.clone();
            let ff_tok = ff_token.clone();
            let runtime = self.clone();
            async move {
                if batch_tok.is_cancelled() || ff_tok.is_cancelled() {
                    return Ok((idx, skipped(&item)));
                }
                let _permit = sem.acquire().await
                    .map_err(|e| anyhow::anyhow!(e))?;
                let result = run_one_item(&runtime, item, batch_tok, ff_tok,
                    config.per_item_timeout, config.fail_fast).await;
                Ok::<_, anyhow::Error>((idx, result))
            }
        })
        .buffer_unordered(limit);

    let mut completed = 0usize;
    while let Some(item) = stream.next().await {
        let (idx, result) = match item {
            Ok(pair) => pair,
            Err(e) => { tracing::error!(error = %e, "batch task join failed"); continue; }
        };
        results[idx] = Some(result);
        completed += 1;
        if let (Some(n), Some(path)) = (config.checkpoint_every, &config.checkpoint_path) {
            if n > 0 && completed % n == 0 {
                let partial: Vec<_> = results.iter().flatten().cloned().collect();
                if let Err(e) = write_checkpoint(path, &partial).await {
                    tracing::warn!(error = %e, path = %path.display(), "checkpoint write failed");
                }
            }
        }
    }
    let final_results: Vec<BatchResult> = results.into_iter()
        .map(|r| r.unwrap_or_else(missing)).collect();
    tracing::info!(total = final_results.len(),
        succeeded = final_results.iter().filter(|r| r.success).count(),
        duration_ms = started.elapsed().as_millis() as u64, "chat_batch complete");
    Ok(final_results)
}

fn resolve_limit(requested: Option<usize>) -> anyhow::Result<usize> {
    let n = requested.unwrap_or_else(|| std::thread::available_parallelism()
        .map(|n| n.get()).unwrap_or(4));
    if n == 0 { anyhow::bail!("max_concurrent must be >= 1"); }
    if n > MAX_CONCURRENT_BATCH_CAP {
        tracing::warn!(requested: n, capped_to: MAX_CONCURRENT_BATCH_CAP, "max_concurrent capped");
        Ok(MAX_CONCURRENT_BATCH_CAP)
    } else { Ok(n) }
}

// `run_one_item(runtime, item, batch_token, ff_token,
//  per_item_timeout, fail_fast) -> BatchResult`:
// - Builds a child `item_token = batch_token.child_token()` and
//   arms `item_token.cancel_after(t)` if `per_item_timeout` is set.
// - Resolves system_prompt / model / max_iterations / tools from
//   item overrides or runtime defaults; filters `tool_allowlist`
//   against `runtime.tools` and `SecurityPolicy::denied_tools`.
// - Wraps the agent loop in
//   `std::panic::AssertUnwindSafe(...).catch_unwind()` to recover
//   from per-item panics.
// - Selects between `item_token.cancelled()` and
//   `runtime.chat_session_with_overrides(...)` via `tokio::select!`
//   so cancellation is observed at the next agent-loop boundary.
// - On `Err`, signals `ff_token.cancel()` if `fail_fast` is set so
//   pending items short-circuit to `skipped` results.
// - Returns a structured `BatchResult` with `success`, `error`,
//   `response`, `tool_calls`, `usage`, and `duration_ms` for each
//   of the three outcomes (Ok, Err, caught panic).
```

### 7.2 Simple batch usage

100 items, 8 concurrent, no checkpointing, no fail-fast:

```rust
let runtime = Runtime::builder()
    .provider(openai_provider)
    .tool(Arc::new(EchoTool))
    .max_concurrent_batch(8)
    .build()?;

let items: Vec<BatchItem> = (0..100).map(|i| BatchItem {
    id: format!("prompt-{i}"),
    prompt: format!("Summarize article {i}"),
    system_prompt: None,
    tool_allowlist: None,
    model: None,
    max_iterations: None,
}).collect();

let results = runtime.chat_batch(items, Some(8)).await;
for r in &results {
    if r.success { println!("{}: {}", r.id, r.response); }
    else if let Some(e) = &r.error { eprintln!("{}: failed: {}", r.id, e); }
}
```

### 7.3 With checkpointing

```rust
use std::path::PathBuf;

let config = BatchConfig {
    max_concurrent: Some(8),
    fail_fast: false,
    checkpoint_every: Some(10),
    checkpoint_path: Some(PathBuf::from("workspace/batch.json")),
    per_item_timeout: Some(Duration::from_secs(120)),
};

let results = runtime.chat_batch_with_config(items, config).await?;
```

### 7.4 Resume from checkpoint

The host crashed mid-batch. Load the checkpoint, filter out
already-completed ids, and re-run the remainder:

```rust
let checkpoint_path = PathBuf::from("workspace/batch.json");
let completed: Vec<BatchResult> = tokio::fs::read(&checkpoint_path).await
    .ok()
    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    .unwrap_or_default();
let completed_ids: HashSet<String> = completed.iter()
    .map(|r| r.id.clone()).collect();

let remaining: Vec<BatchItem> = all_items.into_iter()
    .filter(|item| !completed_ids.contains(&item.id))
    .collect();

let config = BatchConfig {
    max_concurrent: Some(8),
    fail_fast: false,
    checkpoint_every: Some(10),
    checkpoint_path: Some(checkpoint_path),
    per_item_timeout: Some(Duration::from_secs(120)),
};
let new_results = runtime.chat_batch_with_config(remaining, config).await?;

let mut all = completed;
all.extend(new_results);
```

The checkpoint file is a JSON array of `BatchResult`. The host
owns the file's location; Liteclaw never reads or writes outside
the path the host passes. Atomic-rename write pattern adapted
from `hermes-agent/batch_runner.py:725-730`.

### 7.5 ShareGPT-format trajectory output

The host wants to emit each result as a ShareGPT record (one
record per item) for downstream training. The conversion is at
the host layer; `chat_batch` returns the raw `BatchResult`s.

```rust
use std::io::Write;

let results = runtime.chat_batch(items, Some(4)).await;
let mut out = std::fs::File::create("workspace/trajectories.jsonl")?;
for r in results {
    let record = serde_json::json!({
        "id": r.id,
        "conversations": [
            {"from": "human", "value": r.prompt},
            {"from": "gpt", "value": r.response, "tool_calls": r.tool_calls},
        ],
        "metadata": {
            "duration_ms": r.duration_ms,
            "input_tokens": r.usage.input_tokens,
            "output_tokens": r.usage.output_tokens,
        },
        "completed": r.success,
    });
    writeln!(out, "{}", serde_json::to_string(&record)?)?;
}
```

The schema follows `hermes-agent/website/docs/user-guide/features/batch-processing.md:117-151`:
`conversations` uses `from`/`value` rather than `role`/`content`,
and `tool_calls` is an inline list on the assistant turn.

### 7.6 Cancellation example

```rust
let runtime = Arc::new(Runtime::builder()
    .provider(openai_provider)
    .max_concurrent_batch(4)
    .build()?);

let items: Vec<BatchItem> = /* ... 1000 items ... */;
let runtime_clone = Arc::clone(&runtime);
let batch_handle = tokio::spawn(async move {
    runtime_clone.chat_batch(items, Some(4)).await
});

tokio::time::sleep(Duration::from_secs(30)).await;
runtime.cancel();

let results = batch_handle.await??;
let succeeded = results.iter().filter(|r| r.success).count();
let cancelled = results.iter()
    .filter(|r| !r.success && r.error.as_deref() == Some("cancelled"))
    .count();
let pending = results.iter()
    .filter(|r| !r.success && r.error.as_deref() == Some("skipped: cancelled"))
    .count();
println!("succeeded={succeeded} cancelled={cancelled} pending={pending}");
```

In-flight items finish their current provider call and return
`success: false, error: Some("cancelled")`; pending items return
`error: Some("skipped: cancelled")`. The runtime's `cancel_token`
propagates via `batch_token.is_cancelled()` at every item
boundary and `tokio::select!` in the per-item future
(`docs/architecture.md:349-360`).

## 8. Cross-References

- Spec: `docs/specs/automation/delegation.md:1-437` — closest sibling: `DelegateTaskTool` is also async, parent-scoped, uses the same `Arc<dyn Provider>` / `Arc<dyn Memory>` / `CancellationToken` plumbing. `chat_batch` differs: the **host** is the caller (not the LLM), sessions are independent (not child-of-parent), results aggregate into a `Vec` (not returned to a parent turn).
- Spec: `docs/specs/automation/cron.md` — cron jobs that need to run N agent turns in parallel should use `chat_batch_with_config` rather than spawning their own tasks; the host owns the rate-limit story.
- Spec: `docs/specs/core/tools.md` — the `Tool` trait, `ToolResult`, and `ToolSpec` types re-used by `BatchResult::tool_calls`.
- Spec: `docs/specs/core/session.md` (when it lands) — the `Session` shape that `chat_batch` creates fresh per item.
- Source: `hermes-agent/batch_runner.py:1-1145` — reference implementation; `BatchRunner.__init__` at `:532-641`; `_process_single_prompt` at `:244-397`; checkpoint load/save at `:688-730`; resume-by-content at `:732-808`; main `run` loop at `:810-1144`.
- Source: `hermes-agent/website/docs/user-guide/features/batch-processing.md:7-230` — user-facing semantics.
- Source: `zeroclaw/crates/zeroclaw-runtime/src/agent/tool_execution.rs:280-302` — `execute_tools_concurrent` uses `futures_util::future::join_all`; the structural pattern Liteclaw adapts for batch dispatch.
- Source: `zeroclaw/crates/zeroclaw-runtime/src/agent/agent.rs:1857-1861` — second parallel-dispatch pattern; build `Vec<Future>`, then `join_all(futs).await`.
- Research: `my_research/batch-processing.md:1-293` — prior Liteclaw research, including the `chat_batch` vs `chat_session` vs `delegate` comparison at `:23-29` and the isolation table at `:135-150`.
- Architecture: `docs/architecture.md:7-13` (library-not-platform); `:286-360` (`Runtime` + builder); `:336-345` (`Session`); `:349-360` (cancellation); `:362-407` (agent loop); `:442-448` (cancellation check points); `:457-475` (concurrent tool dispatch contract); `:498-514` (graceful shutdown); `:764-786` (provider retry/backoff).
- Standards: `docs/code-standards.md:18-49` (type safety); `:172-189` (tool errors); `:192-206` (errors logged); `:277-282` (`CancellationToken` check); `:371-393` (testing).

## 9. Liteclaw Adaptation

How Batch Processing preserves the **library-not-platform** principle
(`docs/architecture.md:7-13`):

- **Runtime method, not a trait.** `chat_batch` and `chat_batch_with_config` are methods on `Runtime` (`docs/architecture.md:317-328`), not entries in `liteclaw-api` (`docs/architecture.md:117-119`). The ABI crate is trait-only; the core crate owns the implementation. Structural opposite of Hermes's `BatchRunner` class (`hermes-agent/batch_runner.py:527-1144`), which is a CLI driver.
- **`tokio::sync::Semaphore` for bounded concurrency.** Liteclaw uses an in-process `Semaphore` rather than `multiprocessing.Pool` (`hermes-agent/batch_runner.py:41`, `:918`). Trade-off: no GIL-free parallelism, but no IPC cost, no pickling of credentials, no subprocess startup. Matches the ZeroClaw `execute_tools_concurrent` pattern at `zeroclaw/crates/zeroclaw-runtime/src/agent/tool_execution.rs:280-302`.
- **Per-item session isolation.** Every `BatchItem` runs in a fresh `Session` with a UUID-suffixed `id` (`my_research/batch-processing.md:115-122`). The runtime does not share `Session::history` across items; `Arc<dyn Memory>` is shared at the storage layer (read+write), `Arc<dyn Provider>` is shared (rate limits apply globally).
- **Checkpoint files live under the host's workspace dir.** The host passes `checkpoint_path: Some(PathBuf)` — the host owns filesystem paths, not the library. Liteclaw never reads or writes outside that path.
- **No global state.** `chat_batch` reads from `&self`; the semaphore is created per call. Two concurrent `chat_batch` invocations on the same `Runtime` have independent semaphores and independent results. Matches `docs/architecture.md:18-22` (priority 1: Embeddable — no global state).
- **No mandatory async runtime in the API crate.** `chat_batch` lives in `liteclaw` (core), which uses full `tokio` (`docs/code-standards.md:259-270`). The ABI crate stays runtime-agnostic.
- **Cross-compile-friendly via `rustls`.** `chat_batch` itself has no HTTP dependencies, but the per-item path calls `runtime.provider.chat(...)` which routes through the provider. The provider crate already uses `default-features = false, features = ["json", "rustls-tls"]` (`docs/code-standards.md:238-244`).
- **Panic safety via `catch_unwind`.** A per-item panic in the agent loop is caught by `std::panic::AssertUnwindSafe(...).catch_unwind().await` (§7.1) and recorded as `BatchResult { success: false, error: Some("panic recovered") }`. Other items continue. Matches the `DelegateTaskTool` RAII guard pattern at `docs/specs/automation/delegation.md:154-155` and `crates/core/src/tools/delegate_task.rs:255-264`.
- **Tool failures are not panics.** A tool-call failure inside one batch item follows `docs/code-standards.md:172-189`: `ToolResult { success: false, error: Some(...) }` is fed back to the model so it can self-correct. The batch's overall progress is unaffected.
- **No config layer.** Hermes's `BatchRunner.__init__` resolves 30+ parameters from CLI flags + YAML (`hermes-agent/batch_runner.py:532-640`). Liteclaw's `BatchConfig` is 5 fields; the rest (model, base_url, api_key, system_prompt, max_iterations) are runtime-level builder settings (`docs/architecture.md:286-302`). The host that needs a different config layer builds it on top.

## 10. Test Strategy

Every test validates a real-world scenario
(`docs/code-standards.md:371-393` — no dummy tests, no
`assert!(true)`). Unit tests are inline in
`crates/core/src/runtime.rs` under `#[cfg(test)] mod batch_tests`.

| # | Test | What it validates |
|---|------|-------------------|
| 1 | `batch_items_empty_returns_empty_vec` | `chat_batch(vec![], Some(4))` returns `vec![]`; no semaphore, no tasks spawned. |
| 2 | `batch_max_concurrent_zero_returns_error` | `chat_batch_with_config(items, BatchConfig { max_concurrent: Some(0), .. })` returns `Err` with "max_concurrent must be >= 1". |
| 3 | `batch_max_concurrent_oversized_capped` | `chat_batch_with_config(items, BatchConfig { max_concurrent: Some(2000), .. })` logs `tracing::warn!` and clamps to 1000; effective concurrency is 1000. |
| 4 | `batch_per_item_error_recorded_in_result` | A `FakeProvider` returns `Err` on item 2; `results[2].success == false`; `results[2].error.is_some()`; items 0, 1, 3 are `success: true`. |
| 5 | `batch_per_item_max_iterations_recorded` | Item with `max_iterations: Some(2)` and a provider that always returns tool calls exits at iteration 2 with `success: false, error: Some("max_iterations")`; `response` contains the graceful-shutdown summary. |
| 6 | `batch_rate_limited_retries_with_backoff` | A `FakeProvider` returns 429 twice then 200; the retry config (`docs/architecture.md:764-786`) retries with 1s and 2s backoffs; the item ultimately succeeds. Verified via `tokio::time::pause()` + `advance()`. |
| 7 | `batch_cancellation_propagates` | After `runtime.cancel()` fires, all in-flight items return `success: false, error: Some("cancelled")`; pending items get `error: Some("skipped: cancelled")`. |
| 8 | `batch_fail_fast_cancels_batch` | With `fail_fast: true`, the first `Err` triggers `fail_fast_token.cancel()`; subsequent pending items return `error: Some("skipped: cancelled")`; in-flight items continue to completion. |
| 9 | `batch_checkpoint_written_every_n` | With `checkpoint_every: Some(2)`, after every 2 items the checkpoint file is updated; the file is valid JSON containing the partial results. |
| 10 | `batch_checkpoint_resume_skips_completed` | Pre-populate `checkpoint_path` with results for ids 0..5; submit 10 items; only items 5..9 are run; the final results contain both the loaded and the newly-run entries in input order. |
| 11 | `batch_results_in_input_order` | Submit items in order `[a, b, c, d, e]`; the returned `Vec<BatchResult>` has `id` values `[a, b, c, d, e]` regardless of completion order. |
| 12 | `batch_max_concurrent_enforced` | With `max_concurrent: Some(2)` and 10 items, a `CountingProvider` records at most 2 concurrent `chat()` calls at any instant. Verified via `Arc<AtomicUsize>` + `tokio::task::yield_now()`. |
| 13 | `batch_parallel_execution_verified` | 10 items each with a 100ms provider delay run with `max_concurrent: 10` in under 200ms total (proves parallelism); with `max_concurrent: 1` in over 1000ms (proves serialization). |
| 14 | `batch_per_item_timeout_enforced` | `per_item_timeout: Some(Duration::from_millis(50))`; provider delay 200ms; item returns `success: false, error: Some("timeout")`. |
| 15 | `batch_usage_stats_aggregated` | A provider that records 5 input + 10 output tokens per call, with 3 tool-call iterations per item; `results[i].usage.input_tokens == 15` and `output_tokens == 30`. |
| 16 | `batch_tool_calls_aggregated` | A provider that returns 2 tool calls on the first iteration; `results[i].tool_calls.len() == 2` and contains the right `name` and `arguments`. |
| 17 | `batch_error_message_included` | A provider that returns `Err("rate limited: 429")`; `results[i].error == Some("rate limited: 429".to_string())`. |
| 18 | `batch_scratch_workspace_cleanup` | `checkpoint_path = Some(tempdir.path().join("ckpt.json"))`; on test teardown the `tempdir` is dropped, no files leak. |
| 19 | `batch_panic_recovered_in_result` | A provider that calls `panic!()`; `results[i].success == false`; `results[i].error.is_some()`; other items complete normally. |
| 20 | `batch_checkpoint_corrupt_returns_error` | Write garbage to `checkpoint_path`; calling `chat_batch_with_config` returns `Err` with "checkpoint corrupt". |

The unit-test suite uses `FakeProvider` and `CountingProvider` test
doubles (same pattern as
`docs/specs/automation/delegation.md:408-411`). Integration tests
live at `tests/test_batch.rs` and use `wiremock` to exercise the
real provider adapter end-to-end.

## 11. Open Questions

- **Should `BatchResult` include the full session history or just the final response?** Current decision: **just the final response** (and the `tool_calls` list with names + arguments + results). Rationale: the host that needs the full history can opt in via a `BatchConfig::include_history: bool` flag in a future version. Returning the full history by default would balloon memory for large batches. Matches Hermes's `trajectories.jsonl` shape (`hermes-agent/website/docs/user-guide/features/batch-processing.md:117-151`), but the Liteclaw default is the lightweight form.
- **Should `chat_batch` be `async fn` returning a `Vec<BatchResult>`, or should it return a `Stream<Item = BatchResult>` for early results?** Current decision: **`async fn` returning `Vec<BatchResult>`** — simpler for the common case (host awaits everything, then iterates). A `Stream`-returning variant is straightforward to add later (`fn chat_batch_stream(&self, items: Vec<BatchItem>) -> impl Stream<Item = BatchResult>`); the `buffer_unordered` machinery is already a stream (§7.1). Revisit when a concrete host needs backpressure or per-item progress.
- **Should per-item tool calls be filtered (e.g. drop tool calls to denied tools) or returned in full?** Current decision: **full** — every tool call the agent made, including ones denied by `SecurityPolicy` (those are returned as `ToolResult { success: false, error: Some("denied") }` to the model, `docs/architecture.md:697-711`). The host can filter downstream. Mirrors `BatchResult::tool_calls` being a verbatim record of the agent's behaviour, which is what training-data generation needs.
- **Should the checkpoint format be JSON or msgpack?** Current decision: **JSON for v1** — host-readable, debuggable, and the host's toolchain likely has JSON support without extra deps. `rmp-serde` (msgpack) is a one-line swap if a host needs the smaller file size or faster parse. The file extension is `checkpoint.json` to make the format obvious.
- **Should `fail_fast` also cancel in-flight items, or let them complete?** Current decision: **let in-flight items complete** — `fail_fast_token.cancel()` only prevents new items from starting; items already inside `chat_session` continue to their next agent-loop boundary (`docs/architecture.md:442-448`). Rationale: cancelling an in-flight item mid-tool-call could leave external resources (HTTP connections, file handles, shell processes) in an undefined state. The cost is up to `max_concurrent` extra items finishing after the first error; the benefit is clean resource teardown. If a host needs hard cancellation, it can call `runtime.cancel()` which propagates to every in-flight item regardless of `fail_fast`.
