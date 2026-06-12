# ADR-05: HookHandler Trait Shape

## Status

Accepted, 2026-06-12.

## Context

ZeroClaw's `HookHandler` trait at
`zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79` defines
14 hook methods: 9 void hooks fired in parallel
(`on_gateway_start`, `on_gateway_stop`, `on_session_start`,
`on_session_end`, `on_llm_input`, `on_llm_output`,
`on_after_tool_call`, `on_message_sent`, `on_heartbeat_tick`) and
6 modifying hooks that can cancel or rewrite
(`before_model_resolve`, `before_prompt_build`, `before_llm_call`,
`before_tool_call`, `on_message_received`, `on_message_sending`).

In ZeroClaw's production agent loop, only 2 of these 14 hooks are
actually fired:

- `fire_llm_input` at `agent/loop_.rs:1676`
- `fire_after_tool_call` at `agent/loop_.rs:2643`

The other 12 are defined but uncalled. This is a
half-integrated extension surface: the trait defines hooks for
moments the loop never reaches.

The question: does Liteclaw copy the 14-hook shape verbatim, trim
it, or rebuild it?

## Decision

Keep the 14-hook shape from ZeroClaw, with two changes:

1. **Fire all 14 hooks in Liteclaw's agent loop.** Every method
   gets a real call site. The trait lives at
   `crates/liteclaw-api/src/hooks.rs:114-180`.
2. **Remove 5 of ZeroClaw's modifying hooks** that are too coupled
   to ZeroClaw's specific prompt-assembly and message-routing flow:
   `before_model_resolve`, `before_prompt_build`, `before_llm_call`,
   `on_message_received`, `on_message_sending`. Hosts that want
   prompt-rewriting can compose `ContextProvider` with the
   `before_response_send` hook (which is kept).

The remaining 14 hooks in Liteclaw are the 9 void hooks plus
`before_tool_call` and `before_response_send` (the latter replaces
ZeroClaw's removed `before_llm_call` and `on_message_sending` with
a single post-prompt hook that hosts can use to scrub or annotate
output before the channel sends it).

Liteclaw's `HookRunner` (dispatcher) is copied from ZeroClaw
verbatim — the `fire_*` methods iterate registered handlers, run
void hooks concurrently, and run modifying hooks sequentially in
priority order.

## Rationale

- **The 14-hook surface is the proven production pattern from
  ZeroClaw.** `hooks/traits.rs:25-79` defines the shape; production
  code at `agent/loop_.rs:1676` and `agent/loop_.rs:2643` shows the
  call-site pattern. Copying the shape means Liteclaw ports the
  existing call sites (with adjustments for the 5 removed hooks)
  and inherits the same extension vocabulary the ZeroClaw
  ecosystem has learned.
- **The 12 unwired hooks in ZeroClaw are unwired because the
  loop integration is incomplete, not because they're the wrong
  shape.** Half of them are the right hooks for the right
  moments; ZeroClaw just hasn't finished the wiring. Liteclaw
  commits to finishing the wiring as part of the kernel
  implementation. The "all 14 hooks fired" guarantee is a
  differentiator from ZeroClaw, not a copy of its gap.
- **The 5 removed modifying hooks are coupled to ZeroClaw's
  internal prompt-assembly and message-routing flow.** Hooks like
  `before_model_resolve` (line 43) and `before_prompt_build` (line
  51) are tied to the exact   moment in ZeroClaw's `run_conversation`
  host-driven loop (`docs/architecture.md` §1) removes that
  coupling — the host owns the event loop, so the kernel cannot
  promise a `before_prompt_build` callback in a stable location.
  Collapsing the prompt-rewriting concern into a single
  `before_response_send` hook gives hosts a stable extension point
  without locking Liteclaw into a specific loop shape.
- **`HookRunner` is a portable dispatcher.** The void-vs-modifying
  classification, the priority ordering, and the `HookResult<T>`
  pass-through are not ZeroClaw-specific. Copying `HookRunner`
  verbatim saves a re-implementation and gets us the
  fire-and-forget / sequential-by-priority semantics for free.

## Alternatives Considered

| Alternative | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **Copy all 19 hooks verbatim** (i.e. all 15 from ZeroClaw + 4 hypothetical platform-specific ones) | No removal decisions. | The 5 removed hooks are removed for a reason (loop-coupling). The other 4 don't exist in ZeroClaw; speculating their shape is exactly the "speculative infrastructure" anti-pattern. | Rejected. |
| **Trim to 5 hooks** (the 2 fired in production + 3 obvious extensions) | Smaller surface, easier to wire. | Loses the general extension vocabulary. The 5-hook set is enough for the L1-L3 features but forecloses the L7+ observability and governance use cases that benefit from `on_heartbeat_tick`, `on_session_start`, etc. | Rejected. |
| **Use ZeroClaw's `HookRunner` verbatim** | Copy the dispatcher; we already did. | No downside identified. | **Accepted** (explicitly part of this decision). |
| **Replace `HookHandler` with a callback closure API** | Lighter-weight; no trait. | Not object-safe (`Box<dyn Fn>` can't downcast). Would force Liteclaw to invent a registration protocol and lose the priority + name metadata. | Rejected. |

## Consequences

| Enables | Forecloses |
| --- | --- |
| 14 well-defined extension points, all wired into Liteclaw's agent loop. Hosts get the same vocabulary ZeroClaw users have learned. | Hosts that want prompt-rewriting before the LLM call need a different trait, OR compose `ContextProvider` + the kept `before_response_send` hook. |
| Object-safe trait (`let _: Box<dyn HookHandler> = ...;` compiles per `docs/architecture.md` §5). | Removing 5 hooks from ZeroClaw's surface means a ZeroClaw hook handler that overrides one of those 5 does not port directly; the migration is a small refactor. |
| `HookRunner` is a verbatim port — no new dispatcher bugs. | Future extension of the trait (adding more hooks) is a SemVer-major change to the kernel ABI; documented in `docs/abi/hooks.md`. |
| Cleaner loop contract: the kernel owns the loop shape; the hook surface only fires at stable, host-independent points. | Hosts that want very fine-grained prompt-stage interception must implement their own `ContextProvider` and inject via the standard context-prompt path, not via a dedicated `before_prompt_build` hook. |

## Citations

- `crates/liteclaw-api/src/hooks.rs:114-180` — the
  `HookHandler` trait in Liteclaw (planned location).
- `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79` — the
  upstream trait this decision is based on.
- `zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:1676` — the
  only `fire_llm_input` call site in production.
- `zeroclaw/crates/zeroclaw-runtime/src/agent/loop_.rs:2643` — the
  only `fire_after_tool_call` call site in production.
- `docs/architecture.md` §1 — "host owns the event loop", the
  reason 5 platform-coupled modifying hooks are removed.
- `docs/architecture.md` §5 — object-safety requirement that the
  trait must satisfy.
- `docs/abi/hooks.md` — the per-hook ABI documentation that lists
  every kept hook's fire site, signature, and pass-through
  semantics.
