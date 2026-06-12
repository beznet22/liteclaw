# Host-Integration Guides

> **Reading position**: 13 of 15 in the required reading order
> (`docs/project-overview.md:252`). Read this index after `docs/architecture.md`
> and `docs/library-docs.md`; read each individual guide after the relevant
> feature spec in `docs/specs/`.

---

## 1. Purpose

This index organizes every host-integration guide Liteclaw ships. Each
guide is a pattern for embedding Liteclaw inside a host application — a
CLI, a server, a web frontend, a Tauri desktop app, an IDE plugin, a
mobile app, or a messaging bot. Liteclaw is the library; the host is the
application. These guides show how to wire Liteclaw into common host
shapes without forking the kernel, patching a daemon, or inheriting a
default UI.

The guides follow the principle in `docs/project-overview.md:36-39` and
`docs/architecture.md:9-13`: the host owns the process, the event loop,
the user interface, the configuration loader, and the platform
adapters. Liteclaw owns the trait-based kernel ABI, the agent loop, the
concurrent tool dispatch (`docs/architecture.md:457-475`), the
`SecurityPolicy` gate (`docs/architecture.md:693-711`), the iteration cap
(`docs/architecture.md:450-455`), and the session lifecycle
(`docs/architecture.md:334-345`). The guides document the host side; the
kernel side is fixed by the ABI.

---

## 2. When to Use This Index

A host developer should read this index first, then pick the guide(s)
that match the host's deployment shape. Each guide states its
prerequisites at the top of its first page and cites the kernel sections
it depends on, so a host can read guides in parallel or skip guides that
do not match the host's target.

If a host's deployment shape is not covered by an existing guide — for
example, a VR host, a kiosk host, or an in-game NPC host — the host
should still read the trait surface in `docs/architecture.md:117-280`
and the `Tool` spec in `docs/specs/core/tools.md`, then implement the
relevant trait in Rust. Guides are additive, not exhaustive; the kernel
is the contract.

---

## 3. The Host-Integration Guides

Six guides ship as of this writing. Every guide is a host-integration
pattern, not a kernel ABI change — the trait surface, the agent loop,
and the dispatch pipeline are unchanged across all guides.

| # | Path | Title | One-line description | Deployment shape | Prerequisites |
|---|------|-------|----------------------|------------------|---------------|
| 1 | `docs/guides/api-server.md` | API Server | Expose Liteclaw as an OpenAI-compatible HTTP endpoint (`/v1/chat/completions`, `/v1/responses`) so any OpenAI SDK or web client can talk to the host | Server (axum, actix-web, hyper, warp) | `docs/architecture.md:282-855`, `docs/library-docs.md`, Bearer-token auth (host concern) |
| 2 | `docs/guides/acp.md` | ACP Editor Integration | Embed Liteclaw as an ACP (Agent Client Protocol) agent inside VS Code, Zed, or JetBrains via the `agent-client-protocol` crate and JSON-RPC 2.0 stdio | IDE plugin (VS Code, Zed, JetBrains) | `docs/architecture.md:117-280`, `docs/specs/core/tools.md`, `agent-client-protocol` crate |
| 3 | `docs/guides/voice-mode.md` | Voice Mode | Microphone → VAD → STT → `runtime.chat_session()` → TTS → speaker, with barge-in detection and a five-stage pipeline | Desktop, mobile, embedded (any host with audio I/O) | `docs/architecture.md:7-25, 282-407`, `docs/guides/voice-tts.md`, host-side VAD/STT crate |
| 4 | `docs/guides/browser-automation.md` | Browser Automation | Wrap `playwright-rs` (or `fantoccini`, `headless_chrome`, `chromiumoxide`, Browserbase, Browser Use) as a `Tool` so the agent can navigate, click, type, and screenshot | Server, desktop, automation host | `docs/specs/core/tools.md`, `docs/decisions/ADR-08-MediaOutOfScope.md` |
| 5 | `docs/guides/image-generation.md` | Image Generation | Wrap an image generation API (FAL.ai, DALL-E, Stability AI, local Stable Diffusion) as a `Tool` so the agent can produce images from text prompts | Server, desktop, web | `docs/specs/core/tools.md`, `docs/decisions/ADR-08-MediaOutOfScope.md` |
| 6 | `docs/guides/voice-tts.md` | Text-to-Speech | 10 TTS providers (Edge, ElevenLabs, OpenAI, MiniMax, Mistral Voxtral, Google Gemini, xAI, NeuTTS, KittenTTS, Piper) exposed as either a `HookHandler::on_message_sent` post-response hook or an explicit `Tool` | Server, desktop, mobile, accessibility | `docs/specs/core/tools.md`, `docs/decisions/ADR-08-MediaOutOfScope.md`, `docs/specs/learning-loop/02-background-review.md` (for the hook) |

Every guide shares the same internal layout: **Purpose → When to Use
This Pattern → The Trait or Method Used → A Step-by-Step Integration →
Error and Cancellation Handling → Testing → Cross-References**. The
shape is intentional — it lets a host skim the "When to Use" section
first to decide whether the guide applies, then read the integration
sections in order.

---

## 4. The Patterns (Cross-Cutting)

The same shape repeats across every guide. The patterns below are not
guidelines for new guides; they are observations about what every
existing guide already does.

- **Shared runtime instance** — every guide creates a single
  `Runtime` and shares it across the host via `Arc<Runtime>` (or by
  cloning the underlying `Arc<dyn Channel>` /
  `Arc<dyn Memory>` per `docs/architecture.md:318-333`). Two hosts
  never share a `Runtime`; the kernel guarantees independence
  (`docs/project-overview.md:71-72`).
- **Stateful chat via `new_session()`** — every multi-turn guide
  calls `runtime.new_session()` and drives turns with
  `runtime.chat_session(&mut session, msg)`
  (`docs/architecture.md:306-309, 334-345`). Single-turn guides use
  `runtime.chat(msg)` (`docs/architecture.md:303-304`).
- **Cancellation via `cancel_token`** — every long-running guide
  surfaces `runtime.cancel()` (`docs/architecture.md:347-360`) and
  honors `cancel_token.is_cancelled()` at iteration boundaries
  (`docs/architecture.md:442-448`). Voice and browser guides
  additionally bridge host-side cancellation signals (barge-in,
  browser tab close) to the token.
- **Tool registration via `RuntimeBuilder::tool(...)`** — every
  guide that adds a host capability registers it as an `impl Tool`
  per `docs/specs/core/tools.md:49-65` and
  `docs/architecture.md:221-241`. Browser, image-gen, and TTS all
  follow this pattern; the kernel does not learn a new trait
  (`docs/decisions/ADR-08-MediaOutOfScope.md:46-65`).
- **Error handling via `anyhow::Result`** — every guide uses
  `anyhow::Result` for fallible operations
  (`docs/architecture.md:811-819`). Tool execution failures are
  `ToolResult { success: false, error: Some(...) }` and are fed
  back to the model, never panics.
- **Test isolation via `tempfile::tempdir()` and `NoopMemory`** —
  every guide's test section uses `tempfile::tempdir()` for
  filesystem isolation and `NoopMemory` (`docs/architecture.md:642-644`)
  for memory isolation. No guide depends on a live LLM endpoint in
  its unit tests; integration tests that need a real provider
  gate behind an env-var check.
- **Library, not platform** — every guide treats the host as the
  owner of the event loop, the config, the UI, and the platform
  adapters. Liteclaw never spawns a thread, never binds a port,
  never writes a config file unless the host tells it to
  (`docs/project-overview.md:36-39, 122-138`).

---

## 5. Liteclaw Adaptation

These guides are host-integration patterns, not kernel ABI changes.
They use the existing trait surface (`Provider`, `Channel`, `Tool`,
`Memory`, `HookHandler`, `ContextProvider`, `UserProfile`, `Scheduler`,
`SkillStore` per `docs/architecture.md:117-280` and the per-feature
specs in `docs/specs/`) and the existing runtime methods
(`chat`, `chat_session`, `stream_chat`, `new_session`, `cancel_token`
per `docs/architecture.md:286-360`). The guides never modify
Liteclaw's kernel, never introduce a new trait, and never change the
agent loop. A new guide is a Rust file in the host's workspace, plus
a markdown file in this directory, plus tests under `tests/`.

Hosts that need functionality not covered by these guides should:

1. Implement the relevant trait in Rust. For a new capability
   (e.g., a custom code-execution sandbox), implement `Tool` per
   `docs/specs/core/tools.md:49-65`. For a new transport (e.g., a
   Matrix channel), implement `Channel` per
   `docs/architecture.md:188-210`.
2. Register the impl via `RuntimeBuilder` — `provider(...)`,
   `channel(...)`, `tool(...)`, `memory(...)` per
   `docs/architecture.md:286-313`.
3. If the existing trait surface is genuinely insufficient — for
   example, the host needs a per-turn resource budget that cannot
   be expressed through `SecurityPolicy` — file an ADR in
   `docs/decisions/ADR-NN-<name>.md` proposing a new trait, follow
   the ADR template used by `ADR-01` through `ADR-09`, and wait for
   review before implementing.

The kernel grows by ADR, not by pull request to a guide. The guides
document the kernel that already exists.

---

## 6. Cross-References

The reading order in `docs/project-overview.md:224-267` is canonical.
The cross-references below are the most common companion reads for
hosts that follow one of these guides:

- `docs/project-overview.md:252` — guide #13 in the required reading
  order (this file).
- `docs/architecture.md:7-25` — §1 Design Philosophy, the
  library-not-platform principle.
- `docs/architecture.md:282-360` — §4.1 Runtime Builder, the
  public API every guide depends on.
- `docs/architecture.md:362-407` — §4.2 Agent Loop, the sequence
  diagram referenced by `api-server.md` and `voice-mode.md`.
- `docs/architecture.md:457-475` — §4.2 Tool Dispatch, the
  concurrent `join_all` pipeline that
  `browser-automation.md`, `image-generation.md`, and
  `voice-tts.md` all use.
- `docs/specs/core/tools.md:49-65` — the `Tool` trait, the contract
  used by every Tool-wrapping guide.
- `docs/specs/core/tools.md:108-114` — the security policy gate
  (`apply_policy_tool_filter`), the second gate every guide's
  registered tool passes through.
- `docs/specs/core/tools.md:135-146` — the concurrent dispatch
  contract, referenced by the same three guides.
- `docs/specs/integrations/mcp.md` — MCP integration, useful for
  `acp.md` and any host that wants to expose MCP servers as
  registered tools.
- `docs/specs/learning-loop/02-background-review.md` — the
  background review hook, the same `HookHandler::on_message_sent`
  pattern used by `voice-tts.md` pattern (a) and `api-server.md`
  for cache stability.
- `docs/specs/integrations/prompt-caching.md` — cache stability,
  the rationale for the system-prompt-first ordering used by
  `api-server.md` and `acp.md`.
- `docs/decisions/ADR-08-MediaOutOfScope.md` — the decision that
  media (browser, image gen, TTS, voice) is a host concern, not a
  kernel trait, cited by `browser-automation.md`,
  `image-generation.md`, and `voice-tts.md`.

---

## 7. Open Questions

1. **Should the project ship a `liteclaw-derive` crate (proc macros
   to reduce boilerplate for the host)?** — Out of scope for v1.
   Proc-macro crates add a compile-time dependency, conflict with
   the minimal-surface principle (`docs/architecture.md:20-22`),
   and the `#[derive(Tool)]` pattern is premature until there is
   evidence the manual `impl Tool` block is a real friction point.
   Revisit after the first three community hosts ship.
2. **Should there be a "host template" repo (a starter crate for new
   hosts)?** — Community effort, not a kernel concern. A template
   belongs in a separate `liteclaw-template` repository, not in
   this monorepo, because a template's update cadence should match
   the host ecosystem, not the kernel. The `docs/guides/` walk-
   throughs are the in-repo substitute for a template.
3. **Should the guides be cross-linked to the per-feature spec docs
   in `docs/specs/`?** — Yes, and §6 above is the start. As more
   specs land (customization, media, automation, learning-loop),
   extend the cross-references so a host reading
   `docs/guides/voice-mode.md` can jump directly to
   `docs/specs/media/stt.md` (or whatever the final spec path
   is) for the STT sub-mechanism. Track this work in
   `docs/progress-tracker.md` under the guides table.
