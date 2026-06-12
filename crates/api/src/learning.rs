//! Kernel ABI — Self-Improvement Learning Loop
//!
//! This module is the trait surface that lets a host embed a
//! **self-improvement learning loop** into the agent runtime. It is the
//! minimal, embeddable version of Hermes's distinctive background-review /
//! curator machinery, adapted to Liteclaw's "library, not platform"
//! philosophy (`docs/architecture.md` §1).
//!
//! # Feature surface
//!
//! Three things happen in the self-improvement loop, in two execution
//! contexts:
//!
//! 1. **`LearningHook::on_turn_complete`** fires after every conversation
//!    turn (`hermes-agent/agent/background_review.py:573-598`). The host
//!    decides whether to fork a background review, update the user model,
//!    or stay quiet. The cadence is governed by [`NudgeConfig`].
//! 2. **`LearningHook::on_idle`** fires while the runtime is alive but no
//!    user turn is in flight — the slot where the curator consolidates
//!    stale skills and archives orphans
//!    (`hermes-agent/agent/curator.py:198-249`).
//! 3. **Skill governance** — the [`SkillProvenance`] and [`SkillState`]
//!    enums, plus [`SkillEntry`], are the data shape the curator passes
//!    to the hook. Bundled/Hub/Agent classification is **derived at read
//!    time** from the `.bundled_manifest` / `.hub/lock.json` sidecars
//!    (`hermes-agent/tools/skill_usage.py:181-239`,
//!    `hermes-agent/tools/skill_usage.py:836-846`) — it is *not* a stored
//!    field. Liteclaw preserves that distinction.
//!
//! # Design choice — why a separate trait
//!
//! The ZeroClaw codebase has an existing [`MemoryStrategy`] trait that
//! already owns memory consolidation
//! (`zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:431-450`). The ADR
//! that landed this module chose **not** to extend that trait, because
//! the self-improvement loop is broader than memory: it touches skills,
//! provenance, curation, and user-profile state, none of which belong on
//! `MemoryStrategy`. A separate `LearningHook` keeps each trait
//! single-purpose (object-safety is trivial; future per-mechanism
//! sub-traits can extend it).
//!
//! # Spec docs (to land)
//!
//! - Parent feature: `docs/features/self-improvement-learning-loop/overview.md`
//! - Mechanism specs: `docs/specs/learning-loop/{turn-eval,curator,review,injection,feedback}.md`
//! - Diagram: `docs/diagrams/learning-loop-lifecycle.md`
//! - ADR: `docs/decisions/ADR-02-LearningHook.md`
//!
//! # Defaults — match Hermes
//!
//! Every default below is the value Hermes ships. Citations in
//! [`NudgeConfig::default`], [`ConsolidationConfig::default`], and
//! [`LearningConfig::default`] point at the exact Hermes file:line.
//!
//! [`MemoryStrategy`]: https://docs.rs/zeroclaw-api/latest/zeroclaw_api/trait.MemoryStrategy.html

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The integration point between the agent loop and any self-improvement
/// backend (background reviewer, skill curator, user profiler).
///
/// The runtime calls [`on_turn_complete`] once per finished conversation
/// turn, and [`on_idle`] periodically while alive but quiescent. Both
/// methods are default-implemented as no-ops so a host can opt into
/// individual concerns (memory nudges, skill curation, user profiling)
/// without implementing the rest.
///
/// # Object safety
///
/// `LearningHook` is object-safe (`Box<dyn LearningHook>` is valid). It
/// has no generic methods, no `Self` in return position, and the
/// `async fn` desugars to `-> impl Future + Send` under Rust 2024
/// (`docs/architecture.md` §5).
///
/// # Hermes analogue
///
/// The two methods collapse three Hermes surfaces into one trait:
///
/// - `agent.run_conversation`'s post-turn background-review fork
///   (`hermes-agent/agent/background_review.py:573-598`)
/// - `agent/curator.py::maybe_run_curator`'s idle hook
///   (`hermes-agent/agent/curator.py:198-249`)
/// - `agent/turn_finalizer.py`'s post-turn nudge gate
///   (`hermes-agent/agent/turn_finalizer.py:377-378`)
///
/// [`on_turn_complete`]: LearningHook::on_turn_complete
/// [`on_idle`]: LearningHook::on_idle
pub trait LearningHook: Send + Sync {
    /// Called after every conversation turn completes.
    ///
    /// The implementation decides whether to fork a background review,
    /// update the user model, or stay quiet, based on
    /// `NudgeConfig::memory_nudge_interval` (in user turns) and
    /// `NudgeConfig::skill_nudge_interval` (in tool iterations).
    ///
    /// **Default: no-op** — the trait ships disabled (`LearningConfig::default`
    /// has `enabled: false`). Hosts that want self-improvement wire a
    /// concrete implementation via `RuntimeBuilder::learning_hook(...)`.
    ///
    /// # Errors
    ///
    /// Implementations may return `Err`; the runtime logs and continues
    /// (`docs/code-standards.md` §2.3 — never silently swallow).
    async fn on_turn_complete(&self, turn: &TurnContext) -> anyhow::Result<()> {
        Ok(())
    }

    /// Called during idle periods for background maintenance.
    ///
    /// The runtime surfaces this hook while no user turn is in flight
    /// and the runtime is alive. Implementations typically use it for
    /// skill consolidation, memory governance, and protected-builtin
    /// checks. Cadence is governed by `ConsolidationConfig`.
    ///
    /// **Default: no-op** — disabled by default; see
    /// [`LearningConfig::default`].
    ///
    /// # Parameters
    ///
    /// - `idle_duration`: how long the runtime has been quiescent.
    ///   Hosts can use this to batch long-running work (e.g. only
    ///   consolidate after `>= min_idle_hours`).
    async fn on_idle(&self, idle_duration: Duration) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Snapshot of one finished conversation turn, passed to
/// [`LearningHook::on_turn_complete`].
///
/// The runtime populates this from its conversation history and tool
/// dispatch log. It is the only input the hook needs to decide whether
/// to act; the hook does not reach back into the runtime.
///
/// This is the Rust analogue of the implicit `messages_snapshot` that
/// `spawn_background_review_thread` threads through to the forked
/// review agent (`hermes-agent/agent/background_review.py:573-598`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnContext {
    /// Opaque session identifier (matches `Session::id`).
    pub session_id: String,
    /// The user's message that opened this turn.
    pub user_message: String,
    /// The assistant's final text response for this turn.
    pub assistant_response: String,
    /// Every tool call dispatched during this turn, in order.
    pub tool_calls: Vec<ToolCallInfo>,
    /// 1-indexed turn number within the session.
    pub turn_number: usize,
    /// How many tool-iteration rounds the agent loop ran this turn.
    /// Drives the `skill_nudge_interval` cadence check.
    pub tool_iteration_count: usize,
}

/// A single tool call as observed from the agent loop, in the form the
/// learning hook needs to reason about it.
///
/// `arguments` is already deserialized to `serde_json::Value` so the
/// hook can inspect structured fields without re-parsing. `result` is
/// `Some` after execution; the loop records it so the hook can detect
/// failed tool calls without a second round-trip to the runtime.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallInfo {
    /// Tool name (matches `Tool::name()`).
    pub name: String,
    /// Raw arguments as the model emitted them, decoded from JSON.
    pub arguments: serde_json::Value,
    /// Tool result text if execution completed; `None` if the call was
    /// not yet executed when the snapshot was taken (rare).
    pub result: Option<String>,
}

/// Which dimensions of the self-improvement review to run.
///
/// Mirrors the three review prompts in
/// `hermes-agent/agent/background_review.py:34-233`
/// (`_MEMORY_REVIEW_PROMPT`, `_SKILL_REVIEW_PROMPT`, `_COMBINED_REVIEW_PROMPT`).
/// The hook picks one based on which nudges fired this turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewType {
    /// Update memory only (user persona, preferences, durable facts).
    Memory,
    /// Update skills only (class-level instructions, references, templates).
    Skill,
    /// Update both in one pass.
    Combined,
}

/// Cadence knobs that govern when the learning hook fires per turn.
///
/// Defaults match Hermes's `agent._memory_nudge_interval` and
/// `agent._skill_nudge_interval` (verified at
/// `hermes-agent/agent/agent_init.py:1110` and `:1230`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct NudgeConfig {
    /// Fire the memory-nudge check every N user turns. `10` matches
    /// Hermes (`hermes-agent/agent/agent_init.py:1110`,
    /// `hermes-agent/agent/agent_init.py:1118`).
    pub memory_nudge_interval: usize,
    /// Fire the skill-nudge check every N tool iterations. `10` matches
    /// Hermes (`hermes-agent/agent/agent_init.py:1230`,
    /// `hermes-agent/agent/agent_init.py:1233`).
    pub skill_nudge_interval: usize,
}

impl Default for NudgeConfig {
    /// Both intervals default to `10`, matching Hermes's
    /// `agent._memory_nudge_interval = 10` and
    /// `agent._skill_nudge_interval = 10`
    /// (`hermes-agent/agent/agent_init.py:1110`, `:1230`).
    fn default() -> Self {
        Self {
            memory_nudge_interval: 10,
            skill_nudge_interval: 10,
        }
    }
}

/// Cadence knobs that govern background consolidation / archiving.
///
/// Defaults match Hermes's `agent/curator.py` module-level constants
/// (`hermes-agent/agent/curator.py:56-59`):
///
/// - `DEFAULT_INTERVAL_HOURS = 24 * 7` (7 days)
/// - `DEFAULT_MIN_IDLE_HOURS = 2`
/// - `DEFAULT_STALE_AFTER_DAYS = 30`
/// - `DEFAULT_ARCHIVE_AFTER_DAYS = 90`
///
/// `prune_builtins` and `protected_builtins` mirror
/// `tools/skill_usage.py` (`hermes-agent/tools/skill_usage.py:66-68` and
/// `hermes-agent/tools/skill_usage.py:242-260`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsolidationConfig {
    /// How often the curator pass is eligible to run (hours).
    /// `168` = 7 days, matching `DEFAULT_INTERVAL_HOURS`
    /// (`hermes-agent/agent/curator.py:56`).
    pub interval_hours: u64,
    /// Don't run the curator unless the runtime has been idle for at
    /// least this long. `2` matches `DEFAULT_MIN_IDLE_HOURS`
    /// (`hermes-agent/agent/curator.py:57`).
    pub min_idle_hours: u64,
    /// Mark a skill `Stale` after this many days of no use. `30`
    /// matches `DEFAULT_STALE_AFTER_DAYS`
    /// (`hermes-agent/agent/curator.py:58`,
    /// `hermes-agent/agent/curator.py:271`).
    pub stale_after_days: u64,
    /// Archive a skill after this many days of no use. `90` matches
    /// `DEFAULT_ARCHIVE_AFTER_DAYS`
    /// (`hermes-agent/agent/curator.py:59`,
    /// `hermes-agent/agent/curator.py:272`).
    pub archive_after_days: u64,
    /// Whether the curator may prune bundled built-in skills. `true`
    /// matches Hermes's `curator.prune_builtins` default of `True`
    /// (`hermes-agent/tools/skill_usage.py:242-260`).
    pub prune_builtins: bool,
    /// Skills the curator may NEVER archive or consolidate, regardless
    /// of any flag. Defaults to `["plan"]`, matching
    /// `PROTECTED_BUILTIN_SKILLS`
    /// (`hermes-agent/tools/skill_usage.py:66-68`).
    pub protected_builtins: Vec<String>,
}

impl Default for ConsolidationConfig {
    fn default() -> Self {
        Self {
            interval_hours: 168,
            min_idle_hours: 2,
            stale_after_days: 30,
            archive_after_days: 90,
            prune_builtins: true,
            protected_builtins: vec!["plan".to_string()],
        }
    }
}

/// Top-level configuration for the self-improvement loop.
///
/// `LearningConfig::default()` returns `enabled: false` — the loop is
/// opt-in. A host that does not configure a [`LearningHook`] pays **zero
/// runtime cost** (the runtime short-circuits both `on_turn_complete`
/// and `on_idle` calls, per `docs/architecture.md` §1: "embeddable —
/// no global state, no mandatory async runtime").
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LearningConfig {
    /// Per-turn cadence knobs. See [`NudgeConfig`].
    pub nudge: NudgeConfig,
    /// Background-consolidation cadence knobs. See [`ConsolidationConfig`].
    pub consolidation: ConsolidationConfig,
    /// Master switch. `false` (the default) means the runtime never
    /// calls the hook. `true` enables both [`LearningHook::on_turn_complete`]
    /// and [`LearningHook::on_idle`] per their cadence configs.
    pub enabled: bool,
}

/// Where a skill came from.
///
/// **Design note — `Bundled` is derived at read time, not stored.**
/// The `.bundled_manifest` sidecar (one `name:hash` per line) records
/// the set of skills that were seeded from the bundled repo on
/// `hermes update` (`hermes-agent/tools/skill_usage.py:181-201`). The
/// runtime `provenance()` classifier reads that file at query time
/// (`hermes-agent/tools/skill_usage.py:836-846`). Storing `Bundled` as
/// a field would create a second source of truth: when the user runs
/// `hermes update` and the manifest changes, every persisted
/// `Bundled` flag would go stale. Liteclaw preserves the runtime
/// derivation: callers populate `SkillEntry::provenance` by calling
/// the curator's provenance classifier, not by writing a stored bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillProvenance {
    /// Authored by the user (foreground `skill_manage(create)` calls).
    /// See `skill_manager_tool.py:971-976` — only background-review
    /// calls mark a skill agent-created.
    User,
    /// Authored by the agent in a background-review fork
    /// (`hermes-agent/tools/skill_provenance.py:75-78`,
    /// `hermes-agent/tools/skill_manager_tool.py:974-976`).
    Agent,
    /// Seeded from the bundled repo. **Derived at read time** from
    /// `.bundled_manifest`, never stored
    /// (`hermes-agent/tools/skill_usage.py:181-239`,
    /// `hermes-agent/tools/skill_usage.py:836-846`).
    Bundled,
}

/// Lifecycle state of a skill from the curator's perspective.
///
/// Mirrors `STATE_ACTIVE` / `STATE_STALE` / `STATE_ARCHIVED` in
/// `hermes-agent/tools/skill_usage.py:53-55`. The curator's
/// auto-transition walk (`hermes-agent/agent/curator.py:255-310`) moves
/// a skill `Active → Stale → Archived` based on `latest_activity_at`
/// and the configured `stale_after_days` / `archive_after_days` cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillState {
    /// Default. Skill is in active rotation and may be loaded.
    Active,
    /// Skill has been unused for `> stale_after_days`. Still loadable
    /// but visible to the curator as a transition candidate
    /// (`hermes-agent/agent/curator.py:302-304`).
    Stale,
    /// Skill has been unused for `> archive_after_days`. Curated to
    /// `~/.hermes/skills/.archive/` — recoverable but not loaded
    /// (`hermes-agent/agent/curator.py:298-300`).
    Archived,
}

/// One skill as the curator sees it.
///
/// The curator reads these from the filesystem (SKILL.md frontmatter)
/// and the `.usage.json` sidecar (`hermes-agent/tools/skill_usage.py`),
/// then hands them to the learning hook for governance decisions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillEntry {
    /// Skill `name:` field (matches `SKILL.md` frontmatter).
    pub name: String,
    /// Category bucket (e.g. `web-development`, `mlops`). `None` for
    /// uncategorized skills.
    pub category: Option<String>,
    /// Full SKILL.md body, including frontmatter.
    pub content: String,
    /// Provenance classification. See [`SkillProvenance`] for the
    /// runtime-derivation rule.
    pub provenance: SkillProvenance,
    /// Lifecycle state. See [`SkillState`].
    pub state: SkillState,
    /// `true` = exempt from every auto-transition and the LLM
    /// consolidation pass. Pinned skills can still be patched by
    /// `skill_manage` (pin blocks archive/consolidate, not edits)
    /// — see `hermes-agent/agent/curator.py:17` invariants.
    pub pinned: bool,
    /// ISO-8601 UTC creation timestamp. Seeded at first sight for
    /// built-ins (`hermes-agent/agent/curator.py:282-287`).
    pub created_at: String,
    /// Cumulative count of `skill_view` invocations.
    /// Source: `bump_view` at `hermes-agent/tools/skill_usage.py:587-596`.
    pub usage_count: u64,
    /// ISO-8601 UTC timestamp of the most recent use. `None` if never
    /// used. Source: `last_used_at` field, bumped by
    /// `hermes-agent/tools/skill_usage.py:599-608`.
    pub last_used_at: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compile-time assertion that the trait is object-safe
    /// (`docs/architecture.md` §5, `docs/code-standards.md` §1.5).
    #[allow(dead_code)]
    fn _assert_object_safe() {
        let _: Box<dyn LearningHook>;
    }

    #[test]
    fn nudge_config_default_matches_hermes() {
        // 10 / 10 verified at hermes-agent/agent/agent_init.py:1110, 1230.
        let n = NudgeConfig::default();
        assert_eq!(n.memory_nudge_interval, 10);
        assert_eq!(n.skill_nudge_interval, 10);
    }

    #[test]
    fn consolidation_config_default_matches_hermes() {
        // 168/2/30/90 verified at hermes-agent/agent/curator.py:56-59.
        let c = ConsolidationConfig::default();
        assert_eq!(c.interval_hours, 168);
        assert_eq!(c.min_idle_hours, 2);
        assert_eq!(c.stale_after_days, 30);
        assert_eq!(c.archive_after_days, 90);
        assert!(c.prune_builtins);
        // "plan" is the lone protected built-in at
        // hermes-agent/tools/skill_usage.py:66-68.
        assert_eq!(c.protected_builtins, vec!["plan".to_string()]);
    }

    #[test]
    fn learning_config_default_is_disabled() {
        // Zero-cost-when-disabled is a load-bearing promise
        // (docs/architecture.md §1: "embeddable").
        let l = LearningConfig::default();
        assert!(!l.enabled);
    }

    #[test]
    fn skill_provenance_round_trips_json() {
        for variant in [
            SkillProvenance::User,
            SkillProvenance::Agent,
            SkillProvenance::Bundled,
        ] {
            let json = serde_json::to_string(&variant).unwrap();
            let back: SkillProvenance = serde_json::from_str(&json).unwrap();
            assert_eq!(variant, back);
        }
    }

    #[test]
    fn skill_state_round_trips_json() {
        for variant in [
            SkillState::Active,
            SkillState::Stale,
            SkillState::Archived,
        ] {
            let json = serde_json::to_string(&variant).unwrap();
            let back: SkillState = serde_json::from_str(&json).unwrap();
            assert_eq!(variant, back);
        }
    }

    #[test]
    fn skill_entry_round_trips_json() {
        let entry = SkillEntry {
            name: "plan".to_string(),
            category: Some("meta".to_string()),
            content: "---\nname: plan\n---\n".to_string(),
            provenance: SkillProvenance::Bundled,
            state: SkillState::Active,
            pinned: true,
            created_at: "2026-06-12T00:00:00Z".to_string(),
            usage_count: 7,
            last_used_at: Some("2026-06-12T00:05:00Z".to_string()),
        };
        let json = serde_json::to_string(&entry).unwrap();
        let back: SkillEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(back.name, "plan");
        assert_eq!(back.provenance, SkillProvenance::Bundled);
        assert_eq!(back.state, SkillState::Active);
        assert!(back.pinned);
        assert_eq!(back.usage_count, 7);
        assert_eq!(back.last_used_at.as_deref(), Some("2026-06-12T00:05:00Z"));
    }

    #[test]
    fn turn_context_round_trips_json() {
        let turn = TurnContext {
            session_id: "s-1".to_string(),
            user_message: "hello".to_string(),
            assistant_response: "hi".to_string(),
            tool_calls: vec![ToolCallInfo {
                name: "echo".to_string(),
                arguments: serde_json::json!({"message": "hello"}),
                result: Some("hello".to_string()),
            }],
            turn_number: 3,
            tool_iteration_count: 1,
        };
        let json = serde_json::to_string(&turn).unwrap();
        let back: TurnContext = serde_json::from_str(&json).unwrap();
        assert_eq!(back.session_id, "s-1");
        assert_eq!(back.turn_number, 3);
        assert_eq!(back.tool_calls.len(), 1);
        assert_eq!(back.tool_calls[0].name, "echo");
        assert_eq!(
            back.tool_calls[0].arguments,
            serde_json::json!({"message": "hello"})
        );
        assert_eq!(back.tool_calls[0].result.as_deref(), Some("hello"));
    }
}
