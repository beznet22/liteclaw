//! Kernel ABI for the **Skill system** — a pluggable store of on-demand
//! procedural-knowledge documents (SKILL.md) consumed by the agent loop.
//!
//! This module is part of the self-improvement learning-loop feature
//! (see `docs/features/self-improvement-learning-loop/01-skill-provenance-lifecycle.md`).
//! It defines the trait surface that the runtime kernel and any skill backend
//! (the filesystem default, a custom database, an in-memory mock) share. The
//! surface is intentionally split into two traits:
//!
//! - [`Skill`] is a per-skill handle returned by [`SkillStore::get`] /
//!   [`SkillStore::list`] / [`SkillStore::find`]. The implementor owns the
//!   backing persistence — calling [`Skill::set_content`] flushes to whatever
//!   store the originating [`SkillStore`] chose, matching the role of
//!   `SkillsService::write_skill` in
//!   `zeroclaw/crates/zeroclaw-runtime/src/skills/service.rs:154-162`.
//! - [`SkillStore`] is the discovery, CRUD, and query interface that the
//!   agent loop and the `skill_manage` / `skill_view` tools call into.
//!   There is no second implementation in the Liteclaw kernel — drift is
//!   closed by construction
//!   (`zeroclaw/crates/zeroclaw-runtime/src/skills/service.rs:1-3`).
//!
//! Source-of-truth references (all `file:line` citations point to the
//! upstream code that informed this trait surface):
//!
//! | Concern | Source |
//! |---|---|
//! | Canonical skill struct | `zeroclaw/crates/zeroclaw-runtime/src/skills/mod.rs:55-200` |
//! | Canonical frontmatter | `zeroclaw/crates/zeroclaw-runtime/src/skills/frontmatter.rs:19-101` |
//! | Service interface | `zeroclaw/crates/zeroclaw-runtime/src/skills/service.rs:24-80` |
//! | Self-improvement write | `zeroclaw/crates/zeroclaw-runtime/src/skills/improver.rs:13-100` |
//! | Provenance signal | `hermes-agent/tools/skill_provenance.py:1-78` |
//! | Lifecycle telemetry | `hermes-agent/tools/skill_usage.py:1-100, 415-454, 836-846` |
//! | `skill_manage` semantics | `hermes-agent/tools/skill_manager_tool.py:894-984` |
//!
//! **Build note (doc-time only)**: this module uses `#[async_trait]` on
//! [`SkillStore`] and the in-module test suite assumes the same on the
//! test-side `impl SkillStore`. Before this file is compiled, the
//! `liteclaw-api` crate's `Cargo.toml` MUST add:
//!
//! ```toml
//! async-trait = { version = "0.1", default-features = false }
//! ```
//!
//! (The `default-features = false` form mirrors the rustls/cross-compile
//! policy in `docs/architecture.md` §7.) The same `#[cfg(test)]` block
//! uses `#[tokio::test]`, so the test target additionally needs
//! `tokio = { version = "1.38", features = ["macros", "rt"] }` in the
//! dev-dependencies. This file is a doc-first spec — the test block
//! documents what the eventual test suite will assert, and the crate is
//! not expected to build until those two dependencies are declared.

use serde::{Deserialize, Serialize};

use super::learning::{SkillProvenance, SkillState};

/// YAML frontmatter shape for a `SKILL.md` skill document.
///
/// Mirrors the canonical ZeroClaw frontmatter at
/// `zeroclaw/crates/zeroclaw-runtime/src/skills/frontmatter.rs:19-101`
/// with the additions of `tags` and `platforms` carried over from the
/// Liteclaw learning-loop research
/// (`my_research/self-improvement-learning-loop.md:411-423`). The shape
/// is **flat** (no nested `metadata:` block) so the hand-rolled YAML
/// parser used by the reference filesystem backend can cover every
/// field without dragging in a full YAML crate.
///
/// `name` and `description` are required by the open Agent Skills spec
/// (agentskills.io) and by the Hermes loader
/// (`hermes-agent/tools/skill_usage.py:394-412`). `description` is
/// expected to be ≤60 chars per the Hermes skill-authoring standard
/// (`hermes-agent/AGENTS.md` §"Skill authoring standards" item 1); that
/// limit is enforced by the host, not by the type.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SkillFrontmatter {
    /// Skill identifier. Lowercase letters, digits, `-`, `_`, `.` —
    /// the `VALID_NAME_RE` charset at
    /// `hermes-agent/tools/skill_manager_tool.py:168`.
    pub name: String,
    /// One-sentence description injected into the system prompt for
    /// skill discovery (see
    /// `zeroclaw/crates/zeroclaw-runtime/src/skills/mod.rs:1257-1334`).
    pub description: String,
    /// SemVer version. Defaults to `0.1.0` on scaffold
    /// (`zeroclaw/crates/zeroclaw-runtime/src/skills/mod.rs:190-192`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Skill author handle or organisation. Free-form string; the
    /// bundling convention is to credit the human contributor first
    /// (`hermes-agent/AGENTS.md` §"Skill authoring standards" item 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Optional category / domain used as a single directory segment
    /// (see [`SkillStore::create`]). Validated as a single
    /// directory-safe segment by
    /// `hermes-agent/tools/skill_manager_tool.py:192-214`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Free-form tags. Surfaced by the skill picker and the
    /// "available skills" prompt section
    /// (`zeroclaw/crates/zeroclaw-runtime/src/skills/mod.rs:1230-1338`).
    #[serde(default)]
    pub tags: Vec<String>,
    /// OS-gating: `["linux"]`, `["macos", "linux"]`, etc. Empty = all OSes.
    /// See `hermes-agent/AGENTS.md` §"Skill authoring standards" item 3
    /// for the platform-vs-script-imports audit.
    #[serde(default)]
    pub platforms: Vec<String>,
}

/// A single skill handle.
///
/// The handle is **per-skill** (returned by [`SkillStore::get`] / `list` /
/// `find`) rather than a stateless view, because [`Skill::set_content`]
/// is a mutating entry point that may need to flush to the underlying
/// store. The handle therefore owns the canonical read of the skill's
/// metadata; the store is not consulted again on subsequent reads.
///
/// The read methods (`name`, `category`, `description`, `provenance`,
/// `state`, `pinned`, `content`) return `&str` / `Option<&str>` slices
/// borrowed from the handle's internal state. This is a deliberate
/// cost: every read is free, but the handle cannot be sent across
/// tasks that would race on `set_content`'s `&mut self`. Hold the
/// handle in one task at a time — the store is responsible for
/// rebuilding a fresh handle on the next `get` if the consumer
/// crossed a task boundary.
pub trait Skill: Send + Sync {
    /// Skill identifier. Matches the frontmatter `name` field.
    fn name(&self) -> &str;
    /// Optional category / domain used as a single directory segment
    /// (see [`SkillStore::create`]). `None` for uncategorized skills.
    fn category(&self) -> Option<&str>;
    /// One-sentence description injected into the system prompt for
    /// skill discovery.
    fn description(&self) -> &str;
    /// Origin of the skill — determines curator eligibility
    /// (see `SkillProvenance` in `super::learning`). Mirrors the
    /// `provenance()` classifier at
    /// `hermes-agent/tools/skill_usage.py:836-846` and the
    /// `BACKGROUND_REVIEW` sentinel at
    /// `hermes-agent/tools/skill_provenance.py:42-45`. The handle
    /// returns whatever the store last persisted; the value is
    /// stable for the lifetime of the handle.
    fn provenance(&self) -> SkillProvenance;
    /// Lifecycle state of the skill (see `SkillState` in
    /// `super::learning`). Mirrors the `_VALID_STATES` set at
    /// `hermes-agent/tools/skill_usage.py:53-56`. The handle returns
    /// whatever the store last persisted; a curator pass mutates
    /// this through [`SkillStore::list`] filtering, not through the
    /// handle.
    fn state(&self) -> SkillState;
    /// Whether the skill is pinned. Pinned skills are exempt from
    /// every auto-transition and from the LLM consolidation pass —
    /// see `hermes-agent/tools/skill_usage.py:648-651`. Pinned
    /// skills still accept [`Skill::set_content`] and the agent's
    /// edit/patch tools; pin guards only against irrecoverable loss
    /// (`hermes-agent/tools/skill_manager_tool.py:137-161`).
    fn pinned(&self) -> bool;
    /// The SKILL.md content (YAML frontmatter + markdown body).
    /// Borrowed for the lifetime of the handle; callers that need
    /// to outlive the borrow must clone.
    fn content(&self) -> &str;
    /// Replace the SKILL.md content. The implementor is responsible
    /// for crash-safe atomic write (temp file → validate → rename,
    /// the pattern from `SkillImprover::improve_skill` at
    /// `zeroclaw/crates/zeroclaw-runtime/src/skills/improver.rs:46-122`)
    /// and for updating any cached fields (`name`, `description`,
    /// etc.) that the new frontmatter exposed.
    ///
    /// On `Err` the previous content MUST be preserved (atomic-write
    /// guarantee from
    /// `hermes-agent/tools/skill_manager_tool.py:558-565, 654-660`).
    /// The `&mut self` receiver makes the mutation exclusive — no
    /// other read on the same handle is permitted until this future
    /// resolves.
    async fn set_content(&mut self, content: String) -> anyhow::Result<()>;
}

/// Discovery, CRUD, and query interface for the skill library.
///
/// This is the trait the agent loop, the `skill_manage` / `skill_view`
/// tools, and the curator all call into. There is no second
/// implementation in the Liteclaw kernel — drift is closed by
/// construction
/// (`zeroclaw/crates/zeroclaw-runtime/src/skills/service.rs:1-3`).
/// The trait is split from [`Skill`] so the kernel can iterate and
/// fetch without holding a mutating handle.
///
/// All methods are `async` because the filesystem default backing
/// store performs I/O on every call; the trait does not assume
/// in-memory backing. Implementations that DO back with in-memory
/// state should still `async` to keep the trait uniform — the cost
/// of the extra `.await` is negligible next to the unification
/// benefit.
#[async_trait::async_trait]
pub trait SkillStore: Send + Sync {
    /// Create a new skill. Returns the store-specific identifier
    /// (for the filesystem default: the on-disk path).
    ///
    /// `provenance` MUST be recorded at create-time — it is what the
    /// curator filters on. Mirrors the `mark_agent_created` opt-in at
    /// `hermes-agent/tools/skill_usage.py:622-630`, which is fired
    /// automatically when the background review fork creates a skill
    /// (`hermes-agent/tools/skill_provenance.py:42-45` +
    /// `hermes-agent/tools/skill_manager_tool.py:974-976`). The
    /// foreground agent's `skill_manage(action="create")` writes
    /// carry `SkillProvenance::User` and are off-limits to the
    /// curator.
    ///
    /// Implementations MUST validate the frontmatter (presence of
    /// `name` and `description`) before materializing the skill —
    /// the same check the filesystem default performs at
    /// `hermes-agent/tools/skill_manager_tool.py:217-253`.
    async fn create(
        &self,
        name: &str,
        category: Option<&str>,
        content: &str,
        provenance: SkillProvenance,
    ) -> anyhow::Result<String>;

    /// Look up a skill by name. Returns `Ok(None)` (not `Err`) when
    /// the skill does not exist; this matches the not-found path in
    /// `SkillsService::read_skill` at
    /// `zeroclaw/crates/zeroclaw-runtime/src/skills/service.rs:142-152`
    /// and the not-found helper in
    /// `hermes-agent/tools/skill_manager_tool.py:364-398`.
    async fn get(&self, name: &str) -> anyhow::Result<Option<Box<dyn Skill>>>;

    /// Full-content replacement of an existing skill's SKILL.md.
    /// Mirrors `SkillsService::write_skill` at
    /// `zeroclaw/crates/zeroclaw-runtime/src/skills/service.rs:154-162`
    /// and the `_edit_skill` action in
    /// `hermes-agent/tools/skill_manager_tool.py:542-572`. The
    /// store MUST perform the same atomic-write / rollback-on-error
    /// pattern (`hermes-agent/tools/skill_manager_tool.py:558-565`)
    /// and MUST refuse to create a skill that did not previously
    /// exist (use [`SkillStore::create`] for that).
    async fn edit(&self, name: &str, content: &str) -> anyhow::Result<()>;

    /// Delete a skill. Implementations MUST refuse when the skill is
    /// pinned — the pin guard is load-bearing for the curator's
    /// non-destructive contract
    /// (`hermes-agent/tools/skill_manager_tool.py:137-161`,
    /// `hermes-agent/tools/skill_usage.py:137-161`). Refusal is
    /// signalled by returning `Err`, not by silently no-oping.
    /// Mirrors `SkillsService::remove_skill` at
    /// `zeroclaw/crates/zeroclaw-runtime/src/skills/service.rs:181-204`.
    async fn delete(&self, name: &str) -> anyhow::Result<()>;

    /// List skills, optionally filtered by `provenance` and/or
    /// `state`. `None` on either filter means "any". Mirrors
    /// `SkillsService::list_skills` at
    /// `zeroclaw/crates/zeroclaw-runtime/src/skills/service.rs:98-139`
    /// but flattened to a single signature — there is no
    /// `bundle_filter` (that is a ZeroClaw concept that does not
    /// apply to Liteclaw's flat skill layout, see
    /// `my_research/self-improvement-learning-loop.md:357-374`).
    ///
    /// The handle vector is freshly allocated on each call; the
    /// caller owns the returned `Box<dyn Skill>` instances for as
    /// long as they need them.
    async fn list(
        &self,
        provenance: Option<SkillProvenance>,
        state: Option<SkillState>,
    ) -> anyhow::Result<Vec<Box<dyn Skill>>>;

    /// Find skills whose name or description matches `query`. The
    /// matching algorithm is implementation-defined — a filesystem
    /// store may use substring; a database store may use FTS5. The
    /// results MUST be ordered by relevance (best match first) when
    /// the store can compute it. Mirrors the keyword search behind
    /// `skill_manage`'s `find` semantics at
    /// `hermes-agent/tools/skill_manager_tool.py:894-984`.
    async fn find(&self, query: &str) -> anyhow::Result<Vec<Box<dyn Skill>>>;

    /// Pin or unpin a skill. Pinned skills are exempt from every
    /// auto-transition and from the LLM consolidation pass —
    /// `hermes-agent/tools/skill_usage.py:648-651`. Returns `Err`
    /// if the skill does not exist; the agent's edit/patch paths
    /// go through [`SkillStore::edit`] and remain allowed on
    /// pinned skills
    /// (`hermes-agent/tools/skill_manager_tool.py:137-161`).
    /// Pinning has no effect on [`Skill::set_content`] either —
    /// it only guards against destructive transitions
    /// (`delete`, archive, prune).
    async fn set_pinned(&self, name: &str, pinned: bool) -> anyhow::Result<()>;
}

#[cfg(test)]
mod tests {
    //! Spec tests for the Skill ABI.
    //!
    //! These assertions document what the eventual test suite will run
    //! once `liteclaw-api` is wired into the build:
    //!
    //! - **Object-safety compile tests** for both traits — verifies the
    //!   `Box<dyn Skill>` / `Box<dyn SkillStore>` invariant mandated by
    //!   `docs/code-standards.md` §1.5 and `docs/architecture.md` §5.
    //! - **Serde round-trip** for [`SkillFrontmatter`] — confirms
    //!   `#[serde(default)]` and `skip_serializing_if = "Option::is_none"`
    //!   keep the wire form clean and that decoding recovers the
    //!   original value. Mirrors the `prop_fields_matches_struct` and
    //!   `serializes_minimal_skill_without_optional_fields` tests in
    //!   `zeroclaw/crates/zeroclaw-runtime/src/skills/frontmatter.rs:107-132`.
    //! - **Empty store test** — a no-op `SkillStore` returns an empty
    //!   `list` and an empty `find`. Establishes the reference baseline
    //!   that downstream crates can use as a no-skill runtime (analogous
    //!   to `NoopMemory` in `docs/architecture.md` §4.3).

    use super::*;

    /// Compile-time proof that [`Skill`] is object-safe: a
    /// `Box<dyn Skill>` typechecks. Verifies `docs/code-standards.md`
    /// §1.5 and `docs/architecture.md` §5.
    #[allow(dead_code)]
    fn _skill_is_object_safe() {
        let _: Box<dyn Skill>;
    }

    /// Compile-time proof that [`SkillStore`] is object-safe. Verifies
    /// `docs/code-standards.md` §1.5 and `docs/architecture.md` §5.
    #[allow(dead_code)]
    fn _skill_store_is_object_safe() {
        let _: Box<dyn SkillStore>;
    }

    /// `SkillFrontmatter` round-trips through `serde_json` without
    /// losing `None` / empty fields, and `skip_serializing_if` keeps
    /// `None` optionals out of the encoded form. Mirrors the canonical
    /// serialization test in
    /// `zeroclaw/crates/zeroclaw-runtime/src/skills/frontmatter.rs:120-132`.
    #[test]
    fn frontmatter_round_trips_through_serde() {
        let fm = SkillFrontmatter {
            name: "code-review".into(),
            description: "Review pull requests.".into(),
            ..Default::default()
        };
        let json = serde_json::to_value(&fm).expect("serialize");
        assert_eq!(json["name"], "code-review");
        assert_eq!(json["description"], "Review pull requests.");
        // Optionals with `skip_serializing_if = "Option::is_none"` are absent.
        assert!(json.get("version").is_none());
        assert!(json.get("author").is_none());
        assert!(json.get("category").is_none());
        // Vec<String> with `#[serde(default)]` serializes to `[]`,
        // not absent — this is the documented convention.
        assert_eq!(json["tags"], serde_json::json!([]));
        assert_eq!(json["platforms"], serde_json::json!([]));

        let parsed: SkillFrontmatter =
            serde_json::from_value(json).expect("deserialize");
        assert_eq!(parsed, fm);
    }

    /// A `SkillStore` whose only observable behaviour is "no skills
    /// exist" — the reference baseline. Equivalent to the
    /// `NoopMemory` pattern in `docs/architecture.md` §4.3.
    struct EmptySkillStore;

    #[async_trait::async_trait]
    impl SkillStore for EmptySkillStore {
        async fn create(
            &self,
            _name: &str,
            _category: Option<&str>,
            _content: &str,
            _provenance: SkillProvenance,
        ) -> anyhow::Result<String> {
            Ok(String::new())
        }
        async fn get(
            &self,
            _name: &str,
        ) -> anyhow::Result<Option<Box<dyn Skill>>> {
            Ok(None)
        }
        async fn edit(&self, _name: &str, _content: &str) -> anyhow::Result<()> {
            Ok(())
        }
        async fn delete(&self, _name: &str) -> anyhow::Result<()> {
            Ok(())
        }
        async fn list(
            &self,
            _provenance: Option<SkillProvenance>,
            _state: Option<SkillState>,
        ) -> anyhow::Result<Vec<Box<dyn Skill>>> {
            Ok(Vec::new())
        }
        async fn find(
            &self,
            _query: &str,
        ) -> anyhow::Result<Vec<Box<dyn Skill>>> {
            Ok(Vec::new())
        }
        async fn set_pinned(
            &self,
            _name: &str,
            _pinned: bool,
        ) -> anyhow::Result<()> {
            Ok(())
        }
    }

    /// `EmptySkillStore::list` returns an empty `Vec`; `find` does
    /// the same. The default empty behaviour is the only contract a
    /// no-op store needs to satisfy.
    #[tokio::test]
    async fn empty_store_list_returns_empty() {
        let store = EmptySkillStore;
        let listed = store.list(None, None).await.expect("list");
        assert!(listed.is_empty());
        let found = store.find("anything").await.expect("find");
        assert!(found.is_empty());
    }
}
