# Customization — Personality (System Prompt)

> **Module**: `crates/core/src/personality.rs`. **ABI**: reuses
> `Runtime::builder().system_prompt(...)` from
> `docs/architecture.md:286-313`; `ContextProvider` chain from
> `crates/api/src/context.rs:230-291`. No new trait. The host picks
> the prompt; the runtime threads it.
>
> **Source of truth**:
> `zeroclaw/crates/zeroclaw-runtime/src/agent/personality.rs:1-145`;
> `hermes-agent/website/docs/user-guide/features/personality.md:9-254`.

---

## 1. Purpose

The agent's *personality* is defined by its **system prompt** — a
free-text `String` passed to every LLM call. The host picks the
prompt; Liteclaw threads it through every call. The default is
`"You are a helpful assistant."`; hosts typically override with a
project-specific prompt.

The runtime supports a chain of `ContextProvider` impls
(`crates/api/src/context.rs:230-291`) that augment the system prompt
with workspace context — bootstrap files (`SOUL.md`, `AGENTS.md`,
`USER.md`, `BOOTSTRAP.md`, `MEMORY.md`), per-turn `@file:` /
`@git:` / `@url:` references, host-defined sources. The chain runs
in descending `priority()` order
(`crates/api/src/context.rs:215-221`). Together, host prompt +
context blocks + memory snapshot + tool instructions form the full
prompt sent to the model.

The library does not impose a personality. ZeroClaw's
`PERSONALITY_FILES` slice
(`zeroclaw/crates/zeroclaw-runtime/src/agent/personality.rs:15-24`)
and Hermes's built-in presets
(`hermes-agent/website/docs/user-guide/features/personality.md:174-192`)
are *host concerns*. Liteclaw provides the slot; the host fills it.

The system prompt must remain **byte-stable across turns** for
provider-side prefix caching (per
`docs/specs/integrations/prompt-caching.md:23-29`).

---

## 2. Source of Truth

- `zeroclaw/crates/zeroclaw-runtime/src/agent/personality.rs:11,15-24,42-93,100-145` — `MAX_FILE_CHARS`, `PERSONALITY_FILES`, types, `render`, `load_personality`, `truncate_content`.
- `zeroclaw/crates/zeroclaw-runtime/src/agent/personality_templates/SOUL.md:1-53` — stock identity template.
- `hermes-agent/website/docs/user-guide/features/personality.md:9-41,127,139-157,174-192,245-255` — `SOUL.md` slot-1, fallback, vs-`AGENTS.md`, built-in presets, 8-layer stack.
- `docs/architecture.md:121-158,286-313,316-328,362-407,412-441,479-486,498-514` — `Provider`, builder, `Runtime`, agent loop, `build_system_prompt`, overflow recovery, graceful shutdown.
- `crates/api/src/context.rs:85-108,119-145,158-187,215-221,230-291,309-312` — `ContextRequest`, `ContextSource`, `ContextBlock`, priority sort, `ContextProvider` trait (defaults at `:246-248, 263-265, 285-290`), object-safety test.
- `docs/specs/core/context-files.md:7-16,149-160,198-209,241,293,319,335,351-362` — execution flow, cache key, error policy, priorities, ordering, render shape, library-not-platform.
- `docs/specs/integrations/prompt-caching.md:23-29,97-108,113-128,163-166` — byte-stability, cache key, state machine, hot-swap warning.
- `docs/code-standards.md:18-49,142-206,286-332,367-393` — type safety, error handling, doc standards, test discipline.

---

## 3. Kernel ABI Surface

The system prompt is a `String` field on `Runtime` (existing). The
builder exposes a single setter method (existing). **No new traits.
No new fields on `Runtime` or `RuntimeBuilder`. No new struct types
added to `liteclaw-api`.**

`docs/architecture.md:324`:
```rust
pub struct Runtime {
    // ... other fields ...
    pub system_prompt: String,    // line 324
    // ... other fields ...
}
```

`docs/architecture.md:297`:
```rust
impl RuntimeBuilder {
    /// Set the system prompt. Default: "You are a helpful assistant."
    /// Stored verbatim; prepended to every LLM call.
    pub fn system_prompt(mut self, prompt: impl Into<String>) -> Self;
}
```

`ContextProvider` (existing Phase 1 ABI at
`crates/api/src/context.rs:230-291`) is the pluggable augmentation
surface: the host registers zero, one, or many impls via
`RuntimeBuilder::context_provider(...)`. The kernel sorts by
descending `priority()` (`:215-221`), calls `matches()` then
`provide_context()` per turn (`:263-290`), and concatenates the
returned `ContextBlock`s into the system prompt. The internal
ordering — `host → context_blocks → memory_snapshot →
tool_instructions` — is the stable contract and matches the
8-layer stack at
`hermes-agent/website/docs/user-guide/features/personality.md:246-254`.

---

## 4. Execution Flow

Per-turn steps, numbered to match the agent loop at
`docs/architecture.md:362-407`.

1. **Host sets the system prompt** —
   `RuntimeBuilder::system_prompt("...")`. Default:
   `"You are a helpful assistant."` (`docs/architecture.md:297`). The
   string is stored verbatim in `Runtime::system_prompt` (`:324`).
2. **Host registers `ContextProvider`s** via
   `RuntimeBuilder::context_provider(...)`; stored in
   `Vec<Box<dyn ContextProvider>>`, sorted by descending `priority()`
   once at build time (`crates/api/src/context.rs:215-221`).
3. **Host registers tools** — `RuntimeBuilder::tool(MyTool)`. The
   runtime auto-generates the tool instructions section
   (`docs/architecture.md:418-422`).
4. **Per-turn: assemble the prompt** in this fixed order:
   `host_system_prompt` (the host's verbatim string) →
   `context_blocks` (concatenated from all providers whose
   `matches(&request)` returned `true`
   (`crates/api/src/context.rs:263-265, 285-290`); each block wrapped
   in its own `fence_open` / `fence_close` (`:181-186`)) →
   `memory_snapshot` (from `LearningHook`, wrapped in
   `<memory-context>...</memory-context>` fences) →
   `tool_instructions` (auto-generated from registered tools with
   `name`, `description()`, `parameters_schema()`
   (`docs/architecture.md:412-441`)) → `final_prompt` (joined by
   `"\n\n"`).
5. **Per-turn: send to the LLM** — the runtime calls
   `provider.chat_with_system(&final_prompt, &user_message, &model, &temperature).await?`
   (`docs/architecture.md:137-143`). For multi-turn sessions, the
   full `session.history` is passed alongside.
6. **Per-turn: cache the prompt** — `final_prompt` is cached per
   session. The cache key is a SHA-256 of
   `system_prompt || tool.name || tool.description ||
   tool.parameters` (`docs/specs/integrations/prompt-caching.md:97-108`).
7. **Prompt stability for caching** — `host_system_prompt` and
   `tool_instructions` MUST remain STABLE across turns
   (`docs/specs/integrations/prompt-caching.md:23-29`). A hot-swap
   of `system_prompt` mid-session emits a `tracing::warn!` and
   invalidates the cache.

---

## 5. State Machine

The per-turn prompt-assembly lifecycle plus the prompt-cache
sub-state. Every state returns to `Idle` at the end of the turn; the
cache sub-state spans the session.

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Assembling: turn starts; matches() called
    Assembling --> Assembled: blocks concatenated
    Assembled --> Sending: chat_with_system() dispatched
    Sending --> ResponseReceived: LLM returned
    Sending --> Cancelled: cancel_token fired
    Assembled --> Pruned: final_prompt > model max
    Pruned --> Sending: history pruned; retry once
    Pruned --> OverflowErr: retry also fails
    ResponseReceived --> Idle
    Cancelled --> Idle: summary returned
    state Cache { [*] --> Cold --> Warm: created
      Warm --> Warm: hit --> Stale: TTL
      Stale --> Cold Warm --> Invalidated: prompt/tools changed
      Invalidated --> Cold: new SHA-256 }
```

**Idle** — runtime built. **Assembling** — `matches(&request)` then
`provide_context(&request).await` on each provider whose `matches`
returned `true` (`crates/api/src/context.rs:263-265, 285-290`).
**Assembled** — blocks concatenated; `final_prompt` cached.
**Sending** — LLM call dispatched. **Cancelled** — `cancel_token`
fired; one final toolless LLM call for a summary
(`docs/architecture.md:498-514`). **Pruned** — model max context
exceeded; oldest history messages pruned, retry once
(`docs/architecture.md:479-486`). **Cache.Cold / Warm / Stale /
Invalidated** — standard cache lifecycle per
`docs/specs/integrations/prompt-caching.md:113-128`.

---

## 6. Error Paths

| Case | Runtime behavior |
|------|------------------|
| `ContextProvider::provide_context` returns `Err` | Log `tracing::warn!(error = %e, provider = %p.name(), "context provider failed")`; turn continues with the other providers' blocks. Mirrors `docs/specs/core/context-files.md:198-209` and `docs/code-standards.md:198-206`. |
| `ContextProvider::matches` returns `Err` | Not applicable — `matches` is sync (`crates/api/src/context.rs:263-265`). |
| `LearningHook::load_snapshot` returns `Err` | Log `tracing::warn!`; runtime continues with an empty snapshot. |
| Tool instruction auto-generation fails (`parameters_schema` not valid JSON Schema) | The tool is excluded with a `tracing::warn!`; the other tools are still listed. |
| `final_prompt` exceeds the model's max context length | Prune oldest tool results from history (`docs/architecture.md:479-486`); retry once. If the retry also fails, propagate. |
| `final_prompt` exceeds the soft 50KB system-prompt limit | Log `tracing::warn!` and continue; no hard cap (see §11). |
| System prompt is empty (`""`) | Valid; model uses its own default. Tool instructions still appended. |
| Two providers share the same `name(&str)` | Registration-time `tracing::warn!`; no dedup (`docs/specs/core/context-files.md:206`). |
| `cancel_token` fires while `provide_context` is in flight | Host checks its own token inside the future; the trait does not pass one (`crates/api/src/context.rs:279-284`). |

---

## 7. Concrete Examples

No `unwrap()` / `expect()` in production paths
(`docs/code-standards.md:21-49`); all examples use `?` or
`anyhow::Context`.

### 7.1 Default and project-specific system prompts

```rust
// Default (omitting .system_prompt(...) is equivalent)
let r1 = Runtime::builder()
    .provider(Box::new(OpenAiCompatibleProvider::new(...)?))
    .system_prompt("You are a helpful assistant.")
    .build()?;

// Project-specific — stored verbatim in Runtime::system_prompt
let r2 = Runtime::builder()
    .system_prompt(
        "You are a helpful assistant for the Acme Corp team. \
         You have access to a shell, a memory store, and the web. \
         Be concise. Always cite your sources. Never make up data.")
    .build()?;

// Multi-line with sections (raw string literal)
let system_prompt = r#"
# Identity
You are "Atlas", the on-call assistant for the Acme Corp platform team.
# Style
- Be concise. 2-3 sentences per turn.
- Always cite your sources.
# Boundaries
- Never modify files outside /workspace.
"#;
let r3 = Runtime::builder().system_prompt(system_prompt).build()?;
```

### 7.2 The full prompt assembly (runtime-internal)

The runtime's `build_system_prompt` (`crates/core/src/personality.rs`)
runs once per turn. In order, it: (1) pushes
`self.system_prompt.clone()`; (2) sorts `self.context_providers` by
`std::cmp::Reverse(p.priority())`, iterates each, calls
`matches(&request)`, then on `Ok(blocks)` pushes
`format!("{}\n{}\n{}{}", block.fence_open, block.title,
block.content, block.fence_close)` per block (on `Err` logs
`tracing::warn!`); (3) if `self.learning_hook` is `Some` and
`load_snapshot().await` returns `Ok`, pushes
`format!("<memory-context>\n{}\n</memory-context>", snapshot)`; (4)
pushes `self.build_tool_instructions()` (iterates
`self.tools.keys()` sorted alphabetically; emits
`### {name}\n\n{description}\n\nParameters: {json}\n\n` per tool,
excluding tools whose `parameters_schema()` fails JSON serialization
with a `tracing::warn!`); (5) returns `parts.join("\n\n")`.
Citations: `crates/api/src/context.rs:181-186, 215-221, 263-290`;
`docs/architecture.md:412-441`.

### 7.3 The `ContextProvider` integration

```rust
let workspace_root = PathBuf::from("/srv/myproject");
let runtime = Runtime::builder()
    .system_prompt("You are a helpful assistant.")
    .context_provider(BootstrapContextProvider::new(workspace_root.clone()))
    .context_provider(ProjectDocsProvider::new(workspace_root.clone()))
    .build()?;
```

`BootstrapContextProvider` registers with `priority() == 100`
(`docs/specs/core/context-files.md:241`); `ProjectDocsProvider` with
`50` (`:293`). The kernel sorts `100 → 50` and emits bootstrap
blocks before project-docs blocks (`:319`). The full injected
prompt after `build_system_prompt` looks like:

```text
[host's system_prompt]
<bootstrap>AGENTS.md content here</bootstrap>
<bootstrap>SOUL.md content here</bootstrap>
<project-docs>docs/architecture.md content here</project-docs>
<memory-context>...</memory-context>
## Available Tools
### echo  —  Parameters: { "message": { "type": "string" } }
### shell —  Parameters: { "command": { ... } }
```

---

## 8. Cross-References

- **ABI**: `docs/architecture.md:286-313` (`RuntimeBuilder` +
  `.system_prompt(...)`); `docs/architecture.md:316-328` (`Runtime`
  struct, `system_prompt: String` at `:324`); `docs/architecture.md:412-441`
  (system-prompt assembly in agent loop).
- **ABI (Phase 1)**: `crates/api/src/context.rs:85-108`
  (`ContextRequest`); `:119-145` (`ContextSource`); `:158-187`
  (`ContextBlock`); `:215-221` (priority sort); `:230-291`
  (`ContextProvider` trait); `:309-312` (object-safety test).
- **Sister specs**: `docs/specs/core/context-files.md`
  (`BootstrapContextProvider`); `docs/specs/integrations/prompt-caching.md:23-29, 97-108`
  (cache stability).
- **Upstream**: `zeroclaw/crates/zeroclaw-runtime/src/agent/personality.rs:1-145`
  (file loader + truncation at `:135-145`, file list at `:15-24`);
  `.../personality_templates/SOUL.md:1-53` (stock identity).
- **Hermes**: `hermes-agent/website/docs/user-guide/features/personality.md:9-41,127,174-192,245-254`
  (`SOUL.md` slot-1, fallback, built-in presets — *not* in Liteclaw,
  8-layer stack).
- **Architecture**: `docs/architecture.md:121-158` (Provider);
  `:362-407` (agent loop); `:479-486` (overflow recovery);
  `:498-514` (graceful shutdown).
- **Standards**: `docs/code-standards.md:18-49` (type safety);
  `:142-206` (error handling); `:286-332` (doc-comment + citation).

---

## 9. Liteclaw Adaptation

The **library-not-platform** principle
(`docs/architecture.md:9-23`) is preserved by treating the personality
as host-owned data, not a framework constant:

- **System prompt is a `String` field on `Runtime`.** No presets are
  imposed. ZeroClaw's `PERSONALITY_FILES` slice
  (`zeroclaw/crates/zeroclaw-runtime/src/agent/personality.rs:15-24`)
  becomes a `Vec<Box<dyn ContextProvider>>` of which
  `BootstrapContextProvider` is one *default* impl
  (`docs/specs/core/context-files.md:219-277`). Hermes's 14 built-in
  personality presets
  (`hermes-agent/website/docs/user-guide/features/personality.md:174-192`)
  are a *host concern* — Liteclaw ships zero.
- **`ContextProvider` is pluggable.** The host picks which bootstrap
  files matter (markdown projects: `["AGENTS.md", "CLAUDE.md", "SOUL.md"]`;
  financial services: add `["RISK.md", "COMPLIANCE.md"]`). Per
  `crates/api/src/context.rs:230-291` and
  `docs/specs/core/context-files.md:351-362`.
- **Tool instructions are auto-generated** from registered tools
  (`docs/architecture.md:418-422`); the host doesn't write them.
  Tools are listed alphabetically (see
  `tool_instructions_auto_generated_and_sorted`, §10).
- **Assembly is deterministic and testable.** The ordering —
  `host → context_blocks → memory_snapshot → tool_instructions` —
  is fixed. No hidden state. No reflection. No string-template DSL.
- **Cache is provider-side.** The runtime threads a stable SHA-256
  of `(system_prompt || tool_specs)` to the provider
  (`docs/specs/integrations/prompt-caching.md:97-108`); the
  provider's server-side cache is the source of truth (no
  client-side cache duplicates state, per `zeroclaw/AGENTS.md` "No
  DRY Violations").
- **`Personality::preset(name)` is NOT in scope.** Built-in personas
  (Concise, Verbose, Code-focused, Kawaii, Catgirl, Pirate, etc.,
  per
  `hermes-agent/website/docs/user-guide/features/personality.md:174-192`)
  ship in Hermes, not Liteclaw. Hosts that want them register
  personality files on disk and inject them via
  `BootstrapContextProvider`.

---

## 10. Test Strategy

Inline `#[cfg(test)] mod tests` in
`crates/core/src/personality.rs`; integration tests in
`tests/test_personality.rs`. Per `docs/code-standards.md:367-393` — no
`assert!(true)`, no `fn it_works()`, every test asserts a real-world
contract.

1. `default_system_prompt_is_helpful_assistant` — no `.system_prompt(...)`; `runtime.system_prompt == "You are a helpful assistant."`.
2. `custom_system_prompt_used_in_call` — provider mock captures `system_prompt`; equals host's string verbatim.
3. `system_prompt_with_sections_rendered` — multi-line prompt with `# Identity` and `# Boundaries` headings; captured string contains them verbatim.
4. `system_prompt_with_special_chars_escaped` — prompt with newlines, double-quotes, backslashes, unicode (`"日本語 🎉 \n \" \\"`); captured string is byte-identical.
5. `context_provider_blocks_injected_in_priority_order` — `BootstrapContextProvider(100)` + `ProjectDocsProvider(50)`; `<bootstrap>` block appears before `<project-docs>`.
6. `memory_snapshot_fenced_in_prompt` — `LearningHook` returning `"prior: x"`; captured `system_prompt` contains `<memory-context>\nprior: x\n</memory-context>`.
7. `tool_instructions_auto_generated_and_sorted` — `ZTool`, `ATool`, `MTool`; `## Available Tools` lists `ATool`, `MTool`, `ZTool`. Also broken-schema exclusion (`serde_json::Value::String("not an object".into())` → `tracing::warn!`).
8. `final_prompt_concatenation_order` — provider w/ one block, hook `"mem"`, `EchoTool`; assert `host → provider_block → <memory-context>mem</memory-context> → ## Available Tools` in that order.
9. `system_prompt_stable_across_turns_for_cache` — two `chat_session` calls; `system_prompt` byte-identical; SHA-256 of `(system_prompt || tool.name || tool.description || tool.parameters)` stable.
10. `errors_logged_and_continued` — provider + hook both return `Err` plus a working provider; turn completes; captured `system_prompt` has working block but NO `<memory-context>`; both `Err`s → `tracing::warn!`.
11. `final_prompt_overflow_triggers_history_pruning` — mock returns `Err(is_context_overflow)` first, `Ok` second; runtime prunes oldest history; second call succeeds.
12. `system_prompt_size_limit_50kb_soft_warning` — 60,000-char prompt; `tracing::warn!` logged, NOT truncated; captured string is full 60,000 chars.
13. `prompt_assembly_deterministic_for_same_inputs` — two `Runtime` instances w/ identical configs; `build_system_prompt` output byte-identical (no `HashMap` leakage).
14. `personality_runtime_supports_hot_swap` — mutate `runtime.system_prompt` between calls; second call reflects new value; `tracing::warn!` emitted (cache invalidation).
15. `personality_runtime_exposes_system_prompt_getter` — `runtime.system_prompt()` returns verbatim string set by builder (or default).

---

## 11. Open Questions

1. **Per-session system-prompt overrides (e.g. a per-user persona)?**
   No. The system prompt is per-`Runtime`. Hosts that need per-user
   variation construct a `Runtime` per user (or per session), with
   the user-specific prompt baked in at builder time.
2. **Auto-include the `ContextProvider` chain's blocks in the cache
   key?** Yes, each block's hash computed separately. The full
   SHA-256 over `system_prompt || context_blocks || tool_specs` is
   the cache key (per
   `docs/specs/integrations/prompt-caching.md:97-108`).
3. **Expose a `Personality::preset(name)` for built-in personas**
   (Concise, Verbose, Code-focused, etc., mirroring
   `hermes-agent/website/docs/user-guide/features/personality.md:174-192`)?
   **No — the host picks; presets are a host concern.** A future
   `liteclaw-personas` crate (out of scope for v0) could ship
   built-in templates without touching the kernel.
4. **Hide the `tool_instructions` from the model?** No. The OpenAI
   Chat Completions and Anthropic Messages APIs both expect a tools
   array (`docs/architecture.md:121-158`,
   `zeroclaw/crates/zeroclaw-providers/src/anthropic.rs:332-375`).
   The auto-generated text section is a *human-readable*
   companion; the wire-level `tools[]` array is also populated by
   the provider impl.
5. **Should the system prompt be allowed to be empty (`""`)?** Yes.
   The model has its own default behavior. A `tracing::warn!` may
   be logged for visibility. No hard cap at v0; the
   50,000-character soft warning is a host hint, not a kernel
   limit (`docs/architecture.md:316-328` has no `max_len` field).
