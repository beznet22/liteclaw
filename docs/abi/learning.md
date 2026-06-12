# ABI: `LearningHook` — Self-Improvement Learning Loop

## 1. Purpose

The `LearningHook` module is the kernel ABI surface that lets a host embed a
**self-improvement learning loop** into the agent runtime. It is the minimal,
embeddable version of Hermes's background-review / curator machinery,
adapted to Liteclaw's "library, not platform" philosophy
(`docs/architecture.md` §1). Two hook methods (`on_turn_complete`,
`on_idle`) cover three Hermes surfaces: post-turn review fork, post-turn
nudge gate, and idle curator pass. The supporting data types
(`TurnContext`, `SkillEntry`, `ReviewType`, `SkillProvenance`,
`SkillState`, `NudgeConfig`, `ConsolidationConfig`, `LearningConfig`,
`ToolCallInfo`) are the only inputs and outputs the hook sees; the host
owns the persistence and the LLM calls.

## 2. Source of Truth

| Symbol | File:line |
|--------|-----------|
| `LearningHook` trait, `TurnContext`, `ToolCallInfo` | `crates/api/src/learning.rs:90-173` |
| `ReviewType` | `crates/api/src/learning.rs:181-189` |
| `NudgeConfig` + default | `crates/api/src/learning.rs:196-219` |
| `ConsolidationConfig` + default | `crates/api/src/learning.rs:234-276` |
| `LearningConfig` | `crates/api/src/learning.rs:285-295` |
| `SkillProvenance` | `crates/api/src/learning.rs:310-325` |
| `SkillState` | `crates/api/src/learning.rs:334-346` |
| `SkillEntry` | `crates/api/src/learning.rs:353-382` |
| Hermes review fork | `hermes-agent/agent/background_review.py:573-598` |
| Hermes curator cadence + state walk | `hermes-agent/agent/curator.py:56-59`, `:198-249`, `:255-310` |
| Hermes skill state constants | `hermes-agent/tools/skill_usage.py:53-55` |
| Hermes protected built-ins | `hermes-agent/tools/skill_usage.py:66-68` |
| Hermes provenance derivation | `hermes-agent/tools/skill_usage.py:181-201`, `:836-846` |
| Hermes write-origin ContextVar | `hermes-agent/tools/skill_provenance.py:75-78` |
| Embeddability contract | `docs/architecture.md` §1, §3, §5 |
| Doc-comment + object-safety rules | `docs/code-standards.md` §5 |

## 3. Kernel ABI Surface

All signatures copied verbatim from `crates/api/src/learning.rs`. Defaults
are documented inline; **no method body exists beyond `Ok(())` in the
trait's default impls.**

```rust
pub trait LearningHook: Send + Sync {
    async fn on_turn_complete(&self, turn: &TurnContext) -> anyhow::Result<()> {
        Ok(())
    }
    async fn on_idle(&self, idle_duration: Duration) -> anyhow::Result<()> {
        Ok(())
    }
}
```

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnContext {
    pub session_id: String,
    pub user_message: String,
    pub assistant_response: String,
    pub tool_calls: Vec<ToolCallInfo>,
    pub turn_number: usize,
    pub tool_iteration_count: usize,
}
```

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallInfo {
    pub name: String,
    pub arguments: serde_json::Value,
    pub result: Option<String>,
}
```

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewType {
    Memory,
    Skill,
    Combined,
}
```

```rust
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct NudgeConfig {
    pub memory_nudge_interval: usize,  // default: 10
    pub skill_nudge_interval: usize,   // default: 10
}
```

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsolidationConfig {
    pub interval_hours: u64,           // default: 168 (7 days)
    pub min_idle_hours: u64,           // default: 2
    pub stale_after_days: u64,         // default: 30
    pub archive_after_days: u64,       // default: 90
    pub prune_builtins: bool,          // default: true
    pub protected_builtins: Vec<String>, // default: vec!["plan"]
}
```

```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LearningConfig {
    pub nudge: NudgeConfig,
    pub consolidation: ConsolidationConfig,
    pub enabled: bool,                 // default: false (loop is opt-in)
}
```

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillProvenance {
    User,
    Agent,
    Bundled,  // derived at read time from .bundled_manifest — not stored
}
```

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillState {
    Active,
    Stale,
    Archived,
}
```

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillEntry {
    pub name: String,
    pub category: Option<String>,
    pub content: String,
    pub provenance: SkillProvenance,
    pub state: SkillState,
    pub pinned: bool,
    pub created_at: String,    // ISO-8601 UTC
    pub usage_count: u64,
    pub last_used_at: Option<String>,  // ISO-8601 UTC, None if never used
}
```

**Object-safety assertion** (`crates/api/src/learning.rs:391-393`):
`let _: Box<dyn LearningHook>;` compiles, so the trait can be used as a
trait object behind `RuntimeBuilder::learning_hook(...)`.

## 4. Execution Flow

### 4.1 Nudge-triggered review fork (`on_turn_complete`)

1. The agent loop finishes one conversation turn and emits a
   `TurnContext` snapshot. The runtime populates
   `tool_iteration_count` from the loop's own counter.
2. If `LearningConfig::enabled == false`, the runtime short-circuits —
   no call, zero cost (`docs/architecture.md` §1: "embeddable").
3. If `enabled == true`, the runtime calls
   `hook.on_turn_complete(&turn)`.
4. The hook consults `NudgeConfig::memory_nudge_interval` (turn
   cadence) and `NudgeConfig::skill_nudge_interval` (tool-iteration
   cadence). If a cadence check fires, the hook picks a
   `ReviewType` (`Memory`, `Skill`, or `Combined`) — the same three
   prompts Hermes ships at
   `hermes-agent/agent/background_review.py:34-233`.
5. The hook may fork a background agent (the Liteclaw default
   implementation should use the same `spawn_background_review_thread`
   shape as
   `hermes-agent/agent/background_review.py:573-598`).
6. The hook returns `Ok(())` on success; the runtime logs and continues
   on `Err` per `docs/code-standards.md` §2.3.

### 4.2 Idle-triggered curator pass (`on_idle`)

1. The runtime is alive, no user turn is in flight. It surfaces
   `on_idle(idle_duration: Duration)` periodically (cadence is a host
   choice; see ADR-02 to land).
2. The hook evaluates the gate
   `idle_duration >= ConsolidationConfig::min_idle_hours` (default 2h,
   `hermes-agent/agent/curator.py:57`).
3. The hook reads
   `ConsolidationConfig::interval_hours` (default 168h = 7d,
   `hermes-agent/agent/curator.py:56`) against `curator_state.last_run_at`.
4. If eligible, the hook runs the auto-transition walk
   (`hermes-agent/agent/curator.py:255-310`):
   - For each curation-eligible `SkillEntry`, compare
     `last_used_at` (or `created_at` for never-used skills) against
     `stale_after_days` and `archive_after_days`.
   - Apply the `SkillState` transitions
     `Active → Stale → Archived` (see §5).
5. Skills in `protected_builtins` are skipped on every path
   (`hermes-agent/tools/skill_usage.py:66-78`).

### 4.3 `on_turn_complete` hook point

The runtime invokes this once per finished turn. It is the **only**
post-turn hook in the kernel; Hermes's three separate surfaces
(background-review fork, turn-finalizer nudge gate, post-turn memory
write) collapse into one trait call
(`hermes-agent/agent/turn_finalizer.py:377-378`,
`hermes-agent/agent/background_review.py:573-598`).

### 4.4 `on_idle` hook point

The runtime invokes this during quiescent periods. The
`idle_duration: Duration` parameter lets the host batch work without
forcing the kernel to own a scheduler
(`hermes-agent/agent/curator.py:198-249`).

## 5. State Machines

`SkillState` transitions are driven by the curator's auto-transition
walk. `pinned = true` exempts a skill from every transition; skills in
`protected_builtins` are never walked at all.

```mermaid
stateDiagram-v2
    [*] --> Active: skill created / first sight
    Active --> Stale: last_used_at > stale_after_days
    Stale --> Active: last_used_at bumped (re-activated)
    Stale --> Archived: last_used_at > archive_after_days
    Archived --> [*]: restorable from .archive/ only
    note right of Active
        Default. Skill in active rotation,
        loadable by tool dispatch.
    end note
    note right of Stale
        Visible to curator as transition
        candidate. Still loadable.
    end note
    note right of Archived
        Moved to .archive/. Not loaded
        on the normal tool path. Recoverable
        only by explicit restore verb.
    end note
```

The walk is the literal code at
`hermes-agent/agent/curator.py:255-310`; Liteclaw's `on_idle`
implementation is expected to reproduce the same three branches
(`archive_cutoff`, `stale_cutoff`, `reactivation`).

## 6. Error Paths

The trait returns `anyhow::Result<()>`. Every error path is a host
choice — the trait itself cannot fail except by the host returning
`Err`. Documented scenarios:

| Caller | Failure | Runtime behavior |
|--------|---------|------------------|
| `on_turn_complete` | host returns `Err` (e.g. background-review fork crashed) | runtime logs and continues; conversation turn is **not** rolled back (`docs/code-standards.md` §2.3 — never silently swallow) |
| `on_idle` | host returns `Err` (e.g. LLM consolidation pass failed) | runtime logs and continues; next idle tick will retry when cadence elapses |
| `ToolCallInfo::arguments` | malformed JSON the model emitted | not a hook error — runtime hands the hook the deserialized `serde_json::Value`; the hook may `Err` or skip |
| `ToolCallInfo::result` | `None` (call not yet executed when snapshot was taken) | hook treats the call as in-flight; no `Err` required |
| `SkillEntry::last_used_at` | unparseable ISO-8601 from legacy sidecar | hook should treat as `None` (never used); not a `Result::Err` — this is a parsing invariant in the curator impl |
| `SkillProvenance::Bundled` derivation | `.bundled_manifest` missing on disk | hook should fall back to `User` (the conservative default); no `Err` |
| `ConsolidationConfig::protected_builtins` | empty vec | the curator loses the `plan` exemption — documented behavior, not an error |
| `LearningConfig::enabled = true` with no hook installed | runtime must short-circuit on `Arc<dyn LearningHook>::is_none` | no call, no error; a default `NoopLearningHook` is the recommended `RuntimeBuilder` default |

There is **no fallible constructor** in the module; every type is
plain `serde`-derivable. Round-trip JSON coverage is in
`crates/api/src/learning.rs:425-499`.

## 7. Cross-References

- Parent feature overview: `docs/features/self-improvement-learning-loop/overview.md` *(to land)*
- Mechanism specs:
  - `docs/specs/learning-loop/turn-eval.md` *(to land)*
  - `docs/specs/learning-loop/curator.md` *(to land)*
  - `docs/specs/learning-loop/review.md` *(to land)*
  - `docs/specs/learning-loop/injection.md` *(to land)*
  - `docs/specs/learning-loop/feedback.md` *(to land)*
- Lifecycle diagram: `docs/diagrams/learning-loop-lifecycle.md` *(to land)*
- ADR justifying the separate trait: `docs/decisions/ADR-02-LearningHook.md` *(to land)*
- Architecture rules this module encodes:
  - `docs/architecture.md` §1 (embeddable — zero cost when disabled)
  - `docs/architecture.md` §3 (kernel ABI surface)
  - `docs/architecture.md` §5 (object safety + `Send + Sync`)
- Engineering rules: `docs/code-standards.md` §1 (type safety),
  §2 (error handling), §5 (doc comments)
- Sibling ABI: `docs/abi/memory.md` *(to land — `MemoryStrategy` was
  rejected as a host for this loop per `crates/api/src/learning.rs:30-40`)*
- Progress tracker: `docs/progress-tracker.md` (rows for ADR-02, the
  five specs, the diagram, the parent feature overview)

## 8. Liteclaw Adaptation

Liteclaw keeps the **two** entry points of Hermes's three-loop machinery
(`on_turn_complete`, `on_idle`) and discards the platform-specific bits
(per-profile curator state, CLI verb dispatch, tar.gz backup snapshots).
The trait ships **disabled by default** — `LearningConfig::default()`
returns `enabled: false`, so a host that does not wire
`RuntimeBuilder::learning_hook(...)` pays zero runtime cost
(`docs/architecture.md` §1: "embeddable — no global state, no
mandatory async runtime"). `Bundled` provenance is **derived at read
time** from the `.bundled_manifest` sidecar, never stored, to avoid a
second source of truth when the user runs `hermes update`
(`hermes-agent/tools/skill_usage.py:836-846`).
