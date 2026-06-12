# Core / Memory

> **Status**: Draft. Doc-first; no code lands until this spec is reviewed.
> **Layer**: Core / Memory. Consumed by the agent loop's per-turn context
> loading, the learning loop (L1, L2, L5), and explicit `memory_store` /
> `memory_recall` / `memory_forget` tools.
> **Source of truth**: `docs/architecture.md` §3.4, §4.3; `docs/query_layer.md`
> §3; `docs/decisions/ADR-06-SessionSearchIndex.md`; `docs/specs/learning-loop/04-session-search.md`.

---

## § 1. Purpose

The `Memory` trait is the kernel ABI surface for persistence backends
(`docs/architecture.md:250-264`). It exposes a small fixed set of methods
(`name`, `store`, `recall`, `get`, `list`, `forget`, `count`,
`health_check`) plus an OPTIONAL FTS5 extension (`search_sessions`, per
`docs/specs/learning-loop/04-session-search.md:55-75` and
`docs/query_layer.md:55-65`). The trait is the integration point for:

- the agent loop's per-turn context loading — the `MemoryLoader` analog
  to `zeroclaw/crates/zeroclaw-runtime/src/agent/memory_loader.rs:1-90`
- the learning loop's persistence (L1 provenance writes, L2 background
  review, L5 user profile)
- the user's explicit `memory_store` / `memory_recall` / `memory_forget`
  tool calls (per `docs/architecture.md:611-619`)
- the L4 session search tool, which calls `Memory::search_sessions`

The trait is object-safe (`Memory: Send + Sync`, per
`docs/architecture.md:255`) so the runtime kernel holds it as
`Arc<dyn Memory>`.

---

## § 2. Source of Truth

| # | File | Lines | What it grounds |
|---|------|-------|-----------------|
| 1 | `docs/architecture.md` | §3.4 (250-278) | Canonical `Memory` trait + types + category semantics |
| 2 | `docs/architecture.md` | §4.3 (630-691) | Default impls: `InMemoryBackend`, `NoopMemory`, `SqliteMemory` |
| 3 | `docs/query_layer.md` | §3 (27-65), §4.6 (116-123) | Rewritten trait + per-method flow + `search_sessions` |
| 4 | `docs/decisions/ADR-06-SessionSearchIndex.md` | 1-143 | Decision: separate `messages_fts`, not extension of `memories_fts` |
| 5 | `docs/specs/learning-loop/04-session-search.md` | §3-§7 (49-446) | L4 spec; FTS5 schema, search query, trigram routing, reindex |
| 6 | `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs` | 28-65, 87-127, 147-262 | Reference `MemoryEntry` + `MemoryCategory` + base trait |
| 7 | `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs` | 39-94, 253-300, 484-525 | `SqliteMemory` struct, schema, FTS5 BM25 search |
| 8 | `zeroclaw/crates/zeroclaw-memory/src/none.rs` | 30-117 | `NoneMemory` noop stub pattern |
| 9 | `zeroclaw/crates/zeroclaw-memory/src/markdown.rs` | 1-40 | `MarkdownMemory` layout (cited for trait shape; not in Liteclaw) |
| 10 | `zeroclaw/crates/zeroclaw-runtime/src/agent/memory_loader.rs` | 1-90 | `DefaultMemoryLoader` (context-injection pattern) |
| 11 | `zeroclaw/crates/zeroclaw-runtime/src/agent/memory_strategy.rs` | 1-96 | `MemoryStrategy` (lifecycle trait we did NOT extend) |
| 12 | `hermes-agent/hermes_state.py` | 527-580, 3185-3203, 3205-3231 | `messages_fts` schema + search query + CJK trigram routing |
| 13 | `hermes-agent/website/docs/user-guide/features/memory.md` | full file | Memory ergonomics reference |
| 14 | `docs/code-standards.md` | §1, §2, §5 | Type safety, error handling, doc-comment standards |

The trait verbatim at `docs/architecture.md:255-264` is the authoritative
shape. The `search_sessions` extension at `docs/query_layer.md:55-65` is
the authoritative L4 addition.

---

## § 3. Kernel ABI Surface

### 3.1 The `Memory` Trait

Verbatim from `docs/architecture.md:255-264`:

```rust
pub trait Memory: Send + Sync {
    fn name(&self) -> &str;
    async fn store(&self, key: &str, content: &str, category: MemoryCategory, session_id: Option<&str>) -> anyhow::Result<()>;
    async fn recall(&self, query: &str, limit: usize, session_id: Option<&str>, since: Option<&str>, until: Option<&str>) -> anyhow::Result<Vec<MemoryEntry>>;
    async fn get(&self, key: &str) -> anyhow::Result<Option<MemoryEntry>>;
    async fn list(&self, category: Option<&MemoryCategory>, session_id: Option<&str>) -> anyhow::Result<Vec<MemoryEntry>>;
    async fn forget(&self, key: &str) -> anyhow::Result<bool>;
    async fn count(&self) -> anyhow::Result<usize>;
    async fn health_check(&self) -> bool;
}
```

### 3.2 Associated Types

Per `docs/architecture.md:269-272`:

| Type | Fields | Purpose |
|------|--------|---------|
| `MemoryEntry` | `id`, `key`, `content`, `category`, `timestamp`, `session_id`, `score`, `namespace` | Stored memory record |
| `MemoryCategory` | enum: `Core`, `Daily`, `Conversation`, `Custom(String)` | Organization bucket |

**Category semantics** (per `docs/architecture.md:274-278`): `Core` =
long-lived facts, preferences, decisions (persists across sessions);
`Daily` = session logs, summaries (scoped to a day/session);
`Conversation` = raw conversation history; `Custom(name)` = user-defined
buckets for domain-specific data.

### 3.3 Optional FTS5 Extension

Verbatim from `docs/query_layer.md:55-65`:

```rust
async fn search_sessions(
    &self,
    query: &str,
    limit: usize,
) -> anyhow::Result<Vec<SessionSearchResult>> {
    Ok(Vec::new())
}
```

`SessionSearchResult` is `{ session_id: String, excerpt: String, relevance: f64, role: Option<String>, timestamp: Option<String> }` (per
`docs/specs/learning-loop/04-session-search.md:73` and
`docs/decisions/ADR-06-SessionSearchIndex.md:103-104`). Backends without
FTS5 (`NoopMemory`, `InMemoryBackend`) inherit the default and return
`Ok(Vec::new())`. `SqliteMemory` overrides to run an FTS5 query against
`messages_fts` (per `docs/specs/learning-loop/04-session-search.md:55-75`).

The default returns `Vec::new()` rather than `Err` because the absence
of FTS5 is a backend capability gap, not a query failure (per
`docs/query_layer.md:65` and
`docs/decisions/ADR-06-SessionSearchIndex.md:73-75`).

---

## § 4. Execution Flow

### 4.1 `store(key, content, category, session_id)`

1. Validate inputs — reject empty `key` / `content` with
   `Err(InvalidInput)` (per `docs/code-standards.md:33-44`).
2. Generate UUID v4 `id`; capture RFC 3339 `timestamp`.
3. Backend-specific persistence (see §4a).
4. Update derived indexes (FTS5 if applicable; composite unique
   constraint if applicable; trigger pattern per
   `docs/specs/learning-loop/04-session-search.md:182-200`).
5. Return `Ok(())`.

### 4.2 `recall(query, limit, session_id, since, until)`

1. Normalize the query. Empty, whitespace-only, or bare `"*"` =
   recent/time-only recall (per
   `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:133-136`): most
   recent `limit` entries within time bounds, ordered by
   `created_at DESC`.
2. Apply `session_id` scope (filter to `memories.session_id = sid` if
   `Some`).
3. Apply time bounds (RFC 3339 strings; `>= since`, `<= until`,
   inclusive, per `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:166-167`).
4. Per-backend search:
   - `InMemoryBackend` — case-insensitive substring match on
     `content`; top `limit` by insertion order; `score` is `None` (per
     `docs/architecture.md:635`).
   - `SqliteMemory` — split query on whitespace; quote-escape each
     non-prefix term (per `fts5_term_query` at
     `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:527-537`); join
     with ` OR `; execute BM25 query and negate the score (per
     `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:501-517`).
5. Apply time decay (per `DefaultMemoryLoader` at
   `zeroclaw/crates/zeroclaw-runtime/src/agent/memory_loader.rs:53-54`):
   older non-`Core` entries score lower; `Core` is exempt.
6. Filter by `min_relevance_score` (default `0.4`, per
   `zeroclaw/crates/zeroclaw-runtime/src/agent/memory_loader.rs:24`).
7. Return top `limit` results, ordered by relevance (FTS5) or
   insertion order (in-memory).

### 4.3 `get(key)`

Look up by `key`; return `Ok(Some(entry))` or `Ok(None)`. A composite
`(key, agent_id)` lookup is NOT in Liteclaw's initial ABI (per
`docs/architecture.md:255-264`) — the trait carries `session_id` but
not `agent_id`. Per-agent isolation is a HOST concern (per
`docs/architecture.md:1-9`).

### 4.4 `list(category, session_id)`

Filter by `category` if `Some`; filter by `session_id` if `Some`; return
all matches. No pagination at the trait level; callers cap with
`.take(n)`. `score` is `None` for `list` results (per
`docs/query_layer.md:105`).

### 4.5 `forget(key)`

Delete by `key`; FTS5 sync triggers fire (per
`zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:281-284`); return
`Ok(true)` if a row was removed, `Ok(false)` otherwise. Missing key is
NOT an error.

### 4.6 `search_sessions(query, limit)` (FTS5 extension, L4)

Per `docs/specs/learning-loop/04-session-search.md:109-134` and
`docs/decisions/ADR-06-SessionSearchIndex.md:65-71`:

1. Escape FTS5 special characters (per
   `hermes-agent/hermes_state.py:3197-3198` and
   `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:527-537`).
2. Detect CJK. If 3+ CJK chars AND no short-CJK tokens (per
   `hermes-agent/hermes_state.py:3217-3231`), route to
   `messages_fts_trigram`; otherwise route to `messages_fts`.
3. Run the search with `LIMIT ?`:
   ```sql
   SELECT m.id, m.session_id, m.role,
          snippet(messages_fts, 0, '>>>', '<<<', '...', 32) AS excerpt,
          bm25(messages_fts) AS relevance
   FROM messages_fts
   JOIN messages m ON m.id = messages_fts.rowid
   WHERE messages_fts MATCH ?1
   ORDER BY rank LIMIT ?2;
   ```
4. For each hit, build a `SessionSearchResult` (32-token snippet with
   `>>>` / `<<<` markers, per `hermes-agent/hermes_state.py:3190`).
5. Return the results.

Backends without FTS5 (`NoopMemory`, `InMemoryBackend`) inherit the
default `Ok(Vec::new())` (per `docs/query_layer.md:65`).

---

## § 4a. Per-Backend Execution Flow

### 4a.1 `InMemoryBackend` (`docs/architecture.md:630-640`)

Transient `tokio::sync::RwLock<Vec<MemoryEntry>>` (per
`docs/architecture.md:632`): `store` push, `recall` case-insensitive
substring match by insertion order, `get` linear scan, `list` linear
scan with category+session filter, `forget` `retain(!matches key)`,
`count` `vec.len()`, `health_check` always `true`, `search_sessions`
inherits the default `Ok(Vec::new())`. No persistence.

### 4a.2 `NoopMemory` (`docs/architecture.md:642-644`)

A stub mirroring `zeroclaw/crates/zeroclaw-memory/src/none.rs:30-117`:
`store` → `Ok(())`; `recall` → `Ok(Vec::new())`; `get` → `Ok(None)`;
`list` → `Ok(Vec::new())`; `forget` → `Ok(false)`; `count` → `Ok(0)`;
`health_check` → `true`; `search_sessions` → `Ok(Vec::new())`. For
stateless hosts (per `docs/architecture.md:644`).

### 4a.3 `SqliteMemory` (`docs/architecture.md:646-691`)

Persistent embedded storage, feature-gated behind `sqlite`. Liteclaw
owns the database lifecycle (per `docs/architecture.md:648`); the
consumer only provides a workspace directory path.

**Schema** (verbatim from `docs/architecture.md:665-678`):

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

**FTS5 virtual tables** (per
`docs/specs/learning-loop/04-session-search.md:242-263` and
`docs/decisions/ADR-06-SessionSearchIndex.md:50-54`):

```sql
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(content);
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts_trigram USING fts5(
    content, tokenize='trigram'
);
```

Six triggers (insert/delete/update × two tables) keep both indexes in
sync with the `messages` table (per
`hermes-agent/hermes_state.py:532-549, 562-579`).

**PRAGMAs** (verbatim from `docs/architecture.md:680-687`):

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous  = NORMAL;
PRAGMA mmap_size    = 8388608;
PRAGMA cache_size   = -2000;
PRAGMA temp_store   = MEMORY;
```

**Per-method (one-liners):** `store` — `INSERT OR REPLACE INTO memories (...) VALUES (?, ?, ?, ?, ?, ?, ?, 'default')`. `recall` — BM25-joined query against `memories_fts` with session/time filters; negate `bm25()` so higher is better (per `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:501-517`). `get` — `SELECT ... FROM memories WHERE key = ?1 LIMIT 1`. `list` — `(category IS NULL OR ...) AND (session_id IS NULL OR ...)` shape (per `docs/query_layer.md:104`). `forget` — `DELETE FROM memories WHERE key = ?1`; the `memories_ad` AFTER DELETE trigger cascades to `memories_fts` (per `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:281-284`). `count` — `SELECT COUNT(*) FROM memories`. `health_check` — `SELECT 1` round-trip. `search_sessions` — FTS5 query (see §4.6); CJK routing per `hermes-agent/hermes_state.py:3210-3231`.

**Dependency** (per `docs/architecture.md:689`): `rusqlite` with
`bundled` feature; feature-gated so consumers who don't need
persistence don't pay the compile cost.

---

## § 5. State Machine

The `MemoryEntry` lifecycle:

```mermaid
stateDiagram-v2
    [*] --> Stored: store(key, content, category, session_id)
    Stored --> Updated: store(...) same key (upsert)
    Stored --> Forgotten: forget(key)
    Updated --> Forgotten: forget(key)
    Forgotten --> Stored: store(...) same key, NEW id
    Forgotten --> [*]: backend drops the row
    note right of Stored
        MemoryEntry = { id, key, content,
          category, timestamp, session_id,
          score, namespace }
        (docs/architecture.md:271)
    end note
```

If the same `key` is `forget`d and then `store`d again, a NEW
`MemoryEntry` is created with a NEW `id` (UUID v4). The `id` is never
reused.

`MemoryCategory` is a parallel axis on every `MemoryEntry` (per
`docs/architecture.md:274-278` and `docs/query_layer.md:127-134`):

| Variant | Lifetime | Typical use | Persists across sessions? |
|---------|----------|-------------|---------------------------|
| `Core` | Long-lived | User preferences, decisions, environment facts | Yes |
| `Daily` | Session-scoped | Session logs, daily summaries | Per session/day |
| `Conversation` | Per-turn | Raw conversation history | Per session |
| `Custom(name)` | Caller-defined | Domain buckets (`"project_notes"`, `"tool_state"`) | Caller-defined |

---

## § 6. Error Paths

| # | Case | Behavior | Citation |
|---|------|----------|----------|
| 1 | `store` with duplicate `key` | `INSERT OR REPLACE` (upsert); no error | `docs/architecture.md:674` |
| 2 | `store` with empty `key` or `content` | `Err(InvalidInput)` | `docs/code-standards.md:33-44` |
| 3 | `recall` with `since > until` | `Err(InvalidTimeRange)` | `docs/query_layer.md:84-85` |
| 4 | `recall` with FTS5 syntax error | Escape + retry; if still failing, `Err(InvalidQuery)` | `hermes-agent/hermes_state.py:3197-3198` |
| 5 | `forget` on non-existent key | `Ok(false)` (NOT `Err`) | `docs/architecture.md:262` |
| 6 | `count` returns 0 | `Ok(0)` — not an error | `zeroclaw/crates/zeroclaw-memory/src/none.rs:85-87` |
| 7 | `health_check` returns `false` | Not an error; caller decides recovery | `docs/architecture.md:263` |
| 8 | `search_sessions` on backend without FTS5 | `Ok(Vec::new())` (default) | `docs/query_layer.md:65` |
| 9 | `SqliteMemory` open failure | `Err(BackendUnavailable(String))` | `docs/architecture.md:651-654` |
| 10 | `SqliteMemory` disk full / read-only FS | `Err(Io(std::io::Error))` | `docs/query_layer.md:155-156` |
| 11 | Malformed entry on read (corrupt row) | Log + skip; surface a warning | `docs/query_layer.md:157` |
| 12 | Bulk write bypasses FTS5 trigger | Index becomes stale; `reindex()` rebuilds | `docs/specs/learning-loop/04-session-search.md:419-446` |

The trait returns `anyhow::Result<T>` (per `docs/architecture.md:255-264`).
Concrete impls MAY return `anyhow::Error` directly, but should preserve
variant shape when wrapping with `context()` (per `docs/query_layer.md:160`).

---

## § 7. Concrete Examples

```rust
use liteclaw_api::memory::{Memory, MemoryCategory, InMemoryBackend, NoopMemory, SqliteMemory};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 7.1 InMemoryBackend — transient, no persistence.
    let in_mem: Arc<dyn Memory> = Arc::new(InMemoryBackend::new());
    in_mem.store("user_name", "Ada", MemoryCategory::Core, None).await?;
    let hits = in_mem.recall("Ada", 5, None, None, None).await?;
    assert_eq!(hits[0].key, "user_name");

    // 7.2 SqliteMemory — feature-gated, persistent, owns its DB lifecycle.
    let workspace = std::env::temp_dir().join("liteclaw_demo");
    std::fs::create_dir_all(&workspace)?;
    let sqlite: Arc<dyn Memory> = Arc::new(SqliteMemory::new("default", &workspace)?);
    sqlite.store("env_facts", "Runs on a Raspberry Pi 5 with 8GB RAM",
        MemoryCategory::Core, None).await?;
    let hits = sqlite.recall("raspberry", 5, None, None, None).await?;

    // 7.3 NoopMemory — stateless host; writes succeed, reads are empty.
    let noop: Arc<dyn Memory> = Arc::new(NoopMemory);
    noop.store("any_key", "any", MemoryCategory::Core, None).await?;
    assert!(noop.recall("any", 5, None, None, None).await?.is_empty());
    Ok(())
}
```

### 7.4 Context Loading (the Agent Loop's Per-Turn Call)

```rust
use liteclaw_api::memory::{Memory, MemoryEntry};

async fn load_context(
    memory: &dyn Memory,
    user_message: &str,
    session_id: Option<&str>,
) -> anyhow::Result<String> {
    const LIMIT: usize = 5;
    const MIN_RELEVANCE: f64 = 0.4;
    let entries: Vec<MemoryEntry> = memory
        .recall(user_message, LIMIT, session_id, None, None)
        .await?;
    if entries.is_empty() {
        return Ok(String::new());
    }
    let context = entries
        .into_iter()
        .filter(|e| e.score.unwrap_or(1.0) >= MIN_RELEVANCE)
        .map(|e| format!("- {}: {}", e.key, e.content))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(format!("<memory-context>\n{context}\n</memory-context>"))
}
```

Liteclaw port of `DefaultMemoryLoader` from
`zeroclaw/crates/zeroclaw-runtime/src/agent/memory_loader.rs:38-90`.
The `0.4` default and `<memory-context>` sentinel are stable (per
`zeroclaw/crates/zeroclaw-runtime/src/agent/memory_loader.rs:23-24, 74-86`).

### 7.5 FTS5 Session Search

```rust
use liteclaw_api::memory::{Memory, MemoryCategory, SqliteMemory, SessionSearchResult};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let workspace = std::env::temp_dir().join("liteclaw_search");
    let memory: Arc<dyn Memory> = Arc::new(SqliteMemory::new("default", &workspace)?);
    memory.store("msg_3", "Staging server is at 10.0.1.50, SSH port 2222",
        MemoryCategory::Conversation, Some("sess-2")).await?;
    let hits: Vec<SessionSearchResult> = memory.search_sessions("staging", 5).await?;
    for hit in &hits {
        println!("[{}] {} (relevance={:.3})", hit.session_id, hit.excerpt, hit.relevance);
    }
    Ok(())
}
```

FTS5 requires the `sqlite` feature. `NoopMemory` / `InMemoryBackend`
inherit the default and return `Ok(Vec::new())` (per `docs/query_layer.md:65`).

### 7.6 Concurrent `store` is Safe

```rust
use liteclaw_api::memory::{Memory, MemoryCategory, SqliteMemory};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let memory: Arc<dyn Memory> =
        Arc::new(SqliteMemory::new("default", std::env::temp_dir())?);
    let mut handles = Vec::new();
    for i in 0..100 {
        let mem = memory.clone();
        handles.push(tokio::spawn(async move {
            mem.store(&format!("key_{i}"), "value", MemoryCategory::Core, None).await
        }));
    }
    for h in handles { h.await.unwrap()?; }
    assert_eq!(memory.count().await?, 100);
    Ok(())
}
```

`SqliteMemory` guards the connection with `parking_lot::Mutex<Connection>`
(`zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:41, 87-88`);
`InMemoryBackend` uses `tokio::sync::RwLock`
(`docs/architecture.md:632`).

---

## § 8. Cross-References

- **ABI**: `docs/architecture.md` §3.4 (250-278) — canonical `Memory`
  trait and category semantics.
- **ABI**: `docs/architecture.md` §4.3 (630-691) — default
  implementations: `InMemoryBackend`, `NoopMemory`, `SqliteMemory`.
- **ABI extension**: `docs/query_layer.md` §3 (27-65) — the
  `search_sessions` optional method.
- **Spec**: L1 (learning loop writes use `category: Core`); L2
  (background review calls `memory_store` + invokes
  `search_sessions`); L3 (curator does not touch memory); L4
  (session search, `docs/specs/learning-loop/04-session-search.md`);
  L5 (user profile persists via `Memory::store` with `category: Core`).
- **ADR**: `docs/decisions/ADR-06-SessionSearchIndex.md` — FTS5 index
  decision (new `messages_fts` table, not extension of `memories_fts`).
- **Source**: `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:1-517`;
  `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:1-525`.
- **Source**: `hermes-agent/hermes_state.py:527-580, 3185-3231`;
  `hermes-agent/website/docs/user-guide/features/memory.md`.
- **Architecture**: `docs/architecture.md` §1 (4-23), §3.4 (250-278),
  §4.3 (630-691).
- **Standards**: `docs/code-standards.md` §1 (18-100), §2, §5.

---

## § 9. Liteclaw Adaptation

How this spec preserves the library-not-platform principle
(`docs/architecture.md:9-23`):

- **`Memory` is a trait;** the host picks the backend
  (`InMemoryBackend` for tests, `SqliteMemory` for embedded persistence,
  or a custom impl for Postgres / Qdrant / Redis / etc.). Liteclaw
  does not own the storage decision.
- **The trait is small and fixed** (8 base methods + 1 extension). It
  is not a DSL, not a query builder, not a relational algebra (per
  `docs/query_layer.md:7`). Richer queries build on `Memory` via
  `recall()` + `list()`.
- **No procedural macro.** Codegen would couple the ABI to a
  build-time dep, violate the "minimal" principle
  (`docs/architecture.md:21`), and complicate trait-object verification.
- **`SqliteMemory` is a convenience;** hosts can swap it. The backend
  owns its own schema, PRAGMAs, and migrations (per
  `docs/architecture.md:648, 689`).
- **The FTS5 extension is OPTIONAL.** Backends without FTS5 inherit
  the default `Ok(Vec::new())` (per `docs/query_layer.md:65` and
  `docs/decisions/ADR-06-SessionSearchIndex.md:73-75`).
- **Per-agent / per-namespace isolation is a HOST concern, not a trait
  concern.** The trait carries `session_id` + `namespace` but not
  `agent_id` (per `docs/architecture.md:255-264`). A future
  `AgentScopedMemory` wrapper composes the base trait.
- **No `unwrap()` in the trait or default impls.** Every operation
  propagates errors via `anyhow::Result` (per
  `docs/code-standards.md:18-49`).
- **Schema is internal.** The `messages_fts` / `messages_fts_trigram`
  tables, their 6 triggers, and the FTS5 escape function are all
  internal to `SqliteMemory`; the host never writes SQL directly.

---

## § 10. Test Strategy

Numbered test cases, each validating a real-world scenario (no
`assert!(true)`, per `docs/code-standards.md:33-44` and
`docs/query_layer.md:373-382`):

1. **`memory_store_and_recall_round_trip`** — `store("k","v",Core,None)`,
   then `recall("v",5,None,None,None)`; result contains the entry with
   `key == "k"`.
2. **`memory_store_duplicate_key_upsert`** — `store("k","v1",Core,None)`
   then `store("k","v2",Core,None)`; `get("k").content == "v2"`,
   `count() == 1`.
3. **`memory_recall_empty_query_returns_recent`** — `recall("", 5, None, None, None)`
   returns the most recent `limit` entries ordered by `created_at DESC`
   (per `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:133-136`).
4. **`memory_recall_asterisk_equivalent_to_empty`** —
   `recall("*", 5, None, None, None)` returns the same set as
   `recall("", 5, None, None, None)`.
5. **`memory_recall_substring_match`** — store `"Rust is great"`,
   `recall("rust", 5, ...)` finds it; case-insensitive.
6. **`memory_recall_time_bounds`** — store entries at `2026-06-01` and
   `2026-06-30`; a narrow window
   `since=until=2026-06-15` returns zero rows; a wider window covers
   both.
7. **`memory_recall_session_scope`** — store in `sess-1` and `sess-2`;
   `recall("...", 5, Some("sess-1"), None, None)` returns only `sess-1`.
8. **`memory_get_returns_some_then_none`** — `get("k")` returns
   `Some(entry)` after `store`; returns `None` after `forget`.
9. **`memory_list_filters_by_category`** — store 10 entries across
   `Core` / `Daily` / `Custom("notes")`;
   `list(Some(&Core), None).len()` equals the `Core` count.
10. **`memory_list_filters_by_session`** —
    `list(None, Some("sess-1")).len()` equals the `sess-1` count.
11. **`memory_forget_returns_true_then_false`** — `forget("k")` returns
    `true` after `store`; `false` on the second call (key already gone).
12. **`memory_count_increments_on_store`** — `count()` after N distinct
    `store` calls returns N.
13. **`memory_health_check_returns_true`** — `health_check()` returns
    `true` for a working `InMemoryBackend` and `SqliteMemory`.
14. **`memory_noop_returns_empty_for_reads`** — `NoopMemory::recall`
    returns `Ok(Vec::new())`; `get` returns `Ok(None)`; `count` returns
    `Ok(0)`.
15. **`memory_noop_returns_ok_for_writes`** — `NoopMemory::store`
    returns `Ok(())`; `forget` returns `Ok(false)`.
16. **`memory_sqlite_persists_across_restart`** — `store`, drop the
    `Arc<dyn Memory>`, re-open with the same workspace path, `get`
    returns the entry.
17. **`memory_fts5_search_finds_match`** — store a message, then
    `search_sessions("keyword")` returns it with `relevance > 0.0` and
    non-empty `excerpt`.
18. **`memory_fts5_cjk_uses_trigram`** — store a CJK message
    (`"三字符"`), then `search_sessions("字符")` finds it via
    `messages_fts_trigram`. A query like `广西 OR 桂林` (6 CJK chars
    total, but each token is 2 chars) does NOT route to trigram (per
    `hermes-agent/hermes_state.py:3227-3231`).
19. **`memory_reindex_rebuilds_after_bulk_bypass`** — bulk insert
    bypassing the FTS5 trigger; `reindex()` rebuilds the index and
    `search_sessions` returns the expected results (per
    `docs/specs/learning-loop/04-session-search.md:419-446`).
20. **`memory_concurrent_store_is_safe`** — `tokio::spawn` 100 `store`
    calls against a shared `Arc<dyn Memory>`; `count()` returns 100.
21. **`memory_pragmas_applied`** — open a `SqliteMemory`; query
    `PRAGMA journal_mode` returns `"wal"`, `PRAGMA synchronous` returns
    `"1"` (NORMAL).
22. **`memory_fts5_sync_triggers_fire`** — `INSERT` into `messages`
    fires `messages_fts_insert`; `DELETE` fires `messages_fts_delete`;
    `UPDATE` fires `messages_fts_update` (per
    `hermes-agent/hermes_state.py:532-549`).

---

## § 11. Open Questions

- **Per-agent `agent_id` on the trait.** Should `MemoryEntry` carry
  `agent_id: Option<String>`? Current decision: no, per-host, not
  per-trait; `session_id` carries the isolation the runtime needs
  (per `docs/architecture.md:255-264`). A future `AgentScopedMemory`
  wrapper composes the base trait.

- **Order semantics of `recall`.** Relevance-ordered (FTS5 BM25) or
  insertion-ordered (in-memory)? Current decision: relevance for FTS5
  backends, insertion time for in-memory. A future `recall_mode` enum
  (`Relevance` / `Recent`) may be needed if hosts need a stable order
  across backends.

- **`search_sessions` placement.** Base `Memory` trait (with default
  `Ok(Vec::new())`) or a separate `SessionSearchable` sub-trait?
  Current decision: optional method on the base trait with a default
  no-op (per `docs/query_layer.md:65`); backends that don't need FTS5
  pay zero cost.

- **WAL-mode configurability.** Should `SqliteMemory` expose a builder
  method to toggle WAL on/off? Current decision: WAL on by default
  (per `docs/architecture.md:680-687`); host can override via a
  builder method added in a follow-up.

- **Default backend for the runtime builder.** `InMemoryBackend` or
  `NoopMemory`? Current decision: `InMemoryBackend` is the default
  (per `docs/architecture.md:630-640`); `NoopMemory` is opt-in for
  hosts that want zero overhead.

- **Time-decay on `recall`.** The default loader applies time decay
  (per `zeroclaw/crates/zeroclaw-runtime/src/agent/memory_loader.rs:53-54`).
  Should this be in the `Memory` trait, in the loader, or as a builder
  knob on each backend? Current decision: in the loader; the trait's
  `recall` returns raw scores, the loader applies decay.

- **`reindex()` in the base trait or `SqliteMemory`-only.** ZeroClaw's
  base trait exposes `reindex()` with a no-op default
  (`zeroclaw/crates/zeroclaw-api/src/memory_traits.rs:265-277`).
  Current decision: NOT in Liteclaw's initial ABI (per
  `docs/architecture.md:255-264`); added when L4 lands FTS5 as a full
  surface. Backends with FTS5 expose it as a concrete method.
