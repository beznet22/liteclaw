# Text-to-Speech (TTS) — Host Integration Guide

> **Reading position**: A `docs/guides/` host-integration pattern.
> Assumes `docs/architecture.md` §1–§4 and `docs/library-docs.md` have
> been read. This guide shows a host how to integrate text-to-speech
> synthesis with a Liteclaw `Runtime`. The host picks the TTS provider
> (Edge TTS, ElevenLabs, OpenAI TTS, MiniMax, Mistral Voxtral, Google
> Gemini TTS, xAI TTS, NeuTTS, KittenTTS, Piper, or a custom command
> provider), owns the API key, and writes the request/response code.
> Liteclaw owns the agent loop, the `Tool` trait surface, and the
> dispatch.
>
> **This is a host-integration guide, not an in-kernel spec.** Per
> `docs/decisions/ADR-08-MediaOutOfScope.md`, the kernel defines **no
> media traits** — there is no `TtsEngine` in `liteclaw-api`. Hosts
> provide TTS by implementing the `Tool` trait and registering the
> tool with the kernel. No trait surface, ABI, or agent-loop
> invariants are defined here — those live in `docs/architecture.md`
> and `docs/specs/core/tools.md`.

---

## 1. Purpose

This guide shows a host how to integrate text-to-speech with
Liteclaw. The host picks the TTS provider, owns the API key, and
writes the request/response code. Liteclaw owns the agent loop. The
host can use one of two integration patterns:

- **(a) Post-response hook** — the host's `HookHandler::on_message_sent`
  fires after the agent's text response is finalized. The host runs
  TTS on the response text and plays the audio. The agent never
  knows TTS is happening; every response is spoken.
- **(b) Explicit `Tool`** — the host registers a `TtsTool` (an
  `impl Tool` per `docs/architecture.md:225-241`). The agent invokes
  the tool explicitly when it wants to "speak" — e.g. in a
  messaging-app context where some replies are voice and others
  are text. The agent decides per-turn whether to use TTS.

Pattern (a) is the right default for voice-mode and accessibility
use cases (every response is spoken). Pattern (b) is the right
default for messaging apps (agent picks text vs. voice per
message). Both can coexist on the same `Runtime`.

The kernel-level rule: TTS is a host concern. Per
`docs/decisions/ADR-08-MediaOutOfScope.md`, the kernel does not
ship a media stack; each media feature requires a different
runtime dependency that not every host wants or can satisfy.
Putting TTS in `docs/guides/` documents the integration pattern
without forcing the dependency.

---

## 2. When to Use This Pattern

**Use this pattern when:**

- The host wants the agent's text responses to be spoken aloud —
  voice mode, voice messages, screen-reader accessibility.
- The host has a TTS provider's API key (OpenAI, ElevenLabs, etc.)
  or a local TTS engine installed (Piper, KittenTTS, NeuTTS, espeak,
  festival, `say`).
- The host wants a specific voice (cloned, regional, custom) or
  low-latency streaming for voice mode.

**Do NOT use this pattern when:**

- The host doesn't need TTS — skip this guide.
- The host wants STT only — see the `voice-mode.md` guide (when
  it lands) for the full voice pipeline.
- The host wants real-time voice cloning of arbitrary users —
  provider-level (e.g. ElevenLabs voice library, xAI custom voices
  per `tts.md:198-209`). Liteclaw does not own it.
- The host wants the model to "hear" audio. Liteclaw is text-in,
  text-out per `docs/architecture.md:9-13`; the model never
  receives audio.

---

## 3. Architecture (What the Host Owns, What Liteclaw Owns)

| Concern | Owned by | Notes |
|---------|----------|-------|
| TTS provider client (HTTP, SDK, CLI) | **Host** | `reqwest` + rustls per `docs/code-standards.md:237-251`, or any local CLI |
| API key / credentials | **Host** | The host reads the key from its own config or env var |
| Voice selection (default, per-call override) | **Host** | The host picks a default; the agent can override via the `voice` parameter on the `Tool` |
| Audio format selection (MP3, Opus, WAV, PCM) | **Host** | The host matches the output device and channel requirements |
| Audio output device | **Host** | `cpal` for desktop, Web Audio API for web, `AVSpeechSynthesizer` for iOS, `TextToSpeech` for Android |
| Audio post-processing (gain, noise reduction, resampling) | **Host** | Decoded PCM goes through a host-owned pipeline before playback |
| Streaming (chunked HTTP, low-latency playback) | **Host** | Most providers support streaming; the host wires chunked reads to the output device |
| Per-provider request limits (text length, rate limits, cost caps) | **Host** | Enforce before dispatching to the provider; see §7 |
| **Agent loop** | **Liteclaw** | `docs/architecture.md:362-407` |
| **`Tool` trait dispatch** | **Liteclaw** | `docs/architecture.md:457-477` |
| **`HookHandler` lifecycle** | **Liteclaw** | `docs/specs/automation/event-hooks.md:14`, `docs/abi/hooks.md:74-100` |

The boundary: the host calls `RuntimeBuilder::tool(...)` to register
a `TtsTool` (pattern b) and `RuntimeBuilder::hook(...)` to register a
post-response `HookHandler` (pattern a). Everything below those
registration calls is Liteclaw's responsibility; everything above
them is the host's.

Two integration patterns, both first-class:

- **Pattern (a) — post-response hook.** Register a `HookHandler`
  whose `on_message_sent` method calls TTS on the response text and
  plays the audio. The hook receives `(&str, &str, usize)` (channel,
  recipient, byte count) per
  `docs/specs/automation/event-hooks.md:80` and
  `docs/abi/hooks.md:100`. The hook is **fire-and-forget** — the
  runtime does not block on TTS completion. TTS synthesis runs
  concurrently in a `tokio::spawn`, keeping the agent loop tight.
- **Pattern (b) — explicit `Tool`.** Implement
  `liteclaw_api::Tool` (`docs/architecture.md:225-241`) for a
  `TtsTool`. The agent invokes the tool when it wants to speak;
  the tool's `execute` returns a `ToolResult` containing the audio
  bytes (base64-encoded) plus a JSON metadata envelope.

The two patterns differ on **who decides** to speak: pattern (a)
every turn (host decision), pattern (b) per turn (agent decision).
Most production hosts start with pattern (a) and add pattern (b)
when the agent needs to choose between text and voice per message
(e.g. a voice-messaging app with mixed text/voice replies).

---

## 4. TTS Providers

A brief comparison of the 10 TTS providers supported by Hermes
(`hermes-agent/website/docs/user-guide/features/tts.md:17-30`),
adapted to a Rust host-integration context. Per-provider
configuration and edge cases (e.g. ElevenLabs model-aware caps) are
detailed in the Hermes docs; this table is the summary view.

| Provider | API style | Cost | Quality | Voice cloning | Streaming | Per-provider cap (chars) |
|----------|-----------|------|---------|---------------|-----------|--------------------------|
| **Edge TTS** (default) | WebSocket | Free | Good | No | Yes | 5000 (`tts.md:137`) |
| **ElevenLabs** | HTTP | $$$ | Excellent | Yes (`tts.md:198-209`) | Yes | 4000–40000 model-aware (`tts.md:148-156`) |
| **OpenAI TTS** | HTTP | $ | Good | No | Yes | 4096 (`tts.md:139`) |
| **MiniMax TTS** | HTTP | $$ | Good | Yes (`tts.md:60-63`) | Yes | 10000 (`tts.md:141`) |
| **Mistral Voxtral** | HTTP | $ | Good | No | Yes | 4000 (`tts.md:142`) |
| **Google Gemini TTS** | HTTP | $ | Excellent | Yes (`tts.md:69-72`) | Yes | 32000 (`tts.md:143`) |
| **xAI TTS** | HTTP | $$ | Good | Yes (`tts.md:74-78`) | Yes | 15000 (`tts.md:140`) |
| **NeuTTS** | HTTP | $$ | Good | Yes (`tts.md:79-83`) | Yes | 2000 (`tts.md:145`) |
| **KittenTTS** | Local | Free | Decent | No | No | 2000 (`tts.md:146`) |
| **Piper** (local) | CLI | Free | Good | Yes (per-model, `.onnx` file) | No | 5000 (`tts.md:147`) |

**Plus the "custom command" pattern** (Hermes §"Custom command
providers", `tts.md:240-329`): the host can wire any local TTS CLI
(`espeak`, `festival`, `say`, `piper`, `doubao-speech`, etc.) as a
TTS provider without writing HTTP code. Hermes writes the input
text to a temp UTF-8 file, runs the shell command, and reads the
audio file the command produced. In Rust, the host implements
`Tool` with an `execute` that shells out via
`tokio::process::Command`.

For a Rust host, the OpenAI TTS API is the most natural starting
point because the existing `reqwest` client (already in the
`liteclaw` core for the provider at
`docs/architecture.md:91-93`) covers it. ElevenLabs is the next
easiest (also HTTP). Piper is the most natural local pick (CLI,
free, no API key, 44 languages per `tts.md:211-228`). The full
per-provider config surface (model, voice, speed, language, sample
rate) lives in `hermes-agent/website/docs/user-guide/features/tts.md:46-97`
and is the source of truth for what each provider accepts.

---

## 5. Step-by-Step Integration

Assumes `docs/architecture.md` §1–§4 and the `Tool` trait spec at
`docs/architecture.md:225-241` have been read.

1. **Add the TTS dependencies.** `reqwest` is already a workspace
   dep (`docs/architecture.md:91-93`, with `rustls-tls` per
   `docs/code-standards.md:237-251`). Add `hound` (WAV decode),
   `cpal` (desktop audio output), `base64` (encoding audio into
   `ToolResult`). Mobile and web hosts substitute platform-native
   audio APIs (AVFoundation, WebAudio).

2. **Build the Liteclaw `Runtime`** per
   `docs/architecture.md:286-313`. One `Runtime` per process.
   Register the TTS tool via `RuntimeBuilder::tool(...)` (pattern
   b) and the TTS hook via `RuntimeBuilder::hook(...)` (pattern
   a). Both are additive.

3. **Pick an integration pattern.** Pattern (a) for "speak every
   response" (voice mode, accessibility). Pattern (b) for "agent
   decides" (messaging app with mixed text/voice). The two are
   not mutually exclusive — see §3.

4. **Pattern (a) — post-response hook.** Implement
   `liteclaw_api::hooks::HookHandler` per
   `docs/specs/automation/event-hooks.md:62-103` and register via
   `RuntimeBuilder::hook`. The `on_message_sent` method (signature
   at `event-hooks.md:80` and `abi/hooks.md:100`) reads the most
   recent response (the host stores it in a `tokio::sync::Mutex`
   updated by the hook chain), calls the TTS provider, and pipes
   audio to the output device. The hook runs TTS concurrently via
   `tokio::spawn` so the runtime is not blocked.

5. **Pattern (b) — explicit `Tool`.** Implement
   `liteclaw_api::Tool` per `docs/architecture.md:225-241`. The
   `TtsTool` exposes:
   - `name() -> &str` → `"tts"`.
   - `description() -> &str` → a clear description so the LLM
     knows when to invoke it (e.g. "Speak the given text aloud.
     Returns the audio as a base64-encoded WAV. Use this when the
     user asks for a voice reply or when voice-mode is active.").
   - `parameters_schema() -> serde_json::Value` →
     ```json
     {
       "type": "object",
       "properties": {
         "text":   { "type": "string", "description": "Text to speak." },
         "voice":  { "type": "string", "description": "Optional voice ID override." },
         "model":  { "type": "string", "description": "Optional model ID override." },
         "speed":  { "type": "number", "description": "Optional speech-rate multiplier (0.25–4.0)." },
         "format": { "type": "string", "enum": ["mp3","wav","opus","pcm"], "description": "Output audio format." }
       },
       "required": ["text"]
     }
     ```
   - `execute(args) -> anyhow::Result<ToolResult>` → calls the TTS
     API, decodes the response, returns a `ToolResult` with the
     audio as base64 in `output`.

   Register via `RuntimeBuilder::tool(TtsTool::new(api_key,
   default_voice, default_model))`.

6. **Handle the API response.** HTTP providers return audio in
   the response body (OpenAI binary per `tts_tool.py:1022-1025`,
   ElevenLabs binary, Gemini JSON-wrapped base64 PCM per
   `tts_tool.py:1369-1402`). Decode to 16-bit PCM at a known
   sample rate. Local providers (Piper, KittenTTS, espeak) return
   a file on disk; the host reads it.

7. **Handle voice selection.** Each provider has a voice catalog
   (OpenAI: `alloy`/`echo`/`fable`/`onyx`/`nova`/`shimmer` per
   `tts.md:56`; ElevenLabs voice IDs per `tts.md:51-54`; Piper
   `.onnx` files per `tts.md:230-236`). The host picks the
   default at config time; the agent overrides per-call via the
   `voice` parameter. Cache the voice ID per session so the same
   voice is used across turns unless explicitly switched.

8. **Handle streaming.** For low-latency voice mode, stream
   audio as it is generated via chunked HTTP
   (`reqwest::Response::bytes_stream()`); push PCM to the output
   device incrementally. `cpal` needs a queue-backed stream so
   decoder jitter does not cause underruns.

9. **Handle audio output.** Desktop: `cpal`. Web: Web Audio API
   (`AudioContext`, `AudioBufferSourceNode`). iOS:
   `AVSpeechSynthesizer` or `AVAudioEngine`. Android:
   `TextToSpeech` or `AudioTrack`. The host owns this surface
   entirely; Liteclaw never touches an audio device.

10. **Handle errors.** Common failure modes (Hermes truncates
    text before calling the provider per `tts.md:131-167`; the
    host should mirror this):
    - **HTTP 429 (rate limit).** Respect `Retry-After`. The same
      retry policy as `OpenAiCompatibleProvider` at
      `docs/architecture.md:766-784` is a good model.
    - **HTTP 5xx (provider down).** Fail over to a secondary
      provider (OpenAI → Edge TTS) or return a `ToolResult
      { success: false, error: "TTS provider unavailable" }` and
      let the model fall back to a text-only reply.
    - **HTTP 400 (bad voice ID).** Return `Err` with a clear
      message; the LLM retries with a different voice or skips
      speaking.
    - **Text too long.** Truncate to the provider's cap (§7 #1).
    - **Missing API key.** Return `Err` with a config
      diagnostic. Do **not** silently fall back to a free
      provider — the user paid for the configured one.

---

## 6. Full Working Example

A complete `TtsTool` for OpenAI TTS. The example uses OpenAI
because its API is simple (binary response, not JSON-wrapped) and
the existing `reqwest` client in `liteclaw` core covers it
(`docs/architecture.md:91-93`).

```rust
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use liteclaw_api::{Tool, ToolResult};
use reqwest::Client;
use serde_json::{json, Value};
use std::sync::Arc;

/// OpenAI TTS tool. Synthesizes text to MP3 (default) or Opus and
/// returns the audio as base64 in a ToolResult so the host can
/// decode and play it.
pub struct TtsTool {
    http: Client,
    api_key: String,
    base_url: String,
    default_voice: String,
    default_model: String,
}

impl TtsTool {
    pub fn new(
        api_key: impl Into<String>,
        default_voice: impl Into<String>,
        default_model: impl Into<String>,
    ) -> Arc<Self> {
        Arc::new(Self {
            http: Client::builder().build().expect("reqwest client"),
            api_key: api_key.into(),
            base_url: "https://api.openai.com/v1".to_string(),
            default_voice: default_voice.into(),
            default_model: default_model.into(),
        })
    }
}

impl Tool for TtsTool {
    fn name(&self) -> &str { "tts" }

    fn description(&self) -> &str {
        "Speak the given text aloud via OpenAI TTS. \
         Returns the audio as a base64-encoded MP3 (or Opus). \
         Use this when the user asks for a voice reply, or when \
         voice-mode is active and a voice reply is appropriate."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "text":   { "type": "string",  "description": "Text to speak. Max 4096 chars (tts.md:139)." },
                "voice":  { "type": "string",  "description": "Optional voice ID. One of: alloy, echo, fable, onyx, nova, shimmer (tts.md:56)." },
                "model":  { "type": "string",  "description": "Optional model ID. Default: gpt-4o-mini-tts (tts.md:55)." },
                "speed":  { "type": "number",  "description": "Speech-rate multiplier (0.25–4.0). Default: 1.0." },
                "format": { "type": "string",  "enum": ["mp3","opus","wav","pcm"], "description": "Output audio format. Default: mp3." }
            },
            "required": ["text"]
        })
    }

    async fn execute(&self, args: Value) -> Result<ToolResult> {
        let text = args.get("text").and_then(Value::as_str)
            .ok_or_else(|| anyhow!("missing 'text' argument"))?
            .to_string();
        let voice = args.get("voice").and_then(Value::as_str)
            .unwrap_or(&self.default_voice).to_string();
        let model = args.get("model").and_then(Value::as_str)
            .unwrap_or(&self.default_model).to_string();
        let speed = args.get("speed").and_then(Value::as_f64)
            .map(|s| s.clamp(0.25, 4.0))
            .unwrap_or(1.0);
        let format = args.get("format").and_then(Value::as_str)
            .unwrap_or("mp3").to_string();

        if text.is_empty() {
            return Ok(ToolResult {
                success: false, output: String::new(),
                error: Some("text is empty".to_string()),
            });
        }

        // Per-provider cap (tts.md:139): OpenAI's hard cap is 4096
        // chars. The truncation behavior is documented in §7.
        let text = if text.len() > 4096 {
            tracing::warn!(original_len = text.len(), "TTS text exceeds 4096-char cap; truncating");
            text[..4096].to_string()
        } else { text };

        // POST /v1/audio/speech — binary response, not JSON-wrapped
        // (tts_tool.py:1022-1025). response_format controls the container.
        let resp = self.http
            .post(format!("{}/audio/speech", self.base_url))
            .bearer_auth(&self.api_key)
            .json(&json!({
                "model": model, "voice": voice, "input": text,
                "response_format": format, "speed": speed,
            }))
            .send().await
            .context("TTS request to OpenAI failed")?;

        let status = resp.status();
        if status.as_u16() == 429 {
            let retry_after = resp.headers()
                .get("retry-after").and_then(|h| h.to_str().ok())
                .unwrap_or("unknown");
            return Ok(ToolResult {
                success: false, output: String::new(),
                error: Some(format!("rate limited; retry after {retry_after}s")),
            });
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Ok(ToolResult {
                success: false, output: String::new(),
                error: Some(format!("TTS provider returned {status}: {body}")),
            });
        }

        let audio_bytes = resp.bytes().await
            .context("failed to read TTS response body")?;
        let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&audio_bytes);

        Ok(ToolResult {
            success: true,
            output: json!({
                "format": format, "voice": voice, "model": model,
                "size_bytes": audio_bytes.len(),
                "audio_base64": audio_b64,
            }).to_string(),
            error: None,
        })
    }
}
```

**Registration** (lives in `main.rs` next to the runtime
construction at `docs/architecture.md:286-313`):

```rust
use liteclaw::{Runtime, OpenAiCompatibleProvider};
use liteclaw_api::Tool;
use std::sync::Arc;

let tts_tool: Arc<dyn Tool> = TtsTool::new(
    std::env::var("OPENAI_API_KEY")?,
    "alloy",                  // default voice (tts.md:56)
    "gpt-4o-mini-tts",        // default model (tts.md:55)
);

let runtime = Runtime::builder()
    .provider(OpenAiCompatibleProvider::new(/* … */))
    .tool(tts_tool)
    // … other tools, memory, channel, etc.
    .build()?;
```

**Worked example** of the agent calling the tool:

```text
User (voice mode): "Read me the weather forecast for tomorrow."

Agent → tts call:
  {"text": "Tomorrow's forecast for San Francisco: partly cloudy
            with a high of 64°F and a low of 52°F.",
   "voice": "alloy"}

tts → POST https://api.openai.com/v1/audio/speech
     ← 200 OK, audio/mpeg, 48720 bytes

ToolResult: { success: true, output: { format, voice, model,
  size_bytes: 48720, audio_base64: "<base64>" }, error: null }

Host: 1. Decodes base64 → bytes.
      2. Pipes to platform audio output (cpal / Web Audio /
         AVSpeechSynthesizer / AudioTrack).
      3. Plays.
```

The host may pre-decode the MP3 to PCM (via `symphonia` or a
one-shot `ffmpeg` subprocess) before pushing to the output device,
depending on what the device accepts.

---

## 7. Edge Cases and Pitfalls

1. **Long text (> provider's per-call cap).** Each provider has a
   documented cap (the 10-provider table in §4 lists the caps
   from `tts.md:135-156`; OpenAI is 4096 chars per `tts.md:139`).
   The `TtsTool` truncates with a warning before calling the API.
   For a long forecast, the agent should call `tts` multiple
   times (chunked) on sentence boundaries (`"."`, `"!"`, `"?"`)
   so the chunks sound natural.

2. **Streaming latency vs full-response.** Full-response TTS
   waits for the entire audio before playing; streaming starts
   playback as soon as the first bytes arrive. The difference is
   ~1–3s of perceived latency — significant for voice mode. Use
   chunked HTTP (`reqwest::Response::bytes_stream()`) and push
   PCM to the output device incrementally. Edge TTS streams by
   default; OpenAI TTS requires `response_format: "opus"` or a
   streaming-capable endpoint; ElevenLabs has a dedicated
   streaming endpoint
   (`https://api.elevenlabs.io/v1/text-to-speech/{voice_id}/stream`).

3. **Voice consistency across turns.** Cache the voice ID per
   session (`docs/architecture.md:336-345` or a sidecar
   `HashMap`). If the agent calls `tts` with no `voice` argument,
   fall back to the session's cached voice — prevents the voice
   from randomly switching when the model omits the parameter.

4. **SSML vs plain text.** ElevenLabs and xAI accept SSML tags
   for prosody (`<break>`, `<emphasis>`); OpenAI does not — plain
   text only. The `TtsTool` passes input as-is for OpenAI and
   lets the host enable SSML for providers that support it. xAI
   also supports inline audio tags (`[whisper]`, `[laugh]`) per
   `tts_tool.py:1052-1086` — a custom square-bracket grammar, not
   SSML.

5. **Audio format mismatch.** Providers return MP3, Opus, WAV,
   or raw PCM (Hermes's pattern at `tts_tool.py:1022-1025` and
   the Gemini PCM-to-WAV wrapper at `:1369-1402`). The output
   device may only accept PCM (e.g. `cpal`'s default stream).
   Decode to 16-bit PCM at a known sample rate (16/22.05/24/44.1
   kHz) before pushing. Use `symphonia` for MP3/Opus, `hound` for
   WAV. For raw PCM (Gemini), wrap as WAV first via a minimal
   RIFF header writer.

6. **Rate limits.** Respect the `Retry-After` header on HTTP
   429. The `OpenAiCompatibleProvider` retry policy at
   `docs/architecture.md:766-784` is a good model: respect
   `Retry-After`, otherwise exponential backoff with jitter, max
   3 attempts. The host's retry lives in the TTS tool's
   `execute`, not in the kernel.

7. **Cost limits.** TTS APIs are user-billed per character. Set
   a max-cost-per-call (e.g. 10,000 chars/turn) and reject
   larger requests. Mirror the per-provider cap
   (`tts.md:135-156`) and additionally enforce a session-level
   cost accumulator (`HashMap<session_id, AtomicU64>`).

8. **Concurrent requests.** Multiple turns may call the
   `TtsTool` concurrently (multi-channel host, two active
   sessions). Use a `tokio::sync::Semaphore` to cap concurrent
   TTS calls (matching the `delegation.max_concurrent_children`
   pattern). A permit cap of 4 is a reasonable default for
   desktop; mobile/embedded should set it to 1 to avoid
   audio-device contention.

---

## 8. Liteclaw Adaptation

**Host owns** (every item is a host integration concern, not a
kernel concern):

- TTS provider client (HTTP, SDK, CLI wrapper); API key /
  credentials
- Voice selection, audio format selection, audio output device
  (`cpal`, Web Audio, `AVSpeechSynthesizer`, `TextToSpeech`)
- Audio post-processing (decode, gain, noise reduction,
  resampling); streaming logic (chunked HTTP, PCM push to output)
- Per-provider request limits (text length, rate limits, cost
  caps, concurrent permits); error handling (rate-limit retry,
  provider failover, bad-voice fallback); audio caching by text
  hash

**Liteclaw owns** (the kernel does this part):

- Agent loop (`docs/architecture.md:362-407`); `Tool` trait
  dispatch (`docs/architecture.md:457-477`)
- `HookHandler` lifecycle
  (`docs/specs/automation/event-hooks.md:14`,
  `docs/abi/hooks.md:74-100`); session history and cancellation
  (`docs/architecture.md:336-345`, `:326`)

**What the host can do without modifying Liteclaw** (the
"library, not platform" payoff per
`docs/decisions/ADR-08-MediaOutOfScope.md` and
`docs/architecture.md:9-13`):

- **Swap TTS providers** (ElevenLabs → OpenAI → Piper) by
  changing the `TtsTool` impl. The kernel never references the
  TTS provider by name.
- **Choose between post-response hook and explicit Tool** — both
  first-class; the host picks per use case.
- **Add custom voices** (ElevenLabs voice library, xAI custom
  voices per `tts.md:198-209`, Piper `.onnx` files per
  `tts.md:230-236`). The kernel never sees the voice catalog.
- **Wire a local TTS CLI** without HTTP code, using the custom
  command pattern (Hermes §"Custom command providers",
  `tts.md:240-329`).
- **Add provider failover** (OpenAI → Edge TTS) reusing the same
  `fallback-providers.md` pattern that the kernel applies to
  LLM providers.

**What the host cannot do** (and should not try):

- Inject TTS into the kernel's response delivery path
  synchronously. The runtime awaits `channel.send()`, not TTS.
  TTS is a side effect, not a delivery guarantee.
- Force every Liteclaw-backed host to compile a TTS engine. Per
  `docs/code-standards.md` and ADR-08, media dependencies stay
  out of the kernel.

---

## 9. Cross-References

- **Guide**: `docs/guides/voice-mode.md` — the full voice pipeline
  (STT + TTS). This guide covers TTS in isolation; `voice-mode.md`
  (when it lands) covers the loop. Also relevant:
  `docs/guides/api-server.md` (TTS over HTTP) and
  `docs/guides/acp.md` (TTS in an ACP editor).
- **Spec**: `docs/specs/core/tools.md` — the `Tool` trait spec;
  the `TtsTool` in §6 conforms to it.
- **Spec**: `docs/specs/automation/event-hooks.md` — the
  `HookHandler` trait, including `on_message_sent` at
  `event-hooks.md:80` and the registry at `:98-107`. The
  post-response hook in pattern (a) uses this trait.
- **Spec**: `docs/specs/integrations/fallback-providers.md` —
  provider failover pattern (reused for TTS failover in §7 #5).
- **Spec**: `docs/architecture.md` §1 (Design Philosophy), §3
  (Kernel ABI), §4.2 (Agent Loop).
- **ADR**: `docs/decisions/ADR-08-MediaOutOfScope.md` — pins
  TTS as a host concern, not a kernel trait. This guide is the
  host-integration pattern that ADR-08 requires.
- **Source (Hermes)**: `hermes-agent/website/docs/user-guide/features/tts.md:1-672`
  — the 10-provider reference. §4 is the summary view; the
  Hermes doc is the per-provider detail.
- **Source (Hermes)**: `hermes-agent/agent/tts_provider.py:64-274`
  — the Hermes `TTSProvider` ABC. The Rust `TtsTool` in §6 is
  the Liteclaw-flavored equivalent.
- **Source (Hermes)**: `hermes-agent/tools/tts_tool.py:1001-1046`
  — Hermes's OpenAI TTS implementation. §6 mirrors this shape:
  `model`, `voice`, `input`, `response_format`, `speed`, bearer
  auth, binary response.
- **Source (Hermes)**: `hermes-agent/tools/tts_tool.py:2018-2117`
  — the `text_to_speech_tool` dispatch function. Mirrors
  pattern (b).

---

## 10. Open Questions

1. **Should the host support voice cloning (TTS with the user's
   own voice)?** Out of scope for Liteclaw. The kernel defines
   no TTS engine; voice cloning is a provider-level concern
   (ElevenLabs voice library, xAI custom voices per
   `tts.md:198-209`, NeuTTS reference audio per `tts.md:79-83`).
   The host plugs in the provider's API; Liteclaw does not own
   the voice catalog.

2. **Should the host support real-time voice conversion
   (input voice → output voice)?** Out of scope. Real-time
   voice conversion requires low-latency streaming STT and TTS
   in a tight loop, plus a voice conversion model
   (RVC, so-vits-svc). It is a research-grade pipeline, not a
   library concern. Hosts that need it should treat it as a
   dedicated subsystem, not a `Tool` impl.

3. **Should the host auto-attach the audio to the agent's
   context (so the model "hears" what it said)?** No. The
   model never receives audio. Liteclaw is text-in, text-out
   per `docs/architecture.md:9-13`. Multimodal inputs are a
   Provider capability (`ProviderCapabilities.vision` at
   `docs/architecture.md:171`), and even then only for image
   inputs, not audio. TTS output is for the human, not the
   model.

4. **Should the host cache TTS audio by text hash?** Yes — a
   host optimization, not a kernel concern. Hash the input
   text (and the voice + model + speed) with a fast hash
   (`xxhash`, `blake3`) and check the cache before calling the
   provider. Hermes does not implement this
   (`tts_tool.py` always re-synthesizes), but it is a low-risk
   win for hosts that emit repeated phrases. The cache lives
   in the host process.

5. **Should the host support multiple TTS providers per
   `Runtime` (failover)?** Yes — the host can register two
   `TtsTool` instances under different names and fall back on
   rate-limit or 5xx errors. The shape mirrors the kernel's
   LLM provider failover at
   `docs/specs/integrations/fallback-providers.md`: the host
   wraps the two tools in a `FallbackTtsTool` that tries tool
   A, then tool B, then returns whichever succeeded. Liteclaw
   does not provide this wrapper out of the box; it is a host
   concern.
