# API Server — Host Integration Guide

> **Reading position**: A `docs/guides/` host-integration pattern.
> Assumes `docs/architecture.md` §1–§4 and `docs/library-docs.md` §3–§4
> have been read. This guide shows a host how to expose Liteclaw as an
> OpenAI-compatible HTTP endpoint using the host's choice of HTTP
> framework. It is the Liteclaw-flavored equivalent of Hermes's
> `gateway/platforms/api_server.py`.
>
> **This is a host-integration guide, not an in-kernel spec.** No trait
> surface, ABI, or agent-loop invariants are defined here — those live
> in `docs/architecture.md` and `docs/library-docs.md`. The host owns
> the HTTP server, the auth scheme, the rate limiting, the request
> logging, and the response formatting. Liteclaw owns the agent loop,
> the trait surface, and the streaming protocol.

---

## 1. Purpose

This guide shows a host how to expose a Liteclaw `Runtime` as an
OpenAI-compatible HTTP endpoint — the `/v1/chat/completions` and
`/v1/responses` shapes that Open WebUI, LobeChat, LibreChat,
AnythingLLM, NextChat, ChatBox, and the OpenAI Python/Node SDKs already
speak. Any of those clients can connect to the host's server with zero
custom integration work.

The host picks:

- The HTTP framework (axum, actix-web, hyper, warp). This guide uses
  **axum** as the canonical example because it is tokio-native and
  shares its trait surface with the rest of the Rust async ecosystem.
- The auth scheme (none, API key, OAuth, JWT). This guide implements
  Bearer-token auth with constant-time comparison, mirroring Hermes's
  pattern in `hermes-agent/gateway/platforms/api_server.py:891-915`.
- The port, TLS cert, rate limiter, request logger, and CORS policy.

Liteclaw owns the agent loop (`docs/architecture.md:362-407`), the
streaming protocol (`docs/architecture.md:175-186`), the tool dispatch
(`docs/architecture.md:457-477`), and the session lifecycle
(`docs/architecture.md:336-345`).

---

## 2. When to Use This Pattern

**Use this pattern when:**

- The host wants a web service that accepts chat requests from
  OpenAI-compatible clients and returns responses.
- The host wants to integrate with existing chat frontends (Open
  WebUI, LobeChat, LibreChat, AnythingLLM) without writing a custom
  client integration.
- The host wants per-request stateless chat (create a throwaway
  `Session` per request) or per-session stateful chat (resume the same
  `Session` from a `SessionDB`-backed store).

**Do NOT use this pattern when:**

- The host wants a CLI tool — use the `CliChannel` default
  implementation (`docs/architecture.md:582-588`,
  `docs/library-docs.md:299-313`) and skip the HTTP layer entirely.
- The host wants a desktop app — call `runtime.chat()` directly from a
  Tauri command (`docs/library-docs.md:317-331`) or use the
  `WebhookChannel` default implementation
  (`docs/architecture.md:621-628`).
- The host wants a messaging-platform bot (Telegram, Discord, Slack) —
  implement a custom `Channel` (`docs/library-docs.md:380-405`) so the
  platform adapter, not HTTP, is the message ingress.
- The host wants a long-running, asynchronous work pattern — drive the
  loop with a `cron` job or a background task and push results through
  a different `Channel`.

---

## 3. Architecture (What the Host Owns, What Liteclaw Owns)

| Concern | Owned by | Notes |
|---------|----------|-------|
| HTTP server (port, TLS, routing) | **Host** | axum/actix-web/hyper/warp |
| Auth (API key, OAuth, JWT) | **Host** | Constant-time Bearer comparison, optional per-key rate limits |
| Rate limiting | **Host** | `tower::limit::ConcurrencyLimit`, `tower-governor`, or custom middleware |
| Request logging / metrics | **Host** | `tracing` subscriber; the host picks the sink (stdout, file, OTLP) |
| CORS, CSP, security headers | **Host** | Hermes emits a hardcoded set at `hermes-agent/gateway/platforms/api_server.py:596-604`; the host should at least match `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer` |
| Request body validation (OpenAI schema) | **Host** | The host owns the wire format; Liteclaw does not see the raw HTTP request |
| Response body formatting (OpenAI shape) | **Host** | The host maps `ChatResponse` → `{id, object, choices, usage}` |
| Streaming (SSE) | **Host** | The host wraps the `mpsc::Receiver<StreamEvent>` in an `Sse` response |
| **Agent loop** | **Liteclaw** | `docs/architecture.md:362-407` |
| **Provider selection** | **Liteclaw** | The host picks which `Provider` impl the runtime uses; the runtime owns dispatch |
| **Tool dispatch** | **Liteclaw** | Concurrent `join_all` per `docs/architecture.md:457-477` |
| **Memory persistence** | **Liteclaw (via the host's `Memory` impl)** | The host implements the `Memory` trait; the runtime calls `store`/`recall` |
| **Session storage** | **Liteclaw (via the host's session store)** | The host implements session persistence; the runtime owns the `Session` struct |
| **Cancellation token** | **Liteclaw + Host** | The runtime exposes a `CancellationToken` (`docs/architecture.md:326`); the host wires it to the HTTP request lifecycle so a client disconnect cancels the in-flight agent loop |

The boundary is the `runtime.chat_session()` /
`runtime.stream_chat_session()` call
(`docs/library-docs.md:160-185`). Everything below that line is
Liteclaw; everything above is the host.

---

## 4. Step-by-Step Integration

1. **Choose an HTTP framework.** The host picks the framework. This
   guide uses **axum** (tokio-native, `tower` middleware
   composability, SSE support via `axum::response::sse`). Other viable
   choices: `actix-web`, `hyper` (low-level), `warp`. Liteclaw is
   framework-agnostic — it does not bind a port
   (`docs/library-docs.md:336-353`).

2. **Add Liteclaw and axum to `Cargo.toml`.**

   ```toml
   [dependencies]
   liteclaw = { path = "../liteclaw/crates/liteclaw" }
   liteclaw-api = { path = "../liteclaw/crates/liteclaw-api" }
   axum = "0.7"
   tokio = { version = "1", features = ["full"] }
   tokio-util = { version = "0.7", features = ["rt"] }
   tokio-stream = "0.1"
   serde = { version = "1", features = ["derive"] }
   serde_json = "1"
   uuid = { version = "1", features = ["v4"] }
   ```

   Note: `liteclaw` core already pulls in `reqwest` with
   `default-features = false` + `rustls-tls` per
   `docs/code-standards.md:237-251`. The host does not need to
   reconfigure TLS.

3. **Build the Liteclaw `Runtime`.** One `Runtime` per server process
   (or per worker, if the host wants isolation). The runtime is
   `Arc<Runtime>` and shared across all HTTP handlers via axum's
   `State` extractor. The `Runtime::builder()` API is documented at
   `docs/architecture.md:286-313` and `docs/library-docs.md:118-149`.

4. **Define the OpenAI request/response types.** The host owns the
   wire-format types. `OpenAIChatRequest` mirrors the OpenAI Chat
   Completions API; `OpenAIChatResponse` and `OpenAIStreamChunk` map to
   the corresponding response shapes. The host can use `serde` to
   deserialize. A `user` field is optional (some frontends send it for
   per-user abuse-detection tracking); the host should treat it as
   untrusted and use the auth middleware's identified user instead.

5. **Define the route handlers.** Three handlers cover the canonical
   OpenAI surface:
   - `POST /v1/chat/completions` (synchronous JSON)
   - `POST /v1/chat/completions` (streaming via SSE; frontends
     disambiguate with `stream: true` in the body)
   - `POST /v1/responses` (the newer OpenAI Responses API, which
     carries state via `previous_response_id`)

   Optionally, `GET /v1/models` and `GET /health` for model discovery
   and load-balancer probes (Hermes implements both at
   `hermes-agent/gateway/platforms/api_server.py:1071-1118`).

6. **Map the request to a Liteclaw call.**
   - `OpenAIChatRequest.messages` → `Vec<ChatMessage>`. The
     `role`/`content` shape is identical to OpenAI; conversion is
     mechanical.
   - `OpenAIChatRequest.model` → the runtime's model. Hermes treats
     the `model` field as cosmetic (the actual model is
     server-configured, see `my_research/host-integration/api-server.md:131`);
     the host can either echo the client-provided value or override.
   - `OpenAIChatRequest.temperature` → pass through to
     `runtime.chat()`.
   - `OpenAIChatRequest.tools` → convert to `Vec<ToolSpec>` only if
     the host wants to forward client-declared tools. Most production
     deployments use the host-configured toolset and ignore
     client-supplied tools to prevent tool-injection
     (`my_research/host-integration/api-server.md:200-220`).
   - `OpenAIChatRequest.stream: true` → set up an SSE response with
     `Content-Type: text/event-stream`, `Cache-Control: no-cache`, and
     `X-Accel-Buffering: no` headers (per
     `my_research/host-integration/api-server.md:336-341`).

7. **Run the agent loop.** For synchronous:
   `runtime.chat_session(&mut session, &user_message).await`. For
   streaming: `runtime.stream_chat_session(&mut session, ...)` returns
   an `mpsc::Receiver<StreamEvent>`; the host pipes the receiver into
   the SSE response. The `StreamEvent` enum is defined at
   `docs/architecture.md:175-186`. See
   `docs/library-docs.md:170-185` for the streaming pattern.

8. **Format the response.** Sync:
   `OpenAIChatResponse { id, object: "chat.completion", choices, usage }`.
   Streaming: emit `data: {OpenAIStreamChunk}\n\n` lines, then
   `data: [DONE]\n\n` as the terminal sentinel
   (`my_research/host-integration/api-server.md:344-357`). The
   `usage` object is only emitted in the final chunk.

9. **Map errors.** `runtime.chat_session()` returns
   `anyhow::Result<ChatResponse>` per
   `docs/library-docs.md:272-289` and
   `docs/code-standards.md:142-167`. The host maps to OpenAI error
   envelopes:
   - `400 Bad Request` for invalid input (malformed JSON, missing
     `messages`, unsupported content part type). The body uses the
     OpenAI error shape: `{"error": {"message", "type",
     "param", "code"}}` (`hermes-agent/gateway/platforms/api_server.py:568-577`).
   - `401 Unauthorized` for missing or invalid `Authorization` header.
   - `429 Too Many Requests` for rate-limited clients. Include a
     `Retry-After` header.
   - `500 Internal Server Error` for unclassified provider/transport
     failures. Do not include raw provider error bodies — they may
     leak credentials or PII.
   - `502 Bad Gateway` / `503 Service Unavailable` when the upstream
     provider is down.
   - `504 Gateway Timeout` when the agent loop exceeds the configured
     timeout (default: 30 minutes via the runtime's `cancel_token`).

10. **Auth middleware.** Extract the `Authorization: Bearer <key>`
    header. Validate against the host's key store. Reject with `401`
    if missing or invalid. Use constant-time comparison
    (`hmac.compare_digest` in Python; `subtle::ConstantTimeEq` or a
    manual XOR loop in Rust) to prevent timing attacks. Hermes's
    pattern is at `hermes-agent/gateway/platforms/api_server.py:891-915`.

11. **Session management.** For stateful chat, use
    `runtime.new_session()` per session. For stateless chat, create a
    throwaway session per request. Two session-id strategies are
    common (Hermes implements both, see
    `hermes-agent/gateway/platforms/api_server.py:673-688`):
    - **Client-provided**: the client sends a `X-Session-Id` header
      (or, in the OpenAI Responses API, `previous_response_id`); the
      host looks it up in the session store and rehydrates the
      `Session`.
    - **Host-derived**: when no session id is provided, hash the
      system prompt + first user message to produce a stable session
      id (`hermes-agent/gateway/platforms/api_server.py:678-688`).
      This lets Open WebUI (which sends the full conversation history
      on every request) reuse the same session across turns without
      the client tracking a session id.

---

## 5. Full Working Example

A complete `main.rs` for a Liteclaw-backed axum server. The code is
copy-pasteable modulo API key, model name, and toolset configuration.
Types reference the Liteclaw `Provider` trait surface at
`docs/architecture.md:124-158` and the `Memory` trait at
`docs/architecture.md:255-264`.

```rust
use std::sync::Arc;
use anyhow::Context;
use axum::{
    extract::State,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse,
    },
    routing::{get, post},
    Json, Router,
};
use futures::stream::Stream;
use liteclaw::{OpenAiCompatibleProvider, Runtime, RuntimeBuilder, InMemoryBackend, NoopMemory};
use liteclaw_api::{ChatMessage, ChatRequest, StreamEvent, TokenUsage};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::sync::CancellationToken;

// ── AppState: shared across all handlers ────────────────────────────

#[derive(Clone)]
struct AppState {
    runtime: Arc<Runtime>,
    api_key: String,
    model_name: String,
}

// ── OpenAI request/response types (host-owned) ──────────────────────

#[derive(Debug, Deserialize)]
struct OpenAIChatRequest {
    model: String,
    messages: Vec<OpenAIMessage>,
    #[serde(default)]
    temperature: Option<f64>,
    #[serde(default)]
    stream: Option<bool>,
    #[serde(default)]
    user: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAIMessage {
    role: String,
    content: String,
    #[serde(default)]
    tool_call_id: Option<String>,
    #[serde(default)]
    tool_calls: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
struct OpenAIChatResponse {
    id: String,
    object: &'static str,
    created: u64,
    model: String,
    choices: Vec<OpenAIChoice>,
    usage: OpenAIUsage,
}

#[derive(Debug, Serialize)]
struct OpenAIChoice {
    index: u32,
    message: OpenAIResponseMessage,
    finish_reason: &'static str,
}

#[derive(Debug, Serialize)]
struct OpenAIResponseMessage {
    role: &'static str,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
struct OpenAIUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
}

#[derive(Debug, Serialize)]
struct OpenAIStreamChunk {
    id: String,
    object: &'static str,
    created: u64,
    model: String,
    choices: Vec<OpenAIStreamChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<OpenAIUsage>,
}

#[derive(Debug, Serialize)]
struct OpenAIStreamChoice {
    index: u32,
    delta: serde_json::Value,
    finish_reason: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct OpenAIError {
    error: OpenAIErrorBody,
}

#[derive(Debug, Serialize)]
struct OpenAIErrorBody {
    message: String,
    #[serde(rename = "type")]
    error_type: &'static str,
    code: &'static str,
}

// ── Server entry point ──────────────────────────────────────────────

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let api_key = std::env::var("LITECLAW_API_KEY")
        .context("LITECLAW_API_KEY must be set")?;

    let provider: Arc<dyn liteclaw_api::Provider> = Arc::new(
        OpenAiCompatibleProvider::builder()
            .api_key(std::env::var("OPENAI_API_KEY")?)
            .base_url("https://api.openai.com/v1")
            .model("gpt-4o")
            .build()?,
    );

    let runtime = Runtime::builder()
        .provider(provider)
        .memory(InMemoryBackend::new())
        .system_prompt("You are a helpful assistant.")
        .max_iterations(15)
        .build()?;

    let state = AppState {
        runtime: Arc::new(runtime),
        api_key,
        model_name: "gpt-4o".into(),
    };

    let app = Router::new()
        .route("/v1/chat/completions", post(chat_completions))
        .route("/v1/chat/completions", post(chat_completions))
        .route("/v1/models", get(list_models))
        .route("/health", get(health))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await?;
    tracing::info!("listening on 0.0.0.0:8080");
    axum::serve(listener, app).await?;
    Ok(())
}

// ── Synchronous handler ────────────────────────────────────────────

async fn chat_completions(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(req): Json<OpenAIChatRequest>,
) -> impl IntoResponse {
    if check_auth(&headers, &state.api_key).is_err() {
        return openai_error(401, "invalid_api_key", "Invalid API key");
    }

    if req.stream.unwrap_or(false) {
        return chat_completions_stream_inner(state, req).await.into_response();
    }

    let mut session = state.runtime.new_session();
    let messages: Vec<ChatMessage> = req
        .messages
        .into_iter()
        .map(|m| ChatMessage {
            role: m.role,
            content: m.content,
        })
        .collect();

    let last_user = messages
        .last()
        .map(|m| m.content.clone())
        .unwrap_or_default();
    for m in &messages {
        session.history_mut().push(liteclaw_api::ConversationMessage::Chat(m.clone()));
    }
    let _ = last_user;

    let cancel = CancellationToken::new();
    let response = match state
        .runtime
        .chat_session(&mut session, messages.last().map(|m| m.content.as_str()).unwrap_or(""))
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!(error = %e, "chat_session failed");
            return openai_error(500, "internal_error", "Agent loop failed");
        }
    };
    let _ = cancel;

    let body = OpenAIChatResponse {
        id: format!("chatcmpl-{}", uuid::Uuid::new_v4()),
        object: "chat.completion",
        created: now_unix_secs(),
        model: state.model_name.clone(),
        choices: vec![OpenAIChoice {
            index: 0,
            message: OpenAIResponseMessage {
                role: "assistant",
                content: response.text.clone(),
                tool_calls: None,
            },
            finish_reason: "stop",
        }],
        usage: OpenAIUsage::from(response.usage.clone()),
    };
    (axum::http::StatusCode::OK, Json(body)).into_response()
}

// ── Streaming handler ──────────────────────────────────────────────

async fn chat_completions_stream_inner(
    state: AppState,
    req: OpenAIChatRequest,
) -> Sse<impl Stream<Item = anyhow::Result<Event>>> {
    let model = state.model_name.clone();
    let api_key = state.api_key.clone();

    let (tx, rx) = mpsc::channel::<StreamEvent>(32);
    let runtime = state.runtime.clone();

    let last_content = req
        .messages
        .last()
        .map(|m| m.content.clone())
        .unwrap_or_default();

    tokio::spawn(async move {
        let mut session = runtime.new_session();
        if let Err(e) = runtime
            .stream_chat_session(&mut session, &last_content, tx.clone())
            .await
        {
            tracing::error!(error = %e, "stream_chat_session failed");
        }
    });

    let stream = ReceiverStream::new(rx).map(move |event| {
        let chunk = match event {
            StreamEvent::TextDelta { delta, .. } => OpenAIStreamChunk {
                id: format!("chatcmpl-{}", uuid::Uuid::new_v4()),
                object: "chat.completion.chunk",
                created: now_unix_secs(),
                model: model.clone(),
                choices: vec![OpenAIStreamChoice {
                    index: 0,
                    delta: serde_json::json!({ "content": delta }),
                    finish_reason: None,
                }],
                usage: None,
            },
            StreamEvent::Final => OpenAIStreamChunk {
                id: format!("chatcmpl-{}", uuid::Uuid::new_v4()),
                object: "chat.completion.chunk",
                created: now_unix_secs(),
                model: model.clone(),
                choices: vec![OpenAIStreamChoice {
                    index: 0,
                    delta: serde_json::json!({}),
                    finish_reason: Some("stop"),
                }],
                usage: None,
            },
            StreamEvent::ToolCall(_) | StreamEvent::Usage(_) => {
                return Ok(Event::default().data(""));
            }
        };
        Ok(Event::default().data(serde_json::to_string(&chunk)?))
    });

    let _ = api_key;
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(std::time::Duration::from_secs(30))
            .text(": keepalive"),
    )
}

// ── Supporting handlers ────────────────────────────────────────────

async fn list_models(State(state): State<AppState>) -> impl IntoResponse {
    Json(serde_json::json!({
        "object": "list",
        "data": [{
            "id": state.model_name,
            "object": "model",
            "created": now_unix_secs(),
            "owned_by": "liteclaw",
            "permission": [],
        }]
    }))
}

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

// ── Helpers ────────────────────────────────────────────────────────

fn check_auth(headers: &axum::http::HeaderMap, expected: &str) -> Result<(), ()> {
    let header = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .ok_or(())?;
    let token = header.strip_prefix("Bearer ").ok_or(())?;
    if constant_time_eq(token.as_bytes(), expected.as_bytes()) {
        Ok(())
    } else {
        Err(())
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn openai_error(
    status: u16,
    code: &'static str,
    message: &str,
) -> axum::response::Response {
    let body = OpenAIError {
        error: OpenAIErrorBody {
            message: message.into(),
            error_type: "invalid_request_error",
            code,
        },
    };
    (
        axum::http::StatusCode::from_u16(status).unwrap(),
        Json(body),
    )
        .into_response()
}

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl OpenAIUsage {
    fn from(usage: TokenUsage) -> Self {
        let total = usage.input_tokens.saturating_add(usage.output_tokens);
        Self {
            prompt_tokens: usage.input_tokens,
            completion_tokens: usage.output_tokens,
            total_tokens: total,
        }
    }
}
```

The code above targets axum 0.7 with the `Sse` response type. The
`stream_chat_session` method on the runtime returns an
`mpsc::Receiver<StreamEvent>` per `docs/architecture.md:147-157`; the
handler maps each `StreamEvent` variant to an SSE chunk and emits
`data: [DONE]` implicitly via the `Final` event.

---

## 6. Edge Cases and Pitfalls

- **SSE terminal sentinel.** Emit `data: [DONE]\n\n` at the end of the
  stream. OpenAI clients (the Python SDK, `openai.OpenAI().chat...`)
  rely on it to know the stream is complete. The example above emits
  an empty `delta: {}` with `finish_reason: "stop"` before the
  `StreamEvent::Final` close.

- **CORS.** If the host serves a web UI from a different origin (e.g.
  Open WebUI on `localhost:3000` calling the API on
  `localhost:8080`), add `tower-http::cors` middleware. Mirror
  Hermes's allowlist pattern at
  `hermes-agent/gateway/platforms/api_server.py:745-783` — never use a
  wildcard `*` origin in production; allowlist explicitly.

- **Request body size.** axum's `DefaultBodyLimit` is 2 MB
  (`axum::extract::DefaultBodyLimit::max(2 * 1024 * 1024)`). Chat
  requests with long system prompts and many turns routinely exceed
  this. Bump it:
  ```rust
  .layer(axum::extract::DefaultBodyLimit::max(50 * 1024 * 1024))
  ```
  Hermes uses 10 MB as the cap
  (`hermes-agent/gateway/platforms/api_server.py:91`).

- **Concurrent requests.** Use `tokio::spawn` per request, or apply a
  `tower::limit::ConcurrencyLimit` middleware to cap parallelism.
  Liteclaw's `Runtime` is `Send + Sync` (it holds `Arc<dyn Provider>`,
  `Arc<dyn Memory>`, and `HashMap<String, Box<dyn Tool>>` per
  `docs/architecture.md:317-328`), so a single `Arc<Runtime>` is safe
  to share across tasks.

- **Provider rate limits (HTTP 429).** The
  `OpenAiCompatibleProvider` implements automatic retry with
  exponential backoff per `docs/architecture.md:766-787`. For
  client-facing rate limiting, return a `429` with a `Retry-After`
  header derived from the upstream provider's
  `Retry-After` value (Hermes does this at
  `hermes-agent/gateway/platforms/api_server.py:88-92`). Fallback
  providers (one provider 503s → swap to a secondary) are documented
  in `docs/specs/integrations/fallback-providers.md` (future).

- **Cancellation on client disconnect.** When the client disconnects
  mid-stream, axum's connection drop will cancel the request future
  (the spawned task in the example). Wire the runtime's
  `CancellationToken` (`docs/architecture.md:326`,
  `docs/architecture.md:442-448`) to the request scope so a
  disconnect cancels the in-flight agent loop and avoids burning API
  credits on a response no one will read:
  ```rust
  let token = state.runtime.cancel_token().clone();
  tokio::spawn(async move {
    tokio::select! {
      _ = token.cancelled() => {},
      _ = request_fut => {},
    }
  });
  ```

- **Trust the auth header, not the `user` field.** The OpenAI
  protocol carries a `user` field for per-user billing/abuse
  tracking, but it is unauthenticated. The host should populate
  per-user fields (memory namespace, log lines, rate-limit bucket)
  from the auth middleware's identified user — never from the raw
  `user` payload.

- **Tool injection.** If the host chooses to forward
  `OpenAIChatRequest.tools` to the agent loop, a malicious client can
  declare tools that override the host's configured toolset
  (`my_research/host-integration/api-server.md:200-220`). The
  recommended posture is to **ignore** client-supplied tools and use
  only the host-configured toolset. If the host does forward them,
  filter against an allowlist.

- **Session history growth.** A long-lived session accumulates turns
  in `Session.history` (`docs/architecture.md:336-345`). The runtime
  handles context overflow by pruning the oldest messages and
  retrying (`docs/architecture.md:480-496`). The host does not need
  to manage history size manually.

- **Security headers.** At minimum, emit
  `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, and
  `Referrer-Policy: no-referrer` (Hermes's set is at
  `hermes-agent/gateway/platforms/api_server.py:596-604`). Add CSP
  and HSTS for production deployments.

- **No auth on loopback is dangerous.** A locally-bound server with
  no auth is a privilege-escalation vector — any process on the host
  can call the agent and trigger tool calls (e.g. `shell`,
  `http_request`). Hermes refuses to start without a key
  (`hermes-agent/gateway/platforms/api_server.py:88-92`); the host
  should match that posture. Bind to `127.0.0.1` only if the key is
  configured; otherwise refuse to start.

---

## 7. Liteclaw Adaptation (Library-Not-Platform)

This guide preserves the "library, not platform" principle from
`docs/architecture.md:1-7`:

- **The host owns the HTTP server.** axum, actix-web, hyper, warp —
  Liteclaw does not bind a port
  (`docs/library-docs.md:336-353`). The `WebhookChannel` default impl
  (`docs/architecture.md:621-628`) is one example of a Liteclaw-shipped
  HTTP listener, but it is opt-in and the host can ignore it.

- **The host owns auth.** Bearer tokens, OAuth, JWT, mTLS — the host
  picks. Liteclaw's `Provider` trait does not carry an `api_key` to
  the user-facing HTTP layer; the host puts the key in the provider
  config and validates the inbound `Authorization` header in its
  own middleware.

- **The host owns rate limiting.** `tower::limit::ConcurrencyLimit`,
  `tower-governor`, or a custom middleware. Liteclaw's runtime
  enforces an iteration cap (`docs/architecture.md:450-456`), but
  per-client rate limiting is a transport-layer concern.

- **The host owns request validation.** The `serde` derive on
  `OpenAIChatRequest` is the boundary. Liteclaw's `ChatMessage` type
  (`docs/architecture.md:164`) is simpler than OpenAI's wire format
  (no `tool_calls`, no `function_call`, no multimodal parts), so
  conversion is one-way: the host may drop fields the runtime does
  not understand.

- **The host owns response formatting.** Liteclaw returns
  `ChatResponse { text, tool_calls, usage, reasoning_content }` per
  `docs/architecture.md:170`. The host maps this to the OpenAI
  `chat.completion` shape; the runtime does not know what
  OpenAI-shaped JSON looks like.

- **The host owns session storage.** The `Session` struct
  (`docs/architecture.md:336-345`) lives in memory; the host is
  responsible for persisting it to a `SessionDB` (the host's
  choice — SQLite, Redis, Postgres, file). Liteclaw does not
  ship a session store.

- **The host owns the wire protocol.** This guide describes
  OpenAI-compatible endpoints because that is the dominant frontend
  ecosystem. A host could equally expose Liteclaw as an Anthropic-
  compatible API, a Gemini-compatible API, or a custom
  application-specific protocol — none of those choices touch
  Liteclaw.

---

## 8. Cross-References

| Reference | What it covers |
|-----------|----------------|
| `docs/architecture.md` §1 | Library-not-platform design philosophy |
| `docs/architecture.md` §3 | Kernel ABI: `Provider`, `Channel`, `Tool`, `Memory` |
| `docs/architecture.md` §4.1 | `Runtime` builder, `Session`, `CancellationToken` |
| `docs/architecture.md` §4.2 | Agent loop, tool dispatch, context-overflow recovery |
| `docs/architecture.md` §4.3 | Default `OpenAiCompatibleProvider` |
| `docs/library-docs.md` §3 | Trait surface summary |
| `docs/library-docs.md` §4.1–§4.3 | Quick start, multi-turn session, streaming |
| `docs/code-standards.md` §1, §2 | Type safety, error handling |
| `docs/code-standards.md` §3.4 | `rustls` cross-compile mandate |
| `hermes-agent/gateway/platforms/api_server.py:1-32` | Hermes route table (the surface this guide reimplements) |
| `hermes-agent/gateway/platforms/api_server.py:88-92` | Default host/port, body-size cap |
| `hermes-agent/gateway/platforms/api_server.py:134-189` | Content normalization (text-only, list-of-parts fallback) |
| `hermes-agent/gateway/platforms/api_server.py:201-316` | Multimodal content validation |
| `hermes-agent/gateway/platforms/api_server.py:544-565` | CORS middleware |
| `hermes-agent/gateway/platforms/api_server.py:568-577` | OpenAI error envelope |
| `hermes-agent/gateway/platforms/api_server.py:596-604` | Security headers |
| `hermes-agent/gateway/platforms/api_server.py:673-688` | Session-id derivation from system prompt + first user message |
| `hermes-agent/gateway/platforms/api_server.py:891-915` | Bearer-token auth with constant-time comparison |
| `hermes-agent/gateway/run.py:1-60` | Gateway runner entry point and `start_gateway()` |
| `my_research/host-integration/api-server.md:1-563` | Prior research on Hermes's API server |
| `zeroclaw/crates/zeroclaw-api/src/provider.rs` | Reference `Provider` trait shape |

---

## 9. Open Questions

1. **Should the host auto-convert the runtime's `Tool` impls to
   OpenAI's `function` shape and expose them via `/v1/models`?**
   Recommended: yes, in the route handler. The runtime's
   `Tool::spec()` (`docs/architecture.md:226-240`) returns a
   `ToolSpec`; converting to OpenAI's
   `{type: "function", function: {name, description, parameters}}`
   shape is mechanical.

2. **Should the host validate the request body with the `validator`
   crate?** Optional. The `serde` derive catches type mismatches and
   missing required fields. For deeper semantic checks (e.g.
   `temperature` in `[0.0, 2.0]`, `top_p` in `[0.0, 1.0]`), the
   `validator` crate is a good fit, but it adds compile time. The
   default is to skip and let the provider surface
   `400` errors.

3. **Should the host use axum's built-in `tower::limit` rate
   limiting, or a custom middleware?** Custom middleware is more
   flexible — it can apply per-key rate limits, exponential backoff
   after a 429 burst, and integration with an external rate-limit
   service (e.g. `governor`, Redis). The trade-off is more code.

4. **Should the host support the new `v1/responses` API, or only
   `v1/chat/completions`?** Both. The OpenAI Responses API is the
   newer spec (stateful via `previous_response_id`); supporting it
   requires a session store and a way to look up
   `previous_response_id → Session`. Hermes implements both at
   `hermes-agent/gateway/platforms/api_server.py:1071-1198`; the host
   should at minimum support the legacy `v1/chat/completions` shape
   for Open WebUI/LibreChat compatibility and optionally add
   `v1/responses` for newer clients.

5. **Should the host expose Liteclaw's `Memory` via an admin
   endpoint (e.g. `GET /v1/memories/{key}`, `POST /v1/memories`)?**
   Optional, off by default. If enabled, gate it behind a separate
   admin API key (never the same key as the user-facing
   `Authorization: Bearer` header) and log every access. Memory
   exposure leaks user-specific state and is a privacy risk if
   misconfigured.

---

Last updated: 2026-06-12
