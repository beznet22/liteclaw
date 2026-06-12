# L2 — Background Review (Per-Turn / Per-Interval Fork)

> Status: **Spec — implementation-ready**. Part of the five-mechanism learning loop described in `docs/features/self-improvement-learning-loop/overview.md`. Sibling specs: `01-skill-provenance.md`, `03-curator.md`, `04-injection.md`, `05-user-profile.md`.

---

## § 1. Purpose

L2 is the per-turn / per-interval review fork. After every conversation turn the runtime calls `LearningHook::on_turn_complete(&turn)` (`crates/api/src/learning.rs:106-108`). If the nudge interval has elapsed, the Liteclaw-provided `BackgroundReview` implementation forks a **lightweight review agent** that:

- Shares the parent's `Provider` instance for prompt-cache parity (`hermes-agent/agent/background_review.py:402-442`).
- Runs with a **restricted tool whitelist** — only memory and skill tools (`hermes-agent/agent/background_review.py:470-483`).
- Inherits the parent's session messages as a *read-only* snapshot (`hermes-agent/agent/background_review.py:485-493`).
- Writes back to the host's `Memory` and `SkillStore` with `write_origin = "background_review"` so the curator can later identify what the review created (`hermes-agent/tools/skill_provenance.py:42-46`, `hermes-agent/tools/skill_manager_tool.py:971-976`).
- Exits when its task returns or hits `max_iterations = 5`.

The main turn is **never blocked**: the review runs via `tokio::spawn` and the foreground response has already returned to the user (`hermes-agent/agent/turn_finalizer.py:391-399`). L2 is the **most time-sensitive** of the five sub-mechanisms — fired every N turns (default 10, `hermes-agent/agent/agent_init.py:1110`,`:1230`) — and is what makes the agent "learn" in real time.

---

## § 2. Source of Truth

Verbatim citations consulted while writing this spec.

| Reference | What it provides |
|-----------|-----------------|
| `hermes-agent/agent/background_review.py:1-608` | Module — prompts (34-233), fork (327-570), dispatcher (573-598) |
| `hermes-agent/agent/turn_context.py:191-215` | `_turns_since_memory` counter increment + trigger gate |
| `hermes-agent/agent/turn_finalizer.py:377-378` | `_iters_since_skill` counter trigger |
| `hermes-agent/agent/turn_finalizer.py:391-399` | `_spawn_background_review` call site (post-response) |
| `hermes-agent/agent/agent_init.py:1110,1230` | Nudge-interval defaults (10, 10) |
| `hermes-agent/tools/skill_provenance.py:1-78` | `write_origin` ContextVar + `is_background_review()` |
| `hermes-agent/tools/skill_manager_tool.py:971-976` | Provenance enforcement on `skill_manage(create)` |
| `crates/api/src/learning.rs:90-128` | `LearningHook` trait (Phase 1 ABI) |
| `crates/api/src/learning.rs:140-155` | `TurnContext` struct |
| `crates/api/src/learning.rs:181-189` | `ReviewType` enum |
| `crates/api/src/learning.rs:196-219` | `NudgeConfig` struct + `Default` |
| `docs/decisions/ADR-02-LearningHook.md` | Trait shape and object-safety rationale |
| `docs/decisions/ADR-03-SkillProvenance.md` | Why `User` / `Agent` / `Bundled` are split |
| `docs/architecture.md:7-22` | Library-not-platform principle (§1) |
| `docs/architecture.md:117-281` | Kernel ABI (§3) |
| `docs/architecture.md:362-471` | Agent Loop + Cancellation (§4.2) |

---

## § 3. Kernel ABI Surface

Copied **verbatim** from `crates/api/src/learning.rs`. The runtime crate (`liteclaw`) re-exports these and provides the `BackgroundReview` implementation; the ABI itself is trait-only.

### 3.1 `LearningHook` trait (`crates/api/src/learning.rs:90-128`)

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

Both methods default-implement to `Ok(())` so hosts can opt into either concern (per-turn review or idle consolidation) without implementing both (`crates/api/src/learning.rs:97-108`).

### 3.2 `TurnContext` struct (`crates/api/src/learning.rs:140-155`)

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

`tool_iteration_count` is what drives the skill-nudge cadence (`crates/api/src/learning.rs:152-154`, mirroring `hermes-agent/agent/turn_finalizer.py:377-378`).

### 3.3 `ReviewType` enum (`crates/api/src/learning.rs:181-189`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewType {
    Memory,
    Skill,
    Combined,
}
```

### 3.4 `NudgeConfig` struct (`crates/api/src/learning.rs:196-219`)

```rust
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct NudgeConfig {
    pub memory_nudge_interval: usize,
    pub skill_nudge_interval: usize,
}

impl Default for NudgeConfig {
    fn default() -> Self {
        Self {
            memory_nudge_interval: 10,
            skill_nudge_interval: 10,
        }
    }
}
```

Both defaults (`10`) match Hermes (`hermes-agent/agent/agent_init.py:1110,1230`).

### 3.5 `BackgroundReview` — runtime implementation (NOT in the ABI)

`BackgroundReview` is the Liteclaw-shipped concrete `LearningHook` (lives in `crates/core/src/learning/background_review.rs`, not the ABI):

```rust
pub struct BackgroundReview {
    config: NudgeConfig,
    runtime: Weak<Runtime>,
    turns_since_memory: AtomicUsize,
    iters_since_skill: AtomicUsize,
    write_origin: WriteOriginCell,
}
```

`Weak<Runtime>` avoids a reference cycle (the runtime owns the hook; the hook needs the runtime to fork). `WriteOriginCell` is the per-hook task-local that replaces Hermes's global `ContextVar` (`hermes-agent/tools/skill_provenance.py:37-40`) — see §9.

---

## § 4. Execution Flow

Numbered end-to-end lifecycle of a single L2 fire.

1. **Turn completes.** The agent loop in `crates/core/src/agent_loop.rs` reaches the end of `chat_session_inner` (`docs/architecture.md:362-471` §4.2). It builds a `TurnContext` from the session's persisted messages, the final assistant response, and the per-turn `tool_iteration_count` accumulator (`crates/api/src/learning.rs:140-155`).

2. **`on_turn_complete` fires.** The runtime calls `learning_hook.on_turn_complete(&turn).await` once. The hook (here `BackgroundReview`) is held as `Arc<dyn LearningHook>` on `Runtime`. Hermes's analogue is the call to `_spawn_background_review` from `agent/turn_finalizer.py:391-399`, gated on `final_response and not interrupted`.

3. **Nudge check — memory counter.** `BackgroundReview` atomically increments `turns_since_memory` (`fetch_add(1, Ordering::AcqRel)`). If `config.memory_nudge_interval > 0` AND the post-increment value is `>= config.memory_nudge_interval`, a **memory review is triggered**. Mirrors `hermes-agent/agent/turn_context.py:209-217` (the same `if (interval > 0 and tool available and store present)` triple guard).

4. **Nudge check — skill counter.** `BackgroundReview` atomically adds `turn.tool_iteration_count` to `iters_since_skill` (`fetch_add(turn.tool_iteration_count, Ordering::AcqRel)`). If `config.skill_nudge_interval > 0` AND the post-addition value is `>= config.skill_nudge_interval`, a **skill review is triggered**. Mirrors `hermes-agent/agent/turn_finalizer.py:377-378` (the `if (interval > 0 and counter >= interval and "skill_manage" in valid_tool_names)` gate).

5. **ReviewType selection.** The hook computes the dispatch type using exactly the rule from `hermes-agent/agent/background_review.py:588-593`:
   - Both triggered → `ReviewType::Combined`
   - Memory only → `ReviewType::Memory`
   - Skill only → `ReviewType::Skill`
   - Neither → return `Ok(())` early (no review runs)

6. **Tool whitelist computation.** The review agent gets only the five learning tools (verified at `hermes-agent/agent/background_review.py:470-476`, scoped to `enabled_toolsets=["memory", "skills"]`): `memory_store`, `memory_recall`, `memory_forget`, `skill_manage`, `skill_view`. No shell, no HTTP, no delegation, no MCP, no browser. The whitelist is computed by filtering `runtime.tools` (the host's registered tool map), so a host can register a `memory_store` variant and the review picks it up automatically.

7. **Fork the review.** `tokio::spawn` a new task that runs `runtime.run_agent_loop_inner` with:
   - `provider = self.runtime.provider.clone()` (`Arc` clone — same instance, shared prompt-cache prefix; mirrors `hermes-agent/agent/background_review.py:402-411`).
   - `tools = self.build_review_tools()` (the whitelist from step 6).
   - `max_iterations = 5` (cheap, fast). Hermes uses `16` (`background_review.py:404`); Liteclaw tightens to `5` per ADR-02 — see §11.
   - `write_origin = WriteOrigin::BackgroundReview` (set into the task-local cell before the agent loop is entered).
   - `system_prompt = self.review_prompt_for(review_type)` (one of the three prompts in §7).
   - `conversation_history = turn.session_messages.clone()` (the snapshot the foreground turn just produced).

8. **Review runs.** Inside the spawned task, the review agent calls `memory_store`, `skill_manage`, etc. as the prompt directs. When `skill_manage(action="create")` runs, the provenance gate at `hermes-agent/tools/skill_manager_tool.py:974-976` (`if is_background_review(): mark_agent_created(name)`) reads the `write_origin` and stamps the new skill as `SkillProvenance::Agent` (see L1 spec).

9. **Review exits.** The review task returns — either because the model emitted a non-tool response (`"Nothing to save."` is the canonical no-op signal, `background_review.py:42,147,231`), the `max_iterations` cap was hit, or an error fired (see §6). The main turn has **already** returned to the user; the review is fire-and-forget. Mirrors `hermes-agent/agent/background_review.py:541-543` (the bare `except Exception as e: logger.warning(...)` is the entire catch — no rethrow).

10. **Counters reset.** Reset happens at trigger time, not exit time — the Hermes pattern at `turn_context.py:217` and `turn_finalizer.py:381`. Each triggered counter is `store(0, Ordering::Release)` inside `on_turn_complete` *before* the spawn, so a second turn arriving while a review is still in flight does not double-fire on the same accumulated count.

---

## § 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Counting: on_turn_complete fires (counter += 1)
    Counting --> Counting: counter < threshold (return Ok)
    Counting --> Triggered: counter >= threshold (reset to 0)
    Triggered --> Forking: ReviewType resolved, build whitelist
    Forking --> Running: tokio::spawn returns JoinHandle
    Running --> Idle: review task returns (success or error)

    note right of Triggered
        Counter reset happens here,
        not at Running -> Idle,
        so concurrent turns
        don't double-trigger.
    end note
```

Parallel state — `write_origin`:

```mermaid
stateDiagram-v2
    [*] --> Foreground
    Foreground --> BackgroundReview: review task entered
    BackgroundReview --> Foreground: review task returned

    note right of BackgroundReview
        Task-local cell — scoped
        to the spawn future, not
        a global ContextVar.
        Concurrent reviews each
        own their own cell.
    end note
```

`write_origin` is read by `SkillManageTool` and `MemoryStoreTool` to stamp provenance (`hermes-agent/tools/skill_manager_tool.py:974-976`). The Liteclaw analogue uses `tokio::task_local!` so each `tokio::spawn`ed review has an independent cell — no collision between two concurrently running reviews (cf. ADR-03 §3).

---

## § 6. Error Paths

Every `Result::Err` case the implementation must handle. Failures **must not propagate to the foreground turn** — the user has already received their response (`hermes-agent/agent/background_review.py:541-543`).

| # | Failure | Action |
|---|---------|--------|
| 1 | `learning_hook.on_turn_complete` returns `Err` | `tracing::warn!(session_id, error)`. Do NOT propagate — the main turn has already succeeded. |
| 2 | `tokio::spawn` fails (runtime shutting down) | `tracing::warn!`; ignore. The next turn won't happen anyway. |
| 3 | Review task panics | Wrap with `AssertUnwindSafe(fut).catch_unwind()`. Log via `tracing::error!(panic = ?p)`. Counters were already reset at trigger time (§4 step 10), so a panic does not leave them stuck. |
| 4 | Review's `Provider::send` returns `Err` | Log via `tracing::warn!` at the review task's top level. Foreground turn is **not** affected. Mirrors `hermes-agent/agent/background_review.py:541-543`. |
| 5 | Review hits `max_iterations = 5` | Return the partial result with `tracing::warn!(iterations = 5, "background review exhausted iteration cap")`. Do not retry. Hermes uses 16 at `background_review.py:404`; Liteclaw uses 5. |
| 6 | `skill_manage` provenance check fails (called outside the review) | Return `ToolResult { success: false, error: "skill_manage(create) requires background review context" }`. Mirrors Hermes's `ContextVar` default at `skill_provenance.py:37-40`. |
| 7 | Counter overflow on extremely long sessions | On the read side, `if counter.load(...).checked_add(turn.tool_iteration_count).is_none() { reset }` — saturating-add semantics. `usize::MAX` is unreachable in practice. |
| 8 | `Weak<Runtime>` upgrade fails (runtime dropped) | Check `self.runtime.upgrade()` first; if `None`, return `Ok(())` silently. |

---

## § 7. Concrete Examples

### 7.1 Registering the hook

```rust
use std::sync::Arc;
use liteclaw::Runtime;
use liteclaw::learning::BackgroundReview;
use liteclaw_api::learning::NudgeConfig;

let runtime = Arc::new_cyclic(|weak| {
    Runtime::builder()
        .learning_hook(Arc::new(BackgroundReview::new(
            NudgeConfig::default(),
            weak.clone(),
        )))
        .build()
        .expect("runtime build failed")
});
```

`Arc::new_cyclic` breaks the reference cycle (runtime owns hook, hook holds `Weak<Runtime>` — see §3.5).

### 7.2 The review fork (the `tokio::spawn` block)

```rust
tokio::spawn(async move {
    let Some(runtime) = runtime_weak.upgrade() else {
        return;
    };
    let review_session = Session::new("background-review");
    let review_prompt = match review_type {
        ReviewType::Memory => MEMORY_REVIEW_PROMPT,
        ReviewType::Skill => SKILL_REVIEW_PROMPT,
        ReviewType::Combined => COMBINED_REVIEW_PROMPT,
    };
    let result = WRITE_ORIGIN
        .scope(WriteOrigin::BackgroundReview, async {
            runtime
                .run_agent_loop_inner(
                    review_session,
                    &review_tools,
                    runtime.provider.clone(),
                    review_prompt,
                    5, // max_iterations
                    conversation_history,
                )
                .await
        })
        .await;
    if let Err(e) = result {
        tracing::warn!(error = %e, "background review failed");
    }
});
```

### 7.3 `MEMORY_REVIEW_PROMPT` — verbatim from `hermes-agent/agent/background_review.py:34-43`

```text
Review the conversation above and consider saving to memory if appropriate.

Focus on:
1. Has the user revealed things about themselves — their persona, desires, preferences, or personal details worth remembering?
2. Has the user expressed expectations about how you should behave, their work style, or ways they want you to operate?

If something stands out, save it using the memory tool. If nothing is worth saving, just say 'Nothing to save.' and stop.
```

### 7.4 `SKILL_REVIEW_PROMPT` — verbatim from `hermes-agent/agent/background_review.py:45-148`

```text
Review the conversation above and update the skill library. Be ACTIVE — most sessions produce at least one skill update, even if small. A pass that does nothing is a missed learning opportunity, not a neutral outcome.

Target shape of the library: CLASS-LEVEL skills, each with a rich SKILL.md and a `references/` directory for session-specific detail. Not a long flat list of narrow one-session-one-skill entries. This shapes HOW you update, not WHETHER you update.

Signals to look for (any one of these warrants action):
  • User corrected your style, tone, format, legibility, or verbosity. Frustration signals like 'stop doing X', 'this is too verbose', 'don't format like this', 'why are you explaining', 'just give me the answer', 'you always do Y and I hate it', or an explicit 'remember this' are FIRST-CLASS skill signals, not just memory signals. Update the relevant skill(s) to embed the preference so the next session starts already knowing.
  • User corrected your workflow, approach, or sequence of steps. Encode the correction as a pitfall or explicit step in the skill that governs that class of task.
  • Non-trivial technique, fix, workaround, debugging path, or tool-usage pattern emerged that a future session would benefit from. Capture it.
  • A skill that got loaded or consulted this session turned out to be wrong, missing a step, or outdated. Patch it NOW.

Preference order — prefer the earliest action that fits, but do pick one when a signal above fired:
  1. UPDATE A CURRENTLY-LOADED SKILL. Look back through the conversation for skills the user loaded via /skill-name or you read via skill_view. If any of them covers the territory of the new learning, PATCH that one first. It is the skill that was in play, so it's the right one to extend.
  2. UPDATE AN EXISTING UMBRELLA (via skills_list + skill_view). If no loaded skill fits but an existing class-level skill does, patch it. Add a subsection, a pitfall, or broaden a trigger.
  3. ADD A SUPPORT FILE under an existing umbrella. Skills can be packaged with three kinds of support files — use the right directory per kind:
     • `references/<topic>.md` — session-specific detail (error transcripts, reproduction recipes, provider quirks) AND condensed knowledge banks: quoted research, API docs, external authoritative excerpts, or domain notes you found while working on the problem. Write it concise and for the value of the task, not as a full mirror of upstream docs.
     • `templates/<name>.<ext>` — starter files meant to be copied and modified (boilerplate configs, scaffolding, a known-good example the agent can `reproduce with modifications`).
     • `scripts/<name>.<ext>` — statically re-runnable actions the skill can invoke directly (verification scripts, fixture generators, deterministic probes, anything the agent should run rather than hand-type each time).
     Add support files via skill_manage action=write_file with file_path starting 'references/', 'templates/', or 'scripts/'. The umbrella's SKILL.md should gain a one-line pointer to any new support file so future agents know it exists.
  4. CREATE A NEW CLASS-LEVEL UMBRELLA SKILL when no existing skill covers the class. The name MUST be at the class level. The name MUST NOT be a specific PR number, error string, feature codename, library-alone name, or 'fix-X / debug-Y / audit-Z-today' session artifact. If the proposed name only makes sense for today's task, it's wrong — fall back to (1), (2), or (3).

User-preference embedding (important): when the user expressed a style/format/workflow preference, the update belongs in the SKILL.md body, not just in memory. Memory captures 'who the user is and what the current situation and state of your operations are'; skills capture 'how to do this class of task for this user'. When they complain about how you handled a task, the skill that governs that task needs to carry the lesson.

If you notice two existing skills that overlap, note it in your reply — the background curator handles consolidation at scale.

Protected skills (DO NOT edit these):
  • Bundled skills (shipped with Hermes, e.g. 'hermes-agent').
  • Hub-installed skills (installed via 'hermes skills install').
Pinned skills (marked via 'hermes curator pin') CAN be improved — pin only blocks deletion/archive/consolidation by the curator, not content updates. Patch them when a pitfall or missing step turns up, same as any other agent-created skill.
If the only skills that need updating are protected, say
'Nothing to save.' and stop.

Do NOT capture (these become persistent self-imposed constraints that bite you later when the environment changes):
  • Environment-dependent failures: missing binaries, fresh-install errors, post-migration path mismatches, 'command not found', unconfigured credentials, uninstalled packages. The user can fix these — they are not durable rules.
  • Negative claims about tools or features ('browser tools do not work', 'X tool is broken', 'cannot use Y from execute_code'). These harden into refusals the agent cites against itself for months after the actual problem was fixed.
  • Session-specific transient errors that resolved before the conversation ended. If retrying worked, the lesson is the retry pattern, not the original failure.
  • One-off task narratives. A user asking 'summarize today's market' or 'analyze this PR' is not a class of work that warrants a skill.

If a tool failed because of setup state, capture the FIX (install command, config step, env var to set) under an existing setup or troubleshooting skill — never 'this tool does not work' as a standalone constraint.

'Nothing to save.' is a real option but should NOT be the default. If the session ran smoothly with no corrections and produced no new technique, just say 'Nothing to save.' and stop. Otherwise, act.
```

For Liteclaw, replace `'hermes-agent'` with the host's bundled-skill identifier and `'hermes skills install'` / `'hermes curator pin'` with the host's equivalent commands when the prompt is embedded — the prompt is a `&'static str` constant in `crates/core/src/learning/prompts.rs` and the host can override via a builder method (see §11).

### 7.5 `COMBINED_REVIEW_PROMPT` — verbatim from `hermes-agent/agent/background_review.py:150-233`

```text
Review the conversation above and update two things:

**Memory**: who the user is. Did the user reveal persona, desires, preferences, personal details, or expectations about how you should behave? Save facts about the user and durable preferences with the memory tool.

**Skills**: how to do this class of task. Be ACTIVE — most sessions produce at least one skill update. A pass that does nothing is a missed learning opportunity, not a neutral outcome.

Target shape of the skill library: CLASS-LEVEL skills with a rich SKILL.md and a `references/` directory for session-specific detail. Not a long flat list of narrow one-session-one-skill entries.

Signals that warrant a skill update (any one is enough):
  • User corrected your style, tone, format, legibility, verbosity, or approach. Frustration is a FIRST-CLASS skill signal, not just a memory signal. 'stop doing X', 'don't format like this', 'I hate when you Y' — embed the lesson in the skill that governs that task so the next session starts fixed.
  • Non-trivial technique, fix, workaround, or debugging path emerged.
  • A skill that was loaded or consulted turned out wrong, missing, or outdated — patch it now.

Preference order for skills — pick the earliest that fits:
  1. UPDATE A CURRENTLY-LOADED SKILL. Check what skills were loaded via /skill-name or skill_view in the conversation. If one of them covers the learning, PATCH it first. It was in play; it's the right place.
  2. UPDATE AN EXISTING UMBRELLA (skills_list + skill_view to find the right one). Patch it.
  3. ADD A SUPPORT FILE under an existing umbrella via skill_manage action=write_file. Three kinds: `references/<topic>.md` for session-specific detail OR condensed knowledge banks (quoted research, API docs excerpts, domain notes) written concise and task-focused; `templates/<name>.<ext>` for starter files meant to be copied and modified; `scripts/<name>.<ext>` for statically re-runnable actions (verification, fixture generators, probes). Add a one-line pointer in SKILL.md so future agents find them.
  4. CREATE A NEW CLASS-LEVEL UMBRELLA when nothing exists. Name at the class level — NOT a PR number, error string, codename, library-alone name, or 'fix-X / debug-Y' session artifact. If the name only fits today's task, fall back to (1), (2), or (3).

User-preference embedding: when the user complains about how you handled a task, update the skill that governs that task — memory alone isn't enough. Memory says 'who the user is and what the current situation and state of your operations are'; skills say 'how to do this class of task for this user'. Both should carry user-preference lessons when relevant.

If you notice overlapping existing skills, mention it — the background curator handles consolidation.

Protected skills (DO NOT edit these):
  • Bundled skills (shipped with Hermes, e.g. 'hermes-agent').
  • Hub-installed skills (installed via 'hermes skills install').
Pinned skills (marked via 'hermes curator pin') CAN be improved — pin only blocks deletion/archive/consolidation by the curator, not content updates. Patch them when a pitfall or missing step turns up, same as any other agent-created skill.
If the only skills that need updating are protected, say
'Nothing to save.' and stop.

Do NOT capture as skills (these become persistent self-imposed constraints that bite you later when the environment changes):
  • Environment-dependent failures: missing binaries, fresh-install errors, post-migration path mismatches, 'command not found', unconfigured credentials, uninstalled packages. The user can fix these — they are not durable rules.
  • Negative claims about tools or features ('browser tools do not work', 'X tool is broken', 'cannot use Y from execute_code'). These harden into refusals the agent cites against itself for months after the actual problem was fixed.
  • Session-specific transient errors that resolved before the conversation ended. If retrying worked, the lesson is the retry pattern, not the original failure.
  • One-off task narratives. A user asking 'summarize today's market' or 'analyze this PR' is not a class of work that warrants a skill.

If a tool failed because of setup state, capture the FIX (install command, config step, env var to set) under an existing setup or troubleshooting skill — never 'this tool does not work' as a standalone constraint.

Act on whichever of the two dimensions has real signal. If genuinely nothing stands out on either, say 'Nothing to save.' and stop — but don't reach for that conclusion as a default.
```

### 7.6 The tool whitelist

```rust
fn build_review_tools(runtime: &Runtime) -> HashMap<String, Arc<dyn Tool>> {
    runtime.tools.iter()
        .filter(|(name, _)| matches!(name.as_str(),
            "memory_store" | "memory_recall" | "memory_forget"
            | "skill_manage" | "skill_view"))
        .map(|(name, tool)| (name.clone(), Arc::clone(tool)))
        .collect()
}
```

The five-name match mirrors Hermes's `enabled_toolsets=["memory", "skills"]` resolution at `hermes-agent/agent/background_review.py:472-474`.

### 7.7 Provenance gate

The `SkillManageTool` reads the task-local write-origin before stamping the created skill — mirrors `hermes-agent/tools/skill_manager_tool.py:974-976`:

```rust
async fn handle_create(&self, name: &str, body: &str) -> Result<()> {
    self.store.create(name, body).await?;
    if WRITE_ORIGIN.try_with(|o| *o == WriteOrigin::BackgroundReview).unwrap_or(false) {
        self.store.set_provenance(name, SkillProvenance::Agent).await?;
    }
    Ok(())
}
```

Foreground writes (no task-local set, or set to `Foreground`) leave the skill as `SkillProvenance::User`. See L1 (`docs/specs/learning-loop/01-skill-provenance.md`).

### 7.8 Counter reset at trigger time

```rust
if memory_triggered { self.turns_since_memory.store(0, Ordering::Release); }
if skill_triggered   { self.iters_since_skill.store(0, Ordering::Release); }
```

Reset happens **before** the spawn so a second turn arriving during the in-flight review does not double-count.

---

## § 8. Cross-References

| Type | Path | Relation |
|------|------|----------|
| ABI | `crates/api/src/learning.rs:90-128` | `LearningHook` trait |
| ABI | `crates/api/src/learning.rs:140-155` | `TurnContext` struct |
| ABI | `crates/api/src/learning.rs:181-189` | `ReviewType` enum |
| ABI | `crates/api/src/learning.rs:196-219` | `NudgeConfig` + `Default` |
| ADR | `ADR-02-LearningHook.md`, `ADR-03-SkillProvenance.md` | Trait shape + provenance rationale |
| Spec | `01-skill-provenance.md`, `03-curator.md`, `04-injection.md`, `05-user-profile.md` | Sibling mechanisms (L1 sets provenance, L3 picks up Agent skills, L4 reads them, L5 persists traits) |
| Diagram | `docs/diagrams/learning-loop-lifecycle.md` | Steps 4-7 of this spec |
| Source | `hermes-agent/agent/background_review.py:1-608` | Reference Python implementation |
| Source | `hermes-agent/tools/skill_provenance.py:1-78`, `skill_manager_tool.py:971-976` | ContextVar + provenance enforcement |
| Source | `hermes-agent/agent/turn_context.py:191-215`, `turn_finalizer.py:377-378` | Memory + skill counters |
| Architecture | `docs/architecture.md` §1, §3, §4.2 | Library-not-platform, Kernel ABI, Agent loop |

---

## § 9. Liteclaw Adaptation

L2 preserves the library-not-platform principle (`docs/architecture.md:7-22` §1) along six axes:

1. **The hook is a field on `Runtime`, not a global.** `Runtime` holds an `Arc<dyn LearningHook>` (`crates/api/src/learning.rs:90`). Two `Runtime` instances in the same process each have independent `BackgroundReview` state — counters, `write_origin` cells, and the `Weak<Runtime>` back-reference are all per-instance. Hermes's module-level `_write_origin` ContextVar at `tools/skill_provenance.py:37-40` works in Hermes because there is exactly one agent process per profile; Liteclaw cannot make that assumption.

2. **The review fork uses `tokio::spawn`, but it is replaceable.** A host that wants a different scheduler (`smol`, a custom thread pool, a Cloudflare Worker `waitUntil`) implements its own `LearningHook` and registers it instead. The ABI is fork-agnostic — `on_turn_complete` is just an `async fn` returning `Result<()>`. See `docs/architecture.md` §4 Cancellation (lines 347-358, 442-449) for the cancellation model the host inherits.

3. **The tool whitelist is host-derived.** `build_review_tools` filters `runtime.tools` by name. The five strings (`memory_store`, `memory_recall`, `memory_forget`, `skill_manage`, `skill_view`) are the *names the host registered*; if the host registered a `memory_store` backed by SQLite, the review uses that one. Hermes hardcodes the toolset names in `enabled_toolsets=["memory", "skills"]` at `background_review.py:472-474` because toolsets are a Hermes concept; Liteclaw has no toolset abstraction, so it filters by tool name directly.

4. **The review runs in the background without blocking.** `tokio::spawn` returns a `JoinHandle`; `on_turn_complete` returns immediately (`Ok(())`) without `.await`ing it. The foreground turn's `Channel::send` has already happened by the time `on_turn_complete` is called (`hermes-agent/agent/turn_finalizer.py:391-399`). No daemon, no separate thread pool, no internal blocking.

5. **The review writes only to host-owned state.** Every write the review can make is via a registered `Tool`. The host owns `Memory`, the host owns `SkillStore` (see `crates/api/src/skills.rs`). The review has zero access to runtime internals.

6. **`write_origin` is task-local, not global.** Hermes uses `contextvars.ContextVar` (`tools/skill_provenance.py:37-40`); ContextVars propagate through Python's async stack but are still process-scoped. Liteclaw uses `tokio::task_local!`, which is scoped to the spawned future and inherits across `.await` points — but does **not** leak to a sibling task. Two concurrent `BackgroundReview` runs (e.g. two `Runtime` instances both firing at once) keep separate provenance contexts (`crates/api/src/learning.rs:25-28` ADR-03 derivation rule).

---

## § 10. Test Strategy

All tests live in `tests/test_background_review.rs` (root-level integration tests, per `AGENTS.md` §Testing). The runtime under test uses an in-memory provider, an in-memory `SkillStore`, and `InMemoryMemory`. No network.

| # | Test | Asserts |
|---|------|---------|
| 1 | `nudge_memory_fires_at_interval` | After 10 `on_turn_complete` calls (each with `tool_iteration_count=0`), a memory review is triggered; `turns_since_memory` resets to 0; `iters_since_skill` is untouched. |
| 2 | `nudge_skill_fires_at_iters` | After turns whose `tool_iteration_count` sums to `>=10`, a skill review is triggered; `iters_since_skill` resets to 0; `turns_since_memory` is untouched. |
| 3 | `nudge_combined_when_both_fire` | Both counters at threshold in the same `on_turn_complete` call → `ReviewType::Combined` is used; both counters reset. |
| 4 | `nudge_zero_disables` | `NudgeConfig { memory_nudge_interval: 0, skill_nudge_interval: 0 }` never triggers, even after 1000 turns. |
| 5 | `review_uses_review_prompt` | A fake provider records the system prompt the review agent sees; assert it equals `MEMORY_REVIEW_PROMPT` / `SKILL_REVIEW_PROMPT` / `COMBINED_REVIEW_PROMPT` literally. |
| 6 | `review_uses_tool_whitelist` | Register `shell`, `http_request`, `memory_store`, `skill_manage` on the runtime. Trigger a review. Assert the review agent's tool map contains exactly `memory_*` and `skill_*`; assert `shell` / `http_request` are absent. |
| 7 | `review_shares_provider` | Assert `Arc::ptr_eq(&review_provider, &foreground_provider)` — the review must reuse the same `Provider` instance for prompt-cache parity. |
| 8 | `review_max_iterations_5` | Configure a provider that always emits a tool call. Trigger a review. Assert the review's iteration counter reaches 5 and stops; the partial result is logged with a warning. |
| 9 | `review_provenance_marks_agent` | The review calls `skill_manage(action="create", name="x")`. After the review returns, assert `SkillStore::provenance("x") == SkillProvenance::Agent`. |
| 10 | `review_does_not_create_user_skill` | Same as test 9 but assert `SkillStore::provenance("x") != SkillProvenance::User`. The opposite of foreground writes. |
| 11 | `review_failure_does_not_fail_main_turn` | The review's provider returns `Err`. Assert `on_turn_complete` returns `Ok(())`. Assert the foreground turn's response is unaffected. |
| 12 | `review_panic_caught_by_catch_unwind` | The review task panics inside the agent loop. Assert no panic propagates to the test; assert the counter was reset (not stuck). Assert `tracing::error!` was emitted with the panic message. |
| 13 | `counter_reset_after_review` | After a review fires, both `turns_since_memory` and `iters_since_skill` (depending on which triggered) are `0`. Verify with atomic load. |
| 14 | `concurrent_reviews_safe` | Spawn 5 `on_turn_complete` calls concurrently, each at the threshold. Assert exactly 5 reviews ran (no double-counting, no missed counts). Assert each review had its own `WRITE_ORIGIN` cell (no provenance leakage). |

Edge-case tests to include alongside: `review_session_isolated` (the review's `Session::id` is `"background-review"`, parent history untouched); `weak_runtime_upgrade_fails_silently` (drop the `Runtime`, call `on_turn_complete` on a dangling clone, assert `Ok(())`); `foreground_skill_create_stays_user` (foreground `skill_manage(create)` outside any review keeps `SkillProvenance::User`).

---

## § 11. Open Questions

1. **Crate location.** Should `BackgroundReview` and the three prompts live in a separate crate (`liteclaw-learning`) or in `liteclaw` core? Per ADR-02 §6, the current decision is **separate crate** — keeps `liteclaw` core lean for hosts that opt out of the learning loop.

2. **Session sharing.** Should the review be a full separate `Runtime` instance or share the parent's? Current decision: **share the `Runtime` and `Provider`, separate `Session`**. The fork uses `runtime.run_agent_loop_inner` with a fresh `Session::new("background-review")`. Hermes's fork at `background_review.py:402-416` constructs a fresh `AIAgent` while inheriting credentials; Liteclaw collapses that into one `Runtime` because the trait surface is already pluggable.

3. **Mid-review cancellation.** Should the spawned review observe `runtime.cancel_token` and abort mid-iteration? Current decision: **yes for shutdown, no for normal flow** — the review observes the runtime's `CancellationToken` (`docs/architecture.md:347-358`) so process-wide shutdown kills it, but a foreground turn does not cancel a review mid-flight. Otherwise a fast user could starve every review.

4. **Per-session `NudgeConfig` overrides.** Should a host be able to set `memory_nudge_interval` differently per session? Current decision: **no, per-Runtime only**. Per-session knobs add a config dimension with no obvious consumer; punt until a host asks for it.

5. **`max_iterations` value.** Hermes uses `16` (`background_review.py:404`); Liteclaw uses `5`. Is `5` enough for a `Combined` review with multiple `skill_manage` writes? Current decision: **start at 5, instrument, raise if reviews routinely hit the cap**. Watch `tracing::warn!(iterations = 5, ...)` frequency from §6 case 5.

6. **Prompt customization.** Should the host override the three review prompts? Current decision: **builder method, default to Liteclaw's static prompts**. The Hermes prompts reference Hermes-specific affordances (`/skill-name`, `hermes skills install`, `hermes curator pin`); a host that does not surface those commands should be able to swap in its own. Track via `BackgroundReviewBuilder::memory_prompt(...)` etc.

7. **Provenance on `memory_store`.** The L2 fork should also stamp memory writes with `write_origin = "background_review"` so the host can distinguish review-written memory from foreground-written memory. Spec'd here but the schema bit lives in `docs/schemas/memory-entries.md` — confirm it has a `write_origin` field. (Hermes: `background_review.py:417-418`.)