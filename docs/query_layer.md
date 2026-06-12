# Memory Query Specification

## 1. Purpose

This document is the canonical reference for the `Memory` trait's query surface in Liteclaw. It documents the trait methods, the per-backend behavior of the default implementations (`InMemoryBackend`, `NoopMemory`, `SqliteMemory`), the optional FTS5 extension method for session search, and the schema details for the `SqliteMemory` backend.

This is **not** a procedural-macro query language. Liteclaw does not ship a derive-macro query layer. The `Memory` trait is a small fixed surface, not a code-generation system. Consumers who need a richer query layer (relational joins, type-safe state builders, eager loading directives) build one on top of `Memory`, not as a replacement for it.

## 2. Source of Truth

| Source | Lines | Used For |
|--------|-------|----------|
| `docs/architecture.md` §3.4 | 250-278 | Canonical `Memory` trait + associated types + category semantics |
| `docs/architecture.md` §4.3 | 630-691 | Default implementations: `InMemoryBackend`, `NoopMemory`, `SqliteMemory` |
| `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs` | 148-429 | Reference trait shape (ZeroClaw has more methods; Liteclaw's canonical surface is the architecture.md subset) |
| `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs` | 28-85 | `MemoryEntry` struct fields |
| `zeroclaw/crates/zeroclaw-api/src/memory_traits.rs` | 87-127 | `MemoryCategory` enum + serde |
| `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs` | 272-290 | FTS5 virtual table + sync triggers (`memories_fts`) |
| `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs` | 484-525 | `fts5_search` BM25 implementation |
| `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs` | 41-94 | `SqliteMemory` struct + PRAGMA tuning |
| `hermes-agent/hermes_state.py` | 528-575 | `messages_fts` + `messages_fts_trigram` + triggers (session-level FTS5 schema) |
| `hermes-agent/tools/session_search_tool.py` | 494-615 | 4 calling shapes (discovery, scroll, read, browse) |
| `hermes-agent/website/docs/user-guide/features/memory.md` | full file | Hermes memory feature surface for FTS5 ergonomics reference |

The trait verbatim at `architecture.md:255-264` is the authoritative shape for the Liteclaw ABI. The ZeroClaw reference at `memory_traits.rs:148-429` shows the full surface (including `get_for_agent`, `forget_for_agent`, `purge_namespace`, etc.) that Liteclaw may add incrementally — these are **not** part of the initial ABI.

## 3. Kernel ABI Surface

The `Memory` trait abstracts persistence backends (`architecture.md` §3.4). Verbatim from `architecture.md:255-264`:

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

### Associated Types

| Type | Fields | Purpose |
|------|--------|---------|
| `MemoryEntry` | `id`, `key`, `content`, `category`, `timestamp`, `session_id`, `score`, `namespace` | Stored memory record |
| `MemoryCategory` | enum: `Core`, `Daily`, `Conversation`, `Custom(String)` | Organization bucket |

### Optional FTS5 Extension

`SqliteMemory` (feature-gated: `sqlite`) ships an additional method for full-text search across stored entries:

```rust
async fn search_sessions(
    &self,
    query: &str,
    limit: usize,
) -> anyhow::Result<Vec<SessionSearchResult>> {
    Ok(Vec::new())
}
```

`SessionSearchResult` is `{ session_id: String, excerpt: String, relevance: f64 }`. Backends without FTS5 (`NoopMemory`, `InMemoryBackend`) inherit the default and return `Ok(Vec::new())`. The `SqliteMemory` backend overrides this to run a BM25 query against the `memories_fts` virtual table (see §4).

## 4. Execution Flow

### 4.1 `store(key, content, category, session_id)`

1. Generate a UUID v4 entry id (e.g. `uuid::Uuid::new_v4().to_string()`).
2. Capture the current RFC 3339 timestamp (e.g. `chrono::Utc::now().to_rfc3339()`).
3. Persist the entry to the backend:
   - **`InMemoryBackend`**: push `MemoryEntry { id, key, content, category, timestamp, session_id, score: None, namespace: "default".into() }` onto a `Vec` guarded by `tokio::sync::RwLock` (`architecture.md:633`).
   - **`NoopMemory`**: return `Ok(())`. No state is written.
   - **`SqliteMemory`**: `INSERT INTO memories (id, key, content, category, created_at, updated_at, session_id, namespace) VALUES (?, ?, ?, ?, ?, ?, ?, 'default')` (`architecture.md:665-674`). The V3 migration adds a composite `UNIQUE (agent_id, key)` constraint; conflicts surface as `MemoryError::KeyConflict`.
4. Update derived indexes:
   - **`SqliteMemory` FTS5**: the `memories_ai` AFTER INSERT trigger on `memories` (`sqlite.rs:277-280`) inserts the new row into `memories_fts`. No explicit call from `store()` is required.

### 4.2 `recall(query, limit, session_id, since, until)`

1. Normalize the query. If `query` is empty, whitespace-only, or the bare string `"*"`, treat it as a recent/time-only recall and return the most recent `limit` entries within the time bounds (ZeroClaw `is_recent_recall_query` semantics at `memory_traits.rs:133-136`).
2. Apply `session_id` scope: `Some(sid)` filters to `memories.session_id = sid`; `None` includes all sessions.
3. Apply time bounds: `since` and `until` are RFC 3339 strings; filter `created_at >= since` and `created_at <= until` (inclusive).
4. Per-backend search:
   - **`InMemoryBackend`**: case-insensitive substring match on `content`; return top `limit` by insertion order. `MemoryEntry::score` is left `None`.
   - **`SqliteMemory`**: split `query` on whitespace; for each non-prefix term, build a quoted FTS5 term with embedded `"` escaped (`fts5_term_query` at `sqlite.rs:527-537`); join with ` OR `; execute `SELECT m.*, bm25(memories_fts) FROM memories_fts f JOIN memories m ON m.rowid = f.rowid WHERE memories_fts MATCH ?1 ORDER BY score LIMIT ?2` (pattern from `sqlite.rs:501-506`). The BM25 score is negated so that higher means better (`sqlite.rs:517`).
5. Return `Vec<MemoryEntry>` ordered by relevance (FTS5) or insertion order (in-memory).

### 4.3 `get(key)`

1. Build a point lookup on the `key` column:
   - **`InMemoryBackend`**: linear scan for the first entry with matching `key`; return `Some(entry)` or `None`.
   - **`SqliteMemory`**: `SELECT ... FROM memories WHERE key = ?1 LIMIT 1`.
2. Forward-compatibility note: ZeroClaw supports a `(key, agent_id)` composite lookup via `get_for_agent` (`memory_traits.rs:184-200`). When Liteclaw's multi-agent isolation lands, `get(key)` will continue to return a single matching row without agent scope; agent-scoped callers must use the composite variant. Not part of the initial ABI, but the call-site shape is stable.

### 4.4 `list(category, session_id)`

1. If `category` is `Some`, filter to rows where `category` equals the supplied value (string match via `MemoryCategory::to_string()`).
2. If `session_id` is `Some`, additionally filter to rows where `session_id = ?`.
3. If both are `None`, return every entry.
4. Per-backend:
   - **`InMemoryBackend`**: linear scan; insertion order.
   - **`SqliteMemory`**: `SELECT ... FROM memories WHERE (?1 IS NULL OR category = ?1) AND (?2 IS NULL OR session_id = ?2) ORDER BY created_at ASC`.
5. `MemoryEntry::score` is `None` for `list` results.

### 4.5 `forget(key)`

1. Delete by `key`:
   - **`InMemoryBackend`**: `retain(|e| e.key != key)`. Returns `true` if at least one row was removed.
   - **`SqliteMemory`**: `DELETE FROM memories WHERE key = ?1`. Returns the number of rows deleted (cast to `bool` per the trait).
2. Update derived indexes:
   - **`SqliteMemory` FTS5**: the `memories_ad` AFTER DELETE trigger (`sqlite.rs:281-284`) removes the corresponding row from `memories_fts`. The FTS5 virtual table cascades automatically.
3. Forward-compatibility note: ZeroClaw has `forget_for_agent(key, agent_id)` (`memory_traits.rs:214-219`) for multi-agent isolation. The unscoped `forget(key)` deletes every row matching the key regardless of agent. Agent-scoped callers must use the composite variant when it lands.

### 4.6 `search_sessions(query, limit)` (FTS5 extension)

1. If the backend does not override the default, return `Ok(Vec::new())`.
2. **`SqliteMemory` override**: build an FTS5 MATCH expression (same escaping as `recall()`), execute `SELECT m.session_id, snippet(memories_fts, 1, '<', '>', '...', 16) AS excerpt, bm25(memories_fts) AS score FROM memories_fts f JOIN memories m ON m.rowid = f.rowid WHERE memories_fts MATCH ?1 ORDER BY score LIMIT ?2`. The `snippet()` function is FTS5's built-in (`snippet(table, column, start_marker, end_marker, ellipsis, tokens)`).
3. Negate `bm25` (BM25 returns negative scores; lower is better) and convert to `f64`.
4. Return `Vec<SessionSearchResult>` ordered by relevance (best first).

This mirrors the query shape Hermes uses for its session-level FTS5 search (`hermes_state.py:3162-3190`); the Liteclaw shape is per-entry, not per-message, but the FTS5 mechanics are identical.

## 5. State Machine

`MemoryCategory` is an enum with four variants (`architecture.md:272`):

| Variant | Lifetime | Typical use | Persists across sessions? |
|---------|----------|-------------|---------------------------|
| `Core` | Long-lived | User preferences, decisions, environment facts, project conventions | Yes |
| `Daily` | Session-scoped | Session logs, daily summaries, end-of-day digests | Per session/day |
| `Conversation` | Per-turn | Raw conversation history, tool-call traces | Per session |
| `Custom(String)` | Caller-defined | Domain buckets (e.g. `"project_notes"`, `"tool_state"`) | Caller-defined |

```mermaid
stateDiagram-v2
    [*] --> Core: store("user_prefers_dark_mode", ..., Core, None)
    [*] --> Daily: store("session_2026_06_12", ..., Daily, Some("sess-1"))
    [*] --> Conversation: store("turn_42_user", ..., Conversation, Some("sess-1"))
    [*] --> Custom: store("invoice_42", ..., Custom("invoices"), Some("sess-1"))
    Core --> Core: store(...) same key (upsert)
    Daily --> [*]: forget(key) at end of day
    Conversation --> [*]: session closed
    Custom --> Custom: store(...) same key (upsert)
```

A `Core` entry written on day 1 must be retrievable on day N with `recall(query, limit, None, None, None)`. A `Daily` entry is typically scoped to a `session_id` and queried with `recall(query, limit, Some("sess-1"), None, None)`. A `Conversation` entry is per-turn within a session. A `Custom(name)` entry is opaque to Liteclaw; the caller owns the semantics.

## 6. Error Paths

| Variant | Source | Caller action |
|---------|--------|---------------|
| `MemoryError::BackendUnavailable(String)` | SQLite open failure, lock timeout, or I/O error | Retry with backoff; surface to user if persistent |
| `MemoryError::KeyNotFound(String)` | Reserved for future composite-lookup methods | `get` returns `Ok(None)`; `forget` returns `Ok(false)` on a missing key |
| `MemoryError::Io(std::io::Error)` | File/pipe failure (read-only filesystem, disk full) | Check filesystem; surface to user |
| `MemoryError::Serialization(serde_json::Error)` | Malformed entry on read | Log + skip the offending row; surface a warning |
| `MemoryError::Unsupported(String)` | Operation not supported (e.g. `search_sessions` on `NoopMemory`, `search_sessions` on `InMemoryBackend`) | Fall back to `recall()` with the same query; or return `Ok(Vec::new())` for `search_sessions` |

The `Memory` trait returns `anyhow::Result<T>` (`architecture.md` §6). The error variants above are the Liteclaw convention; concrete impls may return `anyhow::Error` directly, but should preserve the variant shape when wrapping with `context()`.

## 7. Concrete Examples

### 7.1 `InMemoryBackend` for a Stateless Single-Session Agent

```rust
use liteclaw_api::memory::{Memory, MemoryCategory, InMemoryBackend};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let memory: Arc<dyn Memory> = Arc::new(InMemoryBackend::new());
    memory.store("user_name", "Ada", MemoryCategory::Core, None).await?;
    let hits = memory.recall("Ada", 5, None, None, None).await?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].key, "user_name");
    Ok(())
}
```

`InMemoryBackend` is a transient `tokio::sync::RwLock<Vec<MemoryEntry>>` (`architecture.md:632-640`). No persistence; data is lost when the `Arc` is dropped. Suitable for tests, one-shot CLIs, and stateless request/response agents.

### 7.2 `SqliteMemory` for an Embedded Device

```rust
use liteclaw_api::memory::{Memory, MemoryCategory, SqliteMemory};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let workspace = std::env::temp_dir().join("liteclaw_demo");
    std::fs::create_dir_all(&workspace)?;
    let memory: Arc<dyn Memory> = Arc::new(SqliteMemory::new("default", &workspace)?);
    memory.store(
        "env_facts",
        "Runs on a Raspberry Pi 5 with 8GB RAM",
        MemoryCategory::Core,
        None,
    ).await?;
    let hits = memory.recall("raspberry", 5, None, None, None).await?;
    Ok(())
}
```

`SqliteMemory` creates `{workspace}/memory/brain.db`, applies the PRAGMA tuning (`journal_mode = WAL`, `synchronous = NORMAL`, etc. from `architecture.md:680-687`), and initializes the schema (`architecture.md:663-678`). It is feature-gated behind `sqlite` (`architecture.md` §4.5). Liteclaw owns the database lifecycle — the consumer only provides the workspace path.

### 7.3 Custom Postgres Backend (Sketch)

```rust
use liteclaw_api::memory::{Memory, MemoryCategory, MemoryEntry};
use async_trait::async_trait;
use sqlx::PgPool;

pub struct PostgresMemory {
    pool: PgPool,
}

#[async_trait]
impl Memory for PostgresMemory {
    fn name(&self) -> &str { "postgres" }

    async fn store(
        &self,
        key: &str,
        content: &str,
        category: MemoryCategory,
        session_id: Option<&str>,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memories (id, key, content, category, created_at, updated_at, session_id)
             VALUES (gen_random_uuid()::text, $1, $2, $3, now()::text, now()::text, $4)
             ON CONFLICT (key) DO UPDATE SET content = EXCLUDED.content, updated_at = now()"
        )
        .bind(key)
        .bind(content)
        .bind(category.to_string())
        .bind(session_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn recall(
        &self,
        query: &str,
        limit: usize,
        session_id: Option<&str>,
        since: Option<&str>,
        until: Option<&str>,
    ) -> anyhow::Result<Vec<MemoryEntry>> {
        let rows = sqlx::query_as::<_, MemoryRow>(
            "SELECT id, key, content, category, created_at, session_id
             FROM memories
             WHERE content ILIKE '%' || $1 || '%'
               AND ($2::text IS NULL OR session_id = $2)
               AND ($3::text IS NULL OR created_at >= $3)
               AND ($4::text IS NULL OR created_at <= $4)
             ORDER BY created_at DESC
             LIMIT $5"
        )
        .bind(query)
        .bind(session_id)
        .bind(since)
        .bind(until)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(MemoryEntry::from).collect())
    }

    async fn get(&self, _key: &str) -> anyhow::Result<Option<MemoryEntry>> {
        Ok(None) // sketch only
    }

    async fn list(
        &self,
        _category: Option<&MemoryCategory>,
        _session_id: Option<&str>,
    ) -> anyhow::Result<Vec<MemoryEntry>> {
        Ok(Vec::new()) // sketch only
    }

    async fn forget(&self, _key: &str) -> anyhow::Result<bool> {
        Ok(false) // sketch only
    }

    async fn count(&self) -> anyhow::Result<usize> {
        Ok(0) // sketch only
    }

    async fn health_check(&self) -> bool {
        sqlx::query("SELECT 1").execute(&self.pool).await.is_ok()
    }
}
```

The consumer wires it via the runtime builder: `Runtime::builder().memory(Arc::new(PostgresMemory { pool }))`. Liteclaw does not own the storage decision (`architecture.md` §1).

### 7.4 `search_sessions()` for the Learning Loop

```rust
use liteclaw_api::memory::{Memory, MemoryCategory, SqliteMemory, SessionSearchResult};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let workspace = std::env::temp_dir().join("liteclaw_loop");
    let memory: Arc<dyn Memory> = Arc::new(SqliteMemory::new("default", &workspace)?);

    memory.store("fact_1", "User prefers dark mode in all editors",
        MemoryCategory::Core, None).await?;
    memory.store("fact_2", "Project ~/code/api uses Go 1.22, sqlc, chi router",
        MemoryCategory::Core, None).await?;
    memory.store("fact_3", "Staging server is at 10.0.1.50, SSH port 2222",
        MemoryCategory::Core, None).await?;

    let hits: Vec<SessionSearchResult> = memory.search_sessions("staging", 5).await?;
    for hit in &hits {
        println!("[{}] {} (relevance={:.3})",
            hit.session_id, hit.excerpt, hit.relevance);
    }
    Ok(())
}
```

The FTS5 path requires the `sqlite` feature. On `NoopMemory` or `InMemoryBackend`, `search_sessions` returns `Ok(Vec::new())` (the default impl). This mirrors the query shape Hermes uses for its `session_search` discovery mode (`tools/session_search_tool.py:393-491`), but at the memory-entry granularity rather than the message granularity.

### 7.5 Per-Agent Memory (Isolated Scopes)

```rust
use liteclaw_api::memory::{Memory, MemoryCategory, InMemoryBackend};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Each Runtime instance owns its own backend.
    let agent_a: Arc<dyn Memory> = Arc::new(InMemoryBackend::new());
    let agent_b: Arc<dyn Memory> = Arc::new(InMemoryBackend::new());

    agent_a.store("preference", "dark mode",  MemoryCategory::Core, None).await?;
    agent_b.store("preference", "light mode", MemoryCategory::Core, None).await?;

    let a_hits = agent_a.recall("mode", 5, None, None, None).await?;
    let b_hits = agent_b.recall("mode", 5, None, None, None).await?;
    assert_eq!(a_hits[0].content, "dark mode");
    assert_eq!(b_hits[0].content, "light mode");
    Ok(())
}
```

For `SqliteMemory`, the V3 migration adds an `agent_id` column with `UNIQUE (agent_id, key)` (`sqlite.rs:256-260`); agent isolation is enforced at the schema level. The unscoped `get(key)` and `forget(key)` methods continue to operate on the unscoped namespace; agent-scoped callers use the composite variants (`get_for_agent`, `forget_for_agent`) from ZeroClaw (`memory_traits.rs:184-219`) when Liteclaw's multi-agent surface lands.

## 8. Cross-References

- `docs/architecture.md` §3.4 (lines 250-278) — Canonical `Memory` trait and category semantics.
- `docs/architecture.md` §4.3 (lines 630-691) — Default implementations: `InMemoryBackend`, `NoopMemory`, `SqliteMemory`.
- `docs/specs/learning-loop/04-session-search.md` — when it lands; FTS5 session search in the learning loop.
- `docs/schemas/memory.md` — when it lands; canonical `MemoryEntry` / `MemoryCategory` JSON schema.
- `docs/abi/memory.md` — when it lands; ABI compatibility matrix for the `Memory` trait.
- `docs/features/integrations/memory-providers.md` — when it lands; third-party memory backend integration guide.

## 9. Liteclaw Adaptation

Every design decision in this spec preserves the library-not-platform principle (`architecture.md` §1):

- **Liteclaw does not own the storage decision.** The host picks the backend: `InMemoryBackend` for tests, `SqliteMemory` for embedded persistence, or a custom `Memory` impl for Postgres / Qdrant / Redis / etc. (`architecture.md` §1: "the host application owns the process").
- **Liteclaw does not own the query language.** The `Memory` trait is a small fixed surface (8 methods + 1 extension). It is not a DSL, not a query builder, not a relational algebra. Consumers who need richer queries (relational joins, type-safe state builders) build them on top of `Memory` via the `recall()` + `list()` primitives.
- **Liteclaw does not own a procedural macro.** A code-generation pass that emits `MemoryEntry` builders or query wrappers would couple the ABI to a build-time codegen dep, violate the "minimal" principle (`architecture.md` §1 priority 3), and leak into the type system in ways that make trait-object verification harder. The plain struct at `memory_traits.rs:28-85` is enough; serde handles the rest.
- **Liteclaw does not own the schema migration story.** The `SqliteMemory` backend runs its own migrations (`init_schema` at `sqlite.rs:184-340`, V3 migration at `v2::migrate_sqlite_memory_to_v3`); the consumer does not write DDL. This is the inverse of an ORM — Liteclaw owns the schema, the consumer owns the data.
- **The `search_sessions` extension is opt-in.** Backends without FTS5 inherit the default `Ok(Vec::new())` and pay zero cost. The FTS5 schema is internal to `SqliteMemory`; the host never sees `memories_fts` or its triggers.

## 10. Test Strategy

1. **Round-trip `store` → `get` for each backend.** Every backend must serialize `MemoryEntry` losslessly on `get` after `store`. Use property tests with arbitrary `key` / `content` / `category` combinations.
2. **`recall` with empty query returns recent entries.** Verify the ZeroClaw `is_recent_recall_query` semantics (`memory_traits.rs:133-136`): empty / whitespace / bare `*` returns the most recent `limit` entries within the time bounds.
3. **`recall` with multi-word query, FTS5 special chars escaped.** Insert an entry with content `"docker \"compose\" networking"` and recall with `docker compose`. The embedded `"` must be escaped per `fts5_term_query` (`sqlite.rs:527-537`).
4. **`forget` removes from derived indexes.** After `forget(key)`, `recall` for terms that matched the forgotten entry's content must return zero results. This is the FTS5 sync-trigger contract from `memories_ad` (`sqlite.rs:281-284`).
5. **`list` filters by category and session.** Insert 10 entries split across `Core` / `Daily` / `Custom("notes")` and 3 sessions; assert `list(Some(&MemoryCategory::Core), None).len() == n_core`, `list(None, Some("sess-1")).len() == n_sess1`, `list(None, None).len() == 10`.
6. **`search_sessions` returns snippets with BM25 scores.** Insert entries whose content matches the query and assert `Vec<SessionSearchResult>` is non-empty, `excerpt` is non-empty, `relevance > 0.0`, and results are ordered by descending relevance.
7. **`search_sessions` returns empty for backends without FTS5.** On `NoopMemory` and `InMemoryBackend`, the default impl returns `Ok(Vec::new())`. Verify no panic, no FTS5 error, no unwrap.
8. **Concurrent `store` and `recall` are safe.** Spawn N tokio tasks that interleave `store` and `recall` against a shared `Arc<dyn Memory>`. No panics, no lost writes, no torn reads. `InMemoryBackend` uses `tokio::sync::RwLock`; `SqliteMemory` uses `parking_lot::Mutex<Connection>` (`sqlite.rs:41-44, 87-88`).
9. **Workspace cleanup on `Drop`.** `SqliteMemory::drop()` closes the SQLite connection cleanly; no file handle leaks, no WAL files left behind on graceful shutdown. Test by spawning the backend, dropping it, and asserting `brain.db-wal` is either absent or zero-length.

## 11. Open Questions

- Should `search_sessions` live in the base `Memory` trait, or behind a separate `SessionSearchable` sub-trait? The current spec puts it in the base trait with a default no-op, which keeps the API surface uniform but means every `Memory` impl pays the cost of declaring the method (even if just to inherit the default). A sub-trait would let `SqliteMemory` opt in explicitly and let `NoopMemory` / `InMemoryBackend` skip the method entirely.
- Should `MemoryEntry` carry an explicit `namespace` field at the Liteclaw ABI level, or only at the `SqliteMemory` storage level? The ZeroClaw shape (`memory_traits.rs:39-40`) has `pub namespace: String` with `#[serde(default = "default_namespace")]`, which is the right default, but Liteclaw's initial surface (`architecture.md:271`) lists `namespace` as a field without committing to a wire-level default.
- Should `recall` return entries ordered by relevance score or insertion order? The ZeroClaw `SqliteMemory` orders by BM25 score ascending (lowest = best match, then negated for ranking at `sqlite.rs:506, 517`); `InMemoryBackend` orders by insertion order. The trait signature does not specify, so consumers must not depend on order. A future `recall_mode` enum (Relevance / Recent) may be needed.
- Should `forget(key)` return `bool` (single-row semantics) or `usize` (bulk delete semantics)? The current trait returns `bool` (`architecture.md:262`); ZeroClaw's V3 schema can hold multiple rows per `key` (one per agent), in which case `bool` is a lossy answer. A migration to `usize` is a breaking change.
