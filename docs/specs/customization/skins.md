# Customization / Skins

> **Spec status:** defer stub. Skins & themes are explicitly **out of scope**
> for the Liteclaw kernel. This document records the deferral so future
> contributors do not re-litigate it. The deferral mirrors the pattern set
> by `docs/decisions/ADR-08-MediaOutOfScope.md`.

## 1. Purpose

In Hermes Agent, **skins** are a CLI presentation feature that controls
the visual appearance of the interactive client: banner colors, spinner
faces and verbs, response-box labels, branding text, and the tool
activity prefix
(`hermes-agent/website/docs/user-guide/features/skins.md:7-14`). The
implementation lives in `KawaiiSpinner` and helpers in
`hermes-agent/agent/display.py:556-787`; the data-driven registry and
built-in skins (`default`, `ares`, `mono`, `slate`, `daylight`,
`warm-lightmode`, `poseidon`, `sisyphus`, `charizard`) are documented at
`hermes-agent/website/docs/user-guide/features/skins.md:32-43`.

Hermes splits **personality** (the agent's tone) from **skin** (the
CLI's appearance)
(`hermes-agent/website/docs/user-guide/features/skins.md:11-14`).
Liteclaw follows the same split: personality lives in the kernel via
`system_prompt` (`docs/architecture.md:296-301`); skins do not.

## 2. Source of Truth

- `hermes-agent/website/docs/user-guide/features/skins.md:7-14` —
  what skins are in Hermes; `:32-43` — the built-in skin set.
- `hermes-agent/agent/display.py:30-78` — `_diff_ansi()` skin-aware
  resolver; `:556-787` — `KawaiiSpinner` and display helpers.
- `docs/architecture.md:7-23` — Design Philosophy, Principle 1
  (Embeddable); `:9-13` — "library, not platform"; `:286-301` —
  `system_prompt` builder; `:582-588` — `CliChannel` default.
- `docs/code-standards.md:18-49` — type-safety; `:115-141` —
  object-safety.
- `docs/decisions/ADR-08-MediaOutOfScope.md:74-89` — analogous
  deferral rationale for media features.
- `crates/api/src/hooks.rs:1-55` — kernel hook surface (event
  source for host-side theming).

## 3. Why Skins Are Not in the Liteclaw Kernel

- **Liteclaw is a library, not a UI.** Per
  `docs/architecture.md:9-13`, the host owns the user interface. The
  kernel ABI defines traits for behavior (`Provider`, `Channel`,
  `Tool`, `Memory`) and leaves presentation to the embedder.
- **Skins are pure presentation.** Banner borders, ANSI escapes,
  spinner widgets, and response-box labels are output-formatting
  concerns — the host's responsibility by the same reasoning that
  ADR-08 keeps voice, browser, image-gen, and TTS out of the kernel
  (`docs/decisions/ADR-08-MediaOutOfScope.md:74-89`).
- **`CliChannel` is intentionally minimal.** The default impl is
  `println!`-based and line-buffered
  (`docs/architecture.md:582-588`). It owns no skin, widget set, or
  color palette; the host can replace it or layer ANSI escapes on
  top via a wrapper (the pattern in
  `hermes-agent/agent/display.py:30-78`).
- **UI primitives are platform-specific.** A Tauri/WASM host has CSS
  variables; a CLI host has ANSI escapes; a mobile host has platform
  stylesheets; a server host has no UI. A library cannot impose one
  theme across all four (`docs/architecture.md:7-23` Principle 1).
- **Personality and appearance are separate.** Agent tone is
  configured through `system_prompt`
  (`docs/architecture.md:296-301`). Agent appearance is a host
  concern. The Hermes split
  (`hermes-agent/website/docs/user-guide/features/skins.md:11-14`)
  carries over: kernel owns the words, host owns the pixels.

## 4. What Hosts Should Do

- **CLI hosts.** The default `CliChannel`
  (`docs/architecture.md:582-588`) is unstyled. The host can
  (a) replace it with a themed `Channel` impl emitting Rich-style
  markup or ANSI escapes, or (b) layer theming on top by wrapping
  the `Channel` and rewriting its output stream.
- **Web/desktop hosts.** Theming belongs at the host's UI layer:
  CSS variables, theme tokens, dark/light mode. Liteclaw's
  `WebhookChannel` (`docs/architecture.md:621-628`) returns JSON;
  the host frontend applies the skin.
- **Server hosts with no UI.** No theming is needed; the `Channel`
  impl may ignore presentation entirely.
- **Per-event-type theming.** Hosts can subscribe to the kernel's
  hook events (`crates/api/src/hooks.rs:1-55`) and apply formatting
  per event type. The hook trait is object-safe
  (`docs/code-standards.md:115-141`) and emits primitives the host
  formats as it wishes.
- **Branding text.** Agent name, tagline, and welcome message are
  the host's choice. The kernel has no `branding` field; if the
  host wants the agent to know its own name, it is conveyed via
  `system_prompt` (`docs/architecture.md:296-301`).

## 5. Liteclaw Adaptation

Per `docs/architecture.md:7-23` Principle 1, Liteclaw is
**embeddable: no global state, no mandatory async runtime, no CLI
assumptions**. A skin engine is a global, CLI-assuming subsystem: it
owns a cached active skin (`hermes-agent/agent/display.py:30-47`),
reads config at startup, and its primitives (ANSI escapes, spinner
widgets, banner markup) make sense only for interactive terminals.
Adding it to the kernel would violate Principle 1 directly and force
the trait shape on hosts with no notion of "skin" (servers, web APIs,
embedded firmware). The deferral matches ADR-08's media deferral
(`docs/decisions/ADR-08-MediaOutOfScope.md:74-89`): the kernel
declares no opinion, the host picks the primitives.

## 6. Cross-References

- `docs/architecture.md:7-23` — Design Philosophy, Principle 1.
- `docs/architecture.md:286-313` — Runtime Builder and
  `system_prompt` configuration.
- `docs/architecture.md:582-588` — `CliChannel` default impl (the
  host's swap point for theming).
- `docs/decisions/ADR-08-MediaOutOfScope.md:74-89` — analogous
  deferral.
- `docs/code-standards.md:18-49`, `:115-141` — type-safety and
  object-safety rules.
- `hermes-agent/website/docs/user-guide/features/skins.md:7-43` —
  upstream feature this deferral documents.
- `hermes-agent/agent/display.py:556-787` — `KawaiiSpinner` and
  skin-aware display helpers (reference only).
- `crates/api/src/hooks.rs:1-55` — kernel hook surface.
- `docs/specs/integrations/api-server.md` — *planned* web host
  theming example (does not yet exist; flagged for follow-up).
- `docs/specs/integrations/acp.md` — *planned* IDE host theming
  example (does not yet exist; flagged for follow-up).

## 7. Open Questions

- **Should the runtime provide a tiny "themed" log macro for
  `CliChannel` users?** *Answer: no.* The default `CliChannel` is
  intentionally minimal (`docs/architecture.md:582-588`); hosts that
  want color wrap the channel themselves. A themed macro would force
  a styling primitive on hosts that have no use for it.
- **Should the runtime auto-include a `personality` block in the
  system prompt (e.g. "be brief", "be verbose")?** *Answer: no.*
  Personality is a host concern conveyed via `system_prompt`
  (`docs/architecture.md:296-301`). Conflating personality with skins
  re-introduces the presentation-layer coupling the deferral is
  designed to avoid. Hermes separates the two for the same reason
  (`hermes-agent/website/docs/user-guide/features/skins.md:11-14`).
- **Should the runtime expose a `Theme` trait for hosts that want
  to plug in a theming system?** *Answer: no.* Theming primitives
  are platform-specific (CSS, ANSI, SwiftUI, Jetpack Compose, none).
  A `Theme` trait in the kernel ABI would be either too narrow to
  be useful or too wide to compile. Hosts that want a theming system
  implement it in user space and pass a styled `Channel` to the
  `Runtime` builder (`docs/architecture.md:290-301`).
