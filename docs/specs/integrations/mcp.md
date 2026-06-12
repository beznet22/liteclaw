# Integrations: MCP (Model Context Protocol)

> **Status**: Draft for review. **Layer**: `liteclaw` core (default impl).
> **Kernel ABI surface**: `Tool` (`docs/architecture.md:225-241`).
> **Implementation location (future)**: `crates/core/src/integrations/mcp.rs`.
> **Spec template**: 11-section (per `docs/build-plan.md` §7).

---

## 1. Purpose

The Model Context Protocol (MCP) is a JSON-RPC 2.0 protocol for
exposing tools from external servers (`mcp_protocol.rs:1-10`). A
Liteclaw host registers MCP tools as `Tool` trait objects
(`docs/architecture.md:225-241`). Two transports are supported:
**stdio** (subprocess + newline-delimited JSON-RPC, mirrors
`mcp_transport.rs:83-208`) and **http** (HTTP POST + SSE, mirrors
`mcp_transport.rs:213-361`). Per-turn filtering via `ToolFilterGroup`
is supported (`zeroclaw-config/src/schema.rs:4353-4401`,
`zeroclaw-runtime/src/agent/loop_.rs:263-299`).

Liteclaw embeds the MCP **client** role only — not the **server**
role. Hosts that want to expose Liteclaw as an MCP server (mirroring
`hermes-agent/mcp_serve.py:1-200`) should write a separate adapter.

---

## 2. Source of Truth

| Path | Provides |
|------|----------|
| `hermes-agent/website/docs/user-guide/features/mcp.md:1-784` | User-facing behavior surface; stdio + HTTP transports; `mcp_<server>_<tool>` naming at `:352-360`; `hermes mcp serve` at `:680-778`; sampling at `:647-678` |
| `hermes-agent/mcp_serve.py:1-200` | MCP **server** role Liteclaw does NOT embed (10 tools, event bridge) |
| `zeroclaw/crates/zeroclaw-tools/src/mcp_client.rs:1-451` | `McpServer::connect` (`:54-160`), handshake (`:64-102`), `tools/list` (`:104-134`), `call_tool` (`:173-227`), `McpRegistry` (`:233-326`), prefix format (`:253`), 180s default / 600s cap timeouts (`:27-30`) |
| `zeroclaw/crates/zeroclaw-tools/src/mcp_transport.rs:1-1037` | `McpTransportConn` trait (`:72-78`), `StdioTransport` (`:83-208`), `HttpTransport` (`:213-361`), factory (`:1031-1037`), 4 MB line ceiling (`:16`), `kill_on_drop` (`:97`) |
| `zeroclaw/crates/zeroclaw-tools/src/mcp_tool.rs:1-230` | `McpToolWrapper` impl of `Tool` (`:40-80`), `approved`-field strip (`:60-66`) |
| `zeroclaw/crates/zeroclaw-tools/src/mcp_protocol.rs:1-80` | `MCP_PROTOCOL_VERSION = "2024-11-05"` (`:10`), JSON-RPC 2.0 types, `McpToolDef` (`:75-80`) |
| `zeroclaw/crates/zeroclaw-config/src/schema.rs:4353-4401` | `ToolFilterGroupMode` (`:4357-4364`), `ToolFilterGroup` (`:4387-4401`) |
| `zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:263-377` | `filter_tool_specs_for_turn` (`:263-299`), `compute_excluded_mcp_tools` (`:354-377`) |
| `docs/architecture.md:1-854` | `Tool` trait (`:225-241`), `Runtime::builder()` (`:289-313`), agent loop (`:362-548`) |
| `docs/code-standards.md:1-468` | `anyhow::Result` default (`:142-165`), no `unwrap` in production (`:25-50`), `rustls`-only TLS (`:237-244`) |

The `mcp-internals.md` developer-guide file does not exist in
`hermes-agent/website/docs/developer-guide/`. The user-facing `mcp.md`
is authoritative; the developer internals are reconstructed from
ZeroClaw source above.

---

## 3. Kernel ABI Surface

MCP is implemented as a `Tool` factory: the runtime registers multiple
`Tool` trait objects (one per MCP tool) using the existing
`docs/architecture.md:225-241` trait. The MCP client is **not** a
kernel ABI type — it is a default implementation in `liteclaw` core.
```rust
impl RuntimeBuilder {
    /// Connect to an MCP server and register its tools.
    pub async fn mcp_server(mut self, config: McpServerConfig)
        -> anyhow::Result<Self>;
}

pub struct McpServerConfig {
    /// Stable name; combined with tool name as "{name}__{tool}".
    pub name: String,
    pub transport: McpTransport,
    /// stdio only.
    pub env: HashMap<String, String>,
    /// stdio only.
    pub working_dir: Option<PathBuf>,
    /// Per-tool-call timeout (seconds). Default 180s, hard cap 600s.
    pub tool_timeout_secs: Option<u64>,
    /// Server can request LLM completions via sampling/createMessage.
    pub sampling_enabled: bool,
    /// Server can list workspace files via roots/list.
    pub roots_enabled: bool,
    /// Per-server tool filter group.
    pub filter_group: Option<ToolFilterGroup>,
}

pub enum McpTransport {
    Stdio { command: String, args: Vec<String> },
    Http { url: String, headers: HashMap<String, String> },
}

pub struct ToolFilterGroup {
    /// Glob patterns matching tool names (`*` wildcard supported).
    pub tools: Vec<String>,
    pub mode: ToolFilterGroupMode,
    /// Case-insensitive substring keywords for `Dynamic` mode.
    pub keywords: Vec<String>,
    /// When true, also filter built-in (non-MCP) tools.
    pub filter_builtins: bool,
}

pub enum ToolFilterGroupMode { Always, Dynamic }
```

`ToolFilterGroup` and `ToolFilterGroupMode` are sourced verbatim
from `zeroclaw-config/src/schema.rs:4357-4364, 4387-4401` and live in
the ABI crate (`liteclaw-api`). `McpServerConfig` and `McpTransport`
live in `liteclaw` core (pull in `PathBuf` and `HashMap`; not meant
for external implementers). The `mcp_server` factory is a method on
`RuntimeBuilder` (`docs/architecture.md:289-313`); it is **not** a
trait method.

---

## 4. Execution Flow

1. **Registration** — host calls
   `runtime_builder.mcp_server(McpServerConfig { name: "github", transport: Stdio { command: "mcp-github", args: vec![] }, .. })`.
2. **Connection spawn** — `create_transport(&config)` (mirrors
   `mcp_transport.rs:1031-1037`). For stdio, the subprocess inherits
   `env` + `working_dir` and is marked `kill_on_drop` (`mcp_transport.rs:97`).
3. **Initialize handshake** — runtime sends
   `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{"sampling":{},"roots":{}},"clientInfo":{"name":"liteclaw","version":"0.1.0"}}}`.
   `protocolVersion` is `mcp_protocol::MCP_PROTOCOL_VERSION` (`mcp_protocol.rs:10`); 30s timeout (`mcp_client.rs:24`).
4. **Initialized notification** — `{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}` (`mcp_client.rs:100`); no response awaited.
5. **Tools list** — `{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}` (`mcp_client.rs:106`); response parsed into `McpToolsListResult` (`mcp_client.rs:120-134`).
6. **Tool registration** — for each tool, the runtime creates a
   `McpToolWrapper` (`mcp_tool.rs:16-80`):
   - `name = "{server_name}__{tool_name}"` (e.g. `github__create_issue`),
     formatted per `mcp_client.rs:253`;
   - `description = tool.description` (or `"MCP tool"` if absent,
     `mcp_tool.rs:30`);
   - `parameters_schema = tool.inputSchema` (`mcp_tool.rs:34, 50-52`);
   - `execute(args)`: strips the `approved` field from object args
     (`mcp_tool.rs:60-66`), calls `McpRegistry::call_tool`
     (`mcp_client.rs:293-313`), returns `ToolResult { success, output,
     error }`. Errors are non-fatal; the runtime feeds them back to the
     model per `docs/code-standards.md:167-189`.
7. **Tool filter group** — if `config.filter_group` is `Some`, the
   runtime stores the group against the registered server. `Always`
   includes the tool every turn; `Dynamic` includes it only when the
   user message contains a case-insensitive keyword substring
   (`schema.rs:4353-4401`, `loop_.rs:263-299`).
8. **Per-turn tool filter** — when the runtime builds the per-turn
   tool spec list (per `docs/specs/core/tools.md` §4 step 2, when that
   spec lands), MCP tools are filtered by `compute_excluded_mcp_tools`
   (`loop_.rs:354-377`) → `filter_tool_specs_for_turn`
   (`loop_.rs:263-299`). Built-in tools (non-`mcp_` names) pass through
   (`loop_.rs:280-282`); MCP tools are included when any group's
   pattern matches AND the mode + keyword check passes
   (`loop_.rs:284-296`).
9. **Tool call** — the LLM emits a `ToolCall`; the dispatcher looks up
   the tool in `Runtime::tools` (`docs/architecture.md:319-332`),
   calls `execute(args)`, and the `McpToolWrapper` JSON-RPCs the
   server via `McpServer::call_tool` (`mcp_client.rs:173-227`):
   `{"jsonrpc":"2.0","id":N,"method":"tools/call","params":{"name":tool_name,"arguments":args}}`
   (`mcp_client.rs:180-184`). Bounded by `tool_timeout_secs` (default
   180s, hard cap 600s, `mcp_client.rs:27-30`). `JsonRpcError`
   responses map to `ToolResult { success: false, error }`
   (`mcp_client.rs:223-225`).
10. **Sampling (optional)** — if `sampling_enabled: true` and the
    server sends `{"method": "sampling/createMessage", ...}`, the
    runtime forwards the request to the host's `Provider`
    (`docs/architecture.md:126-158`) and returns the response. Liteclaw
    does not impose a model. The full Hermes policy knobs
    (`max_rpm`, `max_tool_rounds`, `allowed_models`, `log_level` per
    `hermes-agent/website/docs/user-guide/features/mcp.md:660-666`) are
    deferred to a follow-up ADR (§11).
11. **Roots (optional)** — if `roots_enabled: true`, the runtime
    exposes the host's `workspace_root` as the `roots/list` response.
    The host passes the path at `Runtime::builder()` time; Liteclaw
    does not impose a filesystem.
12. **Disconnect** — when the `Runtime` drops, the stdio subprocess is
    killed via `kill_on_drop` (`mcp_transport.rs:97`); the HTTP
    connection is closed via the transport's `close()`
    (`mcp_transport.rs:204-207, 358-360`). The host can also manually
    disconnect via the future `runtime.disconnect_mcp_server("github")`
    (§11).

---

## 5. State Machine

Per-tool state machine (one instance per registered MCP tool).
`Filtered` is soft — the same tool may be `Called` on a different turn
if the user message changes the filter outcome. `Unavailable` is
terminal for the session; the host can re-register the server to
recover.

```mermaid
stateDiagram-v2
    [*] --> Registered: tools/list returns
    Registered --> Idle: registration complete
    Idle --> Filtered: per-turn filter excludes this tool
    Filtered --> Idle: next turn (re-evaluate)
    Idle --> Called: LLM emits ToolCall
    Called --> Dispatching: McpToolWrapper::execute()
    Dispatching --> Responded: server returns result
    Dispatching --> Timeout: tool_timeout_secs elapsed
    Dispatching --> Errored: JsonRpcError in response
    Dispatching --> Disconnected: server closed stdout / connection lost
    Responded --> Idle: result returned to LLM
    Timeout --> Idle: ToolResult { error: "MCP timeout" } fed to LLM
    Errored --> Idle: ToolResult { error: "MCP error: code message" } fed to LLM
    Disconnected --> Reconnecting: 1 reconnect attempt
    Reconnecting --> Idle: reconnect succeeded
    Reconnecting --> Unavailable: reconnect failed
    Unavailable --> [*]: session ends
    Idle --> [*]: Runtime dropped (subprocess killed / HTTP closed)
```

Per-server state machine (one instance per `McpServer`):

```mermaid
stateDiagram-v2
    [*] --> Connecting: mcp_server(cfg) called
    Connecting --> Handshaking: subprocess spawned / HTTP opened
    Handshaking --> Listing: initialize OK
    Handshaking --> Failed: timeout / JSON-RPC error
    Listing --> Ready: tools/list returned >=0 tools
    Listing --> Failed: tools/list errored
    Ready --> Ready: tool_call dispatched
    Ready --> Disconnected: server crash / HTTP 5xx
    Disconnected --> Reconnecting: 1 attempt
    Reconnecting --> Ready: succeeded
    Reconnecting --> Dead: failed
    Failed --> [*]: caller receives Err
    Dead --> [*]: tools marked unavailable
    Ready --> [*]: Runtime dropped
```

---

## 6. Error Paths

| Origin | Condition | Outcome | Citation |
|--------|-----------|---------|----------|
| `mcp_server` | Duplicate `name` | `Err(DuplicateName)` | (this spec) |
| stdio | `Command::spawn` fails (binary not on PATH, EACCES) | `Err(SpawnFailed { reason })` | `mcp_transport.rs:91-99` |
| http | `reqwest::Client::post` fails (DNS, TCP, TLS) | `Err(ConnectionFailed { reason })` | `mcp_transport.rs:307-310` |
| http | Server returns non-success HTTP status | `Err(ConnectionFailed { reason: "MCP server returned HTTP {status}" })` | `mcp_transport.rs:312-314` |
| initialize | No response within 30s | `Err(HandshakeTimeout)` (wraps `tokio::time::Elapsed`) | `mcp_client.rs:78-88` |
| initialize | Server returns `JsonRpcError` | `Err(InitError { code, message })` | `mcp_client.rs:90-96` |
| tools/list | No `result` field | `Err(ProtocolError)` (logged ERROR) | `mcp_client.rs:120-132` |
| tools/list | Malformed JSON | `Err(ParseError)` | `mcp_client.rs:133-134` |
| tools/list | Server returns zero tools | `Ok(0)`; registers nothing; logs WARN | (this spec, mirrors `mcp_client.rs:135-155`) |
| tools/call | No response within `tool_timeout_secs` (default 180s, max 600s) | `ToolResult { success: false, error: Some("MCP timeout") }` (non-fatal) | `mcp_client.rs:188-221` |
| tools/call | Server returns `JsonRpcError` | `ToolResult { success: false, error: Some("MCP error: {code} {message}") }` (non-fatal) | `mcp_client.rs:223-225` |
| tools/call | Server disconnects mid-session | `ToolResult { success: false, error: Some("MCP server disconnected") }`; runtime attempts 1 reconnect; on failure, marks tools unavailable | `mcp_transport.rs:150-158` |
| stdio | Subprocess exits mid-session | Treated as server disconnect (above) | `mcp_transport.rs:97` |
| http | Response body > 4 MB | `Err(ProtocolError)` | `mcp_transport.rs:16, 159-161` |

Non-fatal outcomes are returned as `ToolResult { success: false, .. }`,
not as `Err` from `execute()`, so the agent loop can feed them back
to the model for self-correction (`docs/code-standards.md:167-189`).
Errors are logged via `tracing::warn!` / `tracing::error!` per
`docs/code-standards.md:198-206` and the pattern in
`mcp_client.rs:199-209`. Bare `let _ = …` is forbidden.
---

## 7. Concrete Examples

### 7.1 The default `McpTool` wrapper

```rust
pub struct McpTool {
    server: Arc<McpClient>,
    tool_name: String,  // e.g. "github__create_issue"
    description: String,
    parameters_schema: Value,
}

impl Tool for McpTool {
    fn name(&self) -> &str { &self.tool_name }
    fn description(&self) -> &str { &self.description }
    fn parameters_schema(&self) -> Value { self.parameters_schema.clone() }

    async fn execute(&self, args: Value) -> Result<ToolResult> {
        let request = json!({
            "jsonrpc": "2.0", "id": Uuid::new_v4(), "method": "tools/call",
            "params": {
                "name": self.tool_name.split("__").nth(1)
                    .ok_or_else(|| anyhow!("invalid MCP tool name: {}", self.tool_name))?,
                "arguments": args,
            },
        });
        match self.server.request(&request).await {
            Ok(resp) => Ok(ToolResult {
                success: true,
                output: serde_json::to_string(&resp.result)?,
                error: None,
            }),
            Err(e) => Ok(ToolResult {
                success: false, output: String::new(),
                error: Some(format!("MCP error: {e}")),
            }),
        }
    }
}
```

Shape mirrors `mcp_tool.rs:16-80`. The `ok_or_else(...)` replaces the
prompt example's `unwrap()` to satisfy `docs/code-standards.md:25-50`.

### 7.2 Registration (stdio + filter group)

```rust
let runtime = Runtime::builder()
    .provider(openai_provider).channel(cli_channel)
    .memory(InMemoryBackend::new())
    .mcp_server(McpServerConfig {
        name: "github".into(),
        transport: McpTransport::Stdio {
            command: "mcp-github".into(),
            args: vec!["--token".into(), env::var("GITHUB_TOKEN")?],
        },
        env: HashMap::new(), working_dir: None, tool_timeout_secs: Some(120),
        sampling_enabled: false, roots_enabled: false,
        filter_group: Some(ToolFilterGroup {
            tools: vec!["github__*".into()],
            mode: ToolFilterGroupMode::Dynamic,
            keywords: vec!["github".into(), "repo".into(), "issue".into()],
            filter_builtins: false,
        }),
    }).await?.build()?;
```

`Dynamic` mode means GitHub tools appear in the per-turn tool spec
list only when the user message contains `github | repo | issue`
(case-insensitive), matching `loop_.rs:289-295, 11419-11433`.

### 7.3 HTTP transport

```rust
.mcp_server(McpServerConfig {
    name: "remote-tools".into(),
    transport: McpTransport::Http {
        url: "https://mcp.example.com/v1".into(),
        headers: HashMap::from([("Authorization".into(), format!("Bearer {api_key}"))]),
    },
    env: HashMap::new(), working_dir: None, tool_timeout_secs: None,
    sampling_enabled: false, roots_enabled: false, filter_group: None,
}).await?
```

HTTP transport sets `Accept: application/json, text/event-stream` by
default (`mcp_transport.rs:28, 303-305`) and preserves session
continuity via the `Mcp-Session-Id` response header
(`mcp_transport.rs:33, 266-275`).

### 7.4 Per-turn tool filtering

Mirrors `filter_tool_specs_for_turn` (`loop_.rs:263-299`) and
`compute_excluded_mcp_tools` (`loop_.rs:354-377`):

```rust
pub fn filter_tool_specs_for_turn(
    tool_specs: Vec<ToolSpec>, groups: &[ToolFilterGroup], user_message: &str,
) -> Vec<ToolSpec> {
    if groups.is_empty() { return tool_specs; }
    let msg_lower = user_message.to_ascii_lowercase();
    tool_specs.into_iter().filter(|spec| {
        if !spec.name.starts_with("mcp_") { return true; }  // built-ins pass (loop_.rs:280-282)
        groups.iter().any(|g| {
            let pattern_matches = g.tools.iter().any(|p| glob_match(p, &spec.name));
            if !pattern_matches { return false; }
            match g.mode {
                ToolFilterGroupMode::Always => true,
                ToolFilterGroupMode::Dynamic => g.keywords.iter()
                    .any(|k| msg_lower.contains(&k.to_ascii_lowercase())),
            }
        })
    }).collect()
}
```

`glob_match` is a single-`*` glob (`loop_.rs:11370-11372`).
Case-insensitive keyword matching verified by `loop_.rs:11453-11464`.
Built-in tools with `filter_builtins: true` (`schema.rs:4399-4400`)
flow through the same group logic instead of passing unconditionally.

> **Prefix mismatch note**: ZeroClaw registers `server__tool`
> (`mcp_client.rs:253`) but the per-turn filter expects `mcp_`
> (`loop_.rs:280`) — the upstream filter therefore matches no
> registered MCP tool. Liteclaw may correct by (a) registering
> `mcp_{server}__{tool}` (Hermes convention at
> `hermes-agent/website/docs/user-guide/features/mcp.md:352-360`) or
> (b) matching `server__tool` in the filter. The decision belongs in
> an ADR; the spec retains the ZeroClaw shape for now.

### 7.5 The sampling handler

```rust
async fn handle_sampling_request(
    server: &McpClient, req: SamplingRequest, provider: &dyn Provider,
) -> Result<SamplingResult> {
    let response = provider.chat_with_system(
        req.system_prompt.as_deref(), &req.messages,
        req.model_preference.as_deref(), None,
    ).await?;
    Ok(SamplingResult { role: "assistant", content: response.text, model: response.model })
}
```

Disabled by default in Liteclaw v0 (Hermes defaults to
`sampling.enabled: true` per
`hermes-agent/website/docs/user-guide/features/mcp.md:651-678`; Liteclaw
stays `false` until the rate-limiter + audit-log design lands — §11).
Model is the host's `Provider` (`docs/architecture.md:126-158`).

---

## 8. Cross-References

- **ABI**: `docs/architecture.md:225-241` (`Tool`), `:289-313`
  (`Runtime::builder()`), `:319-332` (`Runtime::tools`).
- **Spec**: `docs/specs/core/tools.md` (tool dispatch + per-turn
  filter MCP tools participate in); `docs/specs/integrations/fallback-providers.md`
  (MCP server disconnect triggers provider fallback).
- **Source**: `hermes-agent/website/docs/user-guide/features/mcp.md:1-784`;
  `zeroclaw/crates/zeroclaw-tools/src/mcp_{client,transport,tool,protocol}.rs`;
  `zeroclaw/crates/zeroclaw-config/src/schema.rs:4353-4401`;
  `zeroclaw-runtime/src/agent/loop_.rs:263-299, 354-377`.
- **Architecture**: `docs/architecture.md` §1, §3, §4.2.

---

## 9. Liteclaw Adaptation

How MCP preserves the **library-not-platform** principle
(`docs/architecture.md:7-23`):

- **Default impl, not ABI**: MCP lives in `liteclaw` core; the `Tool`
  trait (`liteclaw-api`) is the only kernel surface. Hosts that never
  call `.mcp_server(...)` pay zero compile cost.
- **Pluggable transport**: the `McpTransportConn` pattern
  (`mcp_transport.rs:72-78`) lets hosts add a custom transport (WebSocket,
  gRPC) without forking `liteclaw`.
- **Per-Runtime filter groups**: `ToolFilterGroup` is plain data
  (`schema.rs:4387-4401`); the runtime holds the list. Two `Runtime`
  instances can register the same server with different policies.
- **Delegating handlers**: sampling → host's `Provider`
  (`docs/architecture.md:126-158`); roots → host's `workspace_root`.
  Liteclaw imposes no model, no filesystem.
- **Subprocess lifecycle owned by `Runtime`**: `kill_on_drop`
  (`mcp_transport.rs:97`) ensures the stdio child dies with the
  runtime. Future `runtime.disconnect_mcp_server("github")` (§11) for
  manual control.
- **Cross-compile mandate**: every transport uses `reqwest` with
  `default-features = false` + `rustls-tls` (per
  `docs/code-standards.md:237-244`). No `native-tls`.

---

## 10. Test Strategy

Tests are written **before** impl per `AGENTS.md` §Testing. Unit tests
live inline in `crates/core/src/integrations/mcp.rs` as
`#[cfg(test)] mod tests`; integration tests live at workspace root in
`tests/test_mcp_integration.rs`.

1. `mcp_register_stdio_spawns_subprocess` — stdio spawns the configured command; child PID alive after `mcp_server` returns.
2. `mcp_register_http_opens_connection` — HTTP opens a local TCP connection to a mock server.
3. `mcp_initialize_handshake_succeeds` — handshake completes against a mock server returning `protocolVersion: "2024-11-05"`.
4. `mcp_initialize_handshake_times_out` — slow server exceeds the budget; factory returns `Err(HandshakeTimeout)`.
5. `mcp_tools_list_enumerates_tools` — runtime registers one `McpToolWrapper` per server tool with the expected name/description/schema.
6. `mcp_tool_call_invokes_server` — calling an MCP tool JSON-RPCs the server; result matches the server's JSON value.
7. `mcp_tool_call_timeout_returns_error` — slow tool call returns `ToolResult { error: "MCP timeout" }` (non-fatal).
8. `mcp_tool_call_server_error_propagated` — `JsonRpcError` maps to `ToolResult { success: false, error }`.
9. `mcp_tool_filter_always_includes` — `Always` includes the tool every turn.
10. `mcp_tool_filter_dynamic_excludes_on_no_keyword` — `Dynamic` excludes when no keyword matches.
11. `mcp_tool_filter_dynamic_includes_on_keyword` — `Dynamic` includes when a keyword matches.
12. `mcp_sampling_handler_delegates_to_provider` — `sampling/createMessage` is forwarded to the host's `Provider`.
13. `mcp_roots_handler_returns_workspace` — `roots/list` returns the host's `workspace_root`.
14. `mcp_disconnect_terminates_subprocess` — `Runtime` drop kills the stdio subprocess (PID no longer alive).
15. `mcp_duplicate_name_returns_error` — second `mcp_server` with the same `name` returns `Err(DuplicateName)`.
16. `mcp_zero_tools_registers_nothing` — server with zero tools registers nothing; no error; WARN logged.
17. `mcp_tool_name_format` — name is `"{server_name}__{tool_name}"` (e.g. `github__create_issue`). Mirrors `mcp_client.rs:253, 334-337`.
18. `mcp_concurrent_tool_calls_safe` — 10 concurrent MCP calls to one server; JSON-RPC client serializes them (`mcp_client.rs:179`).
19. `mcp_reconnect_on_disconnect` — server that disconnects mid-session is reconnected (1 attempt); on success, the next call returns normally.
20. `mcp_scrubs_credentials_in_args` — credentials in tool args are redacted before being sent to the model. Matches `docs/specs/core/tools.md` §10 test 7 and the `scrub_credentials` helper at `zeroclaw-runtime/src/agent/loop_.rs:386-419`.

Negative-class invariants (no `#[test]` fn; enumerated for the
reviewer's checklist):

- N1. Factory returns `Err` (does not panic) on malformed
  `McpServerConfig` — empty `name`, empty `command` (stdio), empty
  `url` (HTTP). Mirrors `mcp_client.rs:340-356`.
- N2. HTTP transport returns `Err(ConnectionFailed)` (not a panic)
  when the server is unreachable (use `http://127.0.0.1:1`).
- N3. `McpToolWrapper::execute` returns `Ok(ToolResult { success: false, .. })` (non-fatal) for every error class. Mirrors `mcp_tool.rs:156-174` and `docs/code-standards.md:167-189`.

---

## 11. Open Questions

1. **Server-prefix convention.** ZeroClaw registers `server__tool` (`mcp_client.rs:253`) but the filter expects `mcp_` (`loop_.rs:280`). Either (a) normalize to `mcp_{server}__{tool}` (Hermes at `mcp.md:352-360`) or (b) match `server__tool` in the filter. **Decision: pending ADR.**
2. **OAuth 2.1 for HTTP transports.** Hermes supports `auth: oauth` (`mcp.md:212-247`); Liteclaw v0 is static bearer headers. Follow-up.
3. **mTLS / client certificates.** Hermes supports `client_cert` / `client_key` / `[cert, key, password]` (`mcp.md:248-281`); Liteclaw v0 is plain `headers: HashMap`. Follow-up gated on a real consumer.
4. **Sampling rate-limiter + audit log.** Hermes exposes `max_rpm`, `max_tool_rounds`, `allowed_models`, `log_level` (`mcp.md:660-666`); Liteclaw v0 is `sampling_enabled: bool`. Defer to a follow-up ADR.
5. **Auto-reconnect on subprocess crash.** **Decision: no** — the host can re-register; auto-restart needs a backoff + circuit-breaker design.
6. **Subprocess sandboxing.** Should stdio MCPs be sandboxed (seccomp, no network)? **Decision: no** — the host's OS sandbox is responsible (mirrors `docs/architecture.md:7-23`).
7. **SSE transport.** ZeroClaw also has `McpTransport::Sse` (`mcp_transport.rs:1031-1037`); Liteclaw v0 is stdio + HTTP only (§3). SSE-only path is rarely needed in practice since Hermes's HTTP transport is also streamable-HTTP.
8. **Dynamic tool discovery.** Hermes handles `notifications/tools/list_changed` by re-fetching (`mcp.md:496-502`); Liteclaw v0 is registration-time-only. Follow-up gated on a real consumer.
9. **`Runtime::disconnect_mcp_server(name)` public API.** Mentioned in §4 step 12 and §9 but not yet on `Runtime`. Add as a builder method when the first host needs it.
10. **MCP server role (Liteclaw as a server).** Out of scope (see §1). Hosts that want Liteclaw addressable as an MCP server should write a separate adapter, mirroring `hermes-agent/mcp_serve.py:1-200`.
