# L4 — Session Search

> **Status**: Draft. Doc-first; no code lands until this spec is reviewed.
>
> **Layer**: L4 (episodic memory / on-demand recall). Consumed by L2
> (background review) when the reviewer needs prior context, and
> exposed as a tool the agent can invoke at any turn via the standard
> `Tool` surface (`docs/architecture.md:226-241`).

---

## § 1. Purpose

L4 is the on-demand "episodic memory" of the self-improvement learning
loop. The agent calls `session_search` to query an FTS5 virtual table
over conversation history; the tool returns raw DB rows with anchored
message windows. The tool has four calling shapes — **discover,
scroll, read, browse** — inferred from which arguments are set, with
no explicit mode parameter
(`hermes-agent/tools/session_search_tool.py:494-519`).

L4 is a **tool the agent invokes**, not a background service. The tool
never calls the LLM
(`hermes-agent/tools/session_search_tool.py:23-29`). The model
receives raw DB rows and decides. This is load-bearing: it keeps
`session_search` cheap (single round-trip) and keeps the LLM in
control of synthesis. All four shapes operate on the SQLite session
DB via the FTS5 index
(`hermes-agent/tools/session_search_tool.py:21-23`).

---

## § 2. Source of Truth

| # | File | Lines | What it grounds |
|---|------|-------|-----------------|
| 1 | `hermes-agent/tools/session_search_tool.py` | `1-783` | The full `session_search` tool — handler, schema, registry, error shape |
| 2 | `hermes-agent/tools/session_search_tool.py` | `23-29, 393-491, 269-390, 177-223, 226-266, 627-759` | The 4 calling shapes; discover; scroll; read; browse; JSON Schema |
| 3 | `hermes-agent/hermes_state.py` | `527-580, 3185-3203, 3205-3231` | FTS5 schema (verbatim); FTS5 search query; CJK trigram routing |
| 4 | `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs` | `272-290, 484-525, 1270-1282` | ZeroClaw FTS5 pattern + BM25 + reindex (reference only) |
| 5 | `crates/api/src/learning.rs` | `57-128` | Phase 1 ABI — the `LearningHook` trait that calls into L4 |
| 6 | `docs/architecture.md` | §3.4 (250-278), §4.3 (630-691), §3.3 (226-241) | Existing `Memory` trait, default backends, `Tool` trait |
| 7 | `docs/query_layer.md` | §3 (27-65), §4.6 (116-123) | Rewritten `Memory` query spec, including `search_sessions` |
| 8 | `docs/decisions/ADR-06-SessionSearchIndex.md` | full (1-143) | Decision: a new `messages_fts` table, not an extension of `memories_fts` |
| 9 | `docs/code-standards.md` | §1, §5 | Type safety, error handling, doc-comment rules, inline-citation rule |

---

## § 3. Kernel ABI Surface

L4 is an OPTIONAL extension to the `Memory` trait, plus a
host-callable `Tool`. From `docs/architecture.md:255-264` (existing
`Memory` trait) and `docs/query_layer.md:55-65` (rewritten spec):

```rust
#[async_trait::async_trait]
pub trait Memory: Send + Sync {
    // ... existing methods: name, store, recall, get, list, forget, count, health_check ...
    // (verbatim from docs/architecture.md:255-264 and docs/query_layer.md:32-42)

    /// FTS5 search across conversation history. Default returns empty.
    /// Backends without FTS5 inherit the default. Implemented by
    /// `SqliteMemory` (`docs/query_layer.md:55-65`).
    async fn search_sessions(
        &self,
        query: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<SessionSearchResult>> {
        Ok(Vec::new())
    }
}

// SessionSearchResult { session_id, excerpt, relevance: f64, role: Option<String>, timestamp: Option<String> }
// (full struct at docs/query_layer.md:65 and ADR-06-SessionSearchIndex.md:103-104)
```

The default returns `Vec::new()` rather than `Err` because the absence
of FTS5 is a backend capability gap, not a query failure
(`docs/query_layer.md:65`).

### The `SessionSearchTool`

The `Tool` trait impl the agent invokes. Receives `serde_json::Value`
of args, infers shape from which fields are set (mirroring
`hermes-agent/tools/session_search_tool.py:553-615`), and returns a
JSON-serialized `ToolResult`. The tool struct has no `Provider` field
— the tool never invokes the LLM. This is a structural guarantee, not
a convention (`hermes-agent/tools/session_search_tool.py:23-29`):

```rust
pub struct SessionSearchTool { memory: Arc<dyn Memory> }
impl Tool for SessionSearchTool {
    fn name(&self) -> &str { "session_search" }
    fn description(&self) -> &str { /* see §7.4 */ }
    fn parameters_schema(&self) -> serde_json::Value { /* see §7.4 */ }
    async fn execute(&self, args: serde_json::Value)
        -> anyhow::Result<ToolResult> { /* see §4 */ }
}
```

---

## § 4. Execution Flow

The shape is inferred from which arguments are set, with scroll
taking precedence over read/discover
(`hermes-agent/tools/session_search_tool.py:553-561`).

**Shape 1: DISCOVER** (`query` is set, no `session_id`+`around_message_id`)

1. Receive `args = { query: "rust", limit: 5 }`. Escape FTS5 special
   characters (per `hermes-agent/hermes_state.py:3197-3198` and the
   escape pattern at
   `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:527-537`).
2. Detect CJK content. If 3+ CJK chars AND no short-CJK tokens
   (per `hermes-agent/hermes_state.py:3217-3231`), route to
   `messages_fts_trigram`. Otherwise use `messages_fts`.
3. Call `memory.search_sessions(query, limit * 2).await?` (fetch 2x
   so dedupe-by-lineage can find distinct sessions, per
   `hermes-agent/tools/session_search_tool.py:409`).
4. Look up session metadata (title, when, source, model) by joining
   with the `sessions` table at query time
   (`hermes-agent/hermes_state.py:3199`).
5. Dedupe by lineage: if a result's `parent_session_id != null`,
   walk up to the root and group with the root session
   (`hermes-agent/tools/session_search_tool.py:67-86, 432-446`).
6. For each unique lineage root, fetch an anchored window: ±5
   messages around the FTS5 match, plus the first 3 and last 3
   user+assistant messages as "bookends"
   (`hermes-agent/tools/session_search_tool.py:453-479`).
7. Return the top `limit` results with `matched_role`,
   `match_message_id`, `snippet` (FTS5 `snippet()` with `>>>` /
   `<<<` markers, 32-token window, per
   `hermes-agent/hermes_state.py:3190`), and the anchored window.

**Shape 2: SCROLL** (`session_id` + `around_message_id` are set)

1. Receive `args = { session_id: "abc", around_message_id: 42 }`.
   Clamp `window` to `[1, 20]`, default `5`
   (`hermes-agent/tools/session_search_tool.py:292-297`).
2. Look up the session. If not found, scan every profile's DB
   read-only and rebind
   (`hermes-agent/tools/session_search_tool.py:133-174`).
3. Look up the message; if not in the named session but in a child
   session in the same lineage, rebind transparently
   (`hermes-agent/tools/session_search_tool.py:332-364`).
4. Return the message window (`window` before, the match, `window`
   after), no FTS5, no bookends. The boundary message appears in
   both windows as an orientation marker.

**Shape 3: READ** (`session_id` only)

1. Receive `args = { session_id: "abc" }`. Look up the session. If
   not found, scan every profile's DB read-only and rebind
   (`hermes-agent/tools/session_search_tool.py:573-582`).
2. If `message_count > head + tail` (default 20 + 10 = 30), return
   first 20 + last 10 with a pointer to scroll the middle.
   Otherwise return the full session
   (`hermes-agent/tools/session_search_tool.py:201-222`).

**Shape 4: BROWSE** (no args)

1. Receive `args = {}`. Return the most recent 20 sessions in
   reverse chronological order, excluding the current session
   lineage
   (`hermes-agent/tools/session_search_tool.py:226-254`).
2. Each entry carries `session_id`, `title`, `source`, `started_at`,
   `last_active`, `message_count`, `preview`. No messages, no FTS5.

**No LLM calls.** All four shapes return raw DB rows. The tool struct
has no `Provider` field
(`hermes-agent/tools/session_search_tool.py:23-29`).

---

## § 5. State Machine

L4 is stateless from the tool's perspective. The state lives in the
FTS5 virtual table. The state machine is the trigger system that
keeps `messages_fts` synchronized with the `messages` table.

```mermaid
stateDiagram-v2
    [*] --> Unindexed: message inserted
    Unindexed --> Indexed: messages_fts_insert trigger fires
    Indexed --> Indexed: messages_fts_update trigger fires (UPDATE)
    Indexed --> Unindexed: messages_fts_delete trigger fires (DELETE)
    Indexed --> Rebuilt: reindex() rebuilds entire table
    Rebuilt --> Indexed: reindex() complete
    Indexed --> TrigramIndexed: messages_fts_trigram_insert trigger fires
    TrigramIndexed --> TrigramIndexed: messages_fts_trigram_update trigger fires
    TrigramIndexed --> Unindexed: messages_fts_trigram_delete trigger fires
    note right of Indexed
        Three triggers per virtual table
        (insert / delete / update) keep
        both FTS5 indexes in sync with
        the messages table.
        See hermes_state.py:532-549.
    end note
```

The `messages_fts` table is a contentless FTS5 virtual table (no
`content=`, no `content_rowid=`, per
`hermes-agent/hermes_state.py:528-530`); the rowid IS the
`messages.id` primary key. Three triggers (`messages_fts_insert`,
`messages_fts_delete`, `messages_fts_update`) keep it synchronized
with the `messages` table (`hermes-agent/hermes_state.py:532-549`).

A parallel `messages_fts_trigram` virtual table with
`tokenize='trigram'` provides CJK substring matching
(`hermes-agent/hermes_state.py:556-560`). It carries the same three
triggers (`hermes-agent/hermes_state.py:562-579`). The 3-char minimum
on trigram matching is documented in
`hermes-agent/hermes_state.py:3211-3213`.

---

## § 6. Error Paths

| Error case | Behavior | Citation |
|---|---|---|
| `memory.search_sessions` returns `Err` | Propagate as `ToolResult { success: false, error: Some(...) }`. | `hermes-agent/tools/session_search_tool.py:413-415` |
| Backend does not implement FTS5 (`NoopMemory`, `InMemoryBackend`) | Default impl returns `Ok(Vec::new())`. Tool returns `"no results"` (empty array, not an error). | `docs/query_layer.md:65` |
| FTS5 query has invalid syntax (unbalanced quotes, etc.) | Escape and retry, or return `Err(InvalidQuery)`. The CJK pre-validate (`hermes-agent/hermes_state.py:3214-3231`) catches common CJK failure modes. | `hermes-agent/hermes_state.py:3214-3231` |
| `session_id` is set but doesn't exist (SCROLL / READ) | Scan every profile's DB and rebind, then return `Err` if still missing. | `hermes-agent/tools/session_search_tool.py:191, 317, 367-370` |
| `around_message_id` is set but doesn't exist (SCROLL) | Return `Err(MessageNotFound)`. Lineage rebind is attempted first; only if that fails does the error surface. | `hermes-agent/tools/session_search_tool.py:332-364, 367-370` |
| `memory.search_sessions` returns `Ok(vec![])` | Return `"no matching sessions found"` with empty `results` array. NOT an error — a clean miss. | `hermes-agent/tools/session_search_tool.py:417-425` |
| Tool invoked without any `Memory` backend | Compile-time: `SessionSearchTool` requires `Arc<dyn Memory>` at construction. | `docs/architecture.md:226-241` |

No error path returns a partial result. Either the tool returns a
complete JSON payload with `success: true`, or it returns
`ToolResult { success: false, error: ... }` — never a mix.

---

## § 7. Concrete Examples

### 7.1 The FTS5 schema (verbatim from `hermes-agent/hermes_state.py:527-580`)

```sql
FTS_SQL = """
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    content
);

CREATE TRIGGER IF NOT EXISTS messages_fts_insert AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, content) VALUES (
        new.id,
        COALESCE(new.content, '') || ' ' || COALESCE(new.tool_name, '') || ' ' || COALESCE(new.tool_calls, '')
    );
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_delete AFTER DELETE ON messages BEGIN
    DELETE FROM messages_fts WHERE rowid = old.id;
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_update AFTER UPDATE ON messages BEGIN
    DELETE FROM messages_fts WHERE rowid = old.id;
    INSERT INTO messages_fts(rowid, content) VALUES (
        new.id,
        COALESCE(new.content, '') || ' ' || COALESCE(new.tool_name, '') || ' ' || COALESCE(new.tool_calls, '')
    );
END;
"""

FTS_TRIGRAM_SQL = """
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts_trigram USING fts5(
    content,
    tokenize='trigram'
);

CREATE TRIGGER IF NOT EXISTS messages_fts_trigram_insert AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts_trigram(rowid, content) VALUES (
        new.id,
        COALESCE(new.content, '') || ' ' || COALESCE(new.tool_name, '') || ' ' || COALESCE(new.tool_calls, '')
    );
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_trigram_delete AFTER DELETE ON messages BEGIN
    DELETE FROM messages_fts_trigram WHERE rowid = old.id;
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_trigram_update AFTER UPDATE ON messages BEGIN
    DELETE FROM messages_fts_trigram WHERE rowid = old.id;
    INSERT INTO messages_fts_trigram(rowid, content) VALUES (
        new.id,
        COALESCE(new.content, '') || ' ' || COALESCE(new.tool_name, '') || ' ' || COALESCE(new.tool_calls, '')
    );
END;
"""
```

The `content` column concatenates `messages.content`,
`messages.tool_name`, and `messages.tool_calls` (per the COALESCE
expression in the insert trigger, `hermes-agent/hermes_state.py:535`).
`session_id` and `role` live on the `messages` table and are joined
at query time (per
`docs/decisions/ADR-06-SessionSearchIndex.md:23-28`); they are not
denormalized into the FTS row.

### 7.2 The FTS5 search query (verbatim from `hermes-agent/hermes_state.py:3185-3203`)

```sql
SELECT
    m.id, m.session_id, m.role,
    snippet(messages_fts, 0, '>>>', '<<<', '...', 40) AS snippet,
    m.content, m.timestamp, m.tool_name,
    s.source, s.model, s.started_at AS session_started
FROM messages_fts
JOIN messages m ON m.id = messages_fts.rowid
JOIN sessions s ON s.id = m.session_id
WHERE messages_fts MATCH ?
ORDER BY rank
LIMIT ? OFFSET ?;
```

`snippet()` is FTS5's built-in
`snippet(table, column, start_marker, end_marker, ellipsis, tokens)`.
The `>>>` / `<<<` markers are the convention Hermes uses
(`hermes-agent/hermes_state.py:3190`); they survive into the Liteclaw
tool output unchanged. The token window is 40 in Hermes production
code and 32 in the LLM-facing surface
(`hermes-agent/tools/session_search_tool.py:639`).

### 7.3 The DISCOVER return shape

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoverResult {
    pub success: bool,
    pub mode: String,        // "discover"
    pub query: String,
    pub results: Vec<SearchHit>,
    pub count: usize,
    pub sessions_searched: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub session_id: String,
    pub parent_session_id: Option<String>,
    pub when: String,            // human-readable
    pub source: String,
    pub model: String,
    pub title: String,
    pub matched_role: String,
    pub match_message_id: i64,
    pub snippet: String,
    pub bookend_start: Vec<Message>,
    pub messages: Vec<Message>,  // ±5 around match
    pub bookend_end: Vec<Message>,
    pub messages_before: usize,
    pub messages_after: usize,
}
```

Fields mirror `hermes-agent/tools/session_search_tool.py:463-482`
verbatim. `parent_session_id` is only populated when the hit lives
in a descendant session of the displayed lineage root
(`hermes-agent/tools/session_search_tool.py:480-481`).

### 7.4 The tool parameters schema (JSON Schema)

```json
{
  "type": "object",
  "properties": {
    "query":             { "type": "string",  "description": "Search query (discovery shape). Omit to browse recent sessions." },
    "session_id":        { "type": "string",  "description": "Scroll or read shape. Session to read inside." },
    "around_message_id": { "type": "integer", "description": "Scroll shape. Message id to center the window on." },
    "window":            { "type": "integer", "default": 5, "description": "Scroll shape only. Messages on each side of the anchor. Clamped to [1, 20]." },
    "limit":             { "type": "integer", "default": 5, "description": "Discovery shape only. Max sessions to return (max 10)." }
  },
  "required": []
}
```

Verbatim structure from `hermes-agent/tools/session_search_tool.py:680-758`
with the `limit` default raised from 3 to 5 to match the L4 calling
shape (§4 Shape 1).

### 7.5 The CJK trigram fallback

For queries with 3+ CJK characters, use `messages_fts_trigram` instead
of `messages_fts` (per `hermes-agent/hermes_state.py:3210-3231`):

```rust
fn search_messages_fts(&self, query: &str, limit: usize) -> Result<Vec<RawHit>> {
    if has_cjk_overflow(&query) {
        sqlx::query(
            "SELECT m.id, m.session_id, m.role, \
                    snippet(messages_fts_trigram, 0, '>>>', '<<<', '...', 32) AS snippet \
             FROM messages_fts_trigram \
             JOIN messages m ON m.id = messages_fts_trigram.rowid \
             WHERE messages_fts_trigram MATCH ?1 \
             ORDER BY rank LIMIT ?2"
        )
        .bind(query).bind(limit as i64).fetch_all(&self.pool)
    } else {
        sqlx::query(
            "SELECT m.id, m.session_id, m.role, \
                    snippet(messages_fts, 0, '>>>', '<<<', '...', 32) AS snippet \
             FROM messages_fts \
             JOIN messages m ON m.id = messages_fts.rowid \
             WHERE messages_fts MATCH ?1 \
             ORDER BY rank LIMIT ?2"
        )
        .bind(query).bind(limit as i64).fetch_all(&self.pool)
    }
}
```

`has_cjk_overflow` mirrors `hermes-agent/hermes_state.py:3214-3231`:
3+ CJK chars total AND every non-operator CJK token is ≥3 chars
(trigram requires ≥3 CJK chars per token; the `_any_short_cjk` guard
at `hermes-agent/hermes_state.py:3227-3231`).

### 7.6 The reindex recovery

`Memory::reindex()` rebuilds the FTS index (per
`zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:1270-1282`):

```rust
async fn reindex(&self) -> anyhow::Result<usize> {
    let conn = self.conn.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let conn = conn.lock();
        conn.execute_batch(
            "INSERT INTO messages_fts(messages_fts) VALUES('rebuild'); \
             INSERT INTO messages_fts_trigram(messages_fts_trigram) VALUES('rebuild');"
        )?;
        Ok(())
    })
    .await??;
    Ok(0)
}
```

The `'rebuild'` sentinel is FTS5's built-in command for dropping and
re-populating an FTS5 index from its `content=` source. Because L4's
virtual tables are contentless
(`hermes-agent/hermes_state.py:528-530`), the rebuild is a no-op at
the storage layer; the function exists to recover from a corrupted
or out-of-sync FTS5 index after a bulk write that bypassed the
triggers (per `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:1265-1269`).

---

## § 8. Cross-References

- **ABI**: `docs/architecture.md` §3.4 (250-278) — the existing
  `Memory` trait. L4 adds `search_sessions` as an optional method
  with a `Vec::new()` default.
- **ABI**: `docs/architecture.md` §4.3 (630-691) — the default
  `Memory` backends. L4's FTS5 implementation lives in `SqliteMemory`.
- **ABI**: `docs/architecture.md:226-241` — the `Tool` trait L4
  implements.
- **Spec**: `docs/query_layer.md` §3 (27-65), §4.6 (116-123) — the
  rewritten `Memory` query spec and the `search_sessions` flow.
- **ADR**: `docs/decisions/ADR-06-SessionSearchIndex.md` (1-143) —
  the decision: a new `messages_fts` table, not an extension of
  `memories_fts`. Drives every load-bearing choice in this spec.
- **Phase 1 ABI**: `crates/api/src/learning.rs:57-128` — the
  `LearningHook` trait L2 (background review) uses to call into L4.
- **Specs**: L1 (uses session provenance to filter results by
  `source`); L2 (the background reviewer calls `session_search` to
  look up prior context for the user message being reviewed).
- **Source**: `hermes-agent/tools/session_search_tool.py:1-783` —
  the full reference implementation.
- **Source**: `hermes-agent/hermes_state.py:527-580` — the
  `messages_fts` schema and 6 triggers (verbatim in §7.1).
- **Source**: `hermes-agent/hermes_state.py:3185-3203` — the FTS5
  search query shape (verbatim in §7.2).
- **Reference**: `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:272-290,
  484-525, 1270-1282` — FTS5 pattern reuse, BM25, and reindex.

---

## § 9. Liteclaw Adaptation

How L4 preserves the library-not-platform principle
(`docs/architecture.md` §1):

- **OPTIONAL method on `Memory` trait.** Backends without FTS5
  (`NoopMemory`, `InMemoryBackend`) inherit the default
  `Ok(Vec::new())` and pay zero cost
  (`docs/query_layer.md:55-65`).
- **FTS5 schema owned by the `Memory` backend.** `SqliteMemory`
  creates `messages_fts` and `messages_fts_trigram` in its
  `init_schema` (per `hermes-agent/hermes_state.py:527-580`). The
  host doesn't write SQL directly; the runtime just calls
  `memory.search_sessions(query, limit)`.
- **Regular `Tool`.** `SessionSearchTool` is the same `Tool` trait
  any other tool implements (`docs/architecture.md:226-241`); the
  host can choose to register it or not.
- **Never invokes the LLM.** Matches Hermes's "no LLM calls
  anywhere" design
  (`hermes-agent/tools/session_search_tool.py:23-29`). The tool's
  struct has no `Provider` field, so the absence of LLM calls is a
  structural guarantee.
- **Same 4 calling shapes as Hermes**
  (`hermes-agent/tools/session_search_tool.py:494-519`). A Liteclaw
  consumer who has read Hermes docs will recognize the surface
  without re-learning.
- **6-trigger sync system inherited wholesale** from
  `hermes-agent/hermes_state.py:527-580`. The host pays for a real,
  proven FTS5 schema without a second source of truth.

---

## § 10. Test Strategy

Numbered test cases, each validating a real-world scenario (no
`assert!(true)`, per `docs/code-standards.md:374-381`):

1. **`search_returns_results_for_known_query`** — Store 3 messages,
   call `search_sessions("rust", 5)`, expect 3 `SessionSearchResult`
   entries with `relevance > 0.0` and `excerpt.contains("rust")`.
2. **`search_returns_empty_for_unknown_query`** — Store 3 messages,
   call `search_sessions("xyzzy_no_such_term", 5)`, expect
   `Ok(vec![])`.
3. **`search_handles_fts5_special_characters`** — Query with `"`,
   `(`, `)`, `*`, `^`, `:` does not crash. The escape function
   (`zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:527-537`) is
   called before the MATCH expression is built.
4. **`search_default_returns_empty_for_non_fts5_backend`** —
   `NoopMemory::search_sessions(...)` and
   `InMemoryBackend::search_sessions(...)` both return `Ok(vec![])`
   per the default impl (`docs/query_layer.md:65`).
5. **`search_scroll_returns_window_around_message`** — SCROLL with
   `around_message_id = 42` and `window = 5` returns 11 messages
   (5 before, the match, 5 after), with id 42 carrying
   `anchor: true` (per
   `hermes-agent/tools/session_search_tool.py:103-104`).
6. **`search_scroll_rebinds_to_child_session`** — `session_id` is
   the parent; `around_message_id` lives in a child. Tool rebinds
   transparently and includes a `warning` field (per
   `hermes-agent/tools/session_search_tool.py:354-357`).
7. **`search_read_returns_first_20_last_10`** — A session with 50
   messages returns 30 in the response (20 head + 10 tail), with
   `truncated: true` (per
   `hermes-agent/tools/session_search_tool.py:201-222`).
8. **`search_browse_returns_recent_sessions`** — BROWSE shape
   returns sessions in reverse chronological order, excluding the
   current session lineage. No messages, no FTS5
   (`hermes-agent/tools/session_search_tool.py:226-254`).
9. **`search_cjk_uses_trigram_index`** — A CJK query with 3+ chars
   hits `messages_fts_trigram`, not `messages_fts`. A query like
   `广西 OR 桂林` (6 CJK chars total, but each token is 2 chars)
   does NOT route to trigram (per the `_any_short_cjk` guard at
   `hermes-agent/hermes_state.py:3227-3231`).
10. **`search_triggers_keep_fts_in_sync`** — Insert a message,
    search finds it. Delete the message, search doesn't. Update
    the message, search finds the new content. Tests the 6
    triggers at `hermes-agent/hermes_state.py:532-549, 562-579`.
11. **`search_dedupes_by_lineage`** — A branched session (child has
    the FTS5 match) returns results under the root `session_id`,
    with a `parent_session_id` annotation (per
    `hermes-agent/tools/session_search_tool.py:432-446, 480-481`).
12. **`search_tool_no_llm_calls`** — The tool's `execute` method
    does not call the Provider. Assert by constructing a
    `SessionSearchTool` with no `Provider` field — if `execute`
    tried to call one, the build would fail.
13. **`search_reindex_rebuilds_after_bulk_write`** — A bulk write
    that bypasses the trigger leaves the FTS5 index stale. Calling
    `reindex()` rebuilds the index and a follow-up
    `search_sessions` returns the expected results
    (`zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:1270-1282`).

---

## § 11. Open Questions

- **FTS5 schema shape.** Two virtual tables or one? Current
  decision: **two separate columns** (primary + CJK trigram), per
  `hermes-agent/hermes_state.py:528-530, 557-560`. The `content`
  column already concatenates `content` + `tool_name` + `tool_calls`
  in the insert trigger (`hermes-agent/hermes_state.py:535`).
- **Snippet format.** HTML/markdown, or plain text? Current decision:
  **plain text with `>>>...<<<` markers**, per
  `hermes-agent/hermes_state.py:3190`. Markers are stable across the
  FTS5 layer and the LLM-facing tool output.
- **Time bounds on `search_sessions`.** Should `search_sessions`
  support `since` / `until` (like `recall()`)? Current decision:
  **yes, add to the optional method signature in a future revision**.
  `Memory::recall` already carries `since` / `until`
  (`docs/architecture.md:258`); `search_sessions` should follow the
  same shape. Deferred to keep the initial ABI minimal.
- **Per-host FTS5 schema configuration.** Should the FTS5 schema be
  configurable (e.g. custom tokenizers)? Current decision: **no,
  hardcoded to `unicode61` + `trigram` for CJK** (per
  `hermes-agent/hermes_state.py:528, 559`). Custom tokenizers are a
  footgun for embedders; a host that needs one builds a custom
  `Memory` impl.
- **Tool registration.** Host-registered or auto-registered by the
  runtime? Current decision: **host-registered**, with a convenience
  `RuntimeBuilder::with_default_tools()` that registers it. Matches
  the pattern in `docs/architecture.md:611-619` for the other memory
  tools.
- **Cross-profile reads.** Hermes supports a `profile` argument
  (`hermes-agent/tools/session_search_tool.py:507, 540-551`).
  Liteclaw is single-profile by design (`docs/architecture.md:1`),
  so the `profile` argument is **not** part of L4's initial ABI.
  A host that needs cross-profile reads builds a custom `Memory`
  impl.
- **`sort` field in DISCOVER.** Hermes's `sort` parameter
  (`hermes-agent/tools/session_search_tool.py:506, 603-606`) provides
  recency bias. Current decision: **no, defer**. The initial ABI is
  minimal; a future revision can add `sort` and `since` / `until`
  together.
