# MemoryEntry Schema

> **Status**: Schema spec. Documents the existing `MemoryEntry`,
> `MemoryCategory`, and SQLite storage shape. No new types are
> introduced.
>
> **Source of truth**:
> - `docs/architecture.md` §3.4 (`250-278`) — canonical `Memory` trait + associated types
> - `docs/architecture.md` §4.3 (`630-691`) — `InMemoryBackend`, `NoopMemory`, `SqliteMemory`
> - `docs/query_layer.md` — rewritten `Memory` query spec
> - `docs/specs/learning-loop/04-session-search.md` — L4 `messages_fts` extension
> - `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:30-65` — upstream `MemoryEntry`
> - `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:253-300` — upstream SQLite schema

---

## § 1. Purpose

`MemoryEntry` is the canonical record stored by every `Memory` backend
(`docs/architecture.md:271`). This file pins the schema across three
surfaces — the Rust struct, the JSON wire format used by
`InMemoryBackend` debug dumps, and the SQLite columns managed by
`SqliteMemory` — so multiple backends can interoperate, schema
migrations can be planned, and consumers can parse entries from
disk.

This file is the companion to `docs/query_layer.md`: the trait-level
spec defines the **query surface** (`store`, `recall`, `get`, `list`,
`forget`, `count`, `health_check`, plus the optional `search_sessions`);
this file defines the **stored record** that those methods read and
write. A consumer that understands both can round-trip an entry
through any backend without inspecting the backend's internals.

Liteclaw's `MemoryEntry` is a **strict subset** of ZeroClaw's
(`zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:30-65`), which
adds `embedding`, `importance`, `superseded_by`, `agent_alias`, and
`agent_id`. None of these are part of the initial Liteclaw ABI
(`docs/architecture.md:271`); they are deferred to future revisions.

## § 2. Schema Definition

### 2.1 Rust struct

Verbatim from `docs/architecture.md:271` (fields summarized in the
"Associated Types" table at `docs/architecture.md:269-272`):

```rust
pub struct MemoryEntry {
    pub id: String,                       // UUID v4
    pub key: String,                      // unique per (session_id, namespace); user-supplied or auto-generated
    pub content: String,                  // the memory content (free text)
    pub category: MemoryCategory,         // Core | Daily | Conversation | Custom(String)
    pub timestamp: String,                // RFC 3339
    pub session_id: Option<String>,       // scope filter
    pub score: Option<f64>,               // relevance score (0.0-1.0; from recall())
    pub namespace: String,                // default "default"; per-host override
}
```

### 2.2 `MemoryCategory` enum

Verbatim from `docs/architecture.md:272` and the category-semantics
list at `docs/architecture.md:274-278`:

```rust
pub enum MemoryCategory {
    Core,                // long-term facts, preferences, decisions
    Daily,                // session logs, summaries
    Conversation,         // raw conversation history
    Custom(String),       // user-defined bucket
}
```

### 2.3 JSON wire format

The format used by `InMemoryBackend` debug dumps
(`docs/architecture.md:633-640`); not a stable external API. `score`
appears only when the entry was produced by `recall()`; `session_id`
and `score` are skipped when `None` (per the serde convention at
`zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:24-25`).

```json
{
  "id": "550e8400-e29b-41d4-a716-446655440000",
  "key": "user_favorite_color",
  "content": "blue",
  "category": "core",
  "timestamp": "2026-06-12T10:30:00Z",
  "session_id": "session-abc",
  "score": 0.95,
  "namespace": "default"
}
```

The `category` field serializes as a string. The three built-in
variants map to `"core"`, `"daily"`, `"conversation"`. The
`Custom(name)` variant serializes as the raw `name` string (per
`zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:29`).

## § 3. SQLite Schema

### 3.1 The `memories` table

Verbatim from `docs/architecture.md:665-678`:

```sql
CREATE TABLE IF NOT EXISTS memories (
    id          TEXT PRIMARY KEY,
    key         TEXT NOT NULL UNIQUE,
    content     TEXT NOT NULL,
    category    TEXT NOT NULL DEFAULT 'core',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    session_id  TEXT,
    namespace   TEXT DEFAULT 'default'
);
CREATE INDEX IF NOT EXISTS idx_memories_category ON memories(category);
CREATE INDEX IF NOT EXISTS idx_memories_key ON memories(key);
CREATE INDEX IF NOT EXISTS idx_memories_session ON memories(session_id);
```

The table has **two** timestamp columns (`created_at`, `updated_at`),
not one. The single `timestamp: String` field on `MemoryEntry` maps
to whichever the consumer reads; the runtime maintains both on
`store()`. The `key` column is `UNIQUE`. ZeroClaw's V3 migration
rebuilds this as `UNIQUE (agent_id, key)` for agent-scoped
namespaces (`zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:255-267`);
the V3 shape is **not** part of Liteclaw's initial ABI
(`docs/architecture.md:691`).

### 3.2 PRAGMA tuning

Verbatim from `docs/architecture.md:682-686` (same PRAGMA set as
ZeroClaw):

```sql
PRAGMA journal_mode = WAL;      -- concurrent reads during writes
PRAGMA synchronous  = NORMAL;   -- 2× write speed, still crash-safe
PRAGMA mmap_size    = 8388608;  -- 8MB memory-mapped I/O
PRAGMA cache_size   = -2000;    -- ~2MB page cache
PRAGMA temp_store   = MEMORY;   -- temp tables in memory
```

The SQLite library is statically linked via `rusqlite` with the
`bundled` feature (`docs/architecture.md:689`); the backend is
feature-gated so consumers who don't need persistence don't pay the
compile cost (`docs/architecture.md:646`).

### 3.3 FTS5 virtual table (L4 extension)

The `SqliteMemory` backend also creates an FTS5 index when the L4
session-search extension is enabled. Verbatim from
`docs/specs/learning-loop/04-session-search.md:240-245`:

```sql
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    content
);
```

This is a **contentless** FTS5 table (no `content=`, no
`content_rowid=`, per
`docs/specs/learning-loop/04-session-search.md:202-204`); the rowid
is the `messages.id` primary key. Three triggers
(`messages_fts_insert`, `messages_fts_delete`,
`messages_fts_update`) keep it synchronized with the `messages`
table, per `docs/specs/learning-loop/04-session-search.md:202-207`.

The L4 spec also documents a parallel `messages_fts_trigram` virtual
table for CJK substring matching (per
`docs/specs/learning-loop/04-session-search.md:209-214`); the
`SqliteMemory` backend creates both when the FTS5 extension is
compiled in.

This FTS5 index is **separate from** the `memories` table. The
`memories` table holds the storage entries (§2.1); the
`messages_fts` index holds the conversation transcripts queried by
the L4 `session_search` tool. The two are not unified because the
L4 spec explicitly decided against it (per
`docs/decisions/ADR-06-SessionSearchIndex.md:23-28`).

## § 4. Validation

Validation runs at `store()` time, not at the SQLite boundary.

- **`id`**: valid UUID v4; runtime auto-generates via
  `Uuid::new_v4().to_string()` (`docs/query_layer.md:71`). Treated
  as opaque on read; the SQLite primary key.
- **`key`**: non-empty. `Memory::store` rejects empty keys with
  `Err(InvalidInput)` (per the `MemoryError::InvalidInput`
  convention at `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs`).
  In SQLite the `key` column is `UNIQUE NOT NULL`.
- **`content`**: non-empty. Same `Err(InvalidInput)` contract. In
  SQLite the `content` column is `NOT NULL`.
- **`category`**: one of `"core"`, `"daily"`, `"conversation"`, or
  any custom string (per `MemoryCategory::Custom(String)`). The
  SQLite column has `DEFAULT 'core'` and no `CHECK` constraint;
  out-of-range strings are accepted at the storage layer but are
  not produced by the runtime.
- **`timestamp`**: RFC 3339 (`2026-06-12T10:30:00Z`); runtime
  captures via `chrono::Utc::now().to_rfc3339()`
  (`docs/query_layer.md:72`). The SQLite `created_at` and
  `updated_at` columns are populated from the same source.
- **`session_id`**: optional. If `Some`, must be valid UTF-8. The
  SQLite column is nullable.
- **`score`**: optional. If `Some`, must be in `[0.0, 1.0]`;
  out-of-range values are clamped. The SQLite `memories` table
  does **not** store a score; the field is computed at `recall()`
  time (`docs/query_layer.md` §4.2) and exists only in the Rust
  struct and JSON wire format.
- **`namespace`**: optional. Defaults to `"default"` (per
  `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:67-69`). Must
  be valid UTF-8 with no slashes, no colons, no spaces. The SQLite
  column has `DEFAULT 'default'`.

## § 5. Examples

### 5.1 A `Core` entry (user's favorite color)

```rust
let entry = MemoryEntry {
    id: Uuid::new_v4().to_string(),
    key: "user_favorite_color".to_string(),
    content: "blue".to_string(),
    category: MemoryCategory::Core,
    timestamp: "2026-06-12T10:30:00Z".to_string(),
    session_id: None,
    score: None,
    namespace: "default".to_string(),
};
```

Canonical "long-term fact". `Core` persists across sessions
(`docs/architecture.md:275`); `session_id` is `None`.

### 5.2 A `Daily` entry scoped to a session

```rust
let entry = MemoryEntry {
    id: Uuid::new_v4().to_string(),
    key: "session-abc-2026-06-12".to_string(),
    content: "User asked about Rust ownership. Agent explained borrowing.".to_string(),
    category: MemoryCategory::Daily,
    timestamp: "2026-06-12T10:30:00Z".to_string(),
    session_id: Some("session-abc".to_string()),
    score: None,
    namespace: "default".to_string(),
};
```

Canonical "session log". `Daily` is scoped to a day/session
(`docs/architecture.md:276`); `session_id: Some(...)` lets
`recall()` filter by session.

### 5.3 A `Custom("project_ideas")` entry

```rust
let entry = MemoryEntry {
    id: Uuid::new_v4().to_string(),
    key: "idea-001".to_string(),
    content: "A Liteclaw plugin system that supports WASM".to_string(),
    category: MemoryCategory::Custom("project_ideas".to_string()),
    timestamp: "2026-06-12T10:30:00Z".to_string(),
    session_id: None,
    score: None,
    namespace: "default".to_string(),
};
```

Canonical "domain-specific bucket". `Custom(name)` is a
user-defined organization (`docs/architecture.md:278`); the name
is opaque to the runtime.

## § 6. Cross-References

- **ABI**: `docs/architecture.md` §3.4 (`250-278`) — canonical
  `Memory` trait + associated types + category semantics.
- **ABI**: `docs/architecture.md` §4.3 (`630-691`) — default
  backends (`InMemoryBackend`, `NoopMemory`, `SqliteMemory`) and
  the SQLite PRAGMA set.
- **Spec**: `docs/query_layer.md` — rewritten `Memory` query spec
  (`store` / `recall` / `get` / `list` / `forget` / `count` /
  `health_check`, plus optional FTS5 `search_sessions`).
- **Spec**: `docs/specs/learning-loop/04-session-search.md` — L4
  `messages_fts` extension (verbatim FTS5 schema at `240-290`).
- **Source**: `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:30-65`
  — upstream `MemoryEntry` (richer than Liteclaw's initial ABI;
  adds `importance`, `superseded_by`, `agent_alias`, `agent_id`).
- **Source**: `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:67-69`
  — upstream `default_namespace()` helper that supplies
  `"default"`.
- **Source**: `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:253-300`
  — upstream SQLite schema (adds `embedding` BLOB column and FTS5
  sync triggers on the `memories` table itself; Liteclaw's FTS5
  lives on the separate `messages_fts` table).
- **Source**: `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:484-525`
  — upstream `fts5_search` BM25 query; reference for any future
  port of FTS5 search across the `memories` table.
- **Architecture**: `docs/architecture.md` §1, §3, §4.3 — the
  library-not-platform principles and storage-lifecycle ownership.
