# ReviewResult Schema

> **Status**: Schema spec. Pins the structured result shapes
> returned by the L2 background review fork
> (`docs/specs/learning-loop/02-background-review.md`) and the L3
> skill curator (`docs/specs/learning-loop/03-skill-curator.md`).
> No new types are introduced; this file consolidates the wire
> format so hosts can parse, log, and render results without
> re-reading the source.
>
> **Source of truth**: `docs/specs/learning-loop/02-background-review.md` (L2 spec, `ReviewType` enum at `181-189`); `docs/specs/learning-loop/03-skill-curator.md` (L3 spec, `CURATOR_REVIEW_PROMPT` at `466-474`); `hermes-agent/agent/background_review.py:237-297` (L2 parser); `hermes-agent/agent/curator.py:466-474`, `:652-730`, `:1008-1197`; `crates/api/src/learning.rs:90-128`, `:181-189`; `docs/code-standards.md` §1, §2, §5.

---

## § 1. Purpose

The L2 background review fork and the L3 skill curator both
return **structured results** the runtime parses and applies.
The shapes differ in how the structured data is captured:

- **L2** — The review agent is a regular Liteclaw agent with a
  restricted toolset (`memory_store`, `memory_recall`,
  `memory_forget`, `skill_manage`, `skill_view`,
  `hermes-agent/agent/background_review.py:470-483`). The
  "result" is the **side effect of the tool calls the review
  agent made** during its forked run; the runtime walks the
  review's session messages and records each call, mirroring
  `summarize_background_review_actions` at
  `hermes-agent/agent/background_review.py:237-297`.
- **L3** — The curator is a regular Liteclaw agent with a
  restricted toolset (`skill_manage`, `skill_view`,
  `docs/specs/learning-loop/03-skill-curator.md:243-247`). The
  agent's final response is a YAML block following the
  `CURATOR_REVIEW_PROMPT` template at
  `hermes-agent/agent/curator.py:466-483`. The runtime parses
  this block into `consolidations` and `prunings` to apply,
  mirroring `_parse_structured_summary` at
  `hermes-agent/agent/curator.py:652-730`.

This file pins both shapes — Rust struct, JSON wire format, and
per-field validation — so parsers can be implemented
deterministically and results can be round-tripped through any
host's logging and metrics export.

## § 2. L2 Result Schema (memory + skill writes)

The L2 review agent runs with a fixed five-tool whitelist
(`hermes-agent/agent/background_review.py:470-483`,
`docs/specs/learning-loop/02-background-review.md:150`). The
runtime records each successful or failed tool call the agent
made, in order, with the tool's result, mirroring
`hermes-agent/agent/background_review.py:265-297`.

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewAction {
    pub tool: String,                     // one of the five whitelisted tool names
    pub args: serde_json::Value,          // the JSON args the model emitted
    pub result: ReviewActionResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewActionResult {
    pub success: bool,                    // matches ToolResult.success
    pub output: String,                   // the tool's output (or error message)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewSummary {
    pub turn_session_id: String,          // the parent turn's session id
    pub turn_number: usize,               // the parent turn's turn_number
    pub review_type: ReviewType,          // Memory | Skill | Combined (learning.rs:181-189)
    pub actions: Vec<ReviewAction>,       // the tool calls the review made
    pub duration_ms: u64,                 // wall-clock duration of the review
    pub success: bool,                    // actions.iter().all(|a| a.result.success)
}
```

`ReviewType` is the existing enum at
`crates/api/src/learning.rs:181-189`. The dispatch rule
selecting the variant is at
`hermes-agent/agent/background_review.py:588-593`: both nudges
fired → `Combined`; memory only → `Memory`; skill only →
`Skill`; neither → no review.

JSON wire format:

```json
{
  "turn_session_id": "session-abc",
  "turn_number": 2,
  "review_type": "Memory",
  "actions": [
    { "tool": "memory_store", "args": { "key": "user_prefers_axum", "content": "...", "category": "core" }, "result": { "success": true, "output": "Stored" } }
  ],
  "duration_ms": 1234,
  "success": true
}
```

`success` is computed by the runtime as
`actions.iter().all(|a| a.result.success)`; it is the single
boolean the host can rely on. `duration_ms` is captured around
the spawn block, the same wall-clock window the Hermes parser
uses implicitly (`hermes-agent/agent/background_review.py:541-543`).

## § 3. L3 Result Schema (curator consolidations + prunings)

The L3 curator's final response is required to contain a fenced
YAML block under `## Structured summary (required)`, verbatim per
`hermes-agent/agent/curator.py:466-474`:

```yaml
consolidations:
  - from: <old-skill-name>
    into: <umbrella-skill-name>
    reason: <one short sentence — why merged, not just 'similar'>
prunings:
  - name: <skill-name>
    reason: <one short sentence — why archived with no merge target>
```

The runtime extracts the block with the regex Hermes uses at
`hermes-agent/agent/curator.py:676-680`
(`r"```ya?ml\s*\n(.*?)\n```"`, `DOTALL | IGNORECASE`) and parses
it via `serde_yaml::from_str` (or `yaml.safe_load` for the Python
adapter, `hermes-agent/agent/curator.py:688-690`). Malformed YAML
returns `Err(YamlParseError)`; the curator aborts before applying
any change — the snapshot taken in
`docs/specs/learning-loop/03-skill-curator.md:204-208` is the
recovery point.

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratorSummary {
    pub consolidations: Vec<Consolidation>,
    pub prunings: Vec<Pruning>,
    pub raw_yaml: String,                // the original YAML block, for the run report
    pub success: bool,                   // true if YAML was valid and all actions applied
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Consolidation {
    pub from: String,                    // the skill being absorbed
    pub into: String,                    // the umbrella skill
    pub reason: String,                  // the LLM's justification
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pruning {
    pub name: String,                    // the skill being archived
    pub reason: String,                  // the LLM's justification
}
```

`raw_yaml` is preserved verbatim (not reconstructed) so the
per-run report at
`docs/specs/learning-loop/03-skill-curator.md:264-270` shows the
model output, not a re-serialization. This matches the storage
shape at `hermes-agent/agent/curator.py:1008-1197`.

JSON wire format:

```json
{
  "consolidations": [
    { "from": "hermes-config-aws", "into": "hermes-config", "reason": "overlapping" }
  ],
  "prunings": [
    { "name": "audit-12345", "reason": "one-off error log, not reusable" }
  ],
  "raw_yaml": "consolidations:\n  - from: hermes-config-aws\n...",
  "success": true
}
```

The wire format mirrors the per-run `run.json` written by
`_write_run_report` at
`hermes-agent/agent/curator.py:1008-1197`; the host's
`SkillCurator` records the same fields under
`{workspace_dir}/logs/curator/{ts}/run.json`
(`docs/specs/learning-loop/03-skill-curator.md:267-270`).

## § 4. Validation

Per `docs/code-standards.md` §1 and §2, the parser must validate
before applying.

**L2 actions.** The `tool` field must be one of the five allowed
names (`memory_store`, `memory_recall`, `memory_forget`,
`skill_manage`, `skill_view`); any other name is dropped silently
— a mismatch indicates a parser bug, not adversarial input
(mirror the Hermes drop-on-mismatch pattern at
`hermes-agent/agent/background_review.py:266-281`). The `args`
field must be valid `serde_json::Value` and match the tool's
`parameters_schema`; a mismatch is recorded as
`result.success = false` with `output` set to the validation
error. `result.success` is set by the runtime from the
underlying `ToolResult` per `docs/code-standards.md` §2.2. The
top-level `success` field is
`actions.iter().all(|a| a.result.success)`.

**L3 consolidations.** `from` and `into` must both reference
**existing skill names** known to the host's `SkillStore`; the
runtime validates against `SkillStore::list(None, None)` before
applying. A name that does not resolve is skipped with
`tracing::warn!` (cf. `hermes-agent/agent/curator.py:1071-1101`).
`into` must not equal `from` (no self-consolidation). `into`
must be an **existing** skill, never a name the curator invented;
new umbrella skills are created via
`skill_manage(action="create")` during the LLM pass, not declared
in the summary block. `reason` is free-form, 1-3 sentences; empty
values are recorded verbatim.

**L3 prunings.** `name` must reference an **existing** skill and
must not appear as the `into` target of a consolidation in the
same run (a skill cannot be both umbrella and pruning in one
pass). `name` must not be a `protected_builtins` entry
(`hermes-agent/agent/curator.py:365-369`,
`docs/specs/learning-loop/03-skill-curator.md:34-37`). `reason` is
free-form, 1-3 sentences.

**L3 YAML.** The runtime MUST use `serde_yaml::from_str` (or
`yaml.safe_load` for the reference adapter). Hermes prefers
`yaml.safe_load` and falls back to a hand parser on `ImportError`
or `yaml.YAMLError` (`hermes-agent/agent/curator.py:688-690`).
Invalid YAML returns `Err(YamlParseError)`; the curator aborts
before §4.5 of the L3 spec; the snapshot is preserved. Missing
`consolidations` or `prunings` keys default to empty lists,
matching the `empty = {"consolidations": [], "prunings": []}`
initialization at `hermes-agent/agent/curator.py:668`. A non-dict
top-level YAML node is treated as a missing block — empty lists,
no error surfaced (`hermes-agent/agent/curator.py:694-695`).

## § 5. Examples

### 5.1 L2 — memory review stored a user trait

```json
{
  "turn_session_id": "session-abc",
  "turn_number": 2,
  "review_type": "Memory",
  "actions": [
    { "tool": "memory_store", "args": { "key": "user_prefers_axum", "content": "User mentioned they prefer Axum over Actix-web", "category": "core" }, "result": { "success": true, "output": "Stored" } }
  ],
  "duration_ms": 1234,
  "success": true
}
```

### 5.2 L2 — skill review created a new skill

```json
{
  "turn_session_id": "session-abc",
  "turn_number": 3,
  "review_type": "Skill",
  "actions": [
    { "tool": "skill_manage", "args": { "action": "create", "name": "rust-ownership-rules", "content": "---\nname: rust-ownership-rules\ndescription: ...\n---\n# Rust Ownership\n...", "category": "software-development" }, "result": { "success": true, "output": "Created rust-ownership-rules" } }
  ],
  "duration_ms": 2456,
  "success": true
}
```

`skill_manage(action="create")` writes via the provenance gate at
`hermes-agent/tools/skill_manager_tool.py:974-976`; the new skill
is stamped `SkillProvenance::Agent` because `write_origin` is
`BackgroundReview` (`docs/specs/learning-loop/02-background-review.md:156`).

### 5.3 L3 — curator: one consolidation, one pruning

```json
{
  "consolidations": [
    { "from": "hermes-config-aws", "into": "hermes-config", "reason": "Both are about Hermes configuration; AWS-specific content should be a support file under hermes-config" }
  ],
  "prunings": [
    { "name": "audit-12345", "reason": "One-off error log, not reusable as a skill" }
  ],
  "raw_yaml": "consolidations:\n  - from: hermes-config-aws\n    into: hermes-config\n    reason: Both are about Hermes configuration; AWS-specific content should be a support file under hermes-config\nprunings:\n  - name: audit-12345\n    reason: One-off error log, not reusable as a skill\n",
  "success": true
}
```

The runtime applies this by calling
`SkillStore::delete(&entry.from)` for each consolidation and
`SkillStore::delete(&entry.name)` for each pruning
(`docs/specs/learning-loop/03-skill-curator.md:254-257`). The host
implements `delete` as `Path::rename(active, .archive/<name>)`,
never `Path::remove_dir_all` (ADR-09,
`docs/specs/learning-loop/03-skill-curator.md:708-714`).

## § 6. Cross-References

- `docs/specs/learning-loop/02-background-review.md` — L2 spec, review prompts (`34-43`, `45-148`, `150-233`), tool-whitelist build (`470-483`)
- `docs/specs/learning-loop/03-skill-curator.md` — L3 spec, curator prompt block (`476-631`), per-run report writer (`263-270`)
- `hermes-agent/agent/background_review.py:237-297` — `summarize_background_review_actions`, the L2 result parser
- `hermes-agent/agent/curator.py:466-483` — `CURATOR_REVIEW_PROMPT` and the `## Structured summary (required)` YAML block
- `hermes-agent/agent/curator.py:652-730` — `_parse_structured_summary`, the L3 YAML parser
- `hermes-agent/agent/curator.py:1008-1197` — `_write_run_report`, the per-run `run.json` and `REPORT.md` writer
- `crates/api/src/learning.rs:90-128` — `LearningHook` trait
- `crates/api/src/learning.rs:181-189` — `ReviewType` enum
- `docs/code-standards.md` §1.4, §2.2, §5.3
