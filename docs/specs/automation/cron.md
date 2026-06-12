# Automation/Cron — Host-Driven Scheduler

> **Status**: Implementation-ready. Phase 1 ABI. See `docs/progress-tracker.md`.
> **Kernel ABI**: `crates/api/src/scheduler.rs`.

---

## 1. Purpose

Scheduled tasks let a host run an agent prompt on a schedule. The
`Scheduler` trait is the host-driven kernel ABI for three kinds:

| Kind | Cadence | Example |
|------|---------|---------|
| `ScheduleKind::Cron` | 5-field cron expression, optional IANA timezone | `0 9 * * *` in `America/Los_Angeles` |
| `ScheduleKind::Interval` | Every `interval_secs` seconds | Every 300s |
| `ScheduleKind::OneShot` | Single fire at an absolute `DateTime<Utc>` | `2026-06-13T17:00:00Z` |

The host calls `Scheduler::tick(now)` on its own cadence; the trait
returns the due `JobId`s; the host invokes the agent loop per id and
updates bookkeeping via `Scheduler::update_job`. **Liteclaw does NOT
spawn a tokio task.** The host owns the timer, the event loop, and
the cancellation signal (ADR-07
`docs/decisions/ADR-07-SchedulerTrait.md:55-69`;
`docs/architecture.md:9`). The trait's `tick()` defaults to
`Ok(Vec::new())` so a host that wants a pure CRUD store without
firing pays nothing (`crates/api/src/scheduler.rs:316-322`, 428-433).

---

## 2. Source of Truth

Every claim is grounded in a `file:line` citation per
`docs/code-standards.md` §5.3.

- `crates/api/src/scheduler.rs:86` — `pub type JobId = String;`
- `crates/api/src/scheduler.rs:101-131` — `pub enum ScheduleKind`
- `crates/api/src/scheduler.rs:167-194` — `pub struct Schedule`
- `crates/api/src/scheduler.rs:196-214` — `Default for Schedule` (1h `Interval`, UTC)
- `crates/api/src/scheduler.rs:235-294` — `pub struct ScheduledJob` (9 fields)
- `crates/api/src/scheduler.rs:323-434` — `pub trait Scheduler` (6 methods, default `tick()`)
- `crates/api/src/scheduler.rs:437-649` — inline object-safety + serde round-trip tests
- `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:87-101` — the `Schedule` enum (`Cron`/`At`/`Every`) we adapt
- `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:143-180` — the 17-field `CronJob` we deliberately do NOT copy
- `zeroclaw/crates/zeroclaw-runtime/src/cron/scheduler.rs:121-123` — ZeroClaw's `tokio::time::interval` loop (the kernel-driven pattern Liteclaw inverts)
- `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:7-65` — `next_run_for_schedule()` pipeline
- `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:67-95` — `validate_schedule()` (interval `> 0`, at in the future)
- `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:104-197` — 5-field cron weekday normalization (0/7 → 1)
- `zeroclaw/crates/zeroclaw-runtime/src/cron/store.rs:229-265` — `due_jobs()` per-tick filter
- `zeroclaw/crates/zeroclaw-runtime/src/cron/store.rs:272-305` — `all_overdue_jobs()` startup catch-up
- `zeroclaw/crates/zeroclaw-runtime/src/cron/store.rs:421-472` — `reschedule_after_run()` (recurring → next; `At` → disable)
- `hermes-agent/website/docs/developer-guide/cron-internals.md:23-30` — four schedule formats
- `hermes-agent/website/docs/developer-guide/cron-internals.md:79-100` — Hermes tick cycle
- `hermes-agent/website/docs/developer-guide/cron-internals.md:103-107` — gateway integration (60s tick)
- `hermes-agent/website/docs/developer-guide/cron-internals.md:109-116` — fresh-session isolation rule
- `docs/decisions/ADR-07-SchedulerTrait.md:29-47` — the trait shape decision
- `docs/decisions/ADR-07-SchedulerTrait.md:55-69` — rationale: library-not-platform
- `docs/architecture.md:9` — host owns process + event loop
- `docs/architecture.md:117-280` — the four kernel-ABI trait families
- `docs/architecture.md:790-807` — object-safety rules + `_assert_object_safe` test
- `docs/code-standards.md:117-141` — object-safety rules
- `docs/code-standards.md:332-346` — inline `file:line` citation rule
- `docs/code-standards.md:369-393` — test categories

---

## 3. Kernel ABI Surface

The `Scheduler` ABI lives entirely in `crates/api/src/scheduler.rs`.
The following types and methods are the canonical surface; copied
verbatim from the file. Hosts and reference implementations MUST
match these signatures.

### 3.1 `JobId`

```rust
// crates/api/src/scheduler.rs:86
pub type JobId = String;
```

Stable identifier for a scheduled job. The implementor assigns the
id on `add_job` (which may differ from the caller-supplied
`ScheduledJob.id` if the implementor normalises ids, e.g. by hashing
the prompt). The host uses the returned id for `remove_job` and
`update_job` (`crates/api/src/scheduler.rs:72-85`).

### 3.2 `ScheduleKind`

```rust
// crates/api/src/scheduler.rs:101-131
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduleKind {
    /// Standard 5-field cron expression
    /// (`minute hour day-of-month month day-of-week`).
    Cron,

    /// Run every [`Schedule::interval_secs`] seconds, starting
    /// from the moment the job is added.
    Interval,

    /// Run once at the absolute timestamp [`Schedule::run_at`],
    /// then mark the job complete (`next_run_at = None`).
    OneShot,
}
```

The three variants mirror ZeroClaw's `Schedule::{Cron, At, Every}`
(`zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:87-101`),
renamed to match Hermes's host-friendly vocabulary
(`hermes-agent/website/docs/developer-guide/cron-internals.md:23-30`).

### 3.3 `Schedule`

```rust
// crates/api/src/scheduler.rs:167-194
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schedule {
    /// Which [`ScheduleKind`] this schedule represents.
    pub kind: ScheduleKind,

    /// The cron expression for [`ScheduleKind::Cron`]
    /// (e.g. `"0 9 * * 1-5"` — 9 am weekdays). Ignored for
    /// [`ScheduleKind::Interval`] and [`ScheduleKind::OneShot`].
    pub expression: String,

    /// Seconds between runs for [`ScheduleKind::Interval`].
    /// Ignored for [`ScheduleKind::Cron`] and
    /// [`ScheduleKind::OneShot`].
    pub interval_secs: u64,

    /// Absolute fire time for [`ScheduleKind::OneShot`]. Ignored
    /// for [`ScheduleKind::Cron`] and [`ScheduleKind::Interval`].
    /// In UTC; the host converts from local time if needed.
    pub run_at: Option<chrono::DateTime<chrono::Utc>>,

    /// IANA timezone for cron evaluation. Default: `"UTC"`.
    pub timezone: String,
}
```

`Schedule` is a flat struct with one payload field per `ScheduleKind`
variant. Fields that do not apply to the current `kind` are ignored
at evaluation time (`crates/api/src/scheduler.rs:135-139`).

```rust
// crates/api/src/scheduler.rs:204-214
impl Default for Schedule {
    fn default() -> Self {
        Self {
            kind: ScheduleKind::Interval,
            expression: String::new(),
            interval_secs: 3600,
            run_at: None,
            timezone: "UTC".to_string(),
        }
    }
}
```

`Default` is a 1-hour `Interval` job in `UTC` — the safest fallback
(`crates/api/src/scheduler.rs:196-203`).

### 3.4 `ScheduledJob`

```rust
// crates/api/src/scheduler.rs:235-294
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledJob {
    /// The job's stable id.
    pub id: JobId,

    /// When the job fires.
    pub schedule: Schedule,

    /// The natural-language prompt fed to the agent loop when the
    /// job fires. **Must be self-contained** — cron jobs run in a
    /// fresh session with no history (per
    /// `hermes-agent/website/docs/developer-guide/cron-internals.md:109-116`).
    pub prompt: String,

    /// Optional session id to attach the run to. `None` = fresh
    /// session (typical); `Some(id)` = resume the named session.
    pub session_id: Option<String>,

    /// If `true`, the job is paused. `tick()` MUST NOT return
    /// paused jobs.
    pub paused: bool,

    /// When the job was added. Set by the implementor; never
    /// mutated afterwards.
    pub created_at: chrono::DateTime<chrono::Utc>,

    /// The last time `tick()` returned this job. `None` = never
    /// fired.
    pub last_run_at: Option<chrono::DateTime<chrono::Utc>>,

    /// The next time the job will fire. `None` = done (one-shot
    /// fired, or paused indefinitely).
    pub next_run_at: Option<chrono::DateTime<chrono::Utc>>,

    /// Cumulative count of times the job has fired. Increments on
    /// every `tick()` that returns the job id. The implementor
    /// owns this field; the host reads it via `list_jobs`.
    pub run_count: u64,
}
```

This is a deliberate narrowing of ZeroClaw's 17-field `CronJob`
(`zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:143-180`):
`command` and `prompt` collapse into a single `prompt`; `delivery`,
`allowed_tools`, `uses_memory`, `last_status`, `last_output` are
removed because they are ZeroClaw-specific knobs whose equivalents
in Liteclaw live on the `Runtime` (security policy, tool allowlists)
and in the host's own logs
(`crates/api/src/scheduler.rs:220-234`).

### 3.5 `Scheduler` trait

```rust
// crates/api/src/scheduler.rs:323-434
pub trait Scheduler: Send + Sync {
    /// The scheduler's stable identifier (e.g. `"in-memory"`,
    /// `"sqlite"`, `"host-supplied"`). Short lower-case string.
    fn name(&self) -> &str;

    /// Add a new job. Returns the job id assigned by the
    /// implementor (may differ from `job.id` if the implementor
    /// normalises ids).
    async fn add_job(&self, job: ScheduledJob) -> anyhow::Result<JobId>;

    /// Remove a job by id. `Ok(true)` if removed, `Ok(false)` if
    /// no job with that id existed. The implementor MUST NOT
    /// panic on a missing id.
    async fn remove_job(&self, id: &str) -> anyhow::Result<bool>;

    /// Update an existing job. `Ok(true)` if replaced, `Ok(false)`
    /// if no job with that id existed. The implementor MAY
    /// preserve `last_run_at`, `run_count`, `created_at` from the
    /// previous version.
    async fn update_job(&self, id: &str, job: ScheduledJob) -> anyhow::Result<bool>;

    /// List all jobs, in any order. The list MUST include paused
    /// jobs (the host filters via `ScheduledJob::paused`).
    async fn list_jobs(&self) -> anyhow::Result<Vec<ScheduledJob>>;

    /// Drive the scheduler forward. The host calls this on its
    /// own cadence (e.g. every 1 s, every 100 ms, every 60 s).
    /// Returns the job ids due at `_now`; the host invokes the
    /// agent loop for each. Implementations MUST NOT call
    /// `chrono::Utc::now()` internally — the host owns the clock.
    ///
    /// Default: no-op (returns `Ok(Vec::new())`).
    async fn tick(
        &self,
        _now: chrono::DateTime<chrono::Utc>,
    ) -> anyhow::Result<Vec<JobId>> {
        Ok(Vec::new())
    }
}
```

Object-safety: `Scheduler: Send + Sync` with all-`async fn` methods
is object-safe per `docs/architecture.md:790-807` and
`docs/code-standards.md:117-141`. The `let _: Box<dyn Scheduler>;`
compile-time assertion lives at
`crates/api/src/scheduler.rs:449-452`.

---

## 4. Execution Flow

1. **Job creation** — host calls
   `scheduler.add_job(ScheduledJob { .. })` to register a
   recurring prompt. Returns the canonical `JobId`
   (`crates/api/src/scheduler.rs:332-344`). The host MUST use
   the returned id for all subsequent calls.

2. **Per-tick evaluation** — host calls `scheduler.tick(now)` on
   its own cadence. The default `tick()` is a no-op
   (`crates/api/src/scheduler.rs:316-322, 428-433`). Concrete
   impls walk the job list, compute which are due (cron match,
   interval elapsed, or `run_at <= now`), and return the due
   `JobId`s. The `_now` parameter is the host's authoritative
   clock; impls MUST NOT call `chrono::Utc::now()` internally
   (`crates/api/src/scheduler.rs:407-414`).

3. **Per-due-job execution** — for each due `JobId`, the host:
   - Invokes the agent loop with
     `runtime.chat_session(&mut session, &job.prompt).await?` per
     `docs/architecture.md:374-407`.
   - If `job.session_id` is `Some(id)`, attaches the run to that
     session; otherwise creates a new session via
     `runtime.new_session()` per `docs/architecture.md:336-345`.
   - Updates `last_run_at` and `run_count` via
     `scheduler.update_job(id, job)`.

4. **Cron evaluation** — for a `ScheduleKind::Cron` job, the impl
   evaluates the cron expression against `now` in the job's
   `timezone` (or `UTC` if unset). The 5-field format is
   supported (minute, hour, dom, month, dow); the 5th field
   accepts standard crontab numbering (0/7 = Sunday) and the
   impl normalises to the `cron` crate's 1-7 numbering
   (`zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:104-197`).
   A cron library is used; Liteclaw does not re-implement cron
   parsing.

5. **Interval evaluation** — for a `ScheduleKind::Interval` job,
   the impl checks `now - last_run_at >= interval_secs`. First
   run: `last_run_at` is `None`, so the job fires immediately
   (or after one interval, depending on the impl). ZeroClaw's
   `Every` variant `bail!`s on `every_ms == 0`
   (`zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:48-50,88-93`).

6. **One-shot evaluation** — for a `ScheduleKind::OneShot` job,
   the impl checks `now >= run_at`. After firing, the job is
   auto-removed or marked `paused: true` with `last_run_at` set.
   ZeroClaw's `Schedule::At` is disabled (`enabled = 0`) after
   firing
   (`zeroclaw/crates/zeroclaw-runtime/src/cron/store.rs:442-452`).
   Hosts wanting stricter auto-delete should call `remove_job`
   after the agent loop returns.

7. **Pause/resume** — `update_job` with `paused: true` skips
   firing but keeps the schedule. `paused: false` resumes. Per
   `crates/api/src/scheduler.rs:265-270`, `tick()` MUST NOT
   return paused jobs.

8. **Update** — `update_job` replaces an existing job's fields.
   The `id` is immutable; `schedule` and `prompt` are editable.
   The implementor MAY preserve `last_run_at`, `run_count`, and
   `created_at` from the previous version
   (`crates/api/src/scheduler.rs:385-395`).

9. **Delete** — `remove_job` removes a job by id. Returns
   `Ok(true)` if removed, `Ok(false)` if no job with that id
   existed. Per `crates/api/src/scheduler.rs:375-383`, a missing
   id returns `Ok(false)`, NOT `Err`.

10. **List** — `list_jobs` returns all jobs (paused and
    unpaused, all schedule kinds), in any order. Hosts sort if
    they want a stable order. The list MUST include paused jobs
    so the host can render a paused/active indicator
    (`crates/api/src/scheduler.rs:397-403`).

---

## 5. State Machine

### 5.1 Per-job lifecycle

```mermaid
stateDiagram-v2
    [*] --> None
    None --> Active: add_job(id, schedule, prompt)
    Active --> Active: tick() returns id<br/>host runs agent loop<br/>update_job(last_run_at, run_count++)
    Active --> Paused: update_job(id, {paused: true})
    Paused --> Active: update_job(id, {paused: false})
    Active --> Completed: tick() returns id (OneShot)<br/>host runs agent loop<br/>impl: enabled = false<br/>OR host: remove_job(id)
    Paused --> Completed: update_job(id, {paused: true,<br/>schedule.kind = OneShot, fired})
    Completed --> [*]: remove_job(id) (optional)
```

`None` is the pre-creation state. `Active` covers regular firing
and idle-waiting-for-tick. `Paused` jobs stay in the store and
are listed by `list_jobs()`, but `tick()` MUST NOT return them
(`crates/api/src/scheduler.rs:267-270`). `Completed` is terminal
for a fired `OneShot`; the job may be removed by an explicit
`remove_job` or kept indefinitely.

### 5.2 Per-tick scheduler state

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Evaluating: host calls tick(now)
    Evaluating --> Returning: impl walks job list<br/>computes due set
    Returning --> Idle: returns Vec&lt;JobId&gt;<br/>host invokes agent loop per id
    Evaluating --> Idle: returns Err<br/>host logs warn, continues loop
    Returning --> Returning: due set is empty<br/>returns Ok(vec![])
```

The scheduler itself is stateless across ticks. The store holds
the only persistent state. Each `tick()` call is independent.

---

## 6. Error Paths

### 6.1 `add_job`

- **Duplicate `JobId`** — return
  `Err(anyhow::anyhow!("duplicate job id: {id}"))` per
  `crates/api/src/scheduler.rs:341-344`. No silent overwrite.
- **Invalid cron expression** — return
  `Err(InvalidCron { reason })`. Mirrors
  `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:11-12`.
- **`interval_secs: 0` and `kind: Interval`** — return
  `Err(InvalidInterval)`. Mirrors
  `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:48-50,88-93`.
- **`run_at` in the past and `kind: OneShot`** — log a warning
  via `tracing::warn!`; the job fires on the first `tick()`
  after `now`. ZeroClaw rejects past `at`
  (`zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:75-87`);
  the Liteclaw impl MAY follow either policy.
- **Invalid IANA `timezone`** — return
  `Err(InvalidTimezone { name })`. Mirrors
  `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:14-16`.

### 6.2 `remove_job`

- **Non-existent id** — return `Ok(false)`, NOT `Err`. Per
  `crates/api/src/scheduler.rs:375-383`.

### 6.3 `update_job`

- **Non-existent id** — return `Ok(false)`, NOT `Err`. Per
  `crates/api/src/scheduler.rs:385-395`.
- **New schedule fails validation** (invalid cron,
  `interval_secs == 0`) — return `Err(InvalidSchedule {
  reason })`; do NOT mutate the existing job.

### 6.4 `tick`

- **Backend unavailable** (e.g. SQLite store is locked) —
  return `Err(BackendUnavailable)`; the host's loop MUST log
  via `tracing::warn!` and `continue`, never propagate
  (see §7.3).
- **Cron evaluation throws** (invalid timezone, no future
  occurrence) — log a warning, skip the job for this tick.
  Mirrors
  `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:18-27,33-42`.
- **Same job id returned twice in a row** — allowed; the
  host's bookkeeping is the source of truth. The impl MUST
  NOT silently dedupe.

### 6.5 `list_jobs`

- **Backend unavailable** — return `Err(BackendUnavailable)`.
  The host logs and surfaces. No panic on transient failures.

---

## 7. Concrete Examples

### 7.1 The default `InMemoryScheduler`

```rust
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

pub struct InMemoryScheduler {
    jobs: Arc<RwLock<HashMap<JobId, ScheduledJob>>>,
    cron_parser: Arc<dyn CronParser>,
}

impl Scheduler for InMemoryScheduler {
    fn name(&self) -> &str { "in-memory" }

    async fn add_job(&self, job: ScheduledJob) -> anyhow::Result<JobId> {
        // validate cron / interval / timezone here
        let mut map = self.jobs.write().await;
        if map.contains_key(&job.id) {
            anyhow::bail!("duplicate job id: {}", job.id);
        }
        map.insert(job.id.clone(), job.clone());
        Ok(job.id)
    }

    async fn remove_job(&self, id: &str) -> anyhow::Result<bool> {
        Ok(self.jobs.write().await.remove(id).is_some())
    }

    async fn update_job(&self, id: &str, job: ScheduledJob)
        -> anyhow::Result<bool>
    {
        let mut map = self.jobs.write().await;
        if !map.contains_key(id) { return Ok(false); }
        // preserve last_run_at, run_count, created_at from old
        let mut merged = job;
        if let Some(old) = map.get(id) {
            merged.last_run_at = old.last_run_at;
            merged.run_count = old.run_count;
            merged.created_at = old.created_at;
        }
        map.insert(id.to_string(), merged);
        Ok(true)
    }

    async fn list_jobs(&self) -> anyhow::Result<Vec<ScheduledJob>> {
        Ok(self.jobs.read().await.values().cloned().collect())
    }

    async fn tick(
        &self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> anyhow::Result<Vec<JobId>> {
        let map = self.jobs.read().await;
        let mut due = Vec::new();
        for (id, job) in map.iter() {
            if job.paused { continue; }
            if Self::is_due(job, now, self.cron_parser.as_ref())? {
                due.push(id.clone());
            }
        }
        Ok(due)
    }
}
```

### 7.2 Registration

```rust
let scheduler: Arc<dyn Scheduler> = Arc::new(InMemoryScheduler::new());

let job_id = scheduler.add_job(ScheduledJob {
    id: "daily-summary".to_string(),
    schedule: Schedule {
        kind: ScheduleKind::Cron,
        expression: "0 9 * * *".to_string(),
        interval_secs: 0,
        run_at: None,
        timezone: "America/Los_Angeles".to_string(),
    },
    prompt: "Summarize yesterday's events.".to_string(),
    session_id: None,
    paused: false,
    created_at: chrono::Utc::now(),
    last_run_at: None,
    next_run_at: None,
    run_count: 0,
}).await?;
```

### 7.3 The host's tick loop

```rust
let runtime_clone = runtime.clone();
let scheduler_clone = scheduler.clone();
tokio::spawn(async move {
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    loop {
        interval.tick().await;
        let now = chrono::Utc::now();
        let due_jobs = match scheduler_clone.tick(now).await {
            Ok(jobs) => jobs,
            Err(e) => {
                tracing::warn!(error = %e, "scheduler tick failed");
                continue;
            }
        };
        for job_id in due_jobs {
            let job = scheduler_clone.list_jobs().await
                .ok()
                .and_then(|jobs| jobs.into_iter().find(|j| j.id == job_id));
            let Some(job) = job else { continue; };
            if job.paused { continue; }

            let mut session = runtime_clone.new_session();
            if let Err(e) = runtime_clone.chat_session(&mut session, &job.prompt).await {
                tracing::warn!(error = %e, job_id, "scheduled job failed");
                continue;
            }

            let mut updated = job.clone();
            updated.last_run_at = Some(now);
            updated.run_count += 1;
            if updated.schedule.kind == ScheduleKind::OneShot {
                scheduler_clone.remove_job(&job_id).await.ok();
            } else {
                scheduler_clone.update_job(&job_id, updated).await.ok();
            }
        }
    }
});
```

### 7.4 An interval job

```rust
let job_id = scheduler.add_job(ScheduledJob {
    id: "every-5-minutes".to_string(),
    schedule: Schedule {
        kind: ScheduleKind::Interval,
        expression: String::new(),
        interval_secs: 300,
        run_at: None,
        timezone: "UTC".to_string(),
    },
    prompt: "Check the queue.".to_string(),
    session_id: None,
    paused: false,
    created_at: chrono::Utc::now(),
    last_run_at: None,
    next_run_at: None,
    run_count: 0,
}).await?;
```

### 7.5 A one-shot job

```rust
let job_id = scheduler.add_job(ScheduledJob {
    id: "deploy-friday".to_string(),
    schedule: Schedule {
        kind: ScheduleKind::OneShot,
        expression: String::new(),
        interval_secs: 0,
        run_at: Some(
            chrono::DateTime::parse_from_rfc3339("2026-06-13T17:00:00Z")?
                .with_timezone(&chrono::Utc),
        ),
        timezone: "UTC".to_string(),
    },
    prompt: "Deploy the release.".to_string(),
    session_id: Some("deploy-session".to_string()),
    paused: false,
    created_at: chrono::Utc::now(),
    last_run_at: None,
    next_run_at: None,
    run_count: 0,
}).await?;
```

### 7.6 Pause / resume

```rust
let mut job = scheduler.list_jobs().await?
    .into_iter()
    .find(|j| j.id == "daily-summary")
    .expect("daily-summary must exist");

job.paused = true;
scheduler.update_job("daily-summary", job.clone()).await?;

// ... later ...
job.paused = false;
scheduler.update_job("daily-summary", job).await?;
```

---

## 8. Cross-References

- **ABI**: `crates/api/src/scheduler.rs` (Phase 1, lines 1-650).
- **ADR**: [`docs/decisions/ADR-07-SchedulerTrait.md`](../decisions/ADR-07-SchedulerTrait.md) — host-driven scheduler; rejection of the tokio-internal copy; rationale, alternatives, consequences.
- **Adjacent spec**: `docs/specs/automation/delegation.md` — scheduled tasks may use the delegation subsystem (out of scope, future work).
- **Source (ZeroClaw)**: `zeroclaw/crates/zeroclaw-runtime/src/cron/{types,scheduler,schedule,store}.rs` — the architecture ancestor we adapt, not copy.
- **Source (Hermes)**: `hermes-agent/website/docs/user-guide/features/cron.md`, `hermes-agent/website/docs/developer-guide/cron-internals.md` — the parallel user-facing and developer-facing docs.
- **Architecture**: [`docs/architecture.md`](../architecture.md) §1, §3, §5.
- **Standards**: [`docs/code-standards.md`](../code-standards.md) §1, §2, §5.

---

## 9. Liteclaw Adaptation

Automation/Cron preserves the **library-not-platform** principle
(`docs/architecture.md:9`):

- **The `Scheduler` trait is host-driven.** The host calls
  `tick(now)` on its own cadence; Liteclaw does not spawn a
  tokio task, does not own a `tokio::time::interval`, and does
  not register a shutdown handler. ADR-07:55-69 and
  `crates/api/src/scheduler.rs:296-312`. Hosts on `async-std`,
  `embassy`, or `wasm-bindgen-futures` can drive the scheduler
  with their own timer.

- **The default `tick()` is a no-op.** `Ok(Vec::new())` is the
  monomorphized default
  (`crates/api/src/scheduler.rs:316-322,428-433`). A host
  wanting a pure CRUD store implements only the 4 CRUD
  methods; the default `tick()` is monomorphized away. This is
  the "zero-cost when not used" property from ADR-07:71-75.

- **The cron parser is pluggable.** The reference
  `InMemoryScheduler` in §7.1 holds
  `cron_parser: Arc<dyn CronParser>`. Hosts needing
  Quartz-style expressions swap the parser for
  `tokio-cron-scheduler` or a custom one.

- **The job store is pluggable.** The `Scheduler` trait is the
  storage abstraction. Hosts can use in-memory (`HashMap`),
  SQLite (`rusqlite` with `bundled`, per
  `docs/code-standards.md:247-251`), Postgres, or a custom
  backend — each is just another `impl Scheduler`.

- **`next_run_at` is a stored field, owned by the
  implementor.** ZeroClaw computes `next_run` on every
  `add_job` and `update_job`
  (`zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:7-65`).
  Liteclaw does not impose a recomputation policy; the impl
  owns the field
  (`crates/api/src/scheduler.rs:280-286`).

- **Self-contained prompts are mandatory.** Cron jobs run in a
  fresh session with no history (per
  `hermes-agent/website/docs/developer-guide/cron-internals.md:109-116`
  and the `ScheduledJob::prompt` doc at
  `crates/api/src/scheduler.rs:248-254`). The trait does not
  enforce this; the host either passes `session_id: None` or
  warns the user.

- **No agent-loop integration in the trait.** The `Scheduler`
  is a store + due-list surface; the agent loop lives on the
  `Runtime` (`docs/architecture.md:282-549`). The host
  composes them. `Scheduler` knows about time and jobs;
  `Runtime` knows about the agent loop and tools.

---

## 10. Test Strategy

Numbered test cases for concrete `Scheduler` impls
(`InMemoryScheduler`, `SqliteScheduler`); they live in
`tests/test_scheduler.rs`. Inline `#[cfg(test)] mod tests` in
`crates/api/src/scheduler.rs:436-649` covers the object-safety
assertion, the default `tick()` body, and serde round-trips.

1. **`scheduler_add_job_returns_id`** — `add_job` with a
   valid `ScheduledJob` returns a non-empty `JobId` matching
   `job.id`.

2. **`scheduler_add_job_duplicate_id_returns_conflict`** —
   two `add_job` calls with the same `id`; the second
   returns `Err(duplicate job id: ...)`. The first job is
   not overwritten.

3. **`scheduler_add_job_invalid_cron_returns_error`** —
   `add_job` with `expression: "not a cron"` and
   `kind: Cron` returns `Err(InvalidCron)`; the error
   message contains the bad expression.

4. **`scheduler_add_job_interval_zero_returns_error`** —
   `add_job` with `interval_secs: 0` and `kind: Interval`
   returns `Err(InvalidInterval)`.

5. **`scheduler_remove_job_existing_returns_true`** —
   `add_job` then `remove_job(id)` returns `Ok(true)`;
   `list_jobs` no longer contains the id.

6. **`scheduler_remove_job_missing_returns_false`** —
   `remove_job("nonexistent")` on an empty store returns
   `Ok(false)`. Does NOT panic, does NOT return `Err`. Per
   `crates/api/src/scheduler.rs:375-383`.

7. **`scheduler_update_job_existing_returns_true`** —
   `add_job` then `update_job(id, new_job)` with the same
   id returns `Ok(true)`; `list_jobs` reflects the updated
   `prompt` and `schedule`.

8. **`scheduler_update_job_missing_returns_error`** —
   `update_job("nonexistent", new_job)` returns
   `Ok(false)`; the call does not create the job;
   `list_jobs` is still empty.

9. **`scheduler_list_jobs_returns_all`** — after `add_job`
   for three distinct jobs, `list_jobs` returns length 3.
   Order is unspecified.

10. **`scheduler_tick_default_returns_empty`** — a
    `Scheduler` impl that does not override `tick()` yields
    `Ok(Vec::new())` for any `_now`. Inline test
    `default_tick_returns_empty` at
    `crates/api/src/scheduler.rs:506-515`.

11. **`scheduler_cron_fires_at_scheduled_time`** — a
    `0 9 * * *` job in `timezone: UTC`, ticked at
    `09:00:00`, returns the job id. Mirrors
    `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:204-215`.

12. **`scheduler_cron_does_not_fire_at_other_time`** — a
    `0 9 * * *` job, ticked at `08:59:59`, returns an
    empty `Vec`.

13. **`scheduler_interval_fires_after_elapsed`** — an
    `interval_secs: 5` job with `last_run_at: Some(t0)`,
    ticked at `t0 + 5s`, returns the job id; ticked at
    `t0 + 4s`, returns empty. First run with
    `last_run_at: None` fires immediately.

14. **`scheduler_one_shot_fires_once`** — a `OneShot` job
    with `run_at: t0`, ticked at `t0`, returns the job id;
    the next tick (after `remove_job` or impl-side
    disable) returns empty.

15. **`scheduler_paused_job_does_not_fire`** — a paused
    job, ticked at the scheduled time, returns an empty
    `Vec`. The job is still in `list_jobs`. Per
    `crates/api/src/scheduler.rs:267-270`.

16. **`scheduler_last_run_at_updates_after_fire`** — after
    `tick()` returns a job id, the host's `update_job`
    round-trip shows `last_run_at = Some(now)`. (The
    trait does not require the impl to update
    `last_run_at` itself; the host updates it via
    `update_job` per §4 step 3.)

17. **`scheduler_run_count_increments`** — after 3 ticks
    that each return the same cron job id, `run_count = 3`
    on the `list_jobs()` output.

18. **`scheduler_tick_error_does_not_panic`** — a `tick()`
    that errors (e.g. an injected backend failure) returns
    `Err`. The host's loop logs via `tracing::warn!` and
    `continue`s; it does not panic and does not crash the
    runtime.

19. **`scheduler_cron_timezone_evaluated_in_tz`** — a
    `0 9 * * *` job with `timezone:
    "America/Los_Angeles"`, ticked at `09:00:00` Pacific,
    fires. Ticked at `09:00:00` UTC (which is `01:00:00`
    Pacific), it does NOT fire. Mirrors
    `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:218-227`.

20. **`scheduler_concurrent_tick_safe`** — `tokio::spawn`
    100 ticks in parallel against the same store. The job
    fires at most once per schedule period. No deadlocks,
    no panics, no duplicate `run_count` increments within
    a single period.

---

## 11. Open Questions

- **Should `tick()` return the job objects (with `last_run_at`
  not yet updated) or just the ids?** Current decision: **ids**.
  The host reads the full job via `list_jobs` to get the prompt,
  session id, and schedule, per §4 step 3 and the
  `ScheduledJob` doc at `crates/api/src/scheduler.rs:237-243`.

- **Should `next_run_at` be a stored field (precomputed) or
  computed on every `list_jobs` call?** Current decision:
  **stored**, updated by the impl on each `update_job` or
  `add_job` (matching ZeroClaw's `reschedule_after_run` at
  `zeroclaw/crates/zeroclaw-runtime/src/cron/store.rs:421-472`).
  The trait does not enforce a recomputation policy; the impl
  owns the field.

- **Should a `paused: true` one-shot job be auto-deleted on
  pause, or kept forever?** Current decision: **kept
  forever**. The host can `remove_job` if desired. Mirrors
  ZeroClaw's `Schedule::At` which is `enabled = 0` (not
  deleted) after firing
  (`zeroclaw/crates/zeroclaw-runtime/src/cron/store.rs:442-452`).

- **Should the host be able to register a "tick" callback
  (instead of polling) on the trait?** Current decision:
  **no**. Polling keeps the trait simple and
  runtime-agnostic; hosts that want a callback can wrap the
  trait in their own loop (e.g. an `mpsc::Sender<JobId>` that
  the host awaits via `tokio::select!`). A callback would
  force Liteclaw to spawn a task, violating ADR-07:55-69.

- **Should the cron parser be a separate trait object
  (allowing the host to swap `cron` for
  `tokio-cron-scheduler`)?** Current decision: **yes**. The
  `CronParser` trait (referenced in §7.1 as
  `Arc<dyn CronParser>`) is pluggable. The Liteclaw ABI does
  not pin a parser crate; the impl picks. The default is
  `cron` (matching
  `zeroclaw/crates/zeroclaw-runtime/src/cron/schedule.rs:4`).
