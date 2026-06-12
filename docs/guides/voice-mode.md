# Voice Mode — Host Integration Guide

> **Reading position**: A `docs/guides/` host-integration pattern.
> Assumes `docs/architecture.md` §1, §3, and §4.2 have been read. This
> guide shows a host how to add live voice input (microphone) to a
> Liteclaw-backed application by combining a host-side
> speech-to-text (STT) pipeline with Liteclaw's existing `chat` API.
> It is the Liteclaw-flavored equivalent of Hermes's
> `hermes-agent/website/docs/user-guide/features/voice-mode.md`.
>
> **This is a host-integration guide, not an in-kernel spec.** No trait
> surface, ABI, or agent-loop invariants are defined here — those live
> in `docs/architecture.md` and `docs/library-docs.md`. The host owns
> the microphone, the VAD, the STT pipeline, the TTS engine, the
> playback, and the barge-in state machine. Liteclaw owns the agent
> loop, the trait surface, and the cancellation token.

---

## 1. Purpose

This guide shows a host how to integrate voice mode with Liteclaw. The
host owns:

- Microphone access (OS permission UI, hardware selection, sample
  rate, frame size).
- Voice activity detection (VAD) — when the user starts and stops
  speaking.
- Speech-to-text (STT) — whisper.cpp, faster-whisper, Groq Whisper,
  OpenAI Whisper, Deepgram, Azure Speech, Google STT, etc.
- Text-to-speech (TTS) — see `docs/guides/voice-tts.md` for the
  full provider matrix.
- Audio playback through the default output device.
- Barge-in detection — if the user starts speaking during agent TTS,
  the host must stop playback and start a new turn.

Liteclaw owns the agent loop, the `Provider`/`Channel`/`Tool`/`Memory`
trait surface, the session lifecycle, and the cooperative
`CancellationToken`. The host wires the host-side audio pipeline to
Liteclaw's `runtime.chat_session()` call. Per `docs/architecture.md:9`
"the host application owns the process, the event loop, and the user
interface" — voice is part of the user interface.

Hermes's voice mode is the source-of-truth reference for the
five-stage pipeline shape (`hermes-agent/website/docs/user-guide/features/voice-mode.md:9-9`),
the silence-detection algorithm
(`hermes-agent/website/docs/user-guide/features/voice-mode.md:149-156`),
and the streaming-TTS pattern
(`hermes-agent/website/docs/user-guide/features/voice-mode.md:160-167`).
This guide adapts those patterns to Rust + Liteclaw and strips the
Python-specific glue.

---

## 2. When to Use This Pattern

**Use this pattern when:**

- The host is a desktop app (Tauri, egui, native), a mobile app
  (iOS, Android), or a web app with `getUserMedia` access to the
  microphone.
- The host wants live voice conversations — push-to-talk or
  always-listening with a wake word.
- The host has already picked an STT engine. Local options
  (whisper.cpp, faster-whisper) need no API key; cloud options
  (Groq, OpenAI, Deepgram, Azure) trade a per-minute cost for
  better accuracy and lower CPU usage.
- The host has picked a TTS engine. See
  `docs/guides/voice-tts.md` for the ten provider options.

**Do NOT use this pattern when:**

- The host is a CLI tool — use the `CliChannel` default
  implementation (`docs/architecture.md:582-588`) and skip the
  audio layer entirely.
- The host is a server with no audio I/O — implement a custom
  `Channel` (`docs/library-docs.md:380-405`) and route voice
  traffic from a separate gateway process.
- The host wants a "voice mode" without a real microphone (text
  typed into a chat box played back via TTS). That is a TTS-only
  mode; see `docs/guides/voice-tts.md` §4 for the implementation
  shape.
- The host needs to plug a microphone into an LLM that already
  supports audio input natively (e.g. GPT-4o audio-preview). That
  is a `Provider` capability, not a host concern; see
  `docs/specs/media/vision.md` (planned) for the parallel
  pattern.

---

## 3. Architecture (What the Host Owns, What Liteclaw Owns)

| Concern | Owned by | Notes |
|---------|----------|-------|
| Microphone access (OS permission UI, device selection) | **Host** | `cpal` (desktop), `getUserMedia` (web), `AVAudioSession` (iOS), `AudioRecord` (Android) |
| Audio capture loop (sample rate, frame size, callback) | **Host** | 16 kHz mono int16 frames is the canonical shape; see `hermes-agent/tools/voice_mode.py:275-278` |
| Voice activity detection (VAD) | **Host** | RMS energy threshold (default 200 in `int16` range) plus a 3.0 s silence window — see `hermes-agent/website/docs/user-guide/features/voice-mode.md:149-156` and `hermes-agent/tools/voice_mode.py:281-282` |
| Speech-to-text (STT) | **Host** | whisper.cpp, faster-whisper, Groq Whisper, OpenAI Whisper, Deepgram, Azure, Google |
| Audio playback through the default output device | **Host** | `cpal` output stream, `ffplay`, `aplay`, `afplay` |
| Text-to-speech (TTS) | **Host** | See `docs/guides/voice-tts.md` for the provider matrix |
| Wake-word detection | **Host** | `vosk`, `whisper.cpp` keyword spotter, `porcupine`, etc. |
| Barge-in state machine | **Host** | The host listens for user speech while TTS plays; on detection, stop playback and call `runtime.cancel()` |
| Hallucination filter | **Host** | Whisper emits phantom text ("Thank you for watching") on silent audio. Filter at `hermes-agent/tools/voice_mode.py:824-872` is the reference pattern |
| **Agent loop** | **Liteclaw** | `docs/architecture.md:362-407` — the host calls `runtime.chat_session(&mut session, &stt_text)` and gets back a `ChatResponse` |
| **Provider selection** | **Liteclaw** | The host picks which `Provider` impl the runtime uses at build time |
| **Tool dispatch** | **Liteclaw** | Concurrent `join_all` per `docs/architecture.md:457-477` |
| **Memory persistence** | **Liteclaw (via the host's `Memory` impl)** | The runtime calls `store`/`recall` on the host's `Memory` |
| **Session lifecycle** | **Liteclaw** | `docs/architecture.md:336-345` — the host creates a `Session` per voice session and calls `chat_session` on it |
| **Cancellation token** | **Liteclaw + Host** | The runtime exposes a `CancellationToken` (`docs/architecture.md:326`); the host fires it on barge-in to abort the in-flight agent loop |

The boundary is the `runtime.chat_session(&mut session, &stt_text)`
call. Everything below that line is Liteclaw; everything above is the
host. The same `Runtime` and `Session` that powers a text-mode host
powers a voice-mode host — only the input adapter changes.

---

## 4. Voice Pipeline Overview

A standard voice-mode pipeline has five stages. The shape is lifted
directly from Hermes's `hermes-agent/website/docs/user-guide/features/voice-mode.md:132-143`
(adapted from Python to Rust + Liteclaw):

1. **Microphone capture.** Pull PCM frames from the input device.
   - Web: Web Audio API (`AudioContext` + `MediaStreamSource`).
   - Desktop: `cpal` crate (`cpal::InputStream` with a 16 kHz mono
     `int16` config; see `hermes-agent/tools/voice_mode.py:275-278`
     for the reference constants).
   - iOS: `AVAudioEngine` with `inputNode`.
   - Android: `android.media.AudioRecord` or `kotlinx.coroutines`
     wrappers.

2. **Voice activity detection (VAD).** Decide per-frame whether the
   user is speaking. Two reasonable choices:
   - **Energy-based VAD** (simplest): compute the RMS of each frame;
     if it exceeds a threshold (e.g. 200 in the `int16` range —
     `hermes-agent/tools/voice_mode.py:281`), the user is speaking.
     A 3.0 s continuous-silence window ends the utterance
     (`hermes-agent/tools/voice_mode.py:282`).
   - **Neural VAD** (more robust): `webrtcvad` (GMM-based, 30 ms
     frames) or `silero-vad` (small ONNX model).

3. **Speech-to-text (STT).** On utterance finalization, send the
   captured PCM to the STT engine and receive transcribed text.
   - Local: `whisper-rs` (bindings to whisper.cpp), `whisper.cpp`
     over a sidecar, or `faster-whisper` (Python sidecar).
   - Cloud: Groq Whisper (`whisper-large-v3-turbo`, free tier),
     OpenAI Whisper (`whisper-1`, paid), Deepgram, Azure Speech,
     Google STT.
   - Run a hallucination filter on the result — Whisper emits
     "Thank you for watching" on silence, "Subscribe" on white
     noise, etc. The reference list of 26 known phrases lives at
     `hermes-agent/tools/voice_mode.py:824-852`; a host should
     copy that list verbatim.

4. **Liteclaw agent call.** Call `runtime.chat_session(&mut session,
   &stt_text).await?`. The runtime runs the full agent loop —
   recall, prompt assembly, provider call, tool dispatch, memory
   store — and returns a `ChatResponse` containing the final
   `text` and a `Vec<ToolCall>`. Per `docs/architecture.md:362-407`,
   the loop enforces `max_iterations` and checks the cancellation
   token at every boundary.

5. **Text-to-speech (TTS).** Pass the response text to a TTS engine
   and play the resulting audio.
   - **Streaming TTS** (recommended): buffer text deltas into
     sentences (min 20 chars per `hermes-agent/website/docs/user-guide/features/voice-mode.md:164-164`)
     and dispatch TTS per sentence so the user hears the first
     word within ~1 s. The reference Hermes pattern is at
     `hermes-agent/website/docs/user-guide/features/voice-mode.md:160-167`.
   - **Full-response TTS** (simpler): wait for the full response,
     synthesize, play. Acceptable for short responses; bad for long.
   - Provider options: Edge TTS (free), ElevenLabs (premium),
     OpenAI TTS, NeuTTS (local), PlayHT, Polly. See
     `docs/guides/voice-tts.md` for the full matrix.

Hermes's "echo prevention" pattern
(`hermes-agent/website/docs/user-guide/features/voice-mode.md:368-369`)
applies to Discord voice channels; for a desktop host with
`cpal`-based capture, the simpler approach is to mute the input
stream while TTS plays. See §7 for the barge-in details.

---

## 5. Step-by-Step Integration

1. **Add dependencies.** The canonical Rust stack:
   ```toml
   [dependencies]
   cpal = "0.15"          # Audio capture + playback (desktop)
   webrtcvad = "0.4"      # GMM VAD, 30ms frames
   whisper-rs = "0.10"    # whisper.cpp bindings (local STT)
   # Or for cloud STT: reqwest = { version = "0.12", default-features = false, features = ["rustls-tls"] }
   # tts = "0.6"          # host-chosen TTS crate
   liteclaw = { path = "../liteclaw/crates/core" }
   liteclaw-api = { path = "../liteclaw/crates/api" }
   ```
   `cpal` brings in `alsa-lib` (Linux), `CoreAudio` (macOS), or
   `WASAPI` (Windows) transitively; install the system dev headers
   per `hermes-agent/website/docs/user-guide/features/voice-mode.md:71-80`.

2. **Build the Liteclaw Runtime.** One `Runtime` per voice session,
   with the host's chosen `Provider` and `Tool` set. Cancellation
   is wired to the host's barge-in state machine.
   ```rust,ignore
   let runtime = liteclaw::Runtime::builder()
       .provider(openai_compatible_provider)
       .tool(Arc::new(EchoTool))
       .tool(Arc::new(ShellTool::new(security.clone())))
       .memory(Arc::new(InMemoryBackend::new()))
       .system_prompt("You are a helpful voice assistant.")
       .max_iterations(15)
       .build()?;
   let mut session = runtime.new_session();
   ```

3. **Set up the audio capture loop.** `cpal::Stream` reads from the
   default input device. The reference constants in
   `hermes-agent/tools/voice_mode.py:275-278` are 16 kHz mono
   `int16` — that is whisper's native rate and avoids a resampler.
   Frames should be 30 ms (480 samples at 16 kHz) to match
   `webrtcvad`'s frame size.

4. **Set up VAD.** Per-frame, decide if the user is speaking. When
   VAD detects a pause > 500 ms after a confirmed-speech frame,
   finalize the utterance. The two-stage algorithm in
   `hermes-agent/website/docs/user-guide/features/voice-mode.md:151-156`
   is a good default: wait for RMS > 200 for 0.3 s (tolerating
   brief dips between syllables), then end after 3.0 s of
   continuous silence.

5. **Run STT on the finalized utterance.** Send the captured PCM
   to whisper.cpp / cloud STT and receive the transcribed text:
   ```rust,ignore
   let audio_f32 = whisper_rs::convert_integer_to_float_audio(&pcm_i16);
   let mut state = ctx.create_state()?;
   state.full(params, &audio_f32)?;
   let num_segments = state.full_n_segments()?;
   let transcript: String = (0..num_segments)
       .map(|i| state.full_get_segment_text(i).unwrap_or_default())
       .collect::<Vec<_>>()
       .join(" ");
   ```
   Run the hallucination filter (`hermes-agent/tools/voice_mode.py:824-852`)
   on the result before passing to Liteclaw.

6. **Call the Liteclaw agent.** The full agent loop runs in one
   call:
   ```rust,ignore
   let response = runtime
       .chat_session(&mut session, &transcript)
       .await
       .map_err(|e| anyhow::anyhow!("chat_session failed: {e}"))?;
   let reply_text = response.text;
   ```
   Per `docs/architecture.md:308-310`, the same `Session`
   accumulates history across turns — voice mode gets the same
   multi-turn behavior as text mode.

7. **Run TTS on the response.** See `docs/guides/voice-tts.md` for
   the ten-provider matrix. For streaming TTS, wrap the
   `runtime.stream_chat_session()` call (per
   `docs/architecture.md:175-186`) so each `TextDelta` event
   dispatches TTS as it arrives. The host-side buffer should
   hold the text until a sentence boundary (`.`, `!`, `?`, or
   the 20-char minimum per
   `hermes-agent/website/docs/user-guide/features/voice-mode.md:164-164`).

8. **Play the TTS audio.** `cpal::OutputStream` writes the TTS
   audio to the default output device. For non-WAV formats (MP3,
   Opus), decode to PCM first with `symphonia` or `ffmpeg`.

9. **Handle interruption.** If the user starts speaking during
   TTS playback, the VAD will detect it. The host must:
   (a) stop the playback stream immediately,
   (b) call `runtime.cancel()` to abort the in-flight agent loop
       if one is still running (per `docs/architecture.md:347-358`),
   (c) flush any partial STT buffer, and
   (d) start a new capture cycle for the user's interruption.

10. **Handle barge-in.** Barge-in is the user interrupting the
    agent's TTS. The classic Hermes pattern is to pause the input
    listener while TTS plays
    (`hermes-agent/website/docs/user-guide/features/voice-mode.md:368-369`),
    but that prevents natural interruption. The Liteclaw-friendly
    approach is to keep the input listener active and use VAD to
    detect the interruption; on detection, cancel the in-flight
    agent loop and start a new turn with the user's STT text.

11. **Handle errors.** Three fallback paths:
    - STT failure → log via `tracing::warn!` (per
      `docs/code-standards.md:201-206`) and fall back to text
      input (open a stdin reader for the rest of the session).
    - TTS failure → display the response text on the host's UI
      (terminal, webview, Tauri window) without playing audio.
    - Liteclaw error (provider rate-limit, tool failure) → play a
      "sorry, I had trouble with that" TTS prompt and continue
      the session. `chat_session` returns `Result<ChatResponse,
      anyhow::Error>`; the host decides whether to surface or
      swallow per `docs/code-standards.md:191-206` (errors are
      logged, not swallowed).

---

## 6. Full Working Example

A complete `main.rs` for a Liteclaw-backed voice-mode CLI on desktop.
Uses `cpal` for audio I/O, `webrtcvad` for VAD, `whisper-rs` for
local STT, and a `tts` crate for synthesis. The example is
intentionally copy-pasteable modulo the `Runtime` configuration
(provider URL, model, API key).

```rust,ignore
//! Voice mode — desktop host integration with Liteclaw.
//!
//! Build with: cargo run --example voice_mode
//!
//! Pipeline: cpal (mic capture) → webrtcvad (VAD) → whisper-rs (STT)
//!           → runtime.chat_session (Liteclaw) → tts (synth) → cpal (playback)

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, StreamConfig};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use webrtcvad::{Vad, VadMode};

use liteclaw::Runtime;
use liteclaw_api::OpenAiCompatibleProvider;

// ------------------------------------------------------------------
// VAD wrapper
// ------------------------------------------------------------------

const SAMPLE_RATE_HZ: u32 = 16_000;
const FRAME_DURATION_MS: u32 = 30;
const FRAME_SAMPLES: usize = (SAMPLE_RATE_HZ as usize * FRAME_DURATION_MS as usize) / 1_000;
const SILENCE_FRAMES_TO_END: usize = 33; // 33 * 30ms = ~1s of silence

struct VoiceActivityDetector {
    vad: Vad,
    speech_frames: usize,
    silence_frames: usize,
    in_utterance: bool,
}

impl VoiceActivityDetector {
    fn new() -> Result<Self> {
        let mut vad = Vad::new();
        vad.set_mode(VadMode::Aggressive);
        Ok(Self {
            vad,
            speech_frames: 0,
            silence_frames: 0,
            in_utterance: false,
        })
    }

    /// Feed one 30ms frame. Returns Some(()) on utterance end, None otherwise.
    fn feed_frame(&mut self, frame: &[i16]) -> Result<Option<()>> {
        let is_speech = self.vad.is_voice_segment(frame)
            .context("webrtcvad failed")?;

        if is_speech {
            self.speech_frames += 1;
            self.silence_frames = 0;
            if self.speech_frames >= 3 { // ~90ms confirmation
                self.in_utterance = true;
            }
        } else if self.in_utterance {
            self.silence_frames += 1;
            if self.silence_frames >= SILENCE_FRAMES_TO_END {
                self.in_utterance = false;
                self.speech_frames = 0;
                self.silence_frames = 0;
                return Ok(Some(()));
            }
        } else {
            self.speech_frames = 0;
        }
        Ok(None)
    }
}

// ------------------------------------------------------------------
// STT wrapper
// ------------------------------------------------------------------

struct SttEngine {
    ctx: Arc<whisper_rs::WhisperContext>,
}

impl SttEngine {
    fn new(model_path: &str) -> Result<Self> {
        // whisper-rs WhisperContext::new returns Result with init params.
        let ctx = whisper_rs::WhisperContext::new(&model_path)
            .context("failed to load whisper model")?;
        Ok(Self { ctx: Arc::new(ctx) })
    }

    fn transcribe(&self, pcm: &[i16]) -> Result<String> {
        // Convert int16 PCM → f32 in [-1.0, 1.0] (whisper's native input).
        let audio_f32: Vec<f32> = pcm.iter()
            .map(|s| *s as f32 / i16::MAX as f32)
            .collect();

        let mut state = self.ctx.create_state()
            .context("failed to create whisper state")?;
        let mut params = whisper_rs::FullParams::new(
            whisper_rs::SamplingStrategy::Greedy { best_of: 1 },
        );
        params.set_language(Some("en"));
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);

        state.full(params, &audio_f32)
            .context("whisper inference failed")?;

        let n = state.full_n_segments().context("full_n_segments failed")?;
        let mut text = String::new();
        for i in 0..n {
            if let Some(seg) = state.full_get_segment_text(i) {
                text.push_str(&seg);
                text.push(' ');
            }
        }
        Ok(text.trim().to_string())
    }
}

// ------------------------------------------------------------------
// TTS wrapper (host picks the engine — this example uses the `tts` crate)
// ------------------------------------------------------------------

trait TextToSpeech: Send + Sync {
    fn speak(&self, text: &str) -> Result<Vec<i16>>;
    fn stop(&self);
}

struct EdgeTts {
    inner: Mutex<Option<tts::Tts>>,
}

impl EdgeTts {
    fn new() -> Result<Self> {
        // Host chooses the TTS engine. The `tts` crate wraps native engines
        // (SAPI on Windows, NSSpeechSynthesizer on macOS, espeak on Linux).
        // For Edge TTS or ElevenLabs, swap this for an HTTP client.
        let engine = tts::Tts::default().context("tts init failed")?;
        Ok(Self { inner: Mutex::new(Some(engine)) })
    }
}

impl TextToSpeech for EdgeTts {
    fn speak(&self, text: &str) -> Result<Vec<i16>> {
        let mut guard = self.inner.lock().unwrap();
        let engine = guard.as_mut().context("TTS engine already stopped")?;
        // The `tts` crate's `speak` writes directly to the default device.
        // For sample-by-sample capture, use `speak_into_buffer` instead.
        engine.speak(text).context("tts speak failed")?;
        Ok(Vec::new()) // Returned audio is played by the engine itself.
    }
    fn stop(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(engine) = guard.as_mut() {
                let _ = engine.stop();
            }
        }
    }
}

// ------------------------------------------------------------------
// Audio I/O
// ------------------------------------------------------------------

fn build_input_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    frame_tx: mpsc::Sender<Vec<i16>>,
) -> Result<cpal::Stream> {
    let err_fn = |err| tracing::error!(error = %err, "cpal input stream error");
    let stream = device.build_input_stream(
        config,
        move |data: &[i16], _: &cpal::InputCallbackInfo| {
            // Push fixed-size 30ms frames downstream.
            for chunk in data.chunks_exact(FRAME_SAMPLES) {
                if frame_tx.try_send(chunk.to_vec()).is_err() {
                    // Slow consumer — drop frame. Don't block the audio thread.
                }
            }
        },
        err_fn,
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

// ------------------------------------------------------------------
// Main loop
// ------------------------------------------------------------------

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<()> {
    // tracing init — the host picks the subscriber.
    tracing_subscriber::fmt::init();

    // Build the Liteclaw runtime (host picks the provider).
    let provider = OpenAiCompatibleProvider::new(
        std::env::var("OPENAI_API_KEY")?,
        "https://api.openai.com/v1".to_string(),
        "gpt-4o-mini".to_string(),
    );
    let runtime = Arc::new(
        Runtime::builder()
            .provider(Box::new(provider))
            .memory(Arc::new(liteclaw::InMemoryBackend::new()))
            .system_prompt("You are a helpful voice assistant. Keep replies under 30 words.")
            .max_iterations(10)
            .build()?,
    );

    // Set up the audio capture side.
    let host = cpal::default_host();
    let input_device = host.default_input_device().context("no input device")?;
    let input_config = StreamConfig {
        channels: 1,
        sample_rate: cpal::SampleRate(SAMPLE_RATE_HZ),
        buffer_size: cpal::BufferSize::Fixed(FRAME_SAMPLES as u32),
    };
    let (frame_tx, mut frame_rx) = mpsc::channel::<Vec<i16>>(64);
    let input_stream = build_input_stream(&input_device, &input_config, frame_tx)?;
    std::mem::forget(input_stream); // keep the stream alive for the session

    // STT + TTS.
    let stt = Arc::new(SttEngine::new("ggml-base.en.bin")?);
    let tts: Arc<dyn TextToSpeech> = Arc::new(EdgeTts::new()?);

    // Per-session cancellation token (host fires it on Ctrl+C or barge-in).
    let cancel = CancellationToken::new();
    let mut session = runtime.new_session();

    // Spawn the frame consumer: accumulate frames, run VAD, finalize
    // utterances, call STT, call chat_session, call TTS.
    let runtime_for_loop = runtime.clone();
    let tts_for_loop = tts.clone();
    let cancel_for_loop = cancel.clone();
    tokio::spawn(async move {
        let mut vad = VoiceActivityDetector::new()
            .expect("vad init");
        let mut utterance: Vec<i16> = Vec::new();

        while let Some(frame) = frame_rx.recv().await {
            if cancel_for_loop.is_cancelled() { break; }

            match vad.feed_frame(&frame) {
                Ok(Some(())) => {
                    // Utterance finalized — run STT.
                    let stt_clone = stt.clone();
                    let transcript = match stt_clone.transcribe(&utterance) {
                        Ok(t) if !t.is_empty() => t,
                        Ok(_) => continue,  // hallucination or silence
                        Err(e) => {
                            tracing::warn!(error = %e, "stt failed");
                            continue;
                        }
                    };
                    utterance.clear();

                    // Barge-in: stop any in-flight TTS, cancel any in-flight loop.
                    tts_for_loop.stop();
                    cancel_for_loop.cancel();

                    // New cancellation token for this turn.
                    let turn_cancel = CancellationToken::new();
                    // (host swaps cancel_for_loop with turn_cancel in a real app)

                    // Call the Liteclaw agent.
                    let response = match runtime_for_loop
                        .chat_session(&mut session, &transcript)
                        .await
                    {
                        Ok(r) => r,
                        Err(e) => {
                            tracing::warn!(error = %e, "chat_session failed");
                            continue;
                        }
                    };

                    // Speak the response. Host can implement streaming TTS by
                    // calling runtime.stream_chat_session() instead.
                    if let Err(e) = tts_for_loop.speak(&response.text) {
                        tracing::warn!(error = %e, "tts failed");
                    }
                }
                Ok(None) => {
                    utterance.extend_from_slice(&frame);
                }
                Err(e) => {
                    tracing::warn!(error = %e, "vad failed");
                }
            }
        }
    });

    // Park on Ctrl+C.
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("Ctrl+C received, shutting down");
            cancel.cancel();
        }
    }
    Ok(())
}
```

The example above is intentionally terse — it is the **shape**, not a
production-ready voice assistant. Real hosts will add: noise gating
on the input stream, a wake-word spotter (so the agent is not always
listening), a proper barge-in state machine (mute the input stream
for 200 ms after the agent starts speaking, then re-enable), and a
hallucination filter on the STT result (see
`hermes-agent/tools/voice_mode.py:861-872` for the 26-phrase
reference list).

---

## 7. Edge Cases and Pitfalls

1. **Microphone permission denied.** The OS will surface a system
   permission dialog (web `getUserMedia`, macOS `TCC`, iOS
   `NSMicrophoneUsageDescription`, Android `RECORD_AUDIO`). If the
   user denies, the host should fall back to text input — open a
   stdin reader and call `chat_session` with typed text. Per
   `hermes-agent/website/docs/user-guide/features/voice-mode.md:481-490`,
   the fallback path is well-trodden in Hermes.

2. **STT accuracy.** Out-of-the-box Whisper `base.en` misses
   domain-specific vocabulary (project names, jargon). Two fixes:
   (a) use a larger model (`small.en`, `medium.en`); (b) pass a
   `prompt` parameter with vocabulary hints to whisper
   (`params.set_initial_prompt("Liteclaw, Liteclaw Agent, ...")`).
   Cloud STT (Deepgram, Azure) gives better accuracy on noisy
   audio but costs money per minute.

3. **TTS latency.** Full-response TTS forces the user to wait for
   the longest sentence in the response. Use streaming TTS —
   buffer `TextDelta` events from `runtime.stream_chat_session()`
   until a sentence boundary (`.`, `!`, `?`, or 20 chars per
   `hermes-agent/website/docs/user-guide/features/voice-mode.md:164-164`),
   then dispatch TTS per sentence. Hermes's streaming-TTS
   reference is at
   `hermes-agent/website/docs/user-guide/features/voice-mode.md:160-167`.

4. **VAD over-triggering.** Energy-based VAD with a low RMS
   threshold (e.g. 100) cuts in on background noise — fans,
   traffic, keyboard clicks. Raise the threshold to 200+
   (`hermes-agent/tools/voice_mode.py:281`) or switch to
   `webrtcvad` mode 3 (Aggressive) for noise robustness. The
   trade-off is fewer false positives but slower turn
   finalization.

5. **Background noise.** Apply a noise gate before VAD (a simple
   high-pass filter at 100 Hz kills most HVAC rumble) or use a
   directional microphone. Hermes's "No audio device found"
   troubleshooting section
   (`hermes-agent/website/docs/user-guide/features/voice-mode.md:481-490`)
   covers the OS-level failure modes; a noisy-room failure is a
   host-UX concern, not a kernel one.

6. **Language detection.** Whisper auto-detects language per
   segment. For a multilingual host, call
   `state.full_lang_detect(...)` and switch TTS voice
   accordingly. For a single-language host, lock
   `params.set_language(Some("en"))` to skip detection overhead.
   Edge TTS supports 74 languages
   (`hermes-agent/website/docs/user-guide/features/voice-mode.md:411-412`),
   so the TTS side is rarely the bottleneck.

7. **Interruption handling (barge-in).** The hardest part of voice
   mode. State machine:
   - **Idle** → VAD detects speech → **Listening**.
   - **Listening** → utterance ends → STT → **Thinking**.
   - **Thinking** → `chat_session` returns → TTS → **Speaking**.
   - **Speaking** → VAD detects new speech → **Barge-in**: stop
     TTS, cancel agent loop (per `docs/architecture.md:326` and
     `docs/architecture.md:347-358`), start new **Listening**
     cycle with the user's STT text.
   - On any state → Ctrl+C or shutdown signal → **Exit**.

   Per `docs/code-standards.md:445-449` (cancel is a
   `CancellationToken` check at every agent-loop boundary), the
   agent loop respects cancellation between tool calls and before
   provider calls, so a `runtime.cancel()` from the host
   interrupts the loop without leaving the model or memory in a
   bad state.

8. **Latency budget.** Target < 1 s end-to-end for the first
   sentence of TTS playback. Break the budget down:
   - VAD finalization: ~1 s of silence = 1 s.
   - STT (local whisper.cpp `base.en`): ~0.3 s for a 5 s
     utterance.
   - First LLM token (provider latency): ~0.3–1 s.
   - First TTS sentence synthesis: ~0.3–1 s.
   Total: 2–3 s for the first audio byte after the user stops
   speaking. Streaming TTS (sentence-by-sentence, see §5 step 7)
   is the only way to hit < 1 s for short replies. Per
   `hermes-agent/website/docs/user-guide/features/voice-mode.md:160-167`,
   Hermes's streaming pattern is the reference.

---

## 8. Liteclaw Adaptation

What changes when a host adopts voice mode with Liteclaw:

- **No new trait is added to `liteclaw-api`.** The kernel does not
  declare a `VoiceProvider`, `VadEngine`, or `TtsEngine` trait —
  per `docs/decisions/ADR-08-MediaOutOfScope.md:46-65`, those
  concerns are host-side. The kernel's `Provider`, `Channel`,
  `Tool`, and `Memory` traits are unchanged.
- **The host plugs voice into the existing `chat_session` boundary.**
  Voice input becomes a `&str` passed to `chat_session` — exactly
  the same call as text input. The agent loop, the provider
  dispatch, the tool execution, the memory recall, and the
  cancellation token are reused unchanged.
- **The host can swap STT engines without touching Liteclaw.**
  Switching from local whisper.cpp to Groq Whisper is a one-line
  change in the `SttEngine` struct (swap `transcribe` for an
  HTTP call to `https://api.groq.com/openai/v1/audio/transcriptions`).
  The agent loop does not know which STT engine produced the
  transcript.
- **The host can swap TTS engines without touching Liteclaw.**
  Switching from Edge TTS to ElevenLabs changes the `TextToSpeech`
  trait impl. The agent loop does not know which TTS engine
  produced the audio. See `docs/guides/voice-tts.md` for the
  full provider swap matrix.
- **The host can add custom wake-word detection without touching
  Liteclaw.** A wake-word spotter (Porcupine, Vosk, or a
  whisper.cpp keyword model) gates the `while let Some(frame)`
  loop in §6. When the wake word fires, the loop starts feeding
  VAD; otherwise, frames are discarded. The runtime and session
  are not touched.
- **The host can support multi-speaker voice with speaker
  diarization** by feeding per-speaker audio to a diarization
  pipeline (e.g. `pyannote.audio` sidecar) and dispatching
  `chat_session` per speaker. Per-session state lives in
  separate `Session` instances — one per speaker.
- **The runtime's `CancellationToken` is the host's barge-in
  handle.** When the user interrupts TTS, the host calls
  `runtime.cancel()` (per `docs/architecture.md:326` and
  `docs/architecture.md:347-358`). The agent loop checks
  `cancel_token.is_cancelled()` at every iteration boundary and
  before every provider call, so a single call from the host
  cleanly aborts the in-flight loop. The runtime makes one final
  toolless LLM call for a summary, but the host can choose to
  discard the summary on barge-in and start a fresh turn.
- **The kernel does not own audio dependencies.** A host that
  does not want voice never compiles `cpal`, `webrtcvad`, or
  `whisper-rs`. The `liteclaw-api` crate has zero audio deps
  (per `docs/architecture.md:113-114`); the `liteclaw` core
  crate's only audio-related concern is `tracing` events for
  observability (per `docs/architecture.md:736-750`).

---

## 9. Cross-References

- **Guide**: `docs/guides/voice-tts.md` — TTS provider matrix
  (Edge TTS, ElevenLabs, OpenAI TTS, NeuTTS, PlayHT, Polly,
  Google TTS, Azure Speech, Coqui, Mimic), with example
  integrations for each.
- **Spec**: `docs/architecture.md` §1 (Design Philosophy —
  "library, not platform", the principle that drives voice
  being a host concern), §3 (Kernel ABI — `Provider`,
  `Channel`, `Tool`, `Memory` traits), §4.2 (Agent Loop —
  `chat_session` is the integration boundary; cancellation is
  checked at every iteration).
- **Spec**: `docs/library-docs.md` §3 (Runtime builder, Session
  lifecycle, `chat_session` usage examples).
- **ADR**: `docs/decisions/ADR-08-MediaOutOfScope.md` — the
  architectural decision that voice (along with browser
  automation, image generation, and TTS) lives in
  `docs/guides/`, not in `docs/specs/`, and the kernel defines
  no media traits.
- **Standard**: `docs/code-standards.md` §1 (Type Safety — no
  `unwrap()` in production paths, all public APIs return
  `Result`), §2 (Error Handling — `anyhow::Result<T>` as the
  default surface; tool execution failures are not panics;
  errors are logged, not swallowed), §5 (Documentation
  Standards — inline `file:line` citations).
- **Source**: `hermes-agent/website/docs/user-guide/features/voice-mode.md`
  — the source-of-truth reference for the five-stage pipeline
  shape, the silence-detection algorithm, the streaming-TTS
  pattern, and the hallucination filter.
- **Source**: `hermes-agent/tools/voice_mode.py` — the
  reference Hermes Python implementation of push-to-talk audio
  capture (`AudioRecorder` at `:463-810`), silence detection
  (`:552-631`), hallucination filtering (`:824-872`), and audio
  playback (`:1043-1118`). Rust hosts port the constants and
  algorithms; the design is language-agnostic.

---

## 10. Open Questions

1. **Should the host auto-mute the mic while the agent is
   speaking?** The Hermes Discord pattern
   (`hermes-agent/website/docs/user-guide/features/voice-mode.md:368-369`)
   is to pause the listener while TTS plays. The Rust-friendly
   alternative is to keep the listener active and let VAD
   trigger barge-in (cleaner interruption UX, but the host
   needs careful state management to avoid feedback loops
   where the agent's own TTS triggers the VAD). **Open** —
   depends on the host's hardware (headphones vs speakers) and
   microphone directionality.

2. **Should the host support multi-party voice (multiple
   speakers)?** Speaker diarization (who said what) requires an
   extra pipeline (e.g. `pyannote.audio` sidecar). For
   group-meeting hosts, the diarization adds 100–500 ms of
   latency and 200+ MB of model size. For single-user voice
   assistants, diarization is unnecessary. **Open** — likely
   "yes, with a sidecar" for group hosts and "no" for personal
   assistants.

3. **Should the host support voice cloning (TTS with the user's
   own voice)?** ElevenLabs and PlayHT offer voice cloning as a
   paid feature. The Liteclaw kernel has no opinion; the host
   pays for the API and passes the cloned voice ID to its TTS
   impl. **Open** — provider-level, out of scope for the
   kernel.

4. **Should the host cache TTS audio for repeated phrases?** For
   short, repeated phrases ("Sorry, I didn't catch that",
   "One moment please"), pre-rendered TTS audio saves the
   synthesis cost. The host owns the cache (file system, Redis,
   in-memory LRU). **Open** — host's responsibility; no kernel
   involvement.

5. **Should the host expose a "voice mode toggle" that pauses
   the mic and switches to text?** The Hermes CLI has a `/voice`
   slash command
   (`hermes-agent/website/docs/user-guide/features/voice-mode.md:122-130`).
   For a desktop host, a system tray icon or a global hotkey
   (e.g. `Ctrl+Shift+V` to toggle) gives the same UX. **Open**
   — host's UI; the runtime and session are unchanged
   regardless of input modality.
