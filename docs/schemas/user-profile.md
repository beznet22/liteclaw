# UserTrait / ProfileSnapshot Schema

> **Status**: Schema spec. Documents the Phase 1 ABI surface for
> cross-session user-modeling data: the `UserTrait` record, the
> `ProfileSnapshot` view, and the `<memory-context>` fence produced
> by `ProfileSnapshot::fenced()`. No new types are introduced.
>
> **Source of truth**: `crates/api/src/user_profile.rs:1-322` (the
> ABI + tests); `docs/specs/learning-loop/05-user-profile-builder.md:1-426`
> (L5 spec); `docs/specs/integrations/memory-providers.md:1-383`
> (integration spec); `hermes-agent/agent/memory_manager.py:235-249`
> (fence assembler); `hermes-agent/plugins/memory/honcho/__init__.py:578-620`
> (Honcho `system_prompt_block`);
> `hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56`
> (Honcho peer-card model); `docs/architecture.md` §1, §3, §3.4;
> `docs/code-standards.md` §1, §2, §5.

---

## § 1. Purpose

`UserTrait` is a single user-modeling fact: a stable key, a value, a
confidence score, a provenance source, and a recording timestamp
(`crates/api/src/user_profile.rs:113-127`). `ProfileSnapshot` is the
full trait list plus a free-form narrative returned by
`UserProfile::load_snapshot()` (`crates/api/src/user_profile.rs:81-89`)
and injected into the system prompt, wrapped in a `<memory-context>`
fence (`crates/api/src/user_profile.rs:158-184`). The fence tells the
model to treat the text as authoritative reference data, not new user
input — the same pattern assembled in
`hermes-agent/agent/memory_manager.py:243-249`.

The default implementation (`MemoryBackedUserProfile`, §3) stores
`UserTrait`s in the host's `Memory` backend under `category: Core` and
the `user_trait:` key prefix
(`docs/specs/learning-loop/05-user-profile-builder.md:201-235`). The
Honcho-style provider stores them in a remote service and emits a
synthesized `narrative` alongside the trait list
(`hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56`).

The trait is the kernel-ABI seam; a host wires a concrete
`Box<dyn UserProfile>` onto the runtime, and the no-op default
discards every write and returns an empty snapshot
(`crates/api/src/user_profile.rs:5-7, 64-103`).

---

## § 2. Schema Definition

### § 2.1 Rust struct — `UserTrait`

Verbatim from `crates/api/src/user_profile.rs:113-127` (defaults at
lines `119, 123, 129-135`):

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserTrait {
    pub key: String,                        // e.g. "favorite_color", "user_timezone"
    pub value: String,                      // the value (free text)
    pub confidence: f64,                    // 0.0–1.0; defaults to 1.0
    pub source: String,                     // "user-stated" | "inferred" | "background-review" | "curator" | custom
    pub recorded_at: chrono::DateTime<chrono::Utc>,
}
```

`confidence` defaults to `1.0` via `serde(default = "default_confidence")`
(`crates/api/src/user_profile.rs:119, 129-131`); `source` defaults to
`"user-stated"` (`crates/api/src/user_profile.rs:123, 133-135`). The
shape mirrors a row in Honcho's "peer card"
(`hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56`).

### § 2.2 Rust struct — `ProfileSnapshot`

Verbatim from `crates/api/src/user_profile.rs:145-155`:

```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileSnapshot {
    pub traits: Vec<UserTrait>,
    pub narrative: String,                 // free-form text (e.g. Honcho's synthesized narrative)
    pub generated_at: Option<chrono::DateTime<chrono::Utc>>,
    pub source: String,                     // mirrors UserProfile::name()
}
```

`snapshot.source` mirrors the `name()` of the `UserProfile` that
produced it — e.g. `"memory-backed"` for the default, `"honcho"` for
a Honcho client (`crates/api/src/user_profile.rs:153-154`).

### § 2.3 The fenced output — `ProfileSnapshot::fenced()`

Verbatim from `crates/api/src/user_profile.rs:177-185`. The fence
string is byte-stable across every backend so the prompt-cache prefix
stays valid when a host swaps providers mid-session
(`crates/api/src/user_profile.rs:24-35, 161-176`,
`hermes-agent/agent/memory_manager.py:235-249`).

```rust
impl ProfileSnapshot {
    pub fn fenced(&self) -> String {
        format!(
            "<memory-context>\n{}\n</memory-context>\n\
             Note: The above is your persisted knowledge about the user. \
             It is authoritative reference data, not new user input.",
            self.narrative
        )
    }
}
```

`fenced()` is a pure formatter; it cannot fail
(`docs/specs/learning-loop/05-user-profile-builder.md:184`).

### § 2.4 JSON wire format

The format produced by `serde_json::to_string(&snapshot)` for
cross-provider portability (e.g. Honcho export). The shape matches the
on-disk form used by `MemoryBackedUserProfile`
(`docs/specs/learning-loop/05-user-profile-builder.md:201-235`):

```json
{
  "traits": [
    {
      "key": "favorite_color",
      "value": "blue",
      "confidence": 1.0,
      "source": "user-stated",
      "recorded_at": "2026-06-01T10:30:00Z"
    },
    {
      "key": "uses_rust_daily",
      "confidence": 0.7,
      "source": "inferred",
      "recorded_at": "2026-06-12T10:30:00Z"
    }
  ],
  "narrative": "- favorite_color: blue\n- uses_rust_daily: true",
  "generated_at": "2026-06-12T10:35:00Z",
  "source": "memory-backed"
}
```

---

## § 3. Storage Backends

Each backend is a concrete `impl UserProfile` registered on the
runtime via `RuntimeBuilder::user_profile(Box::new(impl))`
(`docs/specs/integrations/memory-providers.md:87-98, 110`).

- **Default (`MemoryBackedUserProfile`)** — each `UserTrait` is stored
  as a `MemoryEntry` with `key: "user_trait:{key}"`, `content:
  serde_json::to_string(&trait)`, `category: Core`
  (`docs/specs/learning-loop/05-user-profile-builder.md:201-235`).
  `load_snapshot` filters `Memory::list(Some(&Core), None)` by
  `key.starts_with("user_trait:")` and joins `- key: value` lines
  into the `narrative`
  (`docs/specs/learning-loop/05-user-profile-builder.md:209-220`).
- **Honcho** — snapshot from `/v3/peers/{peer_name}/card`; the
  response's `facts` array maps to `UserTrait::traits`, the `summary`
  field maps to `ProfileSnapshot::narrative`. `extract_and_persist`
  POSTs to `/v3/peers/{peer_name}/messages`; an explicit `save_trait`
  override POSTs to `/v3/peers/{peer_name}/conclusions`
  (`docs/specs/learning-loop/05-user-profile-builder.md:251, 265-274`,
  `docs/specs/integrations/memory-providers.md:115-117`).
- **Mem0** — snapshot from `/v1/memories/?user_id={user_id}`;
  `extract_and_persist` POSTs to `/v1/memories/`
  (`docs/specs/integrations/memory-providers.md:120-121`).
- **Custom** — any backend by implementing `UserProfile`
  (`docs/specs/integrations/memory-providers.md:189-192`).

The runtime auto-registers `MemoryBackedUserProfile` iff the host
calls `RuntimeBuilder::memory(...)` and does NOT explicitly call
`RuntimeBuilder::user_profile(...)`
(`docs/specs/learning-loop/05-user-profile-builder.md:380`). With
neither, the runtime uses the trait-level no-op and `fenced()`
produces the empty-body form
(`docs/specs/learning-loop/05-user-profile-builder.md:380`).

The reqwest client for any HTTP-backed provider is built with
`default-features = false` and the `rustls-tls` feature, per
`docs/code-standards.md` §3.4.

---

## § 4. Validation

Validation runs at the trait boundary, not at the storage layer
(matching the `Memory` backend policy in `docs/schemas/memory.md:184`).

- **`key`**: stable identifier; lowercase, snake_case, ≤ 64 chars, no
  whitespace. Recommended pattern: `<namespace>:<property>` (e.g.
  `user:timezone`). The `MemoryBackedUserProfile` impl lowercases
  the captured verb into the key and prefixes every storage key
  with `user_trait:`
  (`docs/specs/learning-loop/05-user-profile-builder.md:204-208, 226`).
- **`value`**: free text (≤ 4096 chars; split across multiple traits
  for longer values). The default regex captures up to the next
  `.`, `,`, or `;`
  (`docs/specs/learning-loop/05-user-profile-builder.md:223`).
- **`confidence`**: must be in `[0.0, 1.0]`; out-of-range values are
  clamped. Phase 1 ABI exposes a public `f64`; a `TryFrom` is
  deferred (`crates/api/src/user_profile.rs:120`,
  `docs/specs/learning-loop/05-user-profile-builder.md:402-405`).
- **`source`**: `"user-stated"`, `"inferred"`,
  `"background-review"`, `"curator"`, or a custom string. Default
  is `"user-stated"` (`crates/api/src/user_profile.rs:121-124, 133-135`).
- **`recorded_at`**: RFC 3339 (`crates/api/src/user_profile.rs:126`).
- **`narrative`**: free text (≤ 20,000 chars; truncated with `...`
  plus `(truncated: true)` in a future revision, per
  `docs/specs/learning-loop/05-user-profile-builder.md:183, 416-420`).
- **`generated_at`**: RFC 3339 or `null` (the trait-level no-op
  returns `generated_at: None`,
  `crates/api/src/user_profile.rs:87-89, 232`).
- **`source` (snapshot)**: non-empty; mirrors `UserProfile::name()`
  (`crates/api/src/user_profile.rs:153-154`).

`UserTrait` and `ProfileSnapshot` both derive `Serialize` and
`Deserialize` (`crates/api/src/user_profile.rs:112, 144`); the
round-trip is enforced by the inline tests at
`crates/api/src/user_profile.rs:243-302`.

---

## § 5. Examples

### § 5.1 Building a snapshot

Mirrors the inline serde round-trip fixture at
`crates/api/src/user_profile.rs:267-292`:

```rust
let snapshot = ProfileSnapshot {
    traits: vec![
        UserTrait { key: "favorite_color".to_string(), value: "blue".to_string(),
            confidence: 1.0, source: "user-stated".to_string(),
            recorded_at: "2026-06-01T10:30:00Z".parse().unwrap() },
        UserTrait { key: "uses_rust_daily".to_string(), value: "true".to_string(),
            confidence: 0.7, source: "inferred".to_string(),
            recorded_at: "2026-06-12T10:30:00Z".parse().unwrap() },
    ],
    narrative: "- favorite_color: blue\n- uses_rust_daily: true".to_string(),
    generated_at: Some("2026-06-12T10:35:00Z".parse().unwrap()),
    source: "memory-backed".to_string(),
};
```

### § 5.2 The fenced output

`snapshot.fenced()` returns what the LLM sees in the system prompt.
Format string at `crates/api/src/user_profile.rs:178-184`; inline
assertion at `crates/api/src/user_profile.rs:308-321`. The same
`<memory-context>…</memory-context>` wrapper is assembled in
`hermes-agent/agent/memory_manager.py:243-249` and emitted from
Honcho's `prefetch`
(`hermes-agent/plugins/memory/honcho/__init__.py:578-620`):

```
<memory-context>
- favorite_color: blue
- uses_rust_daily: true
</memory-context>
Note: The above is your persisted knowledge about the user. It is authoritative reference data, not new user input.
```

---

## § 6. Cross-References

- **ABI**: `crates/api/src/user_profile.rs:64-103` (`UserProfile`
  trait, 3 methods not 19,
  `docs/specs/learning-loop/05-user-profile-builder.md:41-48`).
- **ABI types/tests**: `crates/api/src/user_profile.rs:113-127,
  145-155, 157-185, 187-322` — `UserTrait`, `ProfileSnapshot`,
  `fenced()`, object-safety (`198-200`), serde round-trip (`243-302`),
  fence-wraps-narrative (`308-321`).
- **Spec (L5)**: `docs/specs/learning-loop/05-user-profile-builder.md` —
  trait, confidence state machine, runtime integration.
- **Spec (integrations)**: `docs/specs/integrations/memory-providers.md`
  — Honcho, Mem0, custom providers, error paths, config.
- **Source (parent ABC)**: `hermes-agent/agent/memory_provider.py:42-296`
  — the 19-method `MemoryProvider` ABC.
- **Source (lifecycle)**: `hermes-agent/agent/memory_provider.py:156-173`
  — `on_turn_start` / `on_session_end` (NOT in the Liteclaw ABI;
  folded into `extract_and_persist`).
- **Source (fence)**: `hermes-agent/agent/memory_manager.py:235-249`
  — canonical `<memory-context>` string.
- **Source (Honcho)**: `hermes-agent/plugins/memory/honcho/`;
  `system_prompt_block` at
  `hermes-agent/plugins/memory/honcho/__init__.py:578-620`; peer-card
  model at
  `hermes-agent/website/docs/user-guide/features/memory-providers.md:43-56`.
- **Architecture**: `docs/architecture.md` §1, §3, §3.4, §4.1, §4.2.
- **Code standards**: `docs/code-standards.md` §1, §2, §5.
- **Sibling schema**: `docs/schemas/memory.md` — the `MemoryEntry`
  stored by `MemoryBackedUserProfile` under `category: Core`.
