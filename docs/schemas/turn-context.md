# TurnContext Schema

> **Status**: Schema spec. Documents the existing `TurnContext`,
> `ToolCallInfo`, and `ReviewType` types in the Phase 1 ABI. No new
> types are introduced.
>
> **Source of truth**:
> - `crates/api/src/learning.rs:140-155` — `TurnContext` (canonical)
> - `crates/api/src/learning.rs:164-173` — `ToolCallInfo` (canonical)
> - `crates/api/src/learning.rs:181-189` — `ReviewType` (canonical)
> - `crates/api/src/learning.rs:106-108` — `on_turn_complete` signature
> - `hermes-agent/agent/turn_context.py:191-215` — upstream memory-nudge counter
> - `hermes-agent/agent/turn_finalizer.py:377-378` — upstream skill-iteration counter
> - `docs/specs/learning-loop/02-background-review.md` — the L2 consumer
> - `docs/specs/learning-loop/05-user-profile-builder.md` — the L5 consumer
> - `docs/architecture.md` §1, §3 — library-not-platform + kernel ABI
> - `docs/code-standards.md` §1, §2, §5 — type safety, errors, doc standards

---

## § 1. Purpose

`TurnContext` is a snapshot of one completed conversation turn. The
runtime builds it after the agent loop's `chat_session_inner` finishes a
turn (`docs/architecture.md:362-471` §4.2; `docs/specs/learning-loop/02-background-review.md:136`),
then passes the snapshot by reference to
`LearningHook::on_turn_complete(&turn)`
(`crates/api/src/learning.rs:106-108`).

The snapshot is the **only input** the hook needs to decide whether to
act; the hook does not reach back into the runtime
(`crates/api/src/learning.rs:130-139`).

Two Liteclaw-shipped consumers read it:

- **`BackgroundReview`** (L2) — uses `user_message` and
  `assistant_response` to fork a lightweight review agent that calls
  the host's `Memory` and `SkillStore` tools
  (`docs/specs/learning-loop/02-background-review.md:9-17`).
- **`UserProfileBuilder`** (L5) — uses `user_message` and
  `assistant_response` to extract user traits via
  `UserProfile::extract_and_persist`
  (`docs/specs/learning-loop/05-user-profile-builder.md:111`).

The snapshot is per-turn, in-memory, and never persisted. The
background review may persist derived data (memory writes, skill
patches), but the `TurnContext` itself is ephemeral
(`docs/specs/learning-loop/02-background-review.md:158-162`).

## § 2. Schema Definition

The Rust struct, copied verbatim from `crates/api/src/learning.rs:140-155`:

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnContext {
    pub session_id: String,                  // opaque session id
    pub user_message: String,                // the user's input
    pub assistant_response: String,          // the agent's final response
    pub tool_calls: Vec<ToolCallInfo>,       // the tools the agent invoked this turn
    pub turn_number: usize,                  // 1-indexed; the turn within the session
    pub tool_iteration_count: usize,         // the number of tool iterations in this turn
}
```

`ToolCallInfo`, copied verbatim from `crates/api/src/learning.rs:164-173`:

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallInfo {
    pub name: String,                        // tool name
    pub arguments: serde_json::Value,        // tool args (parsed JSON)
    pub result: Option<String>,              // tool result; None if not yet executed
}
```

`ReviewType`, copied verbatim from `crates/api/src/learning.rs:181-189`,
is the dispatch enum the background review uses to pick which prompt
to run:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewType {
    Memory,    // review for memory writes
    Skill,     // review for skill creates/updates
    Combined,  // both memory and skill in one review
}
```

`tool_iteration_count` drives the skill-nudge cadence; the hook adds
it to its running counter, mirroring
`hermes-agent/agent/turn_finalizer.py:377-378`
(`crates/api/src/learning.rs:152-154`;
`docs/specs/learning-loop/02-background-review.md:142`). The
memory-nudge cadence is driven by `turn_number` (one increment per
call), mirroring `hermes-agent/agent/turn_context.py:191-215`
(`docs/specs/learning-loop/02-background-review.md:140`).

## § 3. In-Memory Lifecycle

`TurnContext` is never written to disk. Lifetime:

1. **Built** by the runtime after `chat_session_inner` finishes a turn
   (`docs/specs/learning-loop/02-background-review.md:136`).
2. **Passed by reference** to `LearningHook::on_turn_complete(&turn)`
   (`crates/api/src/learning.rs:106`) — a zero-copy borrow.
3. **Held** by the hook for the duration of the call; read-only.
4. **Dropped** when the hook call returns.

If the hook is `BackgroundReview` and a nudge has fired, the hook may
fork a review agent via `tokio::spawn`
(`docs/specs/learning-loop/02-background-review.md:152-162`). The fork
**moves** `user_message` and `assistant_response` into the spawned
future; the original `TurnContext` is still dropped when the hook
returns. The default no-op `LearningHook`
(`crates/api/src/learning.rs:98-108`) discards the snapshot immediately,
and hosts without a configured hook pay zero cost
(`docs/architecture.md:284-294`; `docs/code-standards.md` §1.1).

## § 4. Validation

The runtime builds `TurnContext`; the host does not construct it. The
runtime guarantees:

- `session_id` is non-empty and matches the `Session::id` that
  produced the turn (`crates/api/src/learning.rs:142-143`).
- `user_message` is the exact text the user typed (after any host
  pre-processing) — no nudge injection
  (`hermes-agent/agent/turn_context.py:206-207`).
- `assistant_response` is the agent's final text response — the one
  returned to `Channel::send` — after all tool calls and the
  iteration cap or natural end (`docs/architecture.md:498-514`).
- `tool_calls` is in invocation order, with `result: Some(...)` for
  every call that executed. A short-circuited call (e.g. security
  denial) may have `result: None` (`crates/api/src/learning.rs:170-172`).
- `turn_number` is 1-indexed and monotonically increasing per session.
- `tool_iteration_count` is `0` if no tools were invoked; otherwise
  equals the number of agent-loop iterations this turn consumed
  (`crates/api/src/learning.rs:152-154`).

The host may **read** `turn` in a custom `LearningHook` impl; it cannot
construct or mutate one (`crates/api/src/learning.rs:90-128`).

## § 5. Examples

### 5.1 A typical turn (no tools invoked)

```rust
let turn = TurnContext {
    session_id: "session-abc".to_string(),
    user_message: "What is Rust's ownership model?".to_string(),
    assistant_response: "Rust's ownership model is a compile-time \
        memory management system...".to_string(),
    tool_calls: vec![],
    turn_number: 1,
    tool_iteration_count: 0,
};
```

The hook's memory counter increments by `1`; the skill counter by `0`
(`docs/specs/learning-loop/02-background-review.md:140-142`).

### 5.2 A turn with tool calls

```rust
let turn = TurnContext {
    session_id: "session-abc".to_string(),
    user_message: "What did I say about Rust last time?".to_string(),
    assistant_response: "Based on your prior notes, you mentioned \
        Rust's borrow checker...".to_string(),
    tool_calls: vec![
        ToolCallInfo {
            name: "memory_recall".to_string(),
            arguments: serde_json::json!({ "query": "Rust borrow checker", "limit": 5 }),
            result: Some("Found 3 matches: ...".to_string()),
        },
        ToolCallInfo {
            name: "memory_store".to_string(),
            arguments: serde_json::json!({ "key": "user_knows_about_rust", "content": "...", "category": "core" }),
            result: Some("Stored".to_string()),
        },
    ],
    turn_number: 2,
    tool_iteration_count: 2,
};
```

Two tool calls in invocation order, both with `Some(result)`. The
hook's memory counter increments by `1`; the skill counter by `2`
(`docs/specs/learning-loop/02-background-review.md:142`).

## § 6. Cross-References

- **ABI** — `crates/api/src/learning.rs:140-155` (TurnContext), `:164-173` (ToolCallInfo), `:181-189` (ReviewType), `:90-128` (LearningHook, `on_turn_complete` at `:106-108`)
- **Spec (L2)** — `docs/specs/learning-loop/02-background-review.md`
- **Spec (L5)** — `docs/specs/learning-loop/05-user-profile-builder.md`
- **Source** — `hermes-agent/agent/turn_context.py:191-215`; `hermes-agent/agent/turn_finalizer.py:377-378`
- **Architecture** — `docs/architecture.md` §1, §3
- **Code standards** — `docs/code-standards.md` §1, §2, §5
