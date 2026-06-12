# Liteclaw

**A tiny, embeddable AI agent runtime for Rust.**

Liteclaw is an agent runtime kernel — a Rust library you embed in your own application. It talks to LLM providers (OpenAI, Groq, DeepSeek, OpenRouter, Together, and any OpenAI-compatible API), reaches users through channels (CLI, webhooks, or your own custom channel), and acts through tools (shell, HTTP requests, memory management, or any tool you write). Everything runs inside your process, with your keys, under your control.

> Build agents as a library, not as a platform.

Unlike full agent platforms that own your process, Liteclaw is designed to be embedded inside existing Rust applications — Tauri apps, CLIs, servers, embedded devices, WASM projects, or custom runtimes. You bring the binary; Liteclaw brings the brain.

---

## What Liteclaw Supports

| Layer | Built-in | Extensible via trait |
|-------|----------|---------------------|
| **Providers** | OpenAI-compatible (covers 20+ LLM APIs) with streaming (SSE) | `impl Provider` for any LLM backend |
| **Channels** | CLI (stdin/stdout), Webhook (HTTP POST via axum) | `impl Channel` for Discord, Telegram, Slack, etc. |
| **Tools** | Shell execution, HTTP requests, Memory store/recall/forget, Echo | `impl Tool` for any capability |
| **Memory** | In-memory (transient), SQLite (persistent, embedded), No-op (stateless) | `impl Memory` for Postgres, Redis, vector DBs, etc. |
| **Security** | Allowlist/denylist per tool, human-in-the-loop approval gates | Configure via `Runtime::builder()` |
| **Streaming** | SSE streaming from providers via `StreamEvent` channel | Subscribe to `mpsc::Receiver<StreamEvent>` |

### Cross-Compilation Targets

Liteclaw is designed to compile on **all major platforms** including embedded devices. No system C dependencies by default — TLS uses `rustls` (not OpenSSL), SQLite uses `bundled` (statically linked).

| Target | Status |
|--------|--------|
| Linux (x86_64, aarch64) | ✅ Supported |
| macOS (x86_64, Apple Silicon) | ✅ Supported |
| Windows (x86_64) | ✅ Supported |
| Android (ARM64) | ✅ Supported (rustls, no native-tls) |
| iOS (ARM64) | ✅ Supported |
| WASM (wasm32) | ✅ Supported (swap network tools for WASM-compatible variants) |
| Embedded (ARM Cortex, RISC-V) | 🔧 Supported with `no_std`-compatible subset |

---

## Table of Contents
1. [Key Features](#key-features)
2. [Tech Stack](#tech-stack)
3. [Prerequisites](#prerequisites)
4. [Getting Started](#getting-started)
5. [Architecture Overview](#architecture-overview)
6. [Core Components](#core-components)
7. [Feature Flags](#feature-flags)
8. [Environment Variables](#environment-variables)
9. [Available Scripts](#available-scripts)
10. [Testing](#testing)
11. [Deployment & Embedding](#deployment--embedding)
12. [Security Philosophy](#security-philosophy)
13. [Inspiration & Acknowledgements](#inspiration--acknowledgements)
14. [License](#license)

---

## Key Features

* **Embeddable Everywhere**: Runs anywhere Rust compiles — Tauri, WASM, native CLI, servers, Android, iOS, embedded devices.
* **Provider Agnostic**: One `OpenAiCompatibleProvider` adapter covers OpenAI, Groq, DeepSeek, Together, OpenRouter, and any OpenAI-compatible API. Streaming built in.
* **First-Class Tools**: Shell execution, HTTP requests, and memory management ship out of the box. Write custom tools by implementing a single trait.
* **Security Policy Engine**: Allowlist/denylist per tool, human-in-the-loop approval gates, iteration caps to prevent runaway loops.
* **Pluggable Memory**: Swap between transient in-memory storage, persistent embedded SQLite, or your own backend. The agent can manage its own memory via built-in memory tools.
* **Zero System Dependencies**: `rustls` for TLS, `bundled` SQLite — no OpenSSL, no system libsqlite3, no C toolchain headaches.

---

## Tech Stack

* **Language**: Rust (Edition 2024)
* **Build Tool**: Cargo (workspace configuration)
* **Async Runtime**: `tokio` (full runtime in core, sync-only in API crate)
* **HTTP**: `reqwest` with `rustls-tls` (no native-tls)
* **Serialization**: `serde` / `serde_json`
* **Storage**: `rusqlite` with `bundled` feature (optional, feature-gated)
* **Web Server**: `axum` (optional, for webhook channel)

---

## Prerequisites

To build and run Liteclaw locally, you need:

* **Rust Toolchain**: Stable Rust 1.85+ (Edition 2024)
* **Cargo**: Installed automatically with Rust

Install the Rust toolchain via [rustup.rs](https://rustup.rs/):
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

---

## Getting Started

### 1. Clone the Repository
```bash
git clone https://github.com/user/liteclaw.git
cd lite-claw
```

### 2. Add Crate to Your Project
```bash
cargo add liteclaw --package <target-package>
```

### 3. Basic Usage Example
```rust
use liteclaw::{Runtime, OpenAiCompatibleProvider, CliChannel, ShellTool, InMemoryBackend};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let provider = OpenAiCompatibleProvider::new(
        "https://api.openai.com/v1",
        std::env::var("OPENAI_API_KEY")?,
        "gpt-4o",
    );

    let runtime = Runtime::builder()
        .provider(provider)
        .channel(CliChannel::new())
        .tool(ShellTool::new("/tmp"))
        .memory(InMemoryBackend::new())
        .require_approval("shell")  // human-in-the-loop for shell commands
        .max_iterations(10)
        .build()?;

    // Run a single chat turn
    let response = runtime.chat("List all Rust files in the current directory").await?;
    println!("{}", response.text);

    // Or start the interactive loop
    runtime.run().await?;

    Ok(())
}
```

---

## Architecture Overview

Liteclaw decouples execution orchestration from concrete system APIs. The runtime relies entirely on traits, delegating implementation details to adapters provided by the host application or the built-in defaults.

```text
┌──────────────┐
│  Application │  ← Your Tauri app, CLI, server, WASM module, etc.
└──────┬───────┘
       │
       ▼
┌──────────────────────────────────────────┐
│           Liteclaw Runtime Kernel        │
│  ┌─────────┐ ┌──────────┐ ┌──────────┐  │
│  │ Agent   │ │ Security │ │ Builder  │  │
│  │  Loop   │ │  Policy  │ │ Pattern  │  │
│  └────┬────┘ └──────────┘ └──────────┘  │
│       │                                  │
│  ┌────┼────────┬──────────┬──────────┐  │
│  ▼    ▼        ▼          ▼          ▼  │
│ Provider  Channel    Tools      Memory  │
│ (trait)   (trait)    (trait)    (trait)  │
└──────────────────────────────────────────┘
       │          │         │          │
       ▼          ▼         ▼          ▼
  ┌─────────┐ ┌──────┐ ┌────────┐ ┌────────┐
  │ OpenAI  │ │ CLI  │ │ Shell  │ │ SQLite │
  │ Groq    │ │ Web- │ │ HTTP   │ │ In-Mem │
  │ Deep-   │ │ hook │ │ Memory │ │ Noop   │
  │ Seek    │ │      │ │ Echo   │ │        │
  └─────────┘ └──────┘ └────────┘ └────────┘
```

### Directory Structure

```text
.
├── Cargo.toml                  # Workspace definition
├── README.md                   # This documentation
├── AGENTS.md                   # Guidelines for AI coding agents
├── docs/
│   └── architecture.md         # Full architectural specification
├── tests/                      # Root-level integration tests
│   └── test_component.rs
└── crates/
    ├── api/                    # Package: liteclaw-api (trait-only ABI)
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs
    │       ├── provider.rs     # Provider trait + ChatMessage, StreamEvent, etc.
    │       ├── channel.rs      # Channel trait (10 methods)
    │       ├── tool.rs         # Tool trait + ToolResult, ToolSpec
    │       └── memory.rs       # Memory trait + MemoryEntry, MemoryCategory
    └── core/                   # Package: liteclaw (runtime kernel + defaults)
        ├── Cargo.toml
        └── src/
            ├── lib.rs
            ├── runtime.rs      # Runtime builder
            ├── agent_loop.rs   # Iteration loop + tool dispatch
            ├── security.rs     # SecurityPolicy (allow/deny/approval)
            ├── providers/
            │   └── openai_compatible.rs   # SSE streaming parser
            ├── channels/
            │   ├── cli.rs                 # stdin/stdout
            │   └── webhook.rs             # HTTP POST (axum)
            ├── tools/
            │   ├── echo.rs                # Pipeline validation
            │   ├── shell.rs               # Command execution
            │   ├── http_request.rs        # HTTP GET/POST
            │   ├── memory_store.rs        # Agent-callable store
            │   ├── memory_recall.rs       # Agent-callable recall
            │   └── memory_forget.rs       # Agent-callable forget
            └── memory/
                ├── in_memory.rs           # Transient (Vec-backed)
                ├── noop.rs                # Discards everything
                └── sqlite.rs              # Persistent (brain.db)
```

### Agent Execution Flow

```text
User Input
    │
    ▼
Load Context + Memory
    │
    ▼
Call Provider (chat or stream_chat)
    │
    ▼
Tool Request?
 ┌──┴──┐
 │ Yes │
 └──┬──┘
    ▼
Security Policy Check ← allowed? denied? needs approval?
    │
    ▼
Execute Tool
    │
    ▼
Feed Result Back to Provider
    │
    ▼
Max Iterations Reached?
 ┌──┴──┐     ┌──┴──┐
 │ Yes │     │ No  │ → Loop back to "Call Provider"
 └──┬──┘     └─────┘
    ▼
Generate Final Response
    │
    ▼
Persist Memory
```

---

## Core Components

### 1. Runtime
The primary orchestration engine. Manages the agent loop, tool dispatch, security policy, and iteration caps. Configured via builder pattern.

### 2. Providers
LLM inference backends. One built-in adapter covers 20+ OpenAI-compatible APIs.
```rust
pub trait Provider: Send + Sync {
    fn name(&self) -> &str;
    async fn chat(&self, request: ChatRequest<'_>, model: &str, temperature: Option<f64>) -> anyhow::Result<ChatResponse>;
    async fn stream_chat(&self, request: ChatRequest<'_>, model: &str, temperature: Option<f64>) -> anyhow::Result<mpsc::Receiver<StreamEvent>>;
}
```

### 3. Channels
Messaging interfaces. CLI for development, webhooks for production.
```rust
pub trait Channel: Send + Sync {
    fn name(&self) -> &str;
    async fn send(&self, message: &SendMessage) -> anyhow::Result<()>;
    async fn listen(&self, tx: mpsc::Sender<ChannelMessage>) -> anyhow::Result<()>;
    async fn request_approval(&self, recipient: &str, request: &ChannelApprovalRequest) -> anyhow::Result<Option<ChannelApprovalResponse>>;
    // + 5 common methods with default no-op implementations
}
```

### 4. Tools
External capabilities. Six ship out of the box — implement the trait for custom tools.
```rust
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn spec(&self) -> ToolSpec;
    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult>;
}
```

### 5. Memory
Pluggable state backends. Three built-in options — implement the trait for custom storage.
```rust
pub trait Memory: Send + Sync {
    fn name(&self) -> &str;
    async fn store(&self, key: &str, content: &str, category: MemoryCategory, session_id: Option<&str>) -> anyhow::Result<()>;
    async fn recall(&self, query: &str, limit: usize, session_id: Option<&str>, since: Option<&str>, until: Option<&str>) -> anyhow::Result<Vec<MemoryEntry>>;
    async fn forget(&self, key: &str) -> anyhow::Result<bool>;
    // + list, get, count, health_check
}
```

### 6. Security Policy
Tool-call validation checked before every dispatch.
```rust
pub struct SecurityPolicy {
    allowed_tools: Option<HashSet<String>>,  // None = allow all registered
    denied_tools: HashSet<String>,           // Always blocked
    require_approval: HashSet<String>,       // Channel approval before execution
}
```

---

## Feature Flags

Liteclaw uses Cargo feature flags to keep the default build lean:

| Feature | What it enables | Default? |
|---------|----------------|----------|
| `cli-channel` | `CliChannel` (stdin/stdout) | ✅ Yes |
| `webhook-channel` | `WebhookChannel` (axum HTTP server) | No |
| `sqlite` | `SqliteMemory` (persistent embedded storage) | No |

```toml
# Cargo.toml — use only what you need
[dependencies]
liteclaw = { version = "0.1", features = ["sqlite", "webhook-channel"] }
```

---

## Environment Variables

| Variable | Description | Example |
|----------|-------------|---------|
| `OPENAI_API_KEY` | API Key for OpenAI-compatible providers | `sk-proj-...` |

Any OpenAI-compatible endpoint works — set `base_url` in `OpenAiCompatibleProvider::new()` to point at Groq, DeepSeek, Together, OpenRouter, Ollama, etc.

---

## Available Scripts

| Command | Description |
|---------|-------------|
| `cargo build` | Compile the entire workspace |
| `cargo test --workspace` | Run all tests |
| `cargo test --workspace --all-features` | Run tests including SQLite and webhook |
| `cargo check` | Fast typecheck |
| `cargo clippy --workspace --all-targets` | Run Rust linter |
| `cargo fmt --all` | Format all Rust source files |

---

## Testing

### Running Tests
```bash
# All tests, all features
cargo test --workspace --all-features

# Core library only
cargo test --package liteclaw

# With SQLite persistence tests
cargo test --package liteclaw --features sqlite
```

### Writing Tests
Integration tests live at the workspace root in `tests/`. Unit tests are inline within source files. Read ZeroClaw's test patterns before writing new tests — see [AGENTS.md](AGENTS.md) for the lookup table.

---

## Deployment & Embedding

Because Liteclaw compiles into a static Rust library, deployment varies by host:

| Target | How |
|--------|-----|
| **Tauri** | Add `liteclaw` to `src-tauri/Cargo.toml`, call from Tauri commands |
| **CLI** | Build a binary crate that depends on `liteclaw`, use `CliChannel` |
| **Server** | Use `WebhookChannel` with `webhook-channel` feature for HTTP ingress |
| **WASM** | Compile with `wasm-pack`, swap shell/filesystem tools for WASM-compatible variants |
| **Android/iOS** | Cross-compile with `cargo-ndk` or `cargo-lipo`, `rustls` handles TLS |
| **Embedded** | Use the trait-only `liteclaw-api` crate for `no_std`-compatible subset |

---

## Security Philosophy

Liteclaw adopts a strict, layered security model:

1. **Explicit Registration**: Tools must be explicitly registered via `Runtime::builder().tool()` before execution.
2. **Allowlist/Denylist**: `SecurityPolicy` controls which tools the agent can use.
3. **Approval Gates**: Critical tools (shell, HTTP) can be guarded behind `channel.request_approval()` requiring human validation.
4. **Iteration Caps**: `max_iterations` (default 10) prevents runaway tool-call loops and token budget exhaustion.
5. **Audit Trail**: Every tool input and output is stored in conversation history.
6. **No Global State**: Each `Runtime` instance is fully isolated — no singletons, no shared mutable state.

---

## Inspiration & Acknowledgements

Liteclaw is adapted from the architecture and design philosophy of the [ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw) project. The detailed guide [ZeroClaw: Deep Dive — A Build-It-Yourself Guide](https://dev.to/truongpx396/zeroclaw-deep-dive-a-build-it-yourself-guide-1hmi) provides the foundational insights.

Key ideas adapted from ZeroClaw:
* Trait-based microkernel architecture
* Provider/Channel/Tool/Memory trait surfaces
* Agent iteration loop with tool dispatch
* Security-first tool execution
* Object-safe async traits (Rust 2024 edition)
* Embedded SQLite memory with WAL mode

Liteclaw is **not affiliated with ZeroClaw**, but it would not exist without the architectural insights shared by its creators.

---

## License

This project is licensed under either of:

* Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
* MIT license ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.
