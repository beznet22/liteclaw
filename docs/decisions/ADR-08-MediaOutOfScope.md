# ADR-08: Media Features Out of Kernel Scope

## Status

Accepted, 2026-06-12.

## Context

Hermes advertises four media features:

- **Voice Mode** — push-to-talk microphone input + TTS playback.
  `hermes-agent/website/docs/user-guide/features/voice-mode.md`.
- **Browser Automation** — a supervisor/Playwright/Chromium-based
  browser tool. `hermes-agent/website/docs/user-guide/features/browser.md`.
- **Image Generation** — image-gen providers with model selection
  and cost tracking. `hermes-agent/website/docs/user-guide/features/image-generation.md`.
- **Voice & TTS** — text-to-speech synthesis with provider
  selection. `hermes-agent/website/docs/user-guide/features/tts.md`.

All four are platform concerns:

- Voice Mode requires microphone access (browser `getUserMedia`,
  native `cpal` / `AVAudioSession`, OS-level permission UI).
- Browser Automation requires a browser framework
  (Playwright, Chromium, headless-shell, stealth patches).
- Image Generation requires an image-gen API (DALL-E, Stability,
  Midjourney, local Stable Diffusion).
- Voice & TTS requires a TTS engine (ElevenLabs, OpenAI TTS,
  `neutts`, browser `SpeechSynthesis`).

A fifth media feature — **Vision** — is qualitatively different.
Vision is a `Provider` capability, surfaced via
`ProviderCapabilities.vision` and consumed by the agent loop as
"this model can analyze an image you pass it". It does not
require any platform integration beyond what the `Provider` trait
already supplies.

Per `docs/project-overview.md` §7, "host-specific concerns land in
`docs/guides/`, never in `docs/specs/`". And per
`docs/architecture.md` §1, "Liteclaw is a library, not a
platform". The question: where do the four media features live
in the Liteclaw docs tree?

## Decision

Voice Mode, Browser Automation, Image Generation, and Voice & TTS
are all **host concerns**. They land in `docs/guides/` as
host-integration patterns:

- `docs/guides/voice-mode.md` — host integration pattern for
  push-to-talk microphone + TTS playback.
- `docs/guides/browser-automation.md` — host integration pattern
  for a browser framework (with example adapters for Playwright
  and `headless-chrome`).
- `docs/guides/image-generation.md` — host integration pattern
  for an image-gen provider (with example adapters for the
  common APIs).
- `docs/guides/tts.md` — host integration pattern for a TTS
  provider (with example adapters for the common engines).

The kernel defines **no media traits**. There is no
`MediaProvider`, no `BrowserEngine`, no `TtsEngine` trait in
`liteclaw-api`. Hosts provide whichever subset they want by
implementing the `Tool` trait and registering the media tool with
the kernel (e.g. `host.register_tool(Arc::new(MyTtsTool::new()))`).

**Vision is the exception.** It lands in `docs/specs/media/vision.md`
as an in-kernel spec, because vision is a `Provider` capability
flag (`ProviderCapabilities.vision`, defined in
`docs/architecture.md` §3.1). The kernel does not implement
vision; it just declares the capability so the agent loop can
attach images to messages when the provider supports it.

## Rationale

- **Liteclaw is a library, not a platform.** Per
  `docs/architecture.md` §1, the kernel does not ship a media
  stack. Each media feature requires a different runtime
  dependency (microphone library, browser framework, TTS engine)
  that not every host wants or can satisfy. Putting the features
  in `docs/guides/` documents the integration pattern without
  forcing the dependency.
- **Media I/O is a host concern.** Microphone access is gated by
  OS permissions and varies by deployment target (browser, native
  desktop, mobile, server-side). Browser automation requires
  shipping a browser binary, which is a 300+ MB dependency most
  hosts will not want to bundle. Image-gen APIs are user-billed
  per request. TTS engines are paid services or heavy local
  models. None of these are kernel concerns.
- **Hosts choose their media stack; Liteclaw does not impose
  one.** A CLI host might want `cpal` for voice and a headless
  Chromium for browser automation. A web host might want
  `getUserMedia` and Playwright's WASM build. A mobile host
  might want `AVAudioSession` and an in-app `WKWebView`. Forcing
  any one of these in the kernel excludes the other two.
- **Vision is special because it is a `Provider` capability, not
  a separate feature.** The provider already has a model that
  accepts image inputs; the kernel just needs to know which
  providers support that. `ProviderCapabilities.vision` is the
  smallest possible kernel surface for vision. The agent loop
  reads the capability and decides whether to attach images to
  outgoing messages.

## Alternatives Considered

| Alternative | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **Add media traits to `liteclaw-api`** (`MediaProvider`, `BrowserEngine`, `TtsEngine`) | One canonical media contract. Hosts that want a media feature get a ready-made interface. | Forces a media stack on every host. A host that doesn't want browser automation still has to compile the trait and its vtable. Adds 4 traits to the kernel ABI for features most hosts will not use. Locks the trait shape before any real host has implemented it. | Rejected. |
| **Skip media entirely — no docs, no traits, no guides** | Smallest kernel. | The four media features are real Hermes features users expect. Skipping them entirely makes Liteclaw look like it has no answer to the most common "can it do X?" question. The guides can be terse; the silence is worse. | Rejected. |
| **Document only Vision in `docs/specs/` and skip the other four entirely** | Kernel stays narrow. | Leaves Voice Mode, Browser, Image Gen, and TTS undocumented. Hosts that want to implement them have no integration pattern to follow. | Rejected. |
| **Document media in `docs/specs/` as if they were kernel features** | Discoverable via the spec tree. | Violates `docs/project-overview.md` §7 ("host-specific concerns land in `docs/guides/`, never in `docs/specs/`"). Implies the kernel has opinions about media, which it should not. | Rejected. |

## Consequences

| Enables | Forecloses |
| --- | --- |
| Clean library/host separation: the kernel has no media opinions, and every host picks its own media stack. | Hosts that want a batteries-included media experience must assemble the stack themselves (or pull a community recipe like `liteclaw-voice-stack` or `liteclaw-browser-recipes`). |
| `docs/guides/` is the single place to look for host media patterns. A host author can scan four docs to see the integration shape. | The four guides have to be maintained alongside the kernel. Drift is possible (the guide references a specific adapter that the host no longer ships). |
| Vision is preserved as a kernel-level capability flag, so models that support image inputs work without any media infrastructure. | Hosts that want voice or TTS but not vision get no kernel help — they have to implement the integration via the `Tool` trait. |
| Kernel ABI stays small. `liteclaw-api` does not grow media-related traits. | — |

## Citations

- `hermes-agent/website/docs/user-guide/features/voice-mode.md` —
  the Hermes Voice Mode user-facing spec.
- `hermes-agent/website/docs/user-guide/features/browser.md` — the
  Hermes Browser Automation user-facing spec.
- `hermes-agent/website/docs/user-guide/features/image-generation.md` —
  the Hermes Image Generation user-facing spec.
- `hermes-agent/website/docs/user-guide/features/tts.md` — the
  Hermes Voice & TTS user-facing spec.
- `docs/architecture.md` §1 — "library, not platform", the core
  principle that drives this decision.
- `docs/architecture.md` §3.1 — `ProviderCapabilities` (the
  capability-flag surface where `vision` lives).
- `docs/project-overview.md` §7 — the rule that host concerns land
  in `docs/guides/`, never in `docs/specs/`.
- `docs/specs/media/vision.md` — the in-kernel vision spec
  (planned; the exception that proves the rule).
