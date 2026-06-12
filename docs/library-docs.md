# Liteclaw Library Documentation

> **Reading position**: 3 of 10. Assumes `docs/project-overview.md` and
> `docs/architecture.md` §3 have been read. This is the first document a
> host developer reads when embedding Liteclaw.

---

## 1. Purpose

This document is the consumer-facing entry point for the Liteclaw
library. It shows how a host application constructs a `Runtime`, plugs
in adapters, and drives the agent loop. It is **not** a substitute for
the trait definitions in `docs/architecture.md` §3 — it summarizes the
four trait families on a single page, then documents execution flow,
error paths, integration examples, and the test contract a consumer
must verify when embedding Liteclaw.

---

## 2. Source of Truth

| File | Used for |
|------|----------|
| `docs/architecture.md:117-280` | Trait surface (§3) |
| `docs/architecture.md:282-549` | Runtime struct, builder, session, cancellation, agent loop |
| `docs/architecture.md:551-693` | Default provider, channel, tool, memory implementations |
| `docs/architecture.md:693-732` | Security policy, feature flags |
| `docs/architecture.md:792-829` | Object-safety, error handling |
| `docs/project-overview.md` | Ownership boundaries, library-not-platform principle |
| `docs/code-standards.md:18-251` | Type-safety, error handling, cross-compile mandates |
| `hermes-agent/website/docs/developer-guide/architecture.md` | Reference host-architecture shape |
| `hermes-agent/website/docs/developer-guide/programmatic-integration.md` | Reference host-integration patterns |
| `hermes-agent/website/docs/developer-guide/adding-tools.md` | Reference tool-authoring pattern |
| `hermes-agent/website/docs/developer-guide/adding-providers.md` | Reference provider-authoring pattern |
| `hermes-agent/website/docs/developer-guide/agent-loop.md` | Reference agent-loop walkthrough |
| `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:148-429` | `Memory` trait reference shape |
| `zeroclaw/crates/zeroclaw-api/src/runtime_traits.rs:14-71` | `RuntimeAdapter` capability detection |
| `zeroclaw/crates/zeroclaw-runtime/src/agent/tests.rs:51-1021` | Mock-provider / mock-tool test patterns |
| `zeroclaw/tests/test_architecture.rs:1-13` | Architecture-invariant test scaffolding |

Source files in `zeroclaw/` and `hermes-agent/` are reference material.
The canonical definitions for Liteclaw live in `docs/architecture.md`.

---

## 3. Kernel ABI Surface

```rust
// Provider — architecture.md:124-158
pub trait Provider: Send + Sync {
    fn name(&self) -> &str;
    fn capabilities(&self) -> ProviderCapabilities;
    async fn chat(
        &self, request: ChatRequest<'_>, model: &str, temperature: Option<f64>,
    ) -> anyhow::Result<ChatResponse>;
    async fn chat_with_system(
        &self, system_prompt: Option<&str>, message: &str,
        model: &str, temperature: Option<f64>,
    ) -> anyhow::Result<String>;
    /// Default falls back to non-streaming `chat()`.
    async fn stream_chat(
        &self, request: ChatRequest<'_>, model: &str, temperature: Option<f64>,
    ) -> anyhow::Result<mpsc::Receiver<StreamEvent>>;
}

// Channel — architecture.md:193-209. The five "common" methods
// (health_check, start_typing, stop_typing, send_draft, update_draft)
// all have default no-op implementations.
pub trait Channel: Send + Sync {
    fn name(&self) -> &str;
    async fn send(&self, message: &SendMessage) -> anyhow::Result<()>;
    async fn listen(&self, tx: mpsc::Sender<ChannelMessage>) -> anyhow::Result<()>;
    fn supports_draft_updates(&self) -> bool { false }
    async fn request_approval(
        &self, recipient: &str, request: &ChannelApprovalRequest,
    ) -> anyhow::Result<Option<ChannelApprovalResponse>> { Ok(None) }
}

// Tool — architecture.md:226-240
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn parameters_schema(&self) -> serde_json::Value;
    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult>;
    fn spec(&self) -> ToolSpec { /* default: build from the methods above */ }
}

// Memory — architecture.md:255-264
pub trait Memory: Send + Sync {
    fn name(&self) -> &str;
    async fn store(
        &self, key: &str, content: &str,
        category: MemoryCategory, session_id: Option<&str>,
    ) -> anyhow::Result<()>;
    async fn recall(
        &self, query: &str, limit: usize,
        session_id: Option<&str>, since: Option<&str>, until: Option<&str>,
    ) -> anyhow::Result<Vec<MemoryEntry>>;
    async fn get(&self, key: &str) -> anyhow::Result<Option<MemoryEntry>>;
    async fn list(
        &self, category: Option<&MemoryCategory>, session_id: Option<&str>,
    ) -> anyhow::Result<Vec<MemoryEntry>>;
    async fn forget(&self, key: &str) -> anyhow::Result<bool>;
    async fn count(&self) -> anyhow::Result<usize>;
    async fn health_check(&self) -> bool;
}
```

All four traits are object-safe (`docs/architecture.md:792-810`).
Associated types and category semantics are enumerated in
`docs/architecture.md:160-280`.

---

## 4. Execution Flow (the 5 common patterns)

### 4.1 Quick start — 30 lines

```rust
use std::sync::Arc;
use liteclaw::{OpenAiCompatibleProvider, Runtime, CliChannel, EchoTool, InMemoryBackend};
use liteclaw_api::Provider;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 1. Build a provider (any OpenAI-compatible endpoint works).
    let provider: Arc<dyn Provider> = Arc::new(
        OpenAiCompatibleProvider::builder()
            .api_key(std::env::var("OPENAI_API_KEY")?)
            .base_url("https://api.openai.com/v1")
            .model("gpt-4o")
            .build()?,
    );

    // 2. Assemble a runtime.
    let runtime = Runtime::builder()
        .provider(provider)
        .tool(EchoTool)
        .memory(InMemoryBackend::new())
        .system_prompt("You are a helpful assistant.")
        .build()?;

    // 3. Single-turn chat.
    let response = runtime.chat("Summarize the last log line.").await?;
    println!("{response}");
    Ok(())
}
```

`provider` is any `Box<dyn Provider>`; the default
`OpenAiCompatibleProvider` (architecture §4.3) speaks Chat
Completions, so the same code targets OpenAI, Groq, DeepSeek,
Together, OpenRouter. `chat()` creates a throwaway session
(`docs/architecture.md:345`); tool calls accumulate into the
runtime's `HashMap` dispatch table (`docs/architecture.md:330-331`).

### 4.2 Multi-turn session

```rust
let mut session = runtime.new_session();
let r1 = runtime.chat_session(&mut session, "Hello").await?;
let r2 = runtime.chat_session(&mut session, "Tell me more").await?;
```

`new_session()` returns `Session { id, history }`
(`docs/architecture.md:336-345`); the runtime appends each turn's
history before the next call.

### 4.3 Streaming

```rust
use liteclaw_api::StreamEvent;

let mut stream_rx = runtime.provider()
    .stream_chat(request, "gpt-4o", Some(0.7)).await?;
while let Some(event) = stream_rx.recv().await {
    match event {
        StreamEvent::TextDelta { delta, .. } => print!("{delta}"),
        StreamEvent::ToolCall(_)             => {}
        StreamEvent::Usage(_)                => {}
        StreamEvent::Final                   => break,
    }
}
```

The default `Provider::stream_chat` falls back to non-streaming
`chat()` (`docs/architecture.md:147-157`); only providers that
override `stream_chat` (e.g. `OpenAiCompatibleProvider`,
architecture §4.3) emit true `TextDelta` events.

### 4.4 Tool dispatch — host registers a custom `impl Tool`

```rust
use liteclaw_api::{Tool, ToolResult};
use async_trait::async_trait;
use serde_json::json;

struct WeatherTool;

#[async_trait]
impl Tool for WeatherTool {
    fn name(&self) -> &str { "weather" }
    fn description(&self) -> &str { "Look up current weather for a city." }
    fn parameters_schema(&self) -> serde_json::Value {
        json!({ "type": "object", "properties": { "city": { "type": "string" } } })
    }
    async fn execute(&self, _args: serde_json::Value) -> anyhow::Result<ToolResult> {
        Ok(ToolResult { success: true, output: "Weather: 22°C, clear".into(), error: None })
    }
}
```

Multiple tool calls dispatch in parallel via
`futures::future::join_all` (`docs/architecture.md:457-477`); unknown
tool names produce a `ToolResult { success: false, error: "unknown
tool" }` that is fed back to the provider so the model can
self-correct.

### 4.5 Session via channel

```rust
use std::sync::Arc;
use liteclaw::{Runtime, CliChannel, OpenAiCompatibleProvider, InMemoryBackend};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let runtime = Runtime::builder()
        .provider(Arc::new(OpenAiCompatibleProvider::builder()
            .api_key(std::env::var("OPENAI_API_KEY")?).model("gpt-4o").build()?))
        .channel(CliChannel::new()).memory(InMemoryBackend::new()).build()?;
    runtime.run().await  // blocks until channel closes or cancel_token fires
}
```

`runtime.run()` spawns the channel listener and processes messages in
a loop (`docs/architecture.md:516-549`); calling `run()` without a
channel returns `Err`.

---

## 5. State Machine

Four states during the lifetime of a `Runtime` instance
(`docs/architecture.md:286-358`):

```mermaid
stateDiagram-v2
    [*] --> Idle: builder.build()
    Idle --> Running: chat() / chat_session() / run()
    Running --> Running: tool dispatched, provider call, history updated
    Running --> Cancelling: cancel_token.cancel() / channel closed
    Cancelling --> Stopped: graceful summary returned
    Running --> Stopped: max_iterations reached / iteration budget exhausted
    Idle --> Stopped: drop
    Stopped --> [*]
```

| State | Description |
|-------|-------------|
| **Idle** | `Runtime` constructed; no active session. |
| **Running** | Agent loop iterating. Between tool calls, between provider calls, history accumulating. |
| **Cancelling** | `cancel_token` fired. Loop checks the token at every iteration boundary and before every provider/tool call (`docs/architecture.md:442-448`). |
| **Stopped** | `run()` / `chat()` returned, or cancellation finished graceful shutdown (one toolless LLM call, `docs/architecture.md:498-514`). |

Transitions are **cooperative**, not preemptive.

---

## 6. Error Paths

All fallible public operations return `anyhow::Result<T>`; `thiserror`
enums are reserved for callers that need to match variants
(`docs/code-standards.md:142-167`).

| Error surface | When it fires | What the host should do |
|---------------|---------------|-------------------------|
| `chat()` → `anyhow::Error` | Provider transport failure, model refused, context overflow unrecoverable, or unrecoverable tool panic. | Surface to the user with `.context()`. Re-prompt with smaller history if the chain suggests context overflow. |
| `ToolResult { success: false, error: Some(...) }` | A registered tool's `execute()` returned `Err`, or the tool name was unknown. | **Not** propagated as `Result::Err`. The runtime feeds the failure to the provider as a tool result so the model can self-correct. |
| `ProviderError::Transient` (rate-limit, 5xx, network) | The provider's retry policy exhausted. | Back off, surface to the user, optionally swap to a fallback provider. |
| `ProviderError::Permanent` (401, 403, 400) | Auth or bad-request. | Surface immediately; do not retry. |
| `MemoryError::BackendUnavailable` | `Memory::store` / `recall` returned `Err` (SQLite I/O, file lock). | Treat as non-fatal for the current turn. Log via `tracing::warn!`. |
| `SecurityPolicy::Denied` | Tool name matched `denied_tools`, or `allowed_tools` was set and did not include the name. | Agent loop skips the tool and feeds a `ToolResult { success: false, error: "denied" }` back to the model. |
| `SecurityPolicy::RequireApproval` | Tool name matched `require_approval`; `request_approval` returned `Deny` or timed out. | The tool is not executed; the model receives a denial result and continues. |

Tool execution failures are **not panics**
(`docs/code-standards.md:167-191`,
`docs/architecture.md:474-477`).

---

## 7. Concrete Examples

**Host owns** = process, event loop, UI, config, API key, port
binding. **Liteclaw owns** = the `Runtime`, the agent loop, tool
dispatch, the default provider/transport. Cited design:
`docs/architecture.md:1-7` (library, not platform).

### 7.1 CLI tool

```rust
use std::sync::Arc;
use liteclaw::{Runtime, CliChannel, OpenAiCompatibleProvider, EchoTool, InMemoryBackend};
use liteclaw_api::Provider;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let provider: Arc<dyn Provider> = Arc::new(
        OpenAiCompatibleProvider::builder().api_key(std::env::var("OPENAI_API_KEY")?)
            .model("gpt-4o").build()?);
    Runtime::builder().provider(provider).channel(CliChannel::new())
        .tool(EchoTool).memory(InMemoryBackend::new()).build()?.run().await
}
```

### 7.2 Tauri desktop app

```rust
#[tauri::command]
async fn ask(runtime: tauri::State<'_, Arc<Runtime>>, prompt: String) -> Result<String, String> {
    runtime.chat(&prompt).await.map_err(|e| e.to_string())
}

// At app startup — API key from secure store, not the JS bundle:
let runtime = Arc::new(Runtime::builder()
    .provider(Arc::new(OpenAiCompatibleProvider::builder()
        .api_key(/* from keyring */).model("gpt-4o").build()?))
    .tool(EchoTool).memory(InMemoryBackend::new())
    .deny_tool("shell").require_approval("http_request").build()?);
tauri::Builder::default().manage(runtime).invoke_handler(/* … */)
```

### 7.3 Server (axum)

```rust
use liteclaw::{Runtime, OpenAiCompatibleProvider, InMemoryBackend, WebhookChannel};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let provider = OpenAiCompatibleProvider::builder()
        .api_key(std::env::var("OPENAI_API_KEY")?).model("gpt-4o").build()?;
    let runtime = Arc::new(Runtime::builder()
        .provider(Arc::new(provider))
        .channel(WebhookChannel::new("0.0.0.0:8080".parse()?))
        .memory(InMemoryBackend::new()).build()?);
    runtime.run().await
}
```

`WebhookChannel` is the POST ingress → `ChannelMessage` adapter
(architecture §4.3); Liteclaw does not bind a port unless the host
tells it to.

### 7.4 WASM frontend

```rust
use std::sync::Arc;
use liteclaw::{Runtime, OpenAiCompatibleProvider, NoopMemory};
use liteclaw_api::Provider;

#[wasm_bindgen]
pub async fn ask(prompt: String, api_key: String) -> Result<String, JsValue> {
    let provider: Arc<dyn Provider> = Arc::new(
        OpenAiCompatibleProvider::builder().api_key(api_key).model("gpt-4o").build()
            .map_err(|e| JsValue::from_str(&e.to_string()))?);
    let runtime = Runtime::builder().provider(provider).memory(NoopMemory)
        .deny_tool("shell").deny_tool("http_request").max_iterations(5)
        .build().map_err(|e| JsValue::from_str(&e.to_string()))?;
    runtime.chat(&prompt).await.map_err(|e| JsValue::from_str(&e.to_string()))
}
```

Shell and HTTP tools must be denied explicitly in WASM
(`docs/code-standards.md:428-444`); Liteclaw cannot assume a host
sandbox.

### 7.5 Custom channel (messaging platform)

```rust
use liteclaw_api::{Channel, ChannelMessage, SendMessage};
use async_trait::async_trait;
use tokio::sync::mpsc;

struct MyPlatformChannel { bot_token: String, api: reqwest::Client }

#[async_trait]
impl Channel for MyPlatformChannel {
    fn name(&self) -> &str { "myplatform" }
    async fn send(&self, m: &SendMessage) -> anyhow::Result<()> {
        self.api.post(/* platform endpoint */).bearer_auth(&self.bot_token)
            .json(&serde_json::json!({ "to": m.recipient, "text": m.content }))
            .send().await?; Ok(())
    }
    async fn listen(&self, tx: mpsc::Sender<ChannelMessage>) -> anyhow::Result<()> {
        while let Some(ev) = self.poll_once().await? {
            tx.send(ChannelMessage::new(
                ev.id, ev.sender, ev.reply_target, ev.content, "myplatform", ev.timestamp,
            )).await?;
        }
        Ok(())
    }
    // request_approval falls back to the trait default Ok(None).
}
```

---

## 8. Cross-References

| Path | What it covers |
|------|----------------|
| `docs/architecture.md` | System map: workspace layout, trait surface, runtime kernel, defaults, security policy, cross-compile, object-safety rules. **Read fully before this document.** |
| `docs/code-standards.md` | Type-safety, error-handling, object-safety, doc-comment standards, inline-citation rule, cross-compile mandates. |
| `docs/project-overview.md` | Vision, mission, ownership boundaries, success criteria, required reading order. |
| `docs/build-plan.md` | Implementation roadmap, phase exit criteria, risk register. |
| `docs/progress-tracker.md` | Live status of every spec, ADR, and trait. |
| `docs/guides/` | Host-integration patterns per platform (CLI, Tauri, mobile, web, scheduler, voice/TTS, browser automation, ACP, API server). |
| `docs/features/<feature>/overview.md` | Per-feature spec, when those land. |
| `docs/abi/` | Low-level details of each kernel ABI module. |
| `docs/specs/` | Per-mechanism deep specs with execution flow, state machines, error paths. |
| `docs/decisions/ADR-*.md` | Architectural decisions, alternatives considered, consequences. |
| `docs/diagrams/` | Visual maps: Mermaid sequence diagrams, state diagrams, call graphs. |
| `docs/schemas/` | Cross-cutting schemas (memory entries, skill frontmatter, turn context, curator state, user profile). |
| `docs/query_layer.md` | `Memory` query API reference (recall, store, FTS5, `MemoryCategory` semantics). |
| `zeroclaw/` | Architectural ancestor — read `docs/architecture.md` first. |
| `hermes-agent/` | Reference host integration — see `hermes-agent/website/docs/developer-guide/architecture.md` and `programmatic-integration.md`. |

---

## 9. Liteclaw Adaptation

Every design decision in this document preserves the "library, not
platform" principle stated in `docs/architecture.md` §1. The host
application owns the process, the event loop, the UI, the config
loader, and the platform adapters. Liteclaw provides only the
trait-based kernel ABI and the runtime that orchestrates it.

- **Four traits only**: the only surface a consumer needs to learn
  (`docs/project-overview.md:71-72`).
- **Host drives the loop**: `runtime.run()` is for single-channel
  convenience; per-call `runtime.chat_session()` is the integration
  point for hosts that already have an event loop
  (`docs/project-overview.md:124-129`).
- **Error handling**: `anyhow::Result<T>` for the public surface and
  `thiserror` only for structured variants consumers need to match
  (`docs/code-standards.md:142-167`); tool failures feed back to the
  model and are never panics.
- **Cross-compile**: `rustls` and `bundled` SQLite — same trait
  surface works on Linux, macOS, Windows, Android aarch64, and
  (for `liteclaw-api`) WASM (`docs/code-standards.md:237-251`).

---

## 10. Test Strategy

When a consumer embeds Liteclaw, these test categories verify the
integration contract. Patterns adapted from
`zeroclaw/crates/zeroclaw-runtime/src/agent/tests.rs:51-1021`.

1. **Mock `Provider` with canned responses.** `ScriptedModelProvider`
   with a `Vec<ChatResponse>` queue (`:51-117`); pop in order, fall
   through to a "done" text response when empty.
2. **In-memory `Memory` for stateless tests.** `InMemoryBackend`
   (architecture §4.3); verify `store`, `recall`, `forget`, `count`.
3. **`NoopChannel` for tests that don't need I/O.** Minimal
   `Channel` whose `send` and `listen` are no-ops; verify `chat()`
   still works without a channel.
4. **`SecurityPolicy::deny_tool("shell")` to verify the policy
   layer.** Build a runtime with a shell-like tool, deny it, assert
   the agent's response acknowledges the denial as a
   `ToolResult { success: false, … }` rather than a panic
   (`docs/architecture.md:693-711`).
5. **`cancel_token.cancel()` mid-turn to verify graceful shutdown.**
   Mock provider that blocks on a `Notify`; fire the cancel token
   from another task; assert a summary `ChatResponse` is returned
   (graceful shutdown, architecture §4.2).
6. **Iteration cap test.** `max_iterations = 2` and a mock provider
   that always returns `tool_response(tool_call)`; assert the loop
   exits after two iterations (`docs/architecture.md:450-456`).
7. **Round-trip serialization for any custom `Provider`, `Channel`,
   `Tool`, or `Memory`.** For each concrete implementation the
   consumer ships, verify the trait's associated types serialize
   and deserialize without loss.
8. **Object-safety compile test.** In the same file as every custom
   trait impl, add a
   `#[cfg(test)] fn _assert_object_safe() { let _: Box<dyn Trait>; }`
   to catch a regression that breaks `Box<dyn Provider>` dispatch
   (`docs/architecture.md:800-810`).
9. **`NoopMemory` for the failure path.** Build a runtime with
   `NoopMemory`; assert `recall` returns `Ok(vec![])` — the runtime
   must not require memory.
10. **Channel-less `chat()` smoke test.** Build a runtime without a
    channel; call `runtime.chat("hello")`; assert a string response.
    Catches "channel is required" regressions in non-channel paths.

---

## 11. Open Questions

None at this time.

---

Last updated: 2026-06-12
