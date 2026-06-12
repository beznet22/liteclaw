# Core / Checkpoints

> **Spec status:** canonical reference for the `CheckpointStore` trait
> — the file-snapshot mechanism the agent invokes before mutating
> files, with a `rollback()` to restore. Source of truth for the default
> `FilesystemCheckpointStore`, the `checkpoint_*` agent tools, the
> overwrite-to-trash convention, and the host-owned cleanup loop.
> Compose against `core/tools.md` and `core/agent-loop.md`.

## § 1. Purpose

A `Checkpoint` is a snapshot of one or more files in the workspace,
stored under a host-provided checkpoint directory. The agent calls
`checkpoint_store.create(name, paths)` **before** making changes; if
the changes cause problems, the agent calls
`checkpoint_store.rollback(name)` to restore. The default impl
(`FilesystemCheckpointStore`) stores checkpoints as a directory tree
under `{workspace}/.checkpoints/{name}/`; alternative impls (git,
in-memory, S3) are pluggable behind the trait. Checkpoints are
**distinct** from Hermes's workflow checkpoints (SOP pauses for human
approval, `zeroclaw/crates/zeroclaw-runtime/src/sop/types.rs:111-112`)
— Liteclaw's checkpoints are file snapshots for rollback.

The trait lives in `crates/api/src/checkpoint.rs` per
`my_research/checkpoints.md:37-73`; the default impl lives in
`crates/core/src/checkpoints/filesystem.rs`.

## § 2. Source of Truth

- `my_research/checkpoints.md:13-14, 39-73, 101-118, 120-148, 150-181` —
  concept, prior trait sketch (superseded), `CopyCheckpointStore`
  outline (renamed `FilesystemCheckpointStore` here),
  `CheckpointTool` outline (split into three tools),
  auto-checkpoint integration (**out of scope** for this spec).
- `zeroclaw/crates/zeroclaw-runtime/src/sop/types.rs:104-180` —
  `SopStepKind::Checkpoint` (line 112) and `SopStep` (line 144). A
  **workflow** checkpoint that pauses an SOP for human approval;
  the engine returns `SopRunAction::CheckpointWait` per
  `zeroclaw/crates/zeroclaw-runtime/src/sop/engine.rs:127-150`.
  **Not** a file snapshot.
- `hermes-agent/tools/checkpoint_manager.py:579-700, 765-820,
  1227-1378` — Hermes's `CheckpointManager` (git-backed,
  content-addressable, shared store). Per-turn dedup
  (`checkpoint_manager.py:612-620`), per-project metadata
  (`checkpoint_manager.py:457-497`), inspect via manifest
  (`checkpoint_manager.py:661-700`), restore with a pre-rollback
  snapshot (`checkpoint_manager.py:791`) — Liteclaw does **not**
  auto-snapshot on rollback (rationale in § 11). `prune_checkpoints`
  retention adapted to Liteclaw's `delete()` + host-owned cleanup
  loop.
- `hermes-agent/hermes_cli/cli_commands_mixin.py:46-138` —
  `/rollback` CLI command (list, diff, restore). The slash-command
  surface is host-specific; the underlying trait method is the
  agent-tool surface in § 3.
- `hermes-agent/website/docs/user-guide/features/checkpoints-and-rollback.md` —
  Hermes's user-facing feature doc.
- `docs/architecture.md:9-13, 222-242, 282-407` — design philosophy,
  `Tool` trait, runtime kernel + agent loop.
- `docs/code-standards.md:18-49, 130-206, 286-322` — type safety,
  error handling, doc-comment standards.

## § 3. Kernel ABI Surface

The trait, associated types, and tool wrappers below are the public
ABI that lands in `crates/api/src/checkpoint.rs`. No method bodies are
repeated; only signatures and tool parameter schemas.

```rust
/// Store and restore file-system snapshots of the agent's workspace.
pub trait CheckpointStore: Send + Sync {
    /// Copy `paths` (relative to workspace root) into the store. Existing
    /// names are overwritten (older snapshot moves to `.trash/`).
    async fn create(&self, name: &str, paths: &[&str]) -> anyhow::Result<String>;
    /// List checkpoint names (oldest first).
    async fn list(&self) -> anyhow::Result<Vec<String>>;
    /// Return the paths a checkpoint contains and their pre-checkpoint hashes.
    async fn inspect(&self, name: &str) -> anyhow::Result<CheckpointManifest>;
    /// Restore every file in the checkpoint to its pre-checkpoint content.
    /// The checkpoint is NOT deleted.
    async fn rollback(&self, name: &str) -> anyhow::Result<()>;
    /// Delete a checkpoint. Files move to `.trash/`.
    async fn delete(&self, name: &str) -> anyhow::Result<()>;
}

pub struct CheckpointManifest {
    pub name: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub paths: Vec<CheckpointPath>,
}

pub struct CheckpointPath {
    pub path: String,                 // relative to workspace root
    pub sha256: String,               // pre-checkpoint hash
    pub size_bytes: u64,
}
```

Object safety follows `docs/architecture.md:222-242` and
`docs/code-standards.md:114-136`. The trait compiles as
`Box<dyn CheckpointStore>` (assertion lives inline at the impl site).

The three host-registered tools wrap the store with the `Tool` trait
(`docs/architecture.md:226-240`):

```rust
pub struct CheckpointCreateTool { store: Arc<dyn CheckpointStore> }
impl Tool for CheckpointCreateTool {
    fn name(&self) -> &str { "checkpoint_create" }
    fn parameters_schema(&self) -> Value { json!({"type":"object","properties":{
        "name":{"type":"string"},"paths":{"type":"array","items":{"type":"string"}}
    },"required":["name","paths"]}) }
    // execute() -> store.create(name, paths)
}

pub struct CheckpointRollbackTool { store: Arc<dyn CheckpointStore> }
impl Tool for CheckpointRollbackTool {
    fn name(&self) -> &str { "checkpoint_rollback" }
    fn parameters_schema(&self) -> Value { json!({"type":"object","properties":{
        "name":{"type":"string"}},"required":["name"]}) }
    // execute() -> store.rollback(name)
}

pub struct CheckpointListTool { store: Arc<dyn CheckpointStore> }
impl Tool for CheckpointListTool {
    fn name(&self) -> &str { "checkpoint_list" }
    fn parameters_schema(&self) -> Value { json!({"type":"object","properties":{}}) }
    // execute() -> store.list() formatted as a text table
}
```

`CheckpointStore` and the two manifest structs land in
`crates/api/src/checkpoint.rs:39-61` (numbers from
`my_research/checkpoints.md:39-73`); the three tool wrappers land in
`crates/core/src/tools/checkpoint_*.rs` following
`docs/architecture.md:590-619`.

## § 4. Execution Flow

Numbered steps for the full lifecycle. The default impl
(`FilesystemCheckpointStore`) is assumed; alt impls follow the same
contract.

1. **Pre-mutation snapshot** — the agent calls
   `checkpoint_create(name="before-rename", paths=["src/main.rs",
   "Cargo.toml"])`. The tool wrapper forwards to
   `store.create(name, paths)`.
2. **`CheckpointStore::create`** — the default impl: computes the
   checkpoint dir at `{workspace_root}/.checkpoints/{name}`; if the
   dir exists, renames the existing snapshot to
   `.checkpoints/.trash/{name}-{ts}/`; for each `path` in `paths`,
   resolves `workspace_root.join(path)`, verifies containment in
   `workspace_root` (rejects `..` traversal; § 6), copies the file
   into the snapshot dir at `{name}/{path}` (creating parents as
   needed), and records `sha256(content)` + `size_bytes` in a
   `CheckpointPath` entry. Skips silently if the source does not
   exist (path is still recorded with `size_bytes: 0`; § 6).
   Serializes the manifest to
   `.checkpoints/{name}/.manifest.json` and returns the checkpoint
   id (== `name`).
3. **Mutation** — the agent edits the files via `ShellTool`,
   `HttpRequestTool`, `FileWriteTool`, or any other registered tool
   (`docs/architecture.md:594-619`).
4. **Rollback** (if the mutation caused problems) — the agent calls
   `checkpoint_rollback(name="before-rename")`.
5. **`CheckpointStore::rollback`** — the default impl loads the
   manifest and, for each `CheckpointPath`, copies the snapshot back
   to `workspace_root/{path}` (skipping silently if the snapshot file
   is absent). Does **not** delete the checkpoint or update the
   manifest.
6. **Diff** (optional) — `checkpoint_inspect(name=...)` returns a
   `CheckpointManifest` with the pre-checkpoint `sha256` per file.
   The agent compares to current hashes by re-reading the file (or
   by spawning `git diff` if the workspace is a git repo — git is
   not a default dep).
7. **Delete** — `checkpoint_delete(name="before-rename")` renames
   `.checkpoints/{name}/` to `.checkpoints/.trash/{name}-{ts}/`.
8. **Trash cleanup** — a host-configured background task periodically
   purges `.trash/` entries older than `trash_retention_days`
   (default `30`). The host owns the loop (§ 7 example 3).

## § 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> None
    None --> Active: create(name, paths)
    Active --> Active: create(other_name, paths)
    Active --> Restoring: rollback(name)
    Restoring --> Active: rollback complete
    Active --> Trashed: delete(name)
    Trashed --> Purged: cleanup (age > retention)
    Purged --> [*]
```

- **None** — does not exist. **Active** — `.checkpoints/{name}/` has
  `.manifest.json` + per-path snapshots; multiple Active
  checkpoints (different names) may co-exist. **Restoring** —
  transient, during `rollback()` copy. **Trashed** — moved to
  `.trash/{name}-{ts}/`; recoverable until cleanup runs. **Purged**
  — `rm -rf` by host cleanup. Terminal.

The file-level state (inside `workspace_root/{path}`) is independent
of the checkpoint state:

```text
Untouched → Mutated → RolledBack → ReMutated → ReRolledBack → ...
```

Each `rollback()` restores the **original** pre-checkpoint content,
not the most recent mutation — the snapshot is the source of truth
(`checkpoint_manager.py:765-820`).

## § 6. Error Paths

| Operation | Condition | Return |
|-----------|-----------|--------|
| `create` | `name` already exists | `Ok(name)`; old snapshot moves to `.trash/{name}-{ts}/` |
| `create` | `path` does not exist | `Ok(name)`; path recorded in manifest with `size_bytes: 0`; no snapshot file |
| `create` | `path` resolves outside `workspace_root` | `Err(CheckpointError::PathOutsideWorkspace { path })` |
| `create` | manifest write fails (disk full, EACCES) | `Err(CheckpointError::Io)`; partial dir best-effort removed |
| `rollback` | `name` does not exist | `Err(CheckpointError::NotFound { name })` |
| `rollback` | `.manifest.json` is corrupt | `Err(CheckpointError::ManifestCorrupt { name })`; dir left intact |
| `rollback` | snapshot file for a manifest path is absent | skip silently; continue |
| `rollback` | source file deleted by host; snapshot present | restore the snapshot (snapshot is the source of truth) |
| `list` | checkpoint dir does not exist | `Ok(vec![])` |
| `inspect` | `name` does not exist | `Err(CheckpointError::NotFound { name })` |
| `delete` | `name` does not exist | `Ok(())` (idempotent; mirrors `checkpoint_manager.py:1218-1224`) |
| `delete` | source already in `.trash/` | no-op; `Ok(())` |
| Cleanup | `rm -rf` fails (locked file) | `tracing::warn!`; retry next tick |

Structured errors use `thiserror` per
`docs/code-standards.md:142-165`: `NotFound { name }`,
`PathOutsideWorkspace { path }`, `ManifestCorrupt { name }`, and
`Io(std::io::Error)`. Public fallible methods return
`anyhow::Result<T>` at the trait boundary; the enum is internal to
the default impl and re-exposed via `anyhow::Error::downcast` for
callers that want to match variants (dual pattern,
`docs/code-standards.md:142-165`).

## § 7. Concrete Examples

### 7.1 The default `FilesystemCheckpointStore`

```rust
pub struct FilesystemCheckpointStore {
    workspace_root: PathBuf,
    checkpoint_dir: PathBuf,  // {workspace_root}/.checkpoints
    trash_dir: PathBuf,       // {workspace_root}/.checkpoints/.trash
}

impl FilesystemCheckpointStore {
    pub fn new(workspace_root: PathBuf) -> Self {
        let cd = workspace_root.join(".checkpoints");
        Self { workspace_root, checkpoint_dir: cd.clone(),
               trash_dir: cd.join(".trash") }
    }
}

impl CheckpointStore for FilesystemCheckpointStore {
    async fn create(&self, name: &str, paths: &[&str]) -> Result<String> {
        let dir = self.checkpoint_dir.join(name);
        if dir.exists() {
            let trash = self.trash_dir.join(
                format!("{name}-{}", chrono::Utc::now().timestamp()));
            tokio::fs::rename(&dir, &trash).await?;
        }
        tokio::fs::create_dir_all(&dir).await?;
        let mut manifest_paths = Vec::new();
        for path in paths {
            let src = self.workspace_root.join(path);
            if !src.exists() { continue; }
            if !src.starts_with(&self.workspace_root) {
                bail!("path outside workspace: {path}");
            }
            let dst = dir.join(path);
            tokio::fs::create_dir_all(dst.parent().unwrap()).await?;
            tokio::fs::copy(&src, &dst).await?;
            let content = tokio::fs::read(&src).await?;
            manifest_paths.push(CheckpointPath {
                path: path.to_string(),
                sha256: sha256(&content),
                size_bytes: content.len() as u64,
            });
        }
        let manifest = CheckpointManifest {
            name: name.to_string(), created_at: chrono::Utc::now(),
            paths: manifest_paths,
        };
        tokio::fs::write(dir.join(".manifest.json"),
            serde_json::to_string_pretty(&manifest)?).await?;
        Ok(name.to_string())
    }

    async fn rollback(&self, name: &str) -> Result<()> {
        let dir = self.checkpoint_dir.join(name);
        if !dir.exists() {
            bail!(CheckpointError::NotFound { name: name.to_string() });
        }
        let manifest: CheckpointManifest = serde_json::from_str(
            &tokio::fs::read_to_string(dir.join(".manifest.json")).await?,
        )?;
        for entry in manifest.paths {
            let snapshot = dir.join(&entry.path);
            if !snapshot.exists() { continue; }
            let dest = self.workspace_root.join(&entry.path);
            tokio::fs::create_dir_all(dest.parent().unwrap()).await?;
            tokio::fs::copy(&snapshot, &dest).await?;
        }
        Ok(())
    }
    // list, inspect, delete follow the contract in § 3.
}
```

`dst.parent().unwrap()` is safe: the path came from the manifest
(written by `create()`), so `dst` is always a non-root file, and the
`starts_with(workspace_root)` check above rejects `/`-class paths
(invariant per `docs/code-standards.md:46-49`).

### 7.2 The agent workflow and tool registration

```rust
// Before mutating:
checkpoint_create(name="before-rename",
    paths=["src/main.rs", "Cargo.toml"]).await?;
// ... mutate via shell/file_write/patch tools ...
// If something broke:
checkpoint_rollback(name="before-rename").await?;
// Otherwise:
checkpoint_delete(name="before-rename").await?;

let store: Arc<dyn CheckpointStore> =
    Arc::new(FilesystemCheckpointStore::new(workspace_root.clone()));
let runtime = Runtime::builder()
    .checkpoint_store(store.clone())
    .tool(CheckpointCreateTool::new(store.clone()))
    .tool(CheckpointRollbackTool::new(store.clone()))
    .tool(CheckpointListTool::new(store.clone()))
    .build()?;
```

Same "snapshot before mutating" idiom that
`CheckpointManager.ensure_checkpoint` provides per-turn
(`checkpoint_manager.py:627-659`); registration pattern follows
`docs/architecture.md:295-301`.

### 7.3 The trash cleanup background task (host-provided)

```rust
async fn cleanup_trash(store: Arc<dyn CheckpointStore>, retention_days: u64) {
    loop {
        tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
        let checkpoints = store.list().await.unwrap_or_default();
        for name in checkpoints {
            if let Ok(manifest) = store.inspect(&name).await {
                let age = chrono::Utc::now() - manifest.created_at;
                if age.num_days() > retention_days as i64 {
                    let _ = store.delete(&name).await;
                }
            }
        }
    }
}
```

A **host** concern. Liteclaw provides `store.delete()` and the
manifest's `created_at`; the host decides when to call it. Mirrors
`prune_checkpoints()` (`checkpoint_manager.py:1227-1378`) but as a
host loop — keeping the "library, not platform" principle from
`docs/architecture.md:9-13`.

## § 8. Cross-References

- Spec: `my_research/checkpoints.md` — prior research, now
  **superseded** for the `create/list/inspect/rollback/delete` shape
  and the `FilesystemCheckpointStore` naming. Retained for the
  original trade-off analysis and the auto-checkpoint sketch (out of
  scope here, see `my_research/checkpoints.md:150-181`).
- Source: `zeroclaw/crates/zeroclaw-runtime/src/sop/types.rs:104-180`
  — the SOP **workflow** checkpoint (`SopStepKind::Checkpoint`, line
  112). Distinct concept; same word, different mechanism.
- Source: `zeroclaw/crates/zeroclaw-runtime/src/sop/engine.rs:127-150`
  — the SOP engine returns `SopRunAction::CheckpointWait` for a
  `Checkpoint` step; the human-approval pause, not a file snapshot.
- Source:
  `hermes-agent/website/docs/user-guide/features/checkpoints-and-rollback.md`
  — Hermes's user-facing feature doc.
- Source: `hermes-agent/tools/checkpoint_manager.py:579-1175` —
  Hermes's git-backed `CheckpointManager`. Adapted for
  `FilesystemCheckpointStore` (no git dep, no shared object store,
  no per-turn dedup — auto-checkpoint is a separate spec).
- Source: `hermes-agent/hermes_cli/cli_commands_mixin.py:46-138` —
  the `/rollback` CLI command. The slash-command surface is
  host-specific; the underlying `CheckpointStore::list/inspect/
  rollback` methods are the Liteclaw kernel.
- Architecture: `docs/architecture.md:9-13, 222-242, 282-407` (design
  philosophy, `Tool` trait, runtime kernel + agent loop).
- Standards: `docs/code-standards.md:18-49, 130-206, 286-322` (type
  safety, error handling, doc comments).

## § 9. Liteclaw Adaptation

`CheckpointStore` preserves the **library-not-platform** principle
from `docs/architecture.md:9-13` along six axes:

1. **Trait, not concrete type.** The host picks the storage
   (`FilesystemCheckpointStore` default, `GitCheckpointStore` for
   dedup, `InMemoryCheckpointStore` for tests, `S3CheckpointStore`
   for remote agents). The kernel only holds
   `Arc<dyn CheckpointStore>`.
2. **Workspace-local, not global.** Checkpoints live under
   `{workspace_root}/.checkpoints/`, not `~/.hermes/checkpoints/`.
   Deliberate divergence from Hermes's shared git store
   (`checkpoint_manager.py:71-77`).
3. **Default is filesystem, not git.** No git dep; works in non-git
   workspaces (trade-off at `my_research/checkpoints.md:23-31`).
   A host wanting git-versioned checkpoints implements
   `GitCheckpointStore` (delegate to `git stash` / `git worktree`).
4. **Trash retention is host-overridable.** 30-day default per § 4
   step 8; the host picks the actual value (or disables cleanup).
5. **Tool registration is opt-in.** `Runtime::builder()` does not
   auto-register the `checkpoint_*` tools. The host that wants them
   adds them after `.checkpoint_store(...)`.
6. **Cancellation-aware.** The default impl is async (`tokio::fs`);
   long-running `create()` cooperatively checks the runtime's
   `CancellationToken` (`docs/architecture.md:442-448`) at the
   per-file boundary. Mid-`create` cancellation leaves a
   `.checkpoints/{name}/.partial/` marker that the next `create()`
   call cleans up.

## § 10. Test Strategy

Numbered test cases. Filesystem tests use `tempfile::tempdir()` per
`docs/code-standards.md:394-398`. Unit tests land inline in
`crates/api/src/checkpoint.rs` and
`crates/core/src/checkpoints/filesystem.rs`; integration tests at
`tests/test_checkpoints.rs` at the workspace root.

1. `checkpoint_create_copies_files` — copies the file to
   `.checkpoints/{name}/{path}`; source unchanged.
2. `checkpoint_create_records_sha256` / `..._records_size_bytes` —
   manifest fields match `sha256(...)` and `fs::metadata(...).len()`.
3. `checkpoint_rollback_restores_content` — edit then rollback;
   content matches the pre-checkpoint bytes.
4. `checkpoint_rollback_works_after_multiple_mutations` —
   load-bearing invariant: rollback restores to the pre-checkpoint
   state, not the most recent mutation.
5. `checkpoint_rollback_after_source_deleted` — host deletes the
   source; rollback recreates it from the snapshot.
6. `checkpoint_delete_moves_to_trash` — `delete("test")` moves the
   dir to `.trash/test-{ts}/`.
7. `checkpoint_delete_is_idempotent` — `delete("nonexistent")`
   returns `Ok(())`; second `delete` is a no-op.
8. `checkpoint_overwrite_old_to_trash` — `create("test")` twice;
   the first snapshot is in `.trash/`.
9. `checkpoint_rejects_path_outside_workspace` — `create("test",
   &["../../etc/passwd"])` returns `Err(PathOutsideWorkspace)`.
10. `checkpoint_skips_missing_path` — `create("test", &["nope.rs"])`
    returns `Ok(...)`; path in manifest with `size_bytes: 0`.
11. `checkpoint_list_returns_oldest_first` /
    `list_empty_when_no_checkpoints` — ordering and empty-store
    cases.
12. `checkpoint_inspect_returns_manifest` — recorded `paths`,
    `sha256`, `size_bytes`; `created_at` parses as
    `chrono::DateTime<Utc>`.
13. `checkpoint_inspect_not_found` /
    `checkpoint_inspect_manifest_corrupt` — `Err(NotFound)` for
    missing name; `Err(ManifestCorrupt)` for garbage JSON.
14. `checkpoint_concurrent_create` — two `create()` with different
    names in parallel via `tokio::join!`; both succeed.
15. `checkpoint_concurrent_create_same_name` — same-name race; one
    snapshot survives, the other is in `.trash/`.
16. `checkpoint_trash_cleanup_purges_old` — host cleanup purges old
    `.trash/` entries; active checkpoints untouched.
17. `checkpoint_cancellation` — cancel mid-`create`; the partial
    checkpoint is invisible to `list()` and a follow-up `create()`
    with the same name succeeds.
18. `checkpoint_rollback_after_manifest_modified` — manually add a
    path to `.manifest.json`; `rollback()` restores it (manifest is
    the source of truth on rollback).
19. `checkpoint_object_safety` — compile-time test
    `let _: Box<dyn CheckpointStore>;` per
    `docs/code-standards.md:114-125`.
20. `checkpoint_tools_register_and_execute` — register the three
    `Checkpoint*Tool`s; invoke each via `Tool::execute`.
21. `checkpoint_rollback_reversible` — second `rollback()` to the
    same name is a no-op.

## § 11. Open Questions

Resolved at spec time (no longer open; recorded for the ADR):

- **`create` sync or async?** **Async.** File I/O; matches
  `Tool::execute` / `Provider::chat` (`docs/architecture.md:226-240`).
- **Manifest includes `git_status`?** **No.** Git is a host concern;
  the default impl has no git dep. A `GitCheckpointStore` may extend
  `CheckpointPath` if it wants.
- **Incremental checkpoints (only copy changed files since the last
  snapshot)?** **No, full copy.** Every checkpoint is
  self-contained and rollable-back without consulting any prior
  checkpoint. A future extension can add a "checkpoint chain" data
  model.
- **Auto pre-rollback snapshot on `rollback()`?** **No.** Hermes
  does this (`checkpoint_manager.py:791`); Liteclaw does not. The
  caller can `create()` explicitly before rolling back. Trade-off:
  explicit beats implicit (one less hidden state mutation).
- **Versioned checkpoints (multiple snapshots per name)?** **No,
  single-snapshot per name.** The trash dir is the recovery path. A
  `GitCheckpointStore` can provide git-style chains.
- **`delete()` removes or renames the snapshot?** **Renames to
  `.trash/`.** Per § 4 step 7 and the `prune_checkpoints` model
  (`checkpoint_manager.py:1227-1378`). "Deleted by accident" is a
  worse failure than "uses a bit of disk".
- **Auto-register the `checkpoint_*` tools when a `CheckpointStore`
  is set?** **No, opt-in.** Kernel stays free of magic; the host
  that wants the tools asks for them.
