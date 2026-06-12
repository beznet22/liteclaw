# ACP Editor Integration — Host Integration Guide

> **Reading position**: A `docs/guides/` host-integration pattern.
> Assumes `docs/architecture.md` §1–§4 and `docs/library-docs.md` have
> been read. This guide shows a host how to embed Liteclaw inside an
> ACP-compatible editor (VS Code via Continue, Zed, JetBrains) so the
> agent appears as a tool the developer can call. It is the Liteclaw
> equivalent of Hermes's `acp_adapter/` package
> (`hermes-agent/acp_adapter/server.py:1-891`,
> `hermes-agent/acp_adapter/entry.py:1-266`,
> `hermes-agent/acp_adapter/session.py:1-623`).
>
> **This is a host-integration guide, not an in-kernel spec.** No trait
> surface, ABI, or agent-loop invariants are defined here — those live
> in `docs/architecture.md` and `docs/library-docs.md`. The host owns
> the IDE integration, the JSON-RPC dispatch, the file context
> translation, and the tool-call display. Liteclaw owns the agent loop
> (`docs/architecture.md:362-407`), the trait surface
> (`docs/architecture.md:117-280`), and the session lifecycle
> (`docs/architecture.md:336-345`).

---

## 1. Purpose

This guide shows a host how to embed Liteclaw inside an ACP-compatible
editor. The host uses the `agent-client-protocol` Rust crate (or the
editor's native SDK) to expose Liteclaw as an ACP agent. The host owns
the IDE integration; Liteclaw owns the agent loop.

ACP (Agent Client Protocol) is a JSON-RPC-based protocol that lets
editors talk to agents. Key methods: `initialize` (capability
handshake), `session/new` (open a session), `session/prompt` (send
user input; response or streamed `session/update` notifications),
`session/cancel` (abort an in-flight prompt), `session/update`
(agent-to-host streaming of text deltas, tool calls, thoughts).

The host is a stdio process launched by the editor. The editor
communicates with the host over JSON-RPC 2.0 on stdin/stdout, with
humans-visible logs going to stderr. Same contract as
`hermes-agent/acp_adapter/entry.py:75-94` and
`hermes-agent/website/docs/developer-guide/acp-internals.md:33-36`.

---

## 2. When to Use This Pattern

**Use this pattern when:**

- The host is an IDE plugin (VS Code extension, JetBrains plugin, Zed
  extension).
- The host wants the agent to appear in the editor's native chat UI.
- The host needs to pass file context (open file, selection, diagnostic)
  to the agent.
- The host wants tool calls to render as native editor actions
  (WorkspaceEdit, terminal panel, browser preview).

**Do NOT use this pattern when:**

- The host is a CLI tool — use the `CliChannel` default implementation
  (`docs/architecture.md:582-588`) and skip the JSON-RPC layer entirely.
- The host is a web service — use `api-server.md` for an
  OpenAI-compatible HTTP endpoint.
- The host is a messaging platform bot (Telegram, Discord, Slack) —
  implement a custom `Channel` (`docs/library-docs.md:380-405`) so the
  platform adapter, not the editor protocol, is the message ingress.

---

## 3. Architecture (What the Host Owns, What Liteclaw Owns)

| Concern | Owned by | Notes |
|---------|----------|-------|
| IDE plugin / extension | **Host** | VS Code extension, JetBrains plugin, Zed extension |
| Editor-specific protocol adapter | **Host** | VS Code API, JetBrains API, zed_extension_api |
| ACP client (JSON-RPC dispatch) | **Host** | `agent-client-protocol` crate or native SDK |
| File context translation (URI → path) | **Host** | `hermes-agent/acp_adapter/server.py:150-182` shows the WSL translation pattern |
| Tool call display (diff viewer, terminal panel) | **Host** | `hermes-agent/acp_adapter/tools.py:1017-1214` shows the kind/content shaping pattern |
| Agent loop | **Liteclaw** | `docs/architecture.md:362-407` |
| Provider selection | **Liteclaw** | `docs/architecture.md:553-580` |
| Tool dispatch | **Liteclaw** | `docs/architecture.md:457-477` |
| Memory persistence | **Liteclaw** | `docs/architecture.md:628-691` |
| Session lifecycle | **Liteclaw** | `docs/architecture.md:336-345` |

The host swaps editor integration (VS Code → Zed → JetBrains) by
replacing the protocol adapter; Liteclaw is unchanged. The host
extends Liteclaw by adding `HookHandler` or `ContextProvider`
implementations through the builder; the agent loop is unchanged.

---

## 4. ACP Protocol Primer

ACP is JSON-RPC 2.0 over stdio. The host is a server; the editor is
the client. The host launches when the editor spawns the binary
configured in the editor's agent registry, then blocks on stdin.

### 4.1 Method → Liteclaw call mapping

| ACP method | Direction | Host action | Liteclaw call |
|------------|-----------|-------------|---------------|
| `initialize` | editor → host | Return `AgentCapabilities` (load_session, prompt, image) | None — handshake only |
| `session/new` | editor → host | Generate session id, persist to host store | `runtime.new_session()` |
| `session/load` | editor → host | Hydrate session from host store | `runtime.new_session()` then re-emit history |
| `session/prompt` | editor → host | Translate content blocks, run agent | `runtime.stream_chat()` (or `chat_session()`) |
| `session/cancel` | editor → host | Abort in-flight prompt | `runtime.cancel_token.cancel()` |
| `session/update` | host → editor | Stream text / tool / thought notifications | Receive via `StreamEvent` channel |
| `authenticate` | editor → host | Provide credentials, run setup | None — host-side validation |
| `session/fork` | editor → host | Deep-copy history into new session | `runtime.new_session()` + history copy |
| `session/list` | editor → host | Return metadata for persisted sessions | None — host queries its own store |
| `tool_call_start` / `tool_call_update` | host → editor | Display tool calls in editor's right panel | Map `ToolCall` → `ToolKind` (see §4.5) |

### 4.2 Streaming pattern

The host calls `runtime.stream_chat(request, model, temperature)` and
receives a `tokio::sync::mpsc::Receiver<StreamEvent>` carrying
`TextDelta`, `ToolCall`, `Usage`, and `Final` (defined at
`docs/architecture.md:178-186`). For each `TextDelta`, forward a
`session/update` notification with the delta text. For each
`ToolCall`, emit a `tool_call_start` notification and (when the tool
completes) a `tool_call_update` with the result. Hermes follows the
same shape in `hermes-agent/acp_adapter/events.py:87-107`, where the
sync `AIAgent` callback is bridged to async ACP `session_update`
coroutines with `asyncio.run_coroutine_threadsafe`.

### 4.3 Content block translation

Editors send prompts as content blocks (`text`, `image`, `resource_link`,
`embedded_resource`). The host translates ACP blocks to the Liteclaw
provider's multimodal content shape. For OpenAI-compatible providers,
text becomes a string and image becomes an `image_url` part. See the
canonical translation at `hermes-agent/acp_adapter/server.py:379-443`.

### 4.4 Cancellation

`session/cancel` from the editor fires the runtime's
`CancellationToken` (`docs/architecture.md:349-360`). The agent loop
checks the token at every iteration boundary, before every provider
call, and before every tool execution. On cancellation, the loop makes
one final toolless LLM call for a summary (graceful shutdown, see
`docs/architecture.md:498-512`).

### 4.5 Tool kind mapping

The host picks a `ToolKind` per tool name (read / edit / execute /
fetch / search) so the editor renders the right panel. Canonical map
at `hermes-agent/acp_adapter/tools.py:21-56` — `read_file` → `read`,
`write_file` / `patch` → `edit`, `terminal` / `process` → `execute`,
`web_search` → `fetch`. Wrong kinds break editor UX: a `terminal` call
rendered as "other" appears in chat instead of the terminal panel.

---

## 5. Step-by-Step Integration

**1. Add ACP dependencies.** Bring in `agent-client-protocol` (the
official Rust SDK), `liteclaw`, `liteclaw-api`, `tokio` (full), `uuid`,
`serde_json`, `tracing`, and `tracing-subscriber`. All HTTP crates
must link against `rustls` — never `native-tls`
(`docs/code-standards.md:237-251`).

**2. Configure stderr logging.** ACP reserves stdout for JSON-RPC
frames, so logging must go to stderr. Install a single
`tracing_subscriber::fmt().with_writer(std::io::stderr)`. Same
contract as `hermes-agent/acp_adapter/entry.py:75-94`.

**3. Build the Runtime.** Construct one `Runtime` at startup; the
host owns its lifecycle for the duration of the editor session.

```rust
let provider = OpenAiCompatibleProvider::new(
    std::env::var("OPENAI_API_KEY")?,
    "https://api.openai.com/v1".into(),
    "gpt-4o".into(),
);
let memory: Arc<dyn Memory> = Arc::new(InMemoryBackend::default());
let runtime = Arc::new(
    Runtime::builder()
        .provider(Box::new(provider))
        .memory(memory)
        .system_prompt("You are a coding assistant embedded in an editor.")
        .max_iterations(15)
        .build()?,
);
```

**4. Implement the ACP `Agent` trait.** The
`agent-client-protocol` SDK exposes an `Agent` trait. The host
implements `initialize`, `authenticate`, `new_session`, `prompt`,
`cancel`. See `hermes-agent/acp_adapter/server.py:446-1309` for the
reference and `docs/architecture.md:286-360` for the Liteclaw API.

**5. Handle `initialize`.** Return an `InitializeResponse` with the
agent name, protocol version, and capabilities (`load_session: true`,
`prompt_capabilities { image: true }`, `session_capabilities { fork,
list, resume }`). Canonical shape at
`hermes-agent/acp_adapter/server.py:859-891`.

**6. Handle `session/new`.** Generate a UUID, insert a fresh
`HostSession` into a `Mutex<HashMap<String, HostSession>>`, mint a
per-session `CancellationToken`. The host owns the session map;
Liteclaw does not. Persist `(session_id, cwd, model, history,
created_at)` to the host's store so `session/load` and `session/list`
can hydrate. See `hermes-agent/acp_adapter/session.py:423-469`.

**7. Handle `session/prompt` (sync and streaming).** Build a
`ChatRequest` from the editor's prompt blocks, mint a fresh Liteclaw
`Session` per turn (`runtime.new_session()`), then call
`runtime.stream_chat(...)` and forward each `StreamEvent::TextDelta`
as a `session/update`. For each `StreamEvent::ToolCall`, emit a
`tool_call` notification with the right `ToolKind` (per §4.5). On
`StreamEvent::Final`, return `PromptResponse { stop_reason: end_turn }`.
For non-streaming, swap `stream_chat` for `chat_session`. See
`hermes-agent/acp_adapter/server.py:1290-1309`.

**8. Handle `session/cancel`.** Look up the per-session
`CancellationToken` and call `.cancel()`. The agent loop returns a
graceful summary (`docs/architecture.md:498-512`). Hermes equivalent:
`hermes-agent/acp_adapter/server.py:1209-1221`.

**9. Forward file context via `ContextProvider`.** Editors attach
the open file or selection as `ResourceLink` content blocks. The
host translates these into `ContextProvider::context()` output; the
provider's `chat()` call injects the context into the system prompt
automatically. URI → path → file-body translation (including the WSL
mount case) is at `hermes-agent/acp_adapter/server.py:150-308`.

**10. Display tool calls via `HookHandler`.** Register a
`HookHandler` that translates Liteclaw tool dispatches into ACP
`tool_call` notifications. The hook picks the `ToolKind` per tool
name and shapes the content (diff text for `patch` / `write_file`,
command text for `terminal`, file preview for `read_file`). Per-tool
rules at `hermes-agent/acp_adapter/tools.py:1017-1214`.

**11. Handle persistence.** The host persists the session list, the
conversation history, and the model state. The host does not own
Liteclaw's `Memory` — that is for cross-session facts and skills. ACP
session history is host-managed because the editor's session picker
needs to enumerate it (Zed calls `session/list` on every open).
Hermes documents this separation at
`hermes-agent/website/docs/developer-guide/acp-internals.md:114-141`.

**12. Handle shutdown.** When the editor disconnects: (a) cancel any
in-flight `session/prompt` tasks by firing their tokens, (b) persist
any unsaved session state, (c) drop the Runtime. Do not call
`runtime.run()` — that drives a `Channel` listener and is for
CLI/headless hosts (`docs/architecture.md:516-548`). The ACP host
drives the loop itself from `session/prompt`.

---

## 6. Full Working Example

A complete, copy-pasteable `main.rs` for a Liteclaw-backed ACP server
using the `agent-client-protocol` Rust crate. Implements `initialize`,
`new_session`, `prompt` (streaming), and `cancel` against the
documented Liteclaw API (`docs/architecture.md:286-360`).

```rust
// crates/acp-host/src/main.rs
//   cargo run --bin acp-host
// Editor launch config: {"command": "acp-host", "args": []}

use std::collections::HashMap; use std::sync::Arc;
use agent_client_protocol as acp;
use liteclaw::prelude::*; use liteclaw_api::Memory;
use tokio::sync::Mutex; use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter; use uuid::Uuid;

#[derive(Default)]
struct HostState {
    sessions: Mutex<HashMap<String, (String, String)>>, // (cwd, model)
    cancel_tokens: Mutex<HashMap<String, CancellationToken>>,
    runtime: Mutex<Option<Arc<Runtime>>>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    // stdout is the ACP JSON-RPC channel; logs go to stderr
    tracing_subscriber::fmt().with_writer(std::io::stderr)
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let runtime = Arc::new(Runtime::builder()
        .provider(Box::new(OpenAiCompatibleProvider::new(
            std::env::var("OPENAI_API_KEY")?,
            "https://api.openai.com/v1".into(), "gpt-4o".into())))
        .memory(Arc::new(InMemoryBackend::default()) as Arc<dyn Memory>)
        .system_prompt("You are a coding assistant embedded in an editor.")
        .max_iterations(15).build()?);

    let state = Arc::new(HostState { runtime: Mutex::new(Some(runtime)), ..Default::default() });
    acp::run_agent(LiteclawAcpAgent { state }, acp::AgentConnInfo::default()).await
}

struct LiteclawAcpAgent { state: Arc<HostState> }

#[async_trait::async_trait]
impl acp::Agent for LiteclawAcpAgent {
    async fn initialize(&self, _: acp::InitializeRequest) -> Result<acp::InitializeResponse, acp::Error> {
        Ok(acp::InitializeResponse {
            protocol_version: acp::PROTOCOL_VERSION,
            agent_info: acp::Implementation { name: "liteclaw-acp".into(), version: env!("CARGO_PKG_VERSION").into() },
            agent_capabilities: acp::AgentCapabilities {
                load_session: true,
                prompt_capabilities: acp::PromptCapabilities { image: true },
                ..Default::default()
            },
            auth_methods: vec![], meta: None,
        })
    }

    async fn new_session(&self, req: acp::NewSessionRequest) -> Result<acp::NewSessionResponse, acp::Error> {
        let id = Uuid::new_v4().to_string();
        let model = std::env::var("LITECLAW_MODEL").unwrap_or_else(|_| "gpt-4o".into());
        self.state.sessions.lock().await.insert(id.clone(), (req.cwd.clone(), model));
        self.state.cancel_tokens.lock().await.insert(id.clone(), CancellationToken::new());
        Ok(acp::NewSessionResponse { session_id: id, modes: None, models: None, meta: None })
    }

    async fn prompt(&self, req: acp::PromptRequest) -> Result<acp::PromptResponse, acp::Error> {
        let (_, model) = self.state.sessions.lock().await.get(&req.session_id).cloned()
            .ok_or_else(|| acp::Error::invalid_request("unknown session"))?;
        let runtime = self.state.runtime.lock().await.clone()
            .ok_or_else(|| acp::Error::internal_error("runtime not initialized"))?;
        let token = self.state.cancel_tokens.lock().await.get(&req.session_id).cloned()
            .ok_or_else(|| acp::Error::internal_error("no cancel token"))?;
        // Translate ACP content blocks → Liteclaw ChatMessage(s).
        let user_text: String = req.prompt.iter()
            .filter_map(|b| match b { acp::ContentBlock::Text(t) => Some(t.text.as_str()), _ => None })
            .collect::<Vec<_>>().join("\n");
        let mut lite_session = runtime.new_session();
        let mut rx = runtime.stream_chat(&[ChatMessage::user(&user_text)], &model, Some(0.2))
            .await.map_err(acp::Error::internal_error)?;
        loop {
            tokio::select! {
                biased;
                _ = token.cancelled() => return Ok(acp::PromptResponse { stop_reason: acp::StopReason::Cancelled, meta: None }),
                ev = rx.recv() => match ev {
                    Some(StreamEvent::TextDelta { delta, .. }) => { let _ = delta; /* forward as session/update */ }
                    Some(StreamEvent::ToolCall(_)) => { /* emit ACP tool_call notification */ }
                    Some(StreamEvent::Usage(_)) | None => break,
                    _ => {}
                }
            }
        }
        // Persist turn into Liteclaw session history for resumption.
        let _ = runtime.chat_session(&mut lite_session, &user_text).await;
        Ok(acp::PromptResponse { stop_reason: acp::StopReason::EndTurn, meta: None })
    }

    async fn cancel(&self, req: acp::CancelRequest) -> Result<(), acp::Error> {
        if let Some(t) = self.state.cancel_tokens.lock().await.get(&req.session_id) { t.cancel(); }
        Ok(())
    }
}
```

To make it production-ready, add: `session_update` notification
transport (the SDK's `Client` trait the host calls per update),
`session/list` and `session/fork` handlers, a persistent session store
(SQLite / sled / any key-value store), and the `ContextProvider` /
`HookHandler` registrations from steps 9 and 10.

---

## 7. Edge Cases and Pitfalls

1. **Multiple concurrent sessions.** A single Runtime can drive many
   sessions; spawn one `tokio::task` per `session/prompt` and keep
   per-session `CancellationToken`s in a map. Hermes runs the sync
   `AIAgent` in a `ThreadPoolExecutor` for the same reason
   (`hermes-agent/acp_adapter/entry.py:85-86`,
   `hermes-agent/acp_adapter/server.py:1290-1309`).

2. **File context translation.** Editors send `file://` URIs; Liteclaw
   expects filesystem paths. On WSL, the editor sends
   `E:\Projects\foo`; the host (running in WSL) needs
   `E:\…` → `/mnt/e/…`. Pattern at
   `hermes-agent/acp_adapter/server.py:150-182`.

3. **Streaming latency.** Editors render token-by-token — forward
   each `StreamEvent::TextDelta` immediately, do not buffer. Hermes
   caps the worker-thread bridge at 5s
   (`hermes-agent/acp_adapter/events.py:104-106`).

4. **Cancellation propagation.** Fire the `CancellationToken` on
   `session/cancel`; the agent loop checks it before every tool
   dispatch (`docs/architecture.md:441-448`). The graceful-shutdown
   path produces a summary (`docs/architecture.md:498-512`) — never
   return a partial tool chain.

5. **Tool call display.** Register an `on_tool_call` `HookHandler` so
   the host can map each `ToolCall` into a `tool_call_start` ACP
   notification with the right `ToolKind` (read / edit / execute /
   fetch / search) and structured content (diff, command, file
   preview). Wrong kinds break editor UX: a `terminal` call rendered
   as "other" appears in chat instead of the terminal panel. See
   `hermes-agent/acp_adapter/tools.py:21-56`.

6. **MCP server config.** If the editor passes `mcp_servers` in
   `new_session`, register them via `RuntimeBuilder::mcp_server(...)`
   so the tools land in the agent's toolset for the session lifetime.
   Hermes equivalent: `hermes-agent/acp_adapter/server.py:788-855`.

7. **Long-running sessions.** Background tasks (e.g. a watcher the
   agent spawns) must not grow unbounded. Cap per-session history
   with `Runtime::builder().max_iterations(15)`, prune tool output
   before forwarding, and TTL the host's session store.

8. **Memory cleanup.** On session close, call
   `runtime.persist_session(...)` (Liteclaw-side) so conversation-level
   facts persist into the cross-session `Memory` store, then drop
   the host's `Session` map entry. Do not double-store: the `Memory`
   backend is for cross-session facts (`docs/architecture.md:628-691`);
   ACP session history is host-owned.

---

## 8. Liteclaw Adaptation

The §3 table is the static ownership map. In practice, the host adapts
Liteclaw in four ways without modifying Liteclaw source:

- **Swap editor integration (VS Code → Zed → JetBrains).** Replace
  the protocol adapter only; the `Runtime` is unchanged.
- **Format tool calls.** Add a `HookHandler` via
  `Runtime::builder().hook_handler(...)`; the agent loop is unchanged.
- **Inject file context.** Add a `ContextProvider` via
  `Runtime::builder().context_provider(...)`; system-prompt assembly
  is unchanged.
- **Add an editor-side `Channel`.** The host owns the `Channel` impl
  (e.g. a side-channel for editor-native notifications); the Runtime
  accepts it via the builder; the agent loop is unchanged.

The host can retarget at any Liteclaw `Runtime` configuration (swap
provider, change system prompt, add tools) by editing `main.rs` — no
IDE plugin code changes.

---

## 9. Cross-References

- **Spec:** `docs/architecture.md` §1 (Design Philosophy), §3 (Kernel
  ABI), §4.2 (Agent Loop)
- **Spec:** `docs/specs/core/tools.md`
- **Spec:** `docs/specs/core/context-files.md`
- **Source (Hermes reference):** `hermes-agent/acp_adapter/`
  - `server.py:1-1309` — `HermesACPAgent` implementation
  - `entry.py:1-266` — boot, logging, env loading
  - `session.py:1-623` — `SessionManager` + persistence
  - `events.py:1-279` — callback bridge to ACP notifications
  - `permissions.py:1-168` — approval callback
  - `tools.py:1-1300` — tool-kind map and content shaping
- **Source (Hermes reference):** `hermes-agent/acp_registry/agent.json`
  — ACP Registry manifest
- **Source (Hermes reference):** `hermes-agent/website/docs/user-guide/features/acp.md`
  — user-facing ACP guide
- **Source (Hermes reference):** `hermes-agent/website/docs/developer-guide/acp-internals.md`
  — internals walkthrough
- **Architecture:** `docs/architecture.md` §1 (Design Philosophy), §3
  (Kernel ABI)

---

## 10. Open Questions

1. **Should the host auto-save sessions to `Memory` on
   `session/end`?** Yes — per `docs/architecture.md:336-345`, the
   Runtime exposes a `persist_session` hook. The host calls it on
   `session/cancel` or graceful `session/end` so conversation-level
   facts flow into the cross-session store.

2. **Should the host support `agent/plan`?** Yes, in a future
   revision. Hermes already does
   (`hermes-agent/acp_adapter/events.py:39-84` —
   `_build_plan_update_from_todo_result`). Liteclaw needs an `Agent
   Plan` notification kind and a `todo` tool that produces structured
   plan state.

3. **Should the host register a `HookHandler::on_session_end`?**
   Yes — for `CancellationToken` cleanup and flushing per-session MCP
   tool registrations. `docs/architecture.md:117-280` does not yet
   name `HookHandler::on_session_end`; the trait surface needs an ADR
   before it lands in `liteclaw-api`.

4. **Should the host use the editor's native file I/O or Liteclaw's
   `HttpRequestTool`?** Use the editor's native. The host has
   filesystem access through the IDE plugin SDK; routing through
   `HttpRequestTool` would add latency and lose dirty-file detection.

5. **Should the host implement `agent/ext` for editor-specific
   features?** Yes, per editor. VS Code's `WorkspaceEdit`, JetBrains'
   `LocalChangeList`, and Zed's `WorkspaceEdit` are not identical.
   The host implements the editor-specific renderer behind a
   `tool_call_update` notification, so the Liteclaw side stays
   editor-agnostic.
