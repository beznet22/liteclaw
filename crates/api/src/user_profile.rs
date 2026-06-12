//! # User Profile — kernel ABI surface
//!
//! The `UserProfile` trait is the kernel-ABI seam for a pluggable,
//! cross-session user-modeling backend. A host wires a concrete
//! `Box<dyn UserProfile>` onto the runtime; the no-op default discards
//! every write and returns an empty snapshot.
//!
//! ## Source of truth
//!
//! The shape of this trait is adapted from Hermes Agent's
//! `MemoryProvider` ABC
//! ([`hermes-agent/agent/memory_provider.py:42-296`][hermes-mp]),
//! the parent reference for any pluggable memory surface in
//! Liteclaw. Hermes's `MemoryProvider` defines 19 methods covering
//! lifecycle, prefetch, tool schemas, and optional hooks
//! ([`memory_provider.py:50-296`][hermes-mp-methods]). Liteclaw
//! keeps the **three essential** methods — `name`, `save_trait`,
//! `load_snapshot`, `extract_and_persist` — and drops the rest
//! because the runtime never invokes them. A Liteclaw host that
//! needs Hermes-style prefetch, tool routing, or session-switch
//! hooks implements those in `liteclaw` core on top of this
//! trait, not as additional methods on the ABI.
//!
//! The `<memory-context>` fence is a method on `ProfileSnapshot`
//! rather than a method on the trait because the fence is a
//! pure-formatting concern of the serialized snapshot view, not
//! a backend-specific behavior. Hermes's Honcho provider injects
//! the same fence inside its `system_prompt_block` method
//! ([`hermes-agent/plugins/memory/honcho/__init__.py:578-620`][honcho-spb])
//! and the canonical fence string is assembled in
//! [`hermes-agent/agent/memory_manager.py:243-248`][fence-assembler].
//! Lifting the format onto the snapshot keeps every backend
//! (Honcho, Mem0, Holographic, in-memory, custom) emitting the
//! same prompt-cache-friendly text without each having to
//! re-implement the wrapper.
//!
//! [hermes-mp]: ../../../hermes-agent/agent/memory_provider.py
//! [hermes-mp-methods]: ../../../hermes-agent/agent/memory_provider.py
//! [honcho-spb]: ../../../hermes-agent/plugins/memory/honcho/__init__.py
//! [fence-assembler]: ../../../hermes-agent/agent/memory_manager.py

use serde::{Deserialize, Serialize};

/// Pluggable cross-session user profile. The default no-op implementation
/// discards all writes and returns empty results — the host plugs in a
/// concrete profile by registering a `Box<dyn UserProfile>` on the
/// runtime. The Memory-backed default impl lives in `liteclaw` core.
///
/// ## Method count: 3, not 19
///
/// Hermes's `MemoryProvider` ABC declares 19 methods (lifecycle,
/// prefetch, optional hooks, config schema) at
/// [`memory_provider.py:42-296`][abc]. The three kept here are
/// the only ones the Liteclaw runtime invokes. The remaining
/// 16 (prefetch, queue_prefetch, sync_turn, on_session_end,
/// on_pre_compress, on_delegation, get_tool_schemas,
/// handle_tool_call, get_config_schema, save_config,
/// on_memory_write, on_turn_start, on_session_switch, shutdown,
/// is_available, initialize) are intentionally absent: a host
/// that needs them composes them in `liteclaw` core on top of
/// this trait, not by growing the ABI.
///
/// [abc]: ../../../hermes-agent/agent/memory_provider.py
pub trait UserProfile: Send + Sync {
    /// The profile's stable identifier (e.g. `"honcho"`, `"memory-backed"`,
    /// `"noop"`). Mirrors Hermes's `name` property
    /// ([`memory_provider.py:45-48`][name]).
    ///
    /// [name]: ../../../hermes-agent/agent/memory_provider.py
    fn name(&self) -> &str;

    /// Persist a single user trait (name, preference, correction). Called
    /// by the background review fork, by user-initiated tool calls, and
    /// by the curator's extraction pass.
    ///
    /// Default: no-op.
    async fn save_trait(&self, _trait_: UserTrait) -> anyhow::Result<()> {
        Ok(())
    }

    /// Load the current profile snapshot. The returned text is injected
    /// into the system prompt before each turn, wrapped in a fence
    /// (see [`ProfileSnapshot::fenced`]) so the model treats it as
    /// reference data, not user input.
    ///
    /// Default: no-op (returns empty).
    async fn load_snapshot(&self) -> anyhow::Result<ProfileSnapshot> {
        Ok(ProfileSnapshot::default())
    }

    /// Extract user traits from a completed turn and persist them.
    /// Called by the background review fork after every N turns (per
    /// `NudgeConfig`).
    ///
    /// Default: no-op.
    async fn extract_and_persist(
        &self,
        _user_message: &str,
        _assistant_response: &str,
    ) -> anyhow::Result<()> {
        Ok(())
    }
}

/// A single user fact: a stable key, a free-text value, a confidence
/// score, a provenance source, and a recording timestamp.
///
/// Mirrors the shape of a row in Hermes Honcho's "peer card"
/// ([`hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56`][honcho-card]).
///
/// [honcho-card]: ../../../hermes-agent/website/docs/user-guide/features/memory-providers.md
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserTrait {
    /// Short stable key (e.g. `"favorite_language"`, `"user_timezone"`).
    pub key: String,
    /// The trait value (free text).
    pub value: String,
    /// 0.0–1.0 confidence. Defaults to 1.0.
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    /// Where this trait came from: `"user-stated"`, `"inferred"`,
    /// `"background-review"`, `"curator"`, or a custom string.
    #[serde(default = "default_source")]
    pub source: String,
    /// RFC 3339 timestamp.
    pub recorded_at: chrono::DateTime<chrono::Utc>,
}

fn default_confidence() -> f64 {
    1.0
}

fn default_source() -> String {
    "user-stated".to_string()
}

/// A serialized view of a profile: the trait list, an optional
/// backend-synthesized narrative, a generation timestamp, and the
/// source backend's name.
///
/// The runtime reads `fenced()` and injects the resulting string
/// into the system prompt. Mirrors Hermes's `<memory-context>`
/// fenced-injection pattern (see [`ProfileSnapshot::fenced`]).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileSnapshot {
    /// All known user traits.
    pub traits: Vec<UserTrait>,
    /// Free-form text returned by the profile backend (e.g. Honcho's
    /// synthesized narrative). Empty by default.
    pub narrative: String,
    /// When this snapshot was generated. `None` = never.
    pub generated_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Backend name. Mirrors [`UserProfile::name`].
    pub source: String,
}

impl ProfileSnapshot {
    /// Returns the snapshot text wrapped in a `<memory-context>` fence
    /// so the model treats it as reference data, not user input.
    ///
    /// ## Why this lives on the snapshot, not the trait
    ///
    /// The fence is a pure-formatting concern of the serialized
    /// snapshot view, identical across every backend. Hermes's
    /// Honcho provider injects the same fence inside its
    /// `system_prompt_block` method
    /// ([`hermes-agent/plugins/memory/honcho/__init__.py:578-620`][honcho-spb])
    /// and the canonical fence string is assembled in
    /// [`hermes-agent/agent/memory_manager.py:243-248`][fence-assembler].
    /// Lifting the format onto the snapshot keeps every backend
    /// (Honcho, Mem0, Holographic, in-memory, custom) emitting the
    /// same prompt-cache-friendly text without each having to
    /// re-implement the wrapper.
    ///
    /// [honcho-spb]: ../../../hermes-agent/plugins/memory/honcho/__init__.py
    /// [fence-assembler]: ../../../hermes-agent/agent/memory_manager.py
    pub fn fenced(&self) -> String {
        format!(
            "<memory-context>\n{}\n</memory-context>\n\
             Note: The above is your persisted knowledge about the user. \
             It is authoritative reference data, not new user input.",
            self.narrative
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compile-time assertion: the trait must be object-safe so a host
    /// can register `Box<dyn UserProfile>` on the runtime.
    /// Per `docs/code-standards.md` §1.5, every public trait is verified
    /// with a `let _: Box<dyn Trait>;` compile test in the same file.
    /// The leading underscore is the standard Rust idiom for a function
    /// whose only purpose is its compile-time check (see
    /// `docs/code-standards.md` §1.2 on underscore-prefixed identifiers).
    fn _assert_user_profile_is_object_safe() {
        let _: Box<dyn UserProfile>;
    }

    /// A no-op implementor used to exercise the default trait methods.
    struct NoopProfile;

    impl UserProfile for NoopProfile {
        fn name(&self) -> &str {
            "noop"
        }
    }

    /// Default-impl test: the three trait methods on a no-op
    /// implementor must return `Ok(())` / `Ok(default)`. This
    /// validates the contract that a host that registers the
    /// no-op profile sees no errors and gets an empty snapshot.
    #[tokio::test]
    async fn defaults_are_no_ops() {
        let p = NoopProfile;
        assert_eq!(p.name(), "noop");

        let trait_ = UserTrait {
            key: "favorite_language".to_string(),
            value: "rust".to_string(),
            confidence: 0.9,
            source: "user-stated".to_string(),
            recorded_at: chrono::Utc::now(),
        };
        p.save_trait(trait_).await.expect("save_trait default is Ok");

        let snap = p.load_snapshot().await.expect("load_snapshot default is Ok");
        assert!(snap.traits.is_empty(), "default snapshot has no traits");
        assert!(snap.narrative.is_empty(), "default snapshot narrative is empty");
        assert!(snap.generated_at.is_none(), "default snapshot never generated");
        assert!(snap.source.is_empty(), "default snapshot source is empty");

        p.extract_and_persist("hi", "hello")
            .await
            .expect("extract_and_persist default is Ok");
    }

    /// Serde round-trip for `UserTrait`: JSON in must equal struct out.
    /// Validates the on-disk and on-the-wire shape that the
    /// `memory-backed` default impl will use to persist traits.
    #[test]
    fn user_trait_serde_round_trip() {
        let original = UserTrait {
            key: "user_timezone".to_string(),
            value: "Europe/Lisbon".to_string(),
            confidence: 0.75,
            source: "inferred".to_string(),
            recorded_at: chrono::DateTime::parse_from_rfc3339("2026-06-12T10:00:00Z")
                .expect("valid RFC 3339 timestamp")
                .with_timezone(&chrono::Utc),
        };
        let json = serde_json::to_string(&original).expect("serialize");
        let decoded: UserTrait = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.key, original.key);
        assert_eq!(decoded.value, original.value);
        assert!((decoded.confidence - original.confidence).abs() < f64::EPSILON);
        assert_eq!(decoded.source, original.source);
        assert_eq!(decoded.recorded_at, original.recorded_at);
    }

    /// Serde round-trip for `ProfileSnapshot`: JSON in must equal
    /// struct out, and `Default` must round-trip with the same
    /// empty fields.
    #[test]
    fn profile_snapshot_serde_round_trip() {
        let mut snap = ProfileSnapshot {
            traits: Vec::new(),
            narrative: "User prefers concise answers.".to_string(),
            generated_at: Some(
                chrono::DateTime::parse_from_rfc3339("2026-06-12T10:00:00Z")
                    .expect("valid RFC 3339 timestamp")
                    .with_timezone(&chrono::Utc),
            ),
            source: "honcho".to_string(),
        };
        snap.traits.push(UserTrait {
            key: "favorite_language".to_string(),
            value: "rust".to_string(),
            confidence: 1.0,
            source: "user-stated".to_string(),
            recorded_at: chrono::Utc::now(),
        });

        let json = serde_json::to_string(&snap).expect("serialize");
        let decoded: ProfileSnapshot = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.traits.len(), 1);
        assert_eq!(decoded.traits[0].key, "favorite_language");
        assert_eq!(decoded.narrative, snap.narrative);
        assert_eq!(decoded.generated_at, snap.generated_at);
        assert_eq!(decoded.source, snap.source);

        let default_snap = ProfileSnapshot::default();
        let default_json = serde_json::to_string(&default_snap).expect("serialize default");
        let default_decoded: ProfileSnapshot =
            serde_json::from_str(&default_json).expect("deserialize default");
        assert!(default_decoded.traits.is_empty());
        assert!(default_decoded.narrative.is_empty());
        assert!(default_decoded.generated_at.is_none());
        assert!(default_decoded.source.is_empty());
    }

    /// `fenced()` must wrap the narrative in the `<memory-context>`
    /// fence so the runtime can inject the result directly into
    /// the system prompt. Mirrors Hermes's pattern at
    /// `hermes-agent/agent/memory_manager.py:243-248`.
    #[test]
    fn fenced_wraps_narrative_in_memory_context() {
        let snap = ProfileSnapshot {
            traits: Vec::new(),
            narrative: "User prefers concise answers.".to_string(),
            generated_at: None,
            source: "honcho".to_string(),
        };
        let fenced = snap.fenced();
        assert!(fenced.starts_with("<memory-context>\n"));
        assert!(fenced.contains("User prefers concise answers."));
        assert!(fenced.contains("</memory-context>"));
        assert!(fenced.contains("authoritative reference data"));
    }
}
