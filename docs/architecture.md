# Liteclaw — Architecture Specification

> **Reference**: This architecture is adapted from [ZeroClaw: Deep Dive — A Build-It-Yourself Guide](https://dev.to/truongpx396/zeroclaw-deep-dive-a-build-it-yourself-guide-1hmi) and the [ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw) source. Liteclaw strips ZeroClaw's full-platform design down to a minimal, embeddable library kernel.

---

## 1. Design Philosophy

Liteclaw is an **embeddable agent runtime library**, not a platform. The host application owns the process, the event loop, and the user interface. Liteclaw provides:

1. A **trait-based kernel ABI** (`liteclaw-api`) defining extension surfaces.
2. A **runtime kernel** (`liteclaw`) that orchestrates the agent loop.
3.features/host-integration **Concrete default implementations** (OpenAI-compatible provider with streaming, CLI + webhook channels, shell/HTTP/memory tools, in-memory + SQLite storage, basic security policy) so a consumer can run a working agent with zero external crates.

### Principles (prioritized)

| Priority | Principle |
|----------|-----------|
| 1 | **Embeddable** — no global state, no mandatory async runtime, no CLI assumptions |
| 2 | **Trait-driven** — the kernel depends only on trait objects, never on concrete types |
| 3 | **Minimal** — ship the smallest useful surface; additions are additive, not retroactive |
| 4 | **Secure by default** — tool calls require explicit registration; iteration caps prevent runaway loops |

---

## 2. Workspace Layout

```text
lite-claw/
├── Cargo.toml                  # Virtual workspace + [workspace.dependencies]
├── AGENTS.md                   # Rules for AI coding agents
├── README.md
├── docs/
│   ├── architecture.md         # This document
│   └── integrating-whatsapp-telegram.md  # Channel integration guide
├── tests/                      # Root-level integration tests
│   └── test_component.rs
└── crates/
    ├── api/                    # Package: liteclaw-api (trait-only ABI)
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs
    │       ├── provider.rs
    │       ├── channel.rs
    │       ├── tool.rs
    │       ├── memory.rs
    │       └── session.rs          # Session lifecycle (multi-turn history)
    └── core/                   # Package: liteclaw (runtime kernel + defaults)
        ├── Cargo.toml
        └── src/
            ├── lib.rs
            ├── runtime.rs          # Runtime struct + builder + cancel + run()
            ├── agent_loop.rs       # includes system prompt assembly, context overflow recovery
            ├── security.rs
            ├── retry.rs            # RetryConfig + exponential backoff helper
            ├── providers/
            │   ├── mod.rs
            │   └── openai_compatible.rs   # includes SSE streaming parser + retry
            ├── channels/
            │   ├── mod.rs
            │   ├── cli.rs
            │   └── webhook.rs             # HTTP POST ingress (axum)
            ├── tools/
            │   ├── mod.rs
            │   ├── echo.rs
            │   ├── shell.rs               # shell command execution
            │   ├── http_request.rs         # HTTP GET/POST via reqwest
            │   ├── memory_store.rs         # agent-callable memory store (Arc<dyn Memory>)
            │   ├── memory_recall.rs        # agent-callable memory recall (Arc<dyn Memory>)
            │   └── memory_forget.rs        # agent-callable memory forget (Arc<dyn Memory>)
            └── memory/
                ├── mod.rs
                ├── in_memory.rs
                ├── noop.rs
                └── sqlite.rs              # feature-gated: sqlite
```

### Crate Dependency Graph

```mermaid
flowchart TB
    subgraph Workspace
        API["crates/api<br/><b>liteclaw-api</b><br/>traits only"]
        CORE["crates/core<br/><b>liteclaw</b><br/>runtime + defaults"]
    end

    subgraph External
        SERDE["serde / serde_json"]
        TOKIO["tokio"]
        TOKIO_UTIL["tokio_util (CancellationToken)"]
        REQWEST["reqwest (rustls-tls)"]
        ANYHOW["anyhow / thiserror"]
        TRACING["tracing"]
        FUTURES["futures (join_all)"]
        AXUM["axum (webhook channel)"]
        RUSQLITE["rusqlite (bundled, optional)"]
    end

    CORE --> API
    CORE --> REQWEST
    CORE --> TOKIO
    CORE --> TOKIO_UTIL
    CORE --> TRACING
    CORE --> FUTURES
    CORE --> AXUM
    CORE -.-> RUSQLITE
    API --> SERDE
    API --> TOKIO
    API --> ANYHOW
    API --> TRACING
```

**Rule**: `liteclaw-api` has zero network dependencies. Only `liteclaw` (core) pulls in `reqwest`, `tokio_util`, `futures`, and full `tokio`.

---

## 3. Kernel ABI — `liteclaw-api`

The ABI crate defines four trait families and their associated types. No implementations live here. Every other crate in the workspace depends on this crate only.

### 3.1 Provider

The `Provider` trait abstracts LLM inference backends.

```rust
pub trait Provider: Send + Sync {
    fn name(&self) -> &str;
    fn capabilities(&self) -> ProviderCapabilities;

    async fn chat(
        &self,
        request: ChatRequest<'_>,
        model: &str,
        temperature: Option<f64>,
    ) -> anyhow::Result<ChatResponse>;

    async fn chat_with_system(
        &self,
        system_prompt: Option<&str>,
        message: &str,
        model: &str,
        temperature: Option<f64>,
    ) -> anyhow::Result<String>;

    /// Stream a chat completion. Returns a channel receiver of StreamEvents.
    /// Default implementation falls back to non-streaming chat().
    async fn stream_chat(
        &self,
        request: ChatRequest<'_>,
        model: &str,
        temperature: Option<f64>,
    ) -> anyhow::Result<mpsc::Receiver<StreamEvent>> {
        // Default: call chat(), emit text + final as discrete events
        let response = self.chat(request, model, temperature).await?;
        // ... wrap into channel
    }
}
```

#### Associated Types

| Type | Fields | Purpose |
|------|--------|---------|
| `ChatMessage` | `role`, `content` | Single conversation message |
| `ToolCall` | `id`, `name`, `arguments` | Tool invocation from the LLM |
| `ToolResultMessage` | `tool_call_id`, `content` | Result fed back to LLM |
| `ConversationMessage` | enum: `Chat`, `AssistantToolCalls`, `ToolResults` | Multi-turn history entry |
| `ChatRequest<'a>` | `messages`, `tools` | Request payload |
| `ChatResponse` | `text`, `tool_calls`, `usage`, `reasoning_content` | LLM response |
| `TokenUsage` | `input_tokens`, `output_tokens`, `cached_input_tokens` | Token accounting |
| `ProviderCapabilities` | `native_tool_calling`, `vision`, `streaming` | Feature flags |
| `ToolsPayload` | enum: `Gemini`, `Anthropic`, `OpenAI`, `PromptGuided` | Provider-specific tool format |
| `ToolSpec` | `name`, `description`, `parameters` | Tool description for LLM registration |

#### Streaming

Liteclaw uses a single `StreamEvent` enum (no legacy `StreamChunk`):

```rust
pub enum StreamEvent {
    TextDelta { delta: String, reasoning: Option<String> },
    ToolCall(ToolCall),
    Usage(TokenUsage),
    Final,
}
```

### 3.2 Channel

The `Channel` trait abstracts messaging platforms. Liteclaw ships 10 methods (5 core + 5 common), with sensible defaults for optional methods.

```rust
pub trait Channel: Send + Sync {
    // ── Core (required or commonly overridden) ──
    fn name(&self) -> &str;
    async fn send(&self, message: &SendMessage) -> anyhow::Result<()>;
    async fn listen(&self, tx: mpsc::Sender<ChannelMessage>) -> anyhow::Result<()>;
    fn supports_draft_updates(&self) -> bool { false }
    async fn request_approval(
        &self, recipient: &str, request: &ChannelApprovalRequest,
    ) -> anyhow::Result<Option<ChannelApprovalResponse>> { Ok(None) }

    // ── Common (default no-ops) ──
    async fn health_check(&self) -> bool { true }
    async fn start_typing(&self, _recipient: &str) -> anyhow::Result<()> { Ok(()) }
    async fn stop_typing(&self, _recipient: &str) -> anyhow::Result<()> { Ok(()) }
    async fn send_draft(&self, _message: &SendMessage) -> anyhow::Result<Option<String>> { Ok(None) }
    async fn update_draft(&self, _recipient: &str, _message_id: &str, _text: &str) -> anyhow::Result<()> { Ok(()) }
}
```

#### Associated Types

| Type | Fields | Purpose |
|------|--------|---------|
| `ChannelMessage` | `id`, `sender`, `reply_target`, `content`, `channel`, `timestamp` | Inbound message |
| `SendMessage` | `content`, `recipient` | Outbound message |
| `ChannelApprovalRequest` | `tool_name`, `arguments_summary`, `raw_arguments` | Approval prompt |
| `ChannelApprovalResponse` | enum: `Approve`, `Deny`, `AlwaysApprove` | Operator decision |

### 3.3 Tool

The `Tool` trait abstracts agent-callable capabilities.

```rust
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn parameters_schema(&self) -> serde_json::Value;
    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult>;

    /// Default implementation builds a ToolSpec from the other methods.
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().to_string(),
            description: self.description().to_string(),
            parameters: self.parameters_schema(),
        }
    }
}
```

#### Associated Types

| Type | Fields | Purpose |
|------|--------|---------|
| `ToolResult` | `success`, `output`, `error` | Execution outcome |
| `ToolSpec` | `name`, `description`, `parameters` | LLM-facing tool description |

### 3.4 Memory

The `Memory` trait abstracts persistence backends. Includes category-based organization.

```rust
pub trait Memory: Send + Sync {
    fn name(&self) -> &str;
    async fn store(&self, key: &str, content: &str, category: MemoryCategory, session_id: Option<&str>) -> anyhow::Result<()>;
    async fn recall(&self, query: &str, limit: usize, session_id: Option<&str>, since: Option<&str>, until: Option<&str>) -> anyhow::Result<Vec<MemoryEntry>>;
    async fn get(&self, key: &str) -> anyhow::Result<Option<MemoryEntry>>;
    async fn list(&self, category: Option<&MemoryCategory>, session_id: Option<&str>) -> anyhow::Result<Vec<MemoryEntry>>;
    async fn forget(&self, key: &str) -> anyhow::Result<bool>;
    async fn count(&self) -> anyhow::Result<usize>;
    async fn health_check(&self) -> bool;
}
```

#### Associated Types

| Type | Fields | Purpose |
|------|--------|---------|
| `MemoryEntry` | `id`, `key`, `content`, `category`, `timestamp`, `session_id`, `score`, `namespace` | Stored memory record |
| `MemoryCategory` | enum: `Core`, `Daily`, `Conversation`, `Custom(String)` | Organization bucket |

**Category semantics** (from ZeroClaw):
- **`Core`** — long-term facts, preferences, decisions (persists across sessions)
- **`Daily`** — session logs, summaries (scoped to a day/session)
- **`Conversation`** — raw conversation history
- **`Custom(name)`** — user-defined buckets for domain-specific data

---

## 4. Runtime Kernel — `liteclaw`

The core crate provides the runtime engine and ships default implementations for all four trait families.

### 4.1 Runtime Builder

The primary public API. Consumers construct a `Runtime` via the builder pattern:

```rust
let runtime = Runtime::builder()
    .provider(my_provider)
    .channel(cli_channel)
    .tool(echo_tool)
    .tool(shell_tool)
    .memory(memory_store)
    .system_prompt("You are a helpful assistant.")
    .max_iterations(15)        // default: 10
    .deny_tool("dangerous")
    .require_approval("shell")
    .build()?;

// Single-turn (stateless)
let response = runtime.chat("Summarize today's logs").await?;

// Multi-turn session (accumulates history)
let mut session = runtime.new_session();
let r1 = runtime.chat_session(&mut session, "Hello").await?;
let r2 = runtime.chat_session(&mut session, "Tell me more").await?;

// Interactive loop using the channel
runtime.run().await?;
```

#### Runtime Struct

```rust
pub struct Runtime {
    provider: Box<dyn Provider>,
    tools: HashMap<String, Box<dyn Tool>>,
    memory: Arc<dyn Memory>,           // Arc — shared with memory tools
    channel: Option<Box<dyn Channel>>,
    security: SecurityPolicy,
    system_prompt: String,
    max_iterations: usize,
    cancel_token: CancellationToken,   // from tokio_util
}
```

- `memory` uses `Arc` (not `Box`) so memory tools can clone a reference at build time
- `tools` is a `HashMap<String, Box<dyn Tool>>` for O(1) dispatch by name
- `cancel_token` enables external abort of a running agent loop

#### Session

```rust
pub struct Session {
    pub id: String,
    history: Vec<ConversationMessage>,
}
```

A `Session` accumulates conversation history across turns. Created via `runtime.new_session()`. The runtime's `chat_session()` method appends each turn's messages and tool interactions to the session history, then passes the full history to the provider on each call.

`chat()` (no session) is a convenience wrapper that creates a throwaway session for a single turn.

#### Cancellation

The `CancellationToken` (from `tokio_util::sync`) allows external abort:

```rust
let runtime = Runtime::builder()./* ... */.build()?;
let handle = tokio::spawn(runtime.run());

// Later, from another task:
runtime.cancel();  // Signals the agent loop to stop
handle.await??;
```

The agent loop checks `cancel_token.is_cancelled()` at every iteration boundary and before every provider call. On cancellation, the loop makes one final toolless LLM call for a summary (see §4.2 Graceful Shutdown).

### 4.2 Agent Loop

The core execution loop, implementing the request lifecycle:

```mermaid
sequenceDiagram
    participant App as Host Application
    participant RT as Runtime
    participant SEC as SecurityPolicy
    participant MEM as Memory
    participant PR as Provider
    participant TL as Tool

    App->>RT: runtime.chat_session(session, message)
    RT->>RT: check cancel_token
    RT->>MEM: recall(message, limit, session_id)
    MEM-->>RT: prior context
    RT->>RT: build system prompt + memory + tool instructions
    RT->>RT: append user message to session.history
    RT->>PR: chat(request, model, temperature)
    PR-->>RT: ChatResponse

    loop Tool call iterations (max_iterations cap)
        RT->>RT: check cancel_token
        RT->>RT: parse tool_calls from response
        RT->>SEC: check_policy(tool_name) for each tool
        SEC-->>RT: Allow / Deny / RequireApproval
        RT->>TL: execute(args) — concurrent via join_all
        TL-->>RT: ToolResult(s)
        RT->>RT: append tool results to session.history
        RT->>PR: chat(updated_history)
        PR-->>RT: ChatResponse (or context overflow error)
        alt Context overflow
            RT->>RT: prune oldest history (keep system + last N)
            RT->>PR: chat(pruned_history) — retry once
        end
    end

    alt Iteration cap hit OR cancel_token fired
        RT->>PR: chat(history, tools=None) — graceful shutdown
        PR-->>RT: summary text
    end

    RT->>MEM: store(conversation summary)
    RT-->>App: final ChatResponse
```

#### System Prompt Assembly

The runtime constructs the system prompt at the start of each turn:

```rust
fn build_system_prompt(&self) -> String {
    let mut prompt = self.system_prompt.clone();

    // Append tool instructions (auto-generated from registered tools)
    prompt.push_str("\n\n## Available Tools\n");
    for tool in self.tools.values() {
        prompt.push_str(&format!("- {}: {}\n", tool.name(), tool.description()));
    }

    // Append injected memory context (recalled memories)
    // ... append relevant memories

    prompt
}
```

The system prompt is always the first message in the conversation:
```rust
let messages = vec![
    ChatMessage::system(&system_prompt),
    // ... recalled memory context (as system or user messages)
    // ... session history
    ChatMessage::user(user_message),
];
```

Configurable via builder: `Runtime::builder().system_prompt("You are ...")`.

#### Cancellation Check Points

The `CancellationToken` is checked at these points:
1. **Before each loop iteration** — immediate exit if cancelled
2. **Before each provider call** — `tokio::select!` between provider future and token
3. **Before each tool execution** — skip remaining tools if cancelled
4. **On cancellation** — trigger graceful shutdown (see below)

#### Iteration Cap

The loop runs at most `max_iterations` rounds (default 10). This prevents:
- Runaway tool-call loops (model keeps calling tools indefinitely)
- Token budget exhaustion (each round adds to the context window)
- Cost blowouts (each provider call costs money)

#### Tool Dispatch (Concurrent)

When the provider returns tool calls, they are dispatched **concurrently** using `futures::future::join_all`:

```rust
let results = futures::future::join_all(
    tool_calls.iter().map(|tc| async {
        // 1. Security policy check
        self.security.check(&tc.name, self.channel.as_deref()).await?;
        // 2. Look up tool by name
        let tool = self.tools.get(&tc.name)
            .ok_or_else(|| anyhow!("unknown tool: {}", tc.name))?;
        // 3. Execute
        tool.execute(tc.arguments.clone()).await
    })
).await;
```

Unknown tool names produce a `ToolResult { success: false, error: "unknown tool" }` that is fed back to the provider so the model can self-correct.

Single tool calls are dispatched directly (no `join_all` overhead).

#### Context Window Overflow Recovery

When the provider returns a context-window-exceeded error:

1. **Detect**: Match error message patterns (`"context_length_exceeded"`, `"maximum context length"`, HTTP 400 with specific body)
2. **Prune**: Drop the oldest conversation messages (keep system prompt + last N turns, where N = history.len() / 2)
3. **Retry**: Re-call the provider with pruned history (max 1 retry)
4. **Fail**: If the retry also fails, propagate the error

```rust
match self.provider.chat(request, model, temp).await {
    Err(e) if is_context_overflow(&e) => {
        prune_history(&mut session.history);
        self.provider.chat(pruned_request, model, temp).await
    }
    other => other,
}
```

#### Graceful Shutdown

Triggered when `max_iterations` is hit **or** `cancel_token` fires:

1. Make one final LLM call **without tools** (tool schemas stripped from the request)
2. The prompt asks the model to summarize what it accomplished
3. Return the summary as the final response

```rust
let summary_request = ChatRequest {
    messages: &session.history,
    tools: None,  // Force text-only response
};
let summary = self.provider.chat(summary_request, model, temp).await?;
```

This ensures the user always gets a coherent response, never a truncated tool-call chain.

#### The `run()` Interactive Loop

`runtime.run()` starts the channel listener and processes messages in a loop:

```rust
impl Runtime {
    pub async fn run(&self) -> anyhow::Result<()> {
        let channel = self.channel.as_ref()
            .ok_or_else(|| anyhow!("run() requires a channel"))?;
        let (tx, mut rx) = mpsc::channel::<ChannelMessage>(32);
        let mut session = self.new_session();

        // Spawn the channel listener
        let listen_handle = tokio::spawn({
            let channel = channel.clone();  // Arc<dyn Channel>
            async move { channel.listen(tx).await }
        });

        // Process messages until cancelled or channel closes
        while let Some(msg) = tokio::select! {
            msg = rx.recv() => msg,
            _ = self.cancel_token.cancelled() => None,
        } {
            channel.start_typing(&msg.reply_target).await?;
            let response = self.chat_session(&mut session, &msg.content).await?;
            channel.send(&SendMessage::new(response.text, &msg.reply_target)).await?;
            channel.stop_typing(&msg.reply_target).await?;
        }

        listen_handle.abort();
        Ok(())
    }
}
```

### 4.3 Default Implementations

#### Provider: `OpenAiCompatibleProvider`

A single adapter covering any endpoint that speaks the OpenAI Chat Completions API:

| Config | Default | Examples |
|--------|---------|----------|
| `base_url` | `https://api.openai.com/v1` | Groq, DeepSeek, Together, OpenRouter |
| `model` | `gpt-4o` | Any model string the endpoint accepts |
| `api_key` | (required) | `$OPENAI_API_KEY`, `$GROQ_API_KEY`, etc. |

```rust
pub struct OpenAiCompatibleProvider {
    client: reqwest::Client,  // rustls-tls, no native-tls
    api_key: String,
    base_url: String,
    model: String,
}
```

Capabilities: `native_tool_calling: true`, `vision: false`, `streaming: true`.

The provider constructs the standard OpenAI request body:
- `messages[]` with `role`/`content`
- `tools[]` with `type: "function"` wrapping `ToolSpec`
- `tool_choice: "auto"`
- Parses response `choices[0].message.tool_calls` into `Vec<ToolCall>`

**Streaming**: Implements `stream_chat()` with an SSE line parser. Reads `data: {...}` lines from the response stream, parses delta chunks, and emits `StreamEvent::TextDelta` / `StreamEvent::ToolCall` / `StreamEvent::Final` through a `tokio::sync::mpsc` channel. Pattern adapted from ZeroClaw's `compatible.rs` SSE parser.

#### Channel: `CliChannel`

Interactive stdin/stdout channel for development:

- `send()` → `println!` to stdout
- `listen()` → reads lines from stdin via `tokio::io::BufReader`, sends as `ChannelMessage`
- `request_approval()` → prints prompt, reads `y`/`n`/`a` from stdin

#### Tool: `EchoTool`

Returns its input unchanged. Schema: `{ "message": string }`. Used to validate the tool-call pipeline end-to-end.

#### Tool: `ShellTool`

Executes shell commands on the host system. Adapted from ZeroClaw's shell execution patterns.

- Schema: `{ "command": string, "timeout_secs": number (optional, default 30) }`
- Spawns via `tokio::process::Command` with configurable working directory
- Captures stdout + stderr, enforces timeout, returns combined output
- The security policy module validates shell commands before execution

#### Tool: `HttpRequestTool`

Makes HTTP requests using the existing `reqwest` client (rustls-tls).

- Schema: `{ "url": string, "method": string (default "GET"), "headers": object (optional), "body": string (optional) }`
- Returns response status, headers, and body (truncated to prevent context overflow)
- Uses the same `reqwest::Client` as the provider (connection pooling)

#### Tool: `MemoryStoreTool` / `MemoryRecallTool` / `MemoryForgetTool`

Let the agent manage its own memory via tool calls (pattern from ZeroClaw's `memory_store.rs`, `memory_recall.rs`, `memory_forget.rs`).

- **Store**: `{ "key": string, "content": string, "category": string (optional) }` → calls `memory.store()`
- **Recall**: `{ "query": string, "limit": number (optional) }` → calls `memory.recall()`
- **Forget**: `{ "key": string }` → calls `memory.forget()`

These tools receive a reference to the runtime's `Memory` backend. They bridge the agent's natural language intent to the structured Memory trait.

#### Channel: `WebhookChannel`

HTTP POST ingress channel for servers, Tauri apps, and backend services. Uses `axum` (same web framework as ZeroClaw's gateway).

- `listen()` → starts an `axum` HTTP server on a configurable port
- Receives POST requests with JSON body `{ "content": string, "sender": string }`
- Converts to `ChannelMessage` and forwards to the runtime
- `send()` → stores response for synchronous request/response, or calls a configured webhook URL

#### Memory: `InMemoryBackend`

Transient storage using `tokio::sync::RwLock<Vec<MemoryEntry>>`:

- `store()` — push to vector with UUID id and ISO 8601 timestamp
- `recall()` — substring match on content, return top N by insertion order
- `list()` — filter by category and/or session_id
- `forget()` — remove by key
- `count()` — vector length

No persistence. Data is lost when the `Runtime` is dropped.

#### Memory: `NoopMemory`

Stub that discards all writes and returns empty results. For consumers who embed Liteclaw without needing memory (e.g., stateless API endpoints).

#### Memory: `SqliteMemory` (feature-gated: `sqlite`)

Persistent embedded storage following ZeroClaw's pattern. **Liteclaw owns the database lifecycle** — the consumer only provides a workspace directory path. Liteclaw creates `{workspace}/memory/brain.db`, initializes the schema, and manages the connection.

**Why Liteclaw owns the storage (not the application)**:
- ZeroClaw's `zeroclaw-memory` crate creates and manages its own SQLite database. The application never touches SQL directly.
- This follows the "library, not platform" philosophy: the consumer calls `Runtime::builder().memory(SqliteMemory::new(path)?)` and Liteclaw handles everything.
- Schema migrations are internal — the consumer doesn't need to know the table layout.

```rust
pub struct SqliteMemory {
    alias: String,
    conn: Arc<Mutex<Connection>>,  // parking_lot::Mutex for non-poisoning
}
```

**Schema** (simplified from ZeroClaw's `init_schema`):

```sql
CREATE TABLE IF NOT EXISTS memories (
    id          TEXT PRIMARY KEY,
    key         TEXT NOT NULL UNIQUE,
    content     TEXT NOT NULL,
    category    TEXT NOT NULL DEFAULT 'core',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    session_id  TEXT,
    namespace   TEXT DEFAULT 'default'
);
CREATE INDEX IF NOT EXISTS idx_memories_category ON memories(category);
CREATE INDEX IF NOT EXISTS idx_memories_key ON memories(key);
CREATE INDEX IF NOT EXISTS idx_memories_session ON memories(session_id);
```

**SQLite PRAGMA tuning** (from ZeroClaw):
```sql
PRAGMA journal_mode = WAL;      -- concurrent reads during writes
PRAGMA synchronous  = NORMAL;   -- 2× write speed, still crash-safe
PRAGMA mmap_size    = 8388608;  -- 8MB memory-mapped I/O
PRAGMA cache_size   = -2000;    -- ~2MB page cache
PRAGMA temp_store   = MEMORY;   -- temp tables in memory
```

**Dependency**: `rusqlite` with `bundled` feature (statically links SQLite, no system libsqlite3). Feature-gated so consumers who don't need persistence don't pay the compile cost.

**Not included initially** (future extensions): FTS5 full-text search, embedding vectors, hybrid search, embedding cache LRU. These can be added incrementally following the ZeroClaw `sqlite.rs` patterns.

### 4.4 Security Policy

Basic tool-call validation layer consulted by the agent loop before every tool dispatch.

```rust
pub struct SecurityPolicy {
    allowed_tools: Option<HashSet<String>>,  // None = allow all registered
    denied_tools: HashSet<String>,           // Always blocked
    require_approval: HashSet<String>,       // Requires channel approval before execution
}
```

**Behavior**:
1. If `denied_tools` contains the tool name → return `Err` immediately
2. If `allowed_tools` is `Some` and doesn't contain the tool name → return `Err`
3. If `require_approval` contains the tool name → call `channel.request_approval()`
4. Otherwise → allow

Configured via the builder: `Runtime::builder().deny_tool("shell").require_approval("http_request")`.

### 4.5 Feature Flags

Cargo features in `crates/core/Cargo.toml`:

```toml
[features]
default = ["cli-channel"]
sqlite = ["dep:rusqlite", "dep:parking_lot"]
cli-channel = []           # stdin/stdout channel
webhook-channel = ["dep:axum", "dep:hyper"]  # HTTP POST ingress
```

| Feature | What it enables | Default? |
|---------|----------------|----------|
| `cli-channel` | `CliChannel` (stdin/stdout) | ✅ Yes |
| `webhook-channel` | `WebhookChannel` (axum HTTP server) | No |
| `sqlite` | `SqliteMemory` (persistent storage) | No |

Consumers who only need the traits + in-memory runtime pay zero cost for SQLite or axum.

### 4.6 Logging & Observability

Liteclaw uses the [`tracing`](https://docs.rs/tracing) crate for structured, instrumentable logging. The runtime emits spans and events at key lifecycle points; the **consumer** chooses the subscriber (stdout, file, OpenTelemetry, etc.).

#### Instrumented Points

| Component | Span / Event | Level | Key Fields |
|-----------|-------------|-------|------------|
| Agent loop | `agent_loop` span | INFO | `session_id`, `iteration` |
| Provider call | `provider.chat` event | INFO | `model`, `input_tokens`, `output_tokens`, `latency_ms` |
| Tool dispatch | `tool.execute` span | INFO | `tool_name`, `duration_ms`, `success` |
| Security check | `security.check` event | WARN (on deny) | `tool_name`, `decision` |
| Memory op | `memory.store` / `memory.recall` event | DEBUG | `key`, `category`, `result_count` |
| Context overflow | `context.overflow` event | WARN | `history_len`, `pruned_to` |
| Cancellation | `runtime.cancelled` event | INFO | `iteration`, `session_id` |
| Retry | `provider.retry` event | WARN | `attempt`, `status_code`, `delay_ms` |

#### Consumer Setup

```rust
// Consumer wires up their own subscriber — Liteclaw doesn't force one
tracing_subscriber::fmt::init();

let runtime = Runtime::builder()
    .provider(my_provider)
    // ... 
    .build()?;
```

**Dependency**: `tracing` added to workspace dependencies (zero-cost when no subscriber is installed).

### 4.7 Provider Retry & Backoff

The `OpenAiCompatibleProvider` implements automatic retry for transient errors:

| HTTP Status | Behavior |
|-------------|----------|
| 429 (Rate Limited) | Respect `Retry-After` header, or exponential backoff (1s → 2s → 4s) |
| 500, 502, 503 | Exponential backoff with jitter, max 3 attempts |
| 400, 401, 403 | **No retry** — client errors are immediately propagated |
| Network timeout | Retry with backoff, max 3 attempts |

```rust
pub struct RetryConfig {
    pub max_retries: usize,         // default: 3
    pub initial_delay_ms: u64,      // default: 1000
    pub max_delay_ms: u64,          // default: 30000
    pub backoff_multiplier: f64,    // default: 2.0
}
```

Configured via builder: `Runtime::builder().retry_config(RetryConfig { max_retries: 5, .. })`.

The retry loop lives inside the provider, not the agent loop — so tool dispatch and history management are unaffected by retries.

---

## 5. Object Safety

All four traits **must** be object-safe so consumers can use `Box<dyn Provider>`, `Box<dyn Tool>`, etc. This means:

- No generic methods (all type parameters are on associated types or trait-level)
- No `Self` in return position
- `async fn` in traits works via Rust 2024 edition's native support (desugars to `-> impl Future`)

Object safety is verified by compile-time tests:

```rust
fn _assert_object_safe() {
    let _: Box<dyn Provider>;
    let _: Box<dyn Channel>;
    let _: Box<dyn Tool>;
    let _: Box<dyn Memory>;
}
```

---

## 6. Error Handling

All fallible operations return `anyhow::Result<T>`. The `thiserror` crate is available for structured error types where needed (e.g., `StreamError`), but the default surface is `anyhow` for ergonomics in an embeddable library.

**Rules** (from ZeroClaw AGENTS.md):
- No `unwrap()` or `expect()` in production paths
- Propagate errors or document the invariant that makes panic impossible
- Tool execution failures are **not panics** — they produce `ToolResult { success: false, error: Some(...) }` and are fed back to the model

---

## 7. Cross-Compilation

Liteclaw targets embedding in diverse environments (Tauri, WASM, Android, desktop). Key constraints:

- **TLS**: Strictly `rustls`, never `native-tls`/OpenSSL. All HTTP crates use `default-features = false` + `rustls-tls` feature.
- **Async runtime**: The API crate uses only `tokio::sync` (channels, locks). The core crate uses full `tokio` but consumers can gate this behind features in the future.
- **No C dependencies**: Avoid crates that require system libraries (OpenSSL, libsqlite3). Use `bundled` features where SQLite is needed in future.

---

## 8. Future Extension Points

These are **not in scope** for the initial implementation but the architecture is designed to accommodate them:

| Extension | How it fits |
|-----------|-------------|
| Additional providers (Anthropic, Gemini, Ollama) | New `impl Provider` in `crates/core/src/providers/` |
| Additional channels (Discord, Telegram, Slack) | New `impl Channel` in `crates/core/src/channels/` |
| FTS5 full-text search for SQLite memory | Extend `SqliteMemory` with virtual table + BM25 scoring |
| Embedding vectors + hybrid search | Add `EmbeddingProvider` trait + cosine similarity in `SqliteMemory` |
| Tool receipts (HMAC-SHA256) | New module in `crates/core/src/receipts/` |
| Multi-agent coordination | Agent-scoped memory + message routing between Runtime instances |
| Separate provider/channel/tool crates | Split `crates/core/src/providers/` into `crates/providers/` |

---

## 9. References

- [ZeroClaw: Deep Dive — A Build-It-Yourself Guide](https://dev.to/truongpx396/zeroclaw-deep-dive-a-build-it-yourself-guide-1hmi)
- [ZeroClaw Repository](https://github.com/zeroclaw-labs/zeroclaw)
- [ZeroClaw Architecture Overview](https://github.com/zeroclaw-labs/zeroclaw/blob/main/docs/book/src/architecture/overview.md)
- [ZeroClaw Request Lifecycle](https://github.com/zeroclaw-labs/zeroclaw/blob/main/docs/book/src/architecture/request-lifecycle.md)
- [ZeroClaw API Crate](https://github.com/zeroclaw-labs/zeroclaw/tree/main/crates/zeroclaw-api/src) — trait definitions for Provider, Channel, Tool, Memory
