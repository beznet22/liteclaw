# ADR-06: Session Search FTS5 Index

## Status

Accepted, 2026-06-12.

## Context

The L4 background reviewer (per `docs/build-plan.md` §3) needs to
recall past session content when summarizing a user's recent
activity. In Hermes, this is the `session_search` tool, backed by
an FTS5 virtual table named `messages_fts` defined at
`hermes-agent/hermes_state.py:527-580`.

The Hermes schema is:

```sql
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    content
);
```

`content` is a concatenation of `messages.content`,
`messages.tool_name`, and `messages.tool_calls` — the full textual
trace of a turn, indexed as a single FTS5 column. The
`session_id` and `role` columns live on the `messages` table and
are joined at query time; they are not denormalized into the FTS
row.

ZeroClaw's `memories_fts` table, defined at
`zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:272-288`, covers a
different corpus — the `memories` table. Its `content` column is
the long-term memory entry body, not the session text. There is no
FTS5 index for `messages` in ZeroClaw.

The single-source-of-truth rule (per
`zeroclaw/AGENTS.md`, "No piece of state lives in two places")
governs: if session text and memory text are different corpora,
they must live in different tables.

The question: add a new FTS5 table for session text, or extend
`memories_fts`?

## Decision

Add a new `messages_fts` virtual table to the `Memory` backend's
schema, separate from `memories_fts`. The table mirrors Hermes's
shape:

```sql
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    content
);
```

`content` is the concatenation of `role || ' ' || content ||
' ' || tool_name` (the Hermes shape with `role` prepended so
`WHERE messages_fts MATCH 'user:'` filters by role via the
index). `session_id` is **not** denormalized into the FTS row; it
is joined at query time via the `messages` table's primary key.

The `Memory` trait at `crates/liteclaw-api/src/memory.rs` gains an
optional `search_sessions` method:

```rust
async fn search_sessions(
    &self,
    query: &str,
    limit: usize,
) -> Result<Vec<SessionHit>, MemoryError>;
```

with a default implementation that returns `Ok(vec![])`. Backends
that do not support FTS5 (e.g. `NoopMemory`, `InMemoryBackend`) do
not override it.

## Rationale

- **Single-source-of-truth rule.** The FTS5 `content` for a
  session hit is the message text, not the memory text. These are
  two different corpora with two different lifecycles: messages
  are short-lived (per-session), memories are long-lived
  (cross-session). Mixing them in one FTS5 table would require a
  `kind` discriminator column and would make rebuilds and
  retention policies operate on a confused corpus.
- **Hermes's schema is proven.** `hermes_state.py:527-580` is the
  production schema Hermes has shipped; copying it line-for-line
  (with the role prepended for filterable queries) gives Liteclaw
  a working baseline. The two triggers
  (`messages_fts_insert` / `_delete` / `_update`) keep the FTS
  index in sync with the `messages` table without a separate
  background job.
- **Extending `memories_fts` would violate the no-DRY rule.** The
  ZeroClaw rule is explicit: "no piece of state lives in two
  places". If session text and memory text are both stored in
  `memories_fts`, then a search for a session phrase would also
  match the memory entry that *quoted* that phrase — false
  positives. Two tables, two corpora, two indexes.
- **`Memory::recall()` is the wrong method.** Recall searches
  the `memories` table; it returns long-term memory entries,
  not session messages. A new method keeps the existing
  `recall()` contract intact and gives session search its own
  return type (`Vec<SessionHit>` with `session_id`, `role`,
  `content`, and a relevance score).

## Alternatives Considered

| Alternative | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **Extend `memories_fts` with a `kind` discriminator column** (`'session' | 'memory'`) | One table to maintain. | Violates the no-DRY rule (two corpora, one table). Confuses retention — a session row and a memory row with identical text would be indistinguishable in FTS5. A search for "deploy" would return both the session that mentioned deploy and the memory entry that summarized it, with no way to disambiguate at the FTS5 layer. | Rejected. |
| **Use only `Memory::recall()` for session search** | No new method. | `recall()` searches `memories`, not `messages`. The recall API is for long-term memory entry retrieval, with embeddings and category filtering. Pushing session search through it would require adding session-shaped fields to the memory entry type, which is exactly the conflation the no-DRY rule forbids. | Rejected. |
| **Build a third FTS5 table (`session_search_fts`) decoupled from `messages`** | Independent of the messages table. | Doubles the write path (two INSERT triggers per message). Loses the join-on-rowid invariant that Hermes uses for fast session_id lookups. Two indexes with overlapping content is a maintenance burden. | Rejected. |
| **Store `session_id` in the FTS5 row** for filterable queries | Single-table session filter. | Denormalization; the FTS5 index would need to be rebuilt when a message is reclassified. Hermes's choice to join at query time (`hermes_state.py:533-536`) is the proven pattern. | Rejected. |

## Consequences

| Enables | Forecloses |
| --- | --- |
| Proper session search with FTS5 schema parity to Hermes. A background reviewer (L4) can recall "what did the user say about deployment last week" via `Memory::search_sessions`. | Backends that do not support FTS5 (`NoopMemory`, `InMemoryBackend`) return empty `Vec<SessionHit>` from `search_sessions`. Hosts that need session search must use the SQLite backend. |
| The no-DRY rule is satisfied: each piece of state (message text, memory entry text) lives in exactly one FTS5 index, and the indexes are not duplicates of each other. | Future schema changes to `messages_fts` (e.g. adding `role` as a separate indexed column) require a migration story for existing SQLite databases. |
| `Memory::recall()` remains untouched; its return type and semantics are stable. | Hosts that want session search on a non-SQLite backend must implement the FTS5 equivalent themselves. The optional-method default makes the choice explicit. |
| Two triggers (`messages_fts_insert`, `messages_fts_update`) keep the index in sync without a background job — the proven Hermes pattern. | — |

## Citations

- `crates/liteclaw-api/src/memory.rs` — the `Memory` trait and the
  `search_sessions` method (planned location).
- `hermes-agent/hermes_state.py:527-580` — the `messages_fts`
  schema and the three triggers (insert / delete / update) that
  keep it in sync.
- `zeroclaw/crates/zeroclaw-memory/src/sqlite.rs:272-288` — the
  `memories_fts` table we explicitly do not extend.
- `zeroclaw/AGENTS.md` — the single-source-of-truth rule
  ("No piece of state lives in two places. Ever. Anywhere in this
  codebase.") that drives the decision to use a separate table.
- `hermes-agent/tools/session_search_tool.py` — the tool that
  exposes `messages_fts` queries to the agent; Liteclaw
  replicates the API surface (search query, limit, session_id +
  role + content in the result).
- `docs/build-plan.md` §3 L4 — the background reviewer feature
  that consumes `Memory::search_sessions`.
- `docs/query_layer.md` — the `Memory` query API reference, which
  this ADR extends with the `search_sessions` section.
