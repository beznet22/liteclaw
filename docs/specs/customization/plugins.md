# Customization: Plugins

> **Status**: Defer stub. Plugin support is **not** part of the v1 Liteclaw kernel. This doc records (a) what plugins are in the two reference implementations, (b) why the v1 trait surface replaces them, (c) what v1 hosts should do instead, and (d) the shape v2 would need. No new types or traits land in v1.
>
> **Non-goal**: `docs/project-overview.md:135-137` — "Liteclaw will not own a plugin runtime. WASM, Lua, dynamic loading — all deferred to a future workstream if consumer demand materializes." **Build-plan status**: `docs/build-plan.md:211, 295-297` — Plugins is `Planned (defer-stub)` in Phase 7 and listed as Out of Scope. **Sibling ADR (by analogy)**: `docs/decisions/ADR-08-MediaOutOfScope.md` — host concerns stay out of the kernel.

---

## 1. Purpose

Liteclaw's two reference implementations both ship plugin systems. v1 Liteclaw ships **neither**: the kernel is a trait-based micro-kernel and hosts extend it by implementing traits in Rust.

**ZeroClaw's plugin system** is a WASM plugin host (`zeroclaw/crates/zeroclaw-plugins/`). It handles discovery, manifest parsing, Ed25519 signature verification, and Extism-based WASM execution (`zeroclaw/crates/zeroclaw-plugins/AGENTS.md:1-8`); it bridges plugin-exported functions into the `Tool` and `Channel` traits. The manifest is `PluginManifest` (`zeroclaw/crates/zeroclaw-plugins/src/lib.rs:18-44`), the capability surface is `PluginCapability` (`:49-60`), permissions are `PluginPermission` (`:65-78`), the runtime bridge is `zeroclaw/crates/zeroclaw-plugins/src/runtime.rs:1-50`, and discovery is `zeroclaw/crates/zeroclaw-plugins/src/host.rs:13-40`.

**Hermes's plugin system** has four kinds (`hermes-agent/website/docs/user-guide/features/plugins.md:205-216`): **general plugins** (tools, hooks, slash commands, CLI commands — `:130-141`), **memory providers** (Honcho, Mem0, Supermemory, byterover, hindsight, holographic, openviking, retaindb — `:114`; `hermes-agent/AGENTS.md` Plugins section), **context engines** (`hermes-agent/website/docs/developer-guide/context-engine-plugin.md`), and **model providers** (OpenRouter, Anthropic, GMI, DeepSeek, NVIDIA — `:141`). Discovery scans bundled, user, project, and pip entry-point sources (`hermes-agent/website/docs/user-guide/features/built-in-plugins.md:16-25`); bundled plugins ship disabled and require opt-in (`:27-43`). The plugin route — not the core route — is the default for new tools (`hermes-agent/website/docs/developer-guide/contributing.md:23-28`).

**Liteclaw v1 has none of these.** The kernel ABI is four trait families (`Provider`, `Channel`, `Tool`, `Memory` — `docs/architecture.md:117-279`) plus six Phase 1 traits (`LearningHook`, `HookHandler`, `ContextProvider`, `SkillStore`, `Scheduler`, `UserProfile`). Hosts extend by implementing those traits in Rust and registering with `RuntimeBuilder` (`docs/architecture.md:286-328`).

---

## 2. Source of Truth

| Path | Lines | Used for |
|------|-------|----------|
| `zeroclaw/crates/zeroclaw-plugins/AGENTS.md` | 1-43 | Crate scope, dep rules, extension points |
| `zeroclaw/crates/zeroclaw-plugins/Cargo.toml` | 9-22 | extism 1.21, ring 0.17, reqwest rustls-tls, toml |
| `zeroclaw/crates/zeroclaw-plugins/src/lib.rs` | 13-91 | `PluginManifest`, `PluginCapability`, `PluginPermission` |
| `zeroclaw/crates/zeroclaw-plugins/src/runtime.rs` | 1-50 | Extism execution bridge, `HostContext` |
| `zeroclaw/crates/zeroclaw-plugins/src/host.rs` | 13-40 | `PluginHost` discovery and lifecycle |
| `hermes-agent/website/docs/user-guide/features/plugins.md` | 113-141, 205-216 | Four plugin kinds, registration API |
| `hermes-agent/website/docs/user-guide/features/built-in-plugins.md` | 16-25, 27-43 | Discovery scan order, opt-in model |
| `hermes-agent/website/docs/developer-guide/contributing.md` | 23-28 | Plugin route vs core route |
| `hermes-agent/AGENTS.md` (Plugins section) | — | `PluginManager`, memory/model-provider/context-engine surfaces |
| `docs/architecture.md` | 7-23, 117-279, 286-328, 792-807 | Design philosophy, Kernel ABI, `RuntimeBuilder`, object safety |
| `docs/code-standards.md` | 18-49, 113-136, 142-206 | Type safety, object safety, error handling |
| `docs/decisions/ADR-08-MediaOutOfScope.md` | 1-139 | Analogy — host concerns stay out of the kernel |
| `docs/project-overview.md` | 135-137 | Non-goal #6: no plugin runtime in v1 |
| `docs/build-plan.md` | 211, 295-297 | Plugins `Planned (defer-stub)`; out of scope |
| `docs/specs/integrations/memory-providers.md` | — | `UserProfile` replaces Hermes memory plugins |
| `docs/specs/core/context-files.md` | — | `ContextProvider` replaces Hermes context engines |
| `docs/specs/core/tools.md` | — | `Tool` trait that general plugins wrap |
| `AGENTS.md` | 33-48 | Reference Codebase table (no "future crate watch list" exists) |

---

## 3. Why Plugins Are Deferred to v2

- **The v1 kernel must stay minimal.** `docs/architecture.md:21-22` names "Minimal — ship the smallest useful surface" as a top-tier principle. A plugin system is a v2 concern.
- **A WASM plugin system is its own workstream.** ZeroClaw's plugin crate pulls in `extism` 1.21, `ring` 0.17, `reqwest` with `rustls-tls`, `base64`, and a TOML manifest parser (`zeroclaw/crates/zeroclaw-plugins/Cargo.toml:9-22`). That is a separate crate, ABI, threat model, and packaging story.
- **The trait surface already gives hosts every extension point.** The four v0 trait families plus six Phase 1 traits cover every plugin category ZeroClaw and Hermes support — see §4.
- **Memory plugins → `UserProfile`.** The Hermes `MemoryProvider` ABC (Honcho, Mem0, etc.) is replaced by the `UserProfile` trait per `docs/specs/integrations/memory-providers.md:1-17`. Hosts implement it in Rust.
- **Context-engine plugins → `ContextProvider`.** Hermes context engines map to `ContextProvider` per `docs/specs/core/context-files.md:1-27`. The runtime sorts by `priority()`, filters via `matches(&request)`, concatenates `ContextBlock`s, and injects into the system prompt.
- **General plugins → `Tool` + `HookHandler`.** Hermes tools, hooks, slash commands, and CLI commands (`hermes-agent/website/docs/user-guide/features/plugins.md:99-106`) are covered by `Tool` (`docs/architecture.md:222-248`) and the `HookHandler` Phase 1 trait.
- **Model-provider plugins → `Provider`.** OpenRouter, Anthropic, GMI, DeepSeek, NVIDIA map to `impl Provider` per `docs/architecture.md:121-186`. The v1 default is `OpenAiCompatibleProvider` (`:553-580`).
- **The non-goal is explicit.** `docs/project-overview.md:135-137` and `docs/build-plan.md:295-297` close the question for v1: "A future workstream may add a `liteclaw-plugin` companion crate if consumer demand materializes."

---

## 4. What v1 Hosts Should Do Instead

The v1 trait surface is the extension point. A host implements traits in Rust, registers them with the builder, and ships. No plugin is required:

- **Custom Provider** — `impl Provider` (`docs/architecture.md:121-186`); register via `RuntimeBuilder::provider`.
- **Custom Channel** — `impl Channel` (`docs/architecture.md:189-219`); register via `RuntimeBuilder::channel`.
- **Custom Tool** — `impl Tool` (`docs/architecture.md:222-248`); register via `RuntimeBuilder::tool`.
- **Custom Memory** — `impl Memory` (`docs/architecture.md:251-279`); register via `RuntimeBuilder::memory`.
- **Custom Hook** — `impl HookHandler` (per `docs/decisions/ADR-05-HooksTraitShape.md`); register via `RuntimeBuilder::hook`.
- **Cross-language bindings** — a host that needs Python, Swift, Kotlin, or C-ABI bindings publishes a **separate companion crate** (e.g. `liteclaw-py` via PyO3, `liteclaw-ffi` via `extern "C"`) that wraps the kernel. v2 consumer-build concern; does not change the v1 kernel ABI.
- **Domain-specific memory/context providers** — implement `UserProfile` (per `docs/specs/integrations/memory-providers.md:5-7`) or `ContextProvider` (per `docs/specs/core/context-files.md:15-22`) in Rust and register via the builder. No plugin runtime is needed.

---

## 5. The Path to v2 Plugins

This section is a **shape sketch**, not a commitment. The v2 design will require its own ADR; nothing here is API-stable. The intent is to show v2 can be added on top of the v1 trait surface without breaking the kernel ABI.

- **Plugin trait shape** — `pub trait Plugin: Send + Sync { fn name(&self) -> &str; fn manifest(&self) -> PluginManifest; fn activate(&self, ctx: &mut RuntimeBuilder) -> anyhow::Result<()>; }`. The `activate` method calls into the v1 builder — plugins are a different syntax for the same thing.
- **Plugin loader** — `pub struct PluginLoader { manifest_path: PathBuf, sandbox: PluginSandbox, capability_policy: CapabilityPolicy }`.
- **Sandboxed runtime** — Wasmtime (or Extism, as ZeroClaw uses at `zeroclaw/crates/zeroclaw-plugins/Cargo.toml:18`) with capability-based sandboxing. No `fs`, no `net`, no `clock` unless explicitly granted. Permissions mirror `zeroclaw/crates/zeroclaw-plugins/src/lib.rs:65-78` (`HttpClient`, `FileRead`, `FileWrite`, `EnvRead`, `MemoryRead`, `MemoryWrite`).
- **Packaging format** — a `.lplug` file (Liteclaw plugin) containing a `.wasm` payload plus a `plugin.toml` manifest. Fields mirror `zeroclaw/crates/zeroclaw-plugins/src/lib.rs:18-44` (`name`, `version`, `description`, `author`, `wasm_path`, `capabilities`, `permissions`, `signature`, `publisher_key`).
- **Discoverer** — `pub fn discover_plugins(dir: &Path) -> Vec<PluginManifest>`. Idempotent and concurrent-safe.
- **Community registry** — **optional, out of scope for v2.** Liteclaw v2 ships the SDK; the registry is a community effort (analogous to PyPI for `hermes_agent.plugins` entry points at `hermes-agent/website/docs/user-guide/features/plugins.md:125`).

The v2 work does not require any change to the v1 kernel ABI. A v1 host that does not adopt v2 plugins is unaffected.

---

## 6. Liteclaw Adaptation

Per `docs/architecture.md:7-23` ("Design Philosophy"), Liteclaw is **embeddable, trait-driven, minimal, and secure by default**. The v1 trait surface is the right level of abstraction for a library: hosts that link Liteclaw statically get full type safety (`docs/code-standards.md:18-49`), full object safety (`docs/code-standards.md:113-136`), and full `anyhow`/`thiserror` error handling (`docs/code-standards.md:142-206`) without paying for a sandboxed runtime they do not need.

The v2 plugin system sits **on top of** the v1 trait surface, not as a replacement. The `Plugin::activate(&mut RuntimeBuilder)` signature calls into the same `RuntimeBuilder` methods a v1 host calls directly. A v2 plugin author writes the same kind of Rust a v1 host author writes; the WASM boundary is sandboxing and cross-language interop, not a different model.

By analogy with `docs/decisions/ADR-08-MediaOutOfScope.md:61-65` — "The kernel defines no media traits…Hosts provide whichever subset they want by implementing the `Tool` trait and registering the media tool with the kernel" — the v1 kernel defines no plugin traits. Plugins are a future additive layer for consumers that need them, not a v1 ABI commitment.

---

## 7. Cross-References

- `docs/architecture.md` §1, §3, §4 — Design Philosophy, Kernel ABI, `RuntimeBuilder`
- `docs/code-standards.md` §1, §2 — Type Safety, Error Handling
- `docs/decisions/ADR-08-MediaOutOfScope.md` — Host concerns stay out of the kernel (by analogy)
- `docs/project-overview.md:135-137` — Non-goal #6: no plugin runtime
- `docs/build-plan.md:211, 295-297` — Plugins `Planned (defer-stub)`; out of scope
- `AGENTS.md:33-48` — Reference Codebase table (no separate "future crate watch list" entry exists)
- `zeroclaw/crates/zeroclaw-plugins/` — upstream WASM plugin system (structural ancestor)
- `hermes-agent/website/docs/user-guide/features/plugins.md` — Hermes plugins feature (structural ancestor)
- `hermes-agent/website/docs/user-guide/features/built-in-plugins.md` — bundled plugin discovery model
- `docs/specs/integrations/memory-providers.md` — `UserProfile` replaces memory plugins
- `docs/specs/core/context-files.md` — `ContextProvider` replaces context engines
- `docs/specs/core/tools.md` — `Tool` trait that general plugins wrap

---

## 8. Open Questions

- **Should the v2 loader support WASM AND native dynamic libraries (`.so`/`.dylib`/`.dll`)?** — **No.** WASM-only is correct for sandboxing and cross-language interop. Native dynamic libraries are a security risk (no memory isolation, no capability boundary) and would re-introduce the host-binary coupling the v1 trait surface exists to avoid. Revisit only if a concrete host surfaces a real need.
- **Should v2 plugins be allowed to depend on other plugins?** — **Yes**, with a versioning scheme TBD. A plugin graph is a DAG of `name@version` declarations resolved at activate time. SemVer range syntax (`^1.2.0`) is the most likely candidate, matching the Cargo convention hosts already use.
- **Should the v2 plugin manifest be TOML or JSON?** — **TOML.** Matches Liteclaw's config style, is human-editable, and supports comments (which plugins need for capability rationales). The ZeroClaw precedent is TOML — `PluginManifest` deserializes via `serde` + `toml` at `zeroclaw/crates/zeroclaw-plugins/src/lib.rs:13-17`.
