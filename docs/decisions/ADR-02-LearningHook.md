# ADR-02: LearningHook Trait

## Status

Accepted, 2026-06-12.

## Context

Hermes ships a learning loop with three moving parts: a background review
fork that re-reads recent turns, a skill curator that prunes stale
agent-generated skills, and a user profiler that tunes prompt injection.
Liteclaw's L4–L6 learning features (per `docs/build-plan.md`) need an
extension point that lets a host opt into the review/curator/profile
work without making the kernel depend on it.

Two candidate reuse surfaces already exist:

- **`MemoryStrategy`** in `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:431-450` —
  three methods (`load_context`, `consolidate_turn`, `run_governance`).
  The agent loop only fires `load_context` in production; the other two
  are defined but uncalled in ZeroClaw's production loop.
  `MemoryStrategy` is about **memory lifecycle**: prefetch,
  sync, governance of stored entries.
- **`HookHandler`** in `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79` —
  14 hook points covering the full agent loop. Learning work
  (curator-on-idle, post-turn review fork) could be wired as two
  hooks, but the trait is general-purpose, not learning-shaped.

A host that wants the L4 learning loop needs a focused, opt-in trait.
It must not pull in `MemoryStrategy` semantics (memory is orthogonal
to review/curator) and must not pay for 14 hooks just to get two
learning events.

## Decision

Add a new `LearningHook` trait to `crates/liteclaw-api/src/learning.rs:39-60`
with exactly two methods, both defaulting to no-op async:

```rust
#[async_trait]
pub trait LearningHook: Send + Sync {
    /// Fires once a turn completes successfully. The hook sees the
    /// finalized turn context (user message, assistant response,
    /// tool calls, tool results) but is invoked asynchronously and
    /// must not block the response stream.
    async fn on_turn_complete(&self, _turn: &TurnContext) {}

    /// Fires on idle, on a host-driven cadence. The hook is responsible
    /// for its own cadence gating; Liteclaw does not schedule it.
    async fn on_idle(&self) {}
}
```

Hosts compose `LearningHook` alongside `Memory`, `Provider`, and the
other kernel traits. The runtime kernel calls `on_turn_complete` after
the final assistant message is appended to the session log; it calls
`on_idle` only when the host invokes the kernel's `idle_tick()` method
(Liteclaw does not spawn a tokio task; the host drives the cadence).

## Rationale

- **Orthogonal to memory.** `MemoryStrategy` (`memory_traits.rs:431-450`)
  is about reading and writing stored entries; `LearningHook` is about
  reviewing and consolidating at the turn and idle boundaries. A host
  can swap memory backends independently of swapping learning
  strategies; mixing them in one trait would force the two concerns to
  share object safety and trait-method evolution.
- **Focused, not general.** `HookHandler` is 14 hooks because it has
  to be a general extension surface for the whole agent loop
  (`hooks/traits.rs:25-79`). Learning is two events, not fourteen.
  Using `HookHandler` for learning would either (a) make every
  learning host implement the 12 unrelated hooks or (b) introduce
  another level of defaults and trait-inheritance gymnastics.
- **Default no-ops make the feature opt-in.** A host that doesn't want
  the learning loop simply doesn't register a `LearningHook`. The
  runtime kernel's no-op default keeps the kernel loop identical to
  a build that has the feature compiled out.
- **Matches the "minimal" principle.** `docs/architecture.md` §1
  states that Liteclaw is a library, not a platform, and that
  everything is opt-in. A 2-method trait is the smallest possible
  extension surface that captures the learning need.
- **Paves the way for the curator and profiler.** The curator
  (L5) is naturally `on_idle`; the reviewer (L4) is naturally
  `on_turn_complete`. Both can be implemented as separate
  `LearningHook` adapters without further ABI growth.

## Alternatives Considered

| Alternative | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **Extend `MemoryStrategy` with `review_turn` and `run_curator` methods** | Reuses an existing trait. No new surface. | Conflates memory and learning. `MemoryStrategy` is consumed in the hot path (`load_context`); adding learning methods bloats that path. Forces every memory backend to implement learning (or default to confusing no-ops on the memory type). | Rejected. |
| **Reuse `HookHandler` and call two of its 14 methods** | Zero new traits. | `HookHandler` is shaped for the agent loop, not the learning loop. A learning host would either implement 12 unrelated hooks or accept the 14-method surface as baggage. The two events have different semantics (turn context vs. idle cadence) and would share no useful state. | Rejected. |
| **Inline the learning logic in the agent loop** | No trait, no indirection. | Hard-codes learning into the kernel. Violates the trait-driven design rule (`docs/code-standards.md` §5.4). Makes Liteclaw carry an LLM call in the hot path. Breaks the host-owns-the-loop principle (`docs/architecture.md` §1). | Rejected. |

## Consequences

| Enables | Forecloses |
| --- | --- |
| Clean separation of memory and learning concerns; a host can implement them with separate `Box<dyn>` fields. | Agents that want memory + learning in one trait must compose two `Box<dyn>` fields; composition is the only path. |
| Opt-in learning: hosts that don't want L4-L6 pay nothing. | Hosts that want learning must wire `on_turn_complete` and `on_idle` calls themselves if they customize the loop. |
| 2-method trait, object-safe (`let _: Box<dyn LearningHook> = ...;` compiles), no evolution risk. | Adding more learning events later (e.g. `on_consolidation_complete`) means a new trait version, not a 14th hook on `HookHandler`. |
| Mirrors the Liteclaw pattern of "small focused trait per concern": two events, default no-ops, opt-in via composition. | — |

## Citations

- `crates/liteclaw-api/src/learning.rs:39-60` — the `LearningHook` trait
  definition (planned location; the kernel is in the documentation phase
  per `AGENTS.md`).
- `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:431-450` — the
  `MemoryStrategy` trait we explicitly did **not** extend.
- `zeroclaw/crates/zeroclaw-runtime/src/hooks/traits.rs:25-79` — the
  `HookHandler` trait we explicitly did **not** reuse.
- `hermes-agent/agent/background_review.py` — the background review
  fork that motivates the `on_turn_complete` event.
- `hermes-agent/agent/curator.py:56-59, 1407-1608` — the curator
  scheduling pattern that motivates the `on_idle` event.
- `docs/architecture.md` §1 — the "library, not platform" principle
  that makes the trait opt-in with no-op defaults.
- `docs/architecture.md` §5 — the object-safety rule that the trait
  must satisfy.
- `docs/build-plan.md` §3 — the L4–L6 learning features that
  `LearningHook` is the entry point for.
