//! # Scheduler — host-driven cron / interval / one-shot ABI
//!
//! The `Scheduler` trait is the kernel ABI for scheduled tasks. A
//! host plugs in a `Box<dyn Scheduler>` to drive cron, interval, and
//! one-shot jobs without Liteclaw owning the timer or the event
//! loop.
//!
//! ## Source of truth
//!
//! Every claim in this file is grounded in a `file:line` citation
//! per `docs/code-standards.md` §5.3. The references below are the
//! upstream surfaces this module distills.
//!
//! | Source | Lines | What we adapt |
//! |--------|-------|---------------|
//! | `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs` | 143-180 | The canonical `CronJob` record shape (id, schedule, command/prompt, last/next run, run count) |
//! | `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs` | 87-101 | The `Schedule` enum variants (`Cron` / `At` / `Every`) |
//! | `zeroclaw/crates/zeroclaw-runtime/src/cron/scheduler.rs` | 121-123 | ZeroClaw's `time::interval(Duration::from_secs(poll_secs))` loop — the kernel-driven pattern Liteclaw inverts |
//! | `hermes-agent/website/docs/developer-guide/cron-internals.md` | 79-100 | The Hermes tick cycle (load → filter due → run → persist) |
//! | `hermes-agent/website/docs/developer-guide/cron-internals.md` | 103-107 | The Hermes gateway integration ("scheduler runs in a dedicated background thread… calls `scheduler.tick()` every 60 seconds") |
//! | `hermes-agent/website/docs/developer-guide/cron-internals.md` | 109-116 | Fresh-session isolation rule: cron jobs run with no history |
//! | `docs/architecture.md` | 9 | "the host application owns the process, the event loop, and the user interface" |
//! | `docs/project-overview.md` | 125-127 | "Liteclaw will not own an event loop. The host drives the loop." |
//! | `docs/build-plan.md` | 234 | ADR-06: `Scheduler` tick ownership (host-driven vs kernel-driven) |
//!
//! ## Liteclaw adaptation: host drives the tick
//!
//! ZeroClaw owns its event loop:
//! `zeroclaw-runtime/src/cron/scheduler.rs:121-123` builds a
//! `tokio::time::interval` internally and runs the scheduler
//! inside a long-lived task. Hermes does the same with a dedicated
//! background thread
//! (`hermes-agent/website/docs/developer-guide/cron-internals.md:103-107`).
//!
//! Liteclaw inverts that contract. The host calls
//! `Scheduler::tick()` from its own loop on whatever cadence it
//! chooses (1 s, 100 ms, 60 s — the host picks). Liteclaw never
//! spawns a scheduler task; it never starts a `tokio::time` interval.
//! This is documented as a hard non-goal in
//! `docs/project-overview.md:125-127` ("the timer, the task
//! scheduler, and the cancellation signal are the host's") and
//! codified as **ADR-06** in `docs/build-plan.md:234`.
//!
//! The advantage: the kernel stays embeddable across all four
//! targets (CLI, server, Tauri, WASM) without a private runtime
//! (`docs/code-standards.md` §8 cross-compile matrix). The cost:
//! the host must remember to call `tick()` — which is why the
//! default `tick()` implementation is a no-op that returns an
//! empty `Vec`, so a host that forgets pays nothing.
//!
//! ## Object safety
//!
//! Per `docs/architecture.md:792-807` and `docs/code-standards.md`
//! §1.5, `Scheduler` is object-safe. The test block at the bottom
//! of this file asserts `let _: Box<dyn Scheduler>;` at compile
//! time. `async fn` methods in Rust 2024 edition desugar to
//! `-> impl Future + Send`, which is object-safe when the trait
//! itself has the `Send + Sync` bound.
//!
//! ## Style
//!
//! Per `docs/code-standards.md`:
//!
//! - §1.1 — no `unwrap()` / `expect()` in production paths. Tests
//!   may use them.
//! - §1.3 — no truncating `as` casts. This file has no numeric
//!   conversions at all.
//! - §1.4 — every fallible method returns `anyhow::Result<T>`.

use serde::{Deserialize, Serialize};

/// Stable identifier for a scheduled job.
///
/// The implementor of [`Scheduler`] assigns the id on
/// [`Scheduler::add_job`] (which may differ from the caller-supplied
/// `ScheduledJob.id` if the implementor normalises ids, e.g. by
/// hashing the prompt). The host uses the returned id for
/// [`Scheduler::remove_job`] and [`Scheduler::update_job`].
///
/// A `String` matches ZeroClaw's `CronJob.id` at
/// `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:144` and
/// Hermes's `id` at
/// `hermes-agent/website/docs/developer-guide/cron-internals.md:40`.
/// Liteclaw deliberately does not constrain the encoding (UUID,
/// ULID, content hash) — the host picks.
pub type JobId = String;

/// Discriminates the three schedule shapes this ABI supports.
///
/// Mirrors the `Schedule` enum variants at
/// `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:87-101`
/// (`Cron` / `At` / `Every`), renamed to match the host-friendly
/// vocabulary in
/// `hermes-agent/website/docs/developer-guide/cron-internals.md:23-30`
/// (cron expression / interval / ISO timestamp).
///
/// `Copy` is sound because the variants are unit-only — there is
/// no payload on the variant itself; the payload lives on the
/// enclosing [`Schedule`] struct. The host can pass `ScheduleKind`
/// by value without cloning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduleKind {
    /// Standard 5-field cron expression
    /// (`minute hour day-of-month month day-of-week`).
    ///
    /// The expression lives in [`Schedule::expression`]. Standard
    /// 5-field syntax per
    /// `hermes-agent/website/docs/developer-guide/cron-internals.md:29`.
    /// Mirrors ZeroClaw's `Schedule::Cron` variant at
    /// `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:90-94`.
    Cron,

    /// Run every [`Schedule::interval_secs`] seconds, starting
    /// from the moment the job is added.
    ///
    /// Mirrors ZeroClaw's `Schedule::Every` variant at
    /// `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:98-100`.
    /// Stored in seconds (not milliseconds) to match Hermes's
    /// `every 30m` shorthand at
    /// `hermes-agent/website/docs/developer-guide/cron-internals.md:28`.
    Interval,

    /// Run once at the absolute timestamp [`Schedule::run_at`],
    /// then mark the job complete (`next_run_at = None`).
    ///
    /// Mirrors ZeroClaw's `Schedule::At` variant at
    /// `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:95-97`.
    /// Corresponds to Hermes's "ISO timestamp" schedule format at
    /// `hermes-agent/website/docs/developer-guide/cron-internals.md:30`.
    OneShot,
}

/// A `Schedule` describes when a job fires.
///
/// The struct is a flat record with one payload field per
/// [`ScheduleKind`] variant. Fields that don't apply to the
/// current `kind` are ignored at evaluation time (e.g.
/// [`Schedule::expression`] is ignored for [`ScheduleKind::Interval`]).
///
/// ## Liteclaw adaptation: flat struct, not tagged enum
///
/// ZeroClaw models this as a tagged enum
/// (`Schedule::{Cron, At, Every}`) at
/// `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:87-101`.
/// Liteclaw flattens the variants into one struct with a `kind`
/// discriminator. Trade-offs:
///
/// 1. **Simpler JSON** — the on-the-wire shape is one object with
///    null-padded fields, not three enum variants the consumer
///    has to match.
/// 2. **Easier partial updates** — [`Scheduler::update_job`] can
///    overwrite individual fields without round-tripping through a
///    variant decoder.
/// 3. **One struct to derive `Clone` and `Default` on** — ZeroClaw's
///    enum needs a per-variant `Default`, which leaks the variant
///    choice into every call site.
///
/// The cost is one level of indirection at evaluation time
/// (`match self.kind` is one extra branch per tick).
///
/// ## Timezone
///
/// [`Schedule::timezone`] is the IANA zone name used when
/// evaluating cron expressions (e.g. `"America/Los_Angeles"`,
/// `"UTC"`). Default: `"UTC"`. Intervals and one-shots are
/// timezone-independent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schedule {
    /// Which [`ScheduleKind`] this schedule represents.
    pub kind: ScheduleKind,

    /// The cron expression for [`ScheduleKind::Cron`]
    /// (e.g. `"0 9 * * 1-5"` — 9 am weekdays). Ignored for
    /// [`ScheduleKind::Interval`] and [`ScheduleKind::OneShot`].
    /// Standard 5-field syntax per
    /// `hermes-agent/website/docs/developer-guide/cron-internals.md:29`.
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
    /// Mirrors the `tz: Option<String>` field on ZeroClaw's
    /// `Schedule::Cron` variant at
    /// `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:93`.
    pub timezone: String,
}

/// `Schedule::default()` is a 1-hour [`ScheduleKind::Interval`]
/// job in `UTC`.
///
/// This is the **safest fallback** when a host has not yet read a
/// user-supplied schedule. A cron expression is too easy to get
/// wrong to use as a default (one typo means the job never
/// fires), and a one-shot in the past fires immediately or never.
/// `Interval(3600, "UTC")` always works and is always predictable.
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

/// A `ScheduledJob` is a prompt + schedule + bookkeeping pair.
///
/// Mirrors the `CronJob` shape at
/// `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:143-180`,
/// stripped to the fields a host-driven scheduler needs:
///
/// - ZeroClaw's `command` and `prompt` (types.rs:147-148) collapse
///   into a single [`ScheduledJob::prompt`] field, since
///   Liteclaw's agent loop consumes natural language — a
///   "command" is just a prompt to the agent. ZeroClaw's
///   `JobType::{Shell, Agent}` distinction at
///   `types.rs:30-36` is the host's concern, not the kernel's.
/// - ZeroClaw's `delivery`, `allowed_tools`, `uses_memory`, and
///   `source` (types.rs:104-176) are removed — those are
///   ZeroClaw-specific knobs; Liteclaw's agent loop is configured
///   once on the `Runtime`, not per-scheduled-job.
/// - ZeroClaw's `last_status` and `last_output` (types.rs:178-179)
///   are removed — the host captures run output in its own logs;
///   the kernel only needs timestamps and a run count.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledJob {
    /// The job's stable id.
    ///
    /// The implementor may overwrite this on [`Scheduler::add_job`]
    /// (returning the canonical id from the `Result`). The host
    /// uses the returned id for [`Scheduler::remove_job`] and
    /// [`Scheduler::update_job`].
    pub id: JobId,

    /// When the job fires.
    pub schedule: Schedule,

    /// The natural-language prompt fed to the agent loop when the
    /// job fires.
    ///
    /// **Must be self-contained.** Cron jobs run in a fresh session
    /// with no history (per
    /// `hermes-agent/website/docs/developer-guide/cron-internals.md:109-116`),
    /// so the prompt cannot rely on prior conversation context.
    pub prompt: String,

    /// Optional session id to attach the run to.
    ///
    /// `None` means "spin up a fresh session" — the typical cron
    /// pattern. `Some(id)` means "resume the named session", which
    /// is useful for `LastStatus`-style jobs that accumulate
    /// context across runs.
    pub session_id: Option<String>,

    /// If `true`, the job is paused.
    ///
    /// `tick()` MUST NOT return paused jobs. The host toggles this
    /// with [`Scheduler::update_job`] by re-submitting the job with
    /// `paused` flipped.
    pub paused: bool,

    /// When the job was added. Set by the implementor; never
    /// mutated afterwards.
    pub created_at: chrono::DateTime<chrono::Utc>,

    /// The last time `tick()` returned this job. `None` means the
    /// job has never fired.
    pub last_run_at: Option<chrono::DateTime<chrono::Utc>>,

    /// The next time the job will fire.
    ///
    /// `None` means the job is done (one-shot that has fired, or
    /// paused indefinitely). The host can read this for "next
    /// wakeup" displays.
    pub next_run_at: Option<chrono::DateTime<chrono::Utc>>,

    /// Cumulative count of times the job has fired.
    ///
    /// Increments on every `tick()` that returns the job id. The
    /// host does not need to maintain this — the implementor owns
    /// it. The field is exposed so the host can read it via
    /// [`Scheduler::list_jobs`].
    pub run_count: u64,
}

/// The host-driven scheduler.
///
/// The host drives [`Scheduler::tick`] (e.g. once per second) and
/// decides which jobs to run. Liteclaw does not own the timer; the
/// host calls `tick()` from its own event loop. This is the
/// kernel/host split for Phase 4 Automation, planned as **ADR-06**
/// in `docs/build-plan.md:234`.
///
/// # Object safety
///
/// `Scheduler: Send + Sync` with all-`async fn` methods is
/// object-safe per `docs/architecture.md:792-807` and
/// `docs/code-standards.md` §1.5. `async fn` in Rust 2024 edition
/// desugars to `-> impl Future + Send`, which is object-safe when
/// the trait-level `Send + Sync` bound is present. The test block
/// at the bottom of this file verifies this with a
/// `let _: Box<dyn Scheduler>;` compile-time assertion.
///
/// # Default behaviour
///
/// [`Scheduler::tick`] has a default no-op implementation that
/// returns `Ok(Vec::new())`. A `Scheduler` that does not override
/// `tick()` is effectively a "static schedule" the host can read
/// via [`Scheduler::list_jobs`] but never advances. This is
/// useful for in-memory mock schedulers in tests, and for
/// "declarative-only" schedulers whose jobs are pre-computed by
/// config and never advance at runtime.
pub trait Scheduler: Send + Sync {
    /// The scheduler's stable identifier.
    ///
    /// Used in `tracing` spans and log lines so the host can
    /// tell multiple schedulers apart (e.g. `"in-memory"`,
    /// `"sqlite"`, `"host-supplied"`). Should be a short
    /// lower-case string with no whitespace.
    fn name(&self) -> &str;

    /// Add a new job. Returns the job id assigned by the
    /// implementor.
    ///
    /// The returned id may differ from the caller-supplied
    /// [`ScheduledJob::id`] if the implementor normalises ids
    /// (e.g. hashing the prompt to deduplicate, prefixing with the
    /// scheduler name). The host MUST use the returned id for all
    /// subsequent calls.
    ///
    /// Conflicts on duplicate id are the implementor's
    /// responsibility: prefer
    /// `anyhow::anyhow!("duplicate job id: {id}")` to silent
    /// overwrite.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use liteclaw_api::scheduler::{Schedule, ScheduleKind, ScheduledJob, Scheduler};
    /// use chrono::Utc;
    /// # async fn doc(sched: Box<dyn Scheduler>) -> anyhow::Result<()> {
    /// let job = ScheduledJob {
    ///     id: "daily-briefing".into(),
    ///     schedule: Schedule {
    ///         kind: ScheduleKind::Cron,
    ///         expression: "0 9 * * *".into(),
    ///         interval_secs: 0,
    ///         run_at: None,
    ///         timezone: "UTC".into(),
    ///     },
    ///     prompt: "Summarise today's AI news.".into(),
    ///     session_id: None,
    ///     paused: false,
    ///     created_at: Utc::now(),
    ///     last_run_at: None,
    ///     next_run_at: None,
    ///     run_count: 0,
    /// };
    /// let id = sched.add_job(job).await?;
    /// # Ok(())
    /// # }
    /// ```
    async fn add_job(&self, job: ScheduledJob) -> anyhow::Result<JobId>;

    /// Remove a job by id.
    ///
    /// Returns `Ok(true)` if a job was removed, `Ok(false)` if no
    /// job with that id existed. The implementor MUST NOT panic
    /// on a missing id — a `false` return is the normal signal.
    /// Matches the `bool` return contract of
    /// `Memory::forget` at
    /// `docs/architecture.md:261`.
    async fn remove_job(&self, id: &str) -> anyhow::Result<bool>;

    /// Update an existing job.
    ///
    /// Returns `Ok(true)` if the job was found and replaced,
    /// `Ok(false)` if no job with that id existed. The
    /// implementor MAY preserve [`ScheduledJob::last_run_at`],
    /// [`ScheduledJob::run_count`], and
    /// [`ScheduledJob::created_at`] from the previous version
    /// (typical — bookkeeping survives a prompt edit) or reset
    /// them (debatable — the spec leaves the choice to the
    /// implementor, who MUST document the decision).
    async fn update_job(&self, id: &str, job: ScheduledJob) -> anyhow::Result<bool>;

    /// List all jobs, in any order the implementor chooses.
    ///
    /// Hosts that want sorted output sort the result themselves.
    /// The list MUST include paused jobs (the host filters via
    /// [`ScheduledJob::paused`]) so the host can render a
    /// paused/active indicator.
    async fn list_jobs(&self) -> anyhow::Result<Vec<ScheduledJob>>;

    /// Drive the scheduler forward. The host calls this on its
    /// own cadence (e.g. every 1 s, every 100 ms, every 60 s).
    ///
    /// The `_now` parameter is the host's authoritative "now" —
    /// the host owns the clock. Implementations use `_now` to
    /// decide which jobs are due; they MUST NOT call
    /// `chrono::Utc::now()` internally (that would re-introduce
    /// the runtime ownership the host-driven contract is designed
    /// to avoid — see `docs/architecture.md:9` and
    /// `docs/project-overview.md:125-127`).
    ///
    /// Returns the list of jobs that are due to run at `_now`;
    /// the host invokes the agent loop for each. The host is
    /// responsible for concurrency, retries, run recording, and
    /// updating [`ScheduledJob::last_run_at`] /
    /// [`ScheduledJob::next_run_at`] / [`ScheduledJob::run_count`]
    /// on the returned jobs (typically via a follow-up
    /// [`Scheduler::update_job`] call).
    ///
    /// Default: no-op (returns `Ok(Vec::new())`). Implementations
    /// that want to be driven by `tokio::time::interval` may opt
    /// in via a `tokio_scheduler` extension trait (out of scope
    /// for `liteclaw-api`).
    async fn tick(
        &self,
        _now: chrono::DateTime<chrono::Utc>,
    ) -> anyhow::Result<Vec<JobId>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    //! Compile-time object-safety + serde round-trip + default
    //! no-op coverage for the `Scheduler` ABI.
    //!
    //! Tests are allowed to use `unwrap` / `expect` per
    //! `docs/code-standards.md` §1.1.
    use super::*;

    /// `Scheduler` is object-safe per
    /// `docs/architecture.md:792-807` and
    /// `docs/code-standards.md` §1.5. This function only needs to
    /// type-check; the `let _ = ...` discards the value.
    #[allow(dead_code)]
    fn _assert_object_safe() {
        let _: Box<dyn Scheduler>;
    }

    /// Minimal `Scheduler` that uses the default `tick()` no-op.
    /// Used to verify the default impl returns `Ok(vec![])` without
    /// any host-driven setup. The async trait methods that the
    /// host would call directly (add/remove/update/list) are
    /// stubbed to return their `Ok` defaults so the struct
    /// satisfies the trait.
    struct NoopScheduler;

    impl Scheduler for NoopScheduler {
        fn name(&self) -> &str { "noop" }

        async fn add_job(
            &self,
            _job: ScheduledJob,
        ) -> anyhow::Result<JobId> {
            Ok("noop-id".to_string())
        }

        async fn remove_job(&self, _id: &str) -> anyhow::Result<bool> {
            Ok(false)
        }

        async fn update_job(
            &self,
            _id: &str,
            _job: ScheduledJob,
        ) -> anyhow::Result<bool> {
            Ok(false)
        }

        async fn list_jobs(&self) -> anyhow::Result<Vec<ScheduledJob>> {
            Ok(Vec::new())
        }

        // `tick()` deliberately inherits the trait-default no-op
        // so `default_tick_returns_empty` exercises the default
        // body in the trait, not an override.
    }

    /// Wraps a future in a single-threaded tokio runtime so the
    /// async `tick()` can be awaited from a sync `#[test]`. Uses
    /// `tokio` test utilities (allowed in `#[cfg(test)]` per
    /// `docs/code-standards.md` §4.1, which restricts production
    /// code only).
    fn block_on<F: std::future::Future>(fut: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio current-thread runtime")
            .block_on(fut)
    }

    #[test]
    fn default_tick_returns_empty() {
        let sched = NoopScheduler;
        let result = block_on(sched.tick(chrono::Utc::now()))
            .expect("default tick() must return Ok");
        assert!(
            result.is_empty(),
            "default tick() must return an empty Vec"
        );
    }

    #[test]
    fn schedule_kind_serde_round_trip() {
        for kind in [
            ScheduleKind::Cron,
            ScheduleKind::Interval,
            ScheduleKind::OneShot,
        ] {
            let json = serde_json::to_string(&kind).expect("serialise kind");
            let parsed: ScheduleKind =
                serde_json::from_str(&json).expect("parse kind");
            assert_eq!(kind, parsed);
        }
    }

    #[test]
    fn schedule_default_is_interval_utc_1h() {
        let s = Schedule::default();
        assert_eq!(s.kind, ScheduleKind::Interval);
        assert_eq!(s.interval_secs, 3600);
        assert_eq!(s.timezone, "UTC");
        assert!(s.expression.is_empty());
        assert!(s.run_at.is_none());
    }

    #[test]
    fn schedule_serde_round_trip_cron() {
        let s = Schedule {
            kind: ScheduleKind::Cron,
            expression: "0 9 * * 1-5".to_string(),
            interval_secs: 0,
            run_at: None,
            timezone: "America/Los_Angeles".to_string(),
        };
        let json = serde_json::to_string(&s).expect("serialise cron schedule");
        let parsed: Schedule =
            serde_json::from_str(&json).expect("parse cron schedule");
        assert_eq!(parsed.kind, s.kind);
        assert_eq!(parsed.expression, s.expression);
        assert_eq!(parsed.timezone, s.timezone);
        assert_eq!(parsed.interval_secs, s.interval_secs);
        assert_eq!(parsed.run_at, s.run_at);
    }

    #[test]
    fn schedule_serde_round_trip_interval() {
        let s = Schedule {
            kind: ScheduleKind::Interval,
            expression: String::new(),
            interval_secs: 90,
            run_at: None,
            timezone: "UTC".to_string(),
        };
        let json = serde_json::to_string(&s).expect("serialise interval schedule");
        let parsed: Schedule =
            serde_json::from_str(&json).expect("parse interval schedule");
        assert_eq!(parsed.kind, s.kind);
        assert_eq!(parsed.interval_secs, s.interval_secs);
    }

    #[test]
    fn schedule_serde_round_trip_oneshot() {
        let at: chrono::DateTime<chrono::Utc> = "2026-06-15T09:00:00Z"
            .parse()
            .expect("parse RFC 3339");
        let s = Schedule {
            kind: ScheduleKind::OneShot,
            expression: String::new(),
            interval_secs: 0,
            run_at: Some(at),
            timezone: "UTC".to_string(),
        };
        let json = serde_json::to_string(&s).expect("serialise one-shot schedule");
        let parsed: Schedule =
            serde_json::from_str(&json).expect("parse one-shot schedule");
        assert_eq!(parsed.kind, s.kind);
        assert_eq!(parsed.run_at, Some(at));
    }

    #[test]
    fn scheduled_job_serde_round_trip() {
        let job = ScheduledJob {
            id: "daily".to_string(),
            schedule: Schedule {
                kind: ScheduleKind::Cron,
                expression: "0 9 * * *".to_string(),
                interval_secs: 0,
                run_at: None,
                timezone: "UTC".to_string(),
            },
            prompt: "Summarise today's AI news.".to_string(),
            session_id: Some("main".to_string()),
            paused: false,
            created_at: "2026-01-01T00:00:00Z"
                .parse()
                .expect("parse RFC 3339"),
            last_run_at: None,
            next_run_at: Some("2026-01-02T09:00:00Z".parse().expect("parse RFC 3339")),
            run_count: 0,
        };
        let json = serde_json::to_string(&job).expect("serialise job");
        let parsed: ScheduledJob =
            serde_json::from_str(&json).expect("parse job");
        assert_eq!(parsed.id, job.id);
        assert_eq!(parsed.prompt, job.prompt);
        assert_eq!(parsed.session_id, job.session_id);
        assert_eq!(parsed.paused, job.paused);
        assert_eq!(parsed.created_at, job.created_at);
        assert_eq!(parsed.last_run_at, job.last_run_at);
        assert_eq!(parsed.next_run_at, job.next_run_at);
        assert_eq!(parsed.run_count, job.run_count);
        assert_eq!(parsed.schedule.kind, job.schedule.kind);
        assert_eq!(parsed.schedule.expression, job.schedule.expression);
    }

    #[test]
    fn schedule_kind_serializes_as_string() {
        // The unenumm'd `ScheduleKind` derives default serde
        // representation, which is the variant name as a string.
        // This pins the on-the-wire shape so future derive
        // changes (e.g. `#[serde(tag = "kind")]`) are deliberate.
        assert_eq!(
            serde_json::to_string(&ScheduleKind::Cron).expect("serialise"),
            r#""Cron""#
        );
        assert_eq!(
            serde_json::to_string(&ScheduleKind::Interval).expect("serialise"),
            r#""Interval""#
        );
        assert_eq!(
            serde_json::to_string(&ScheduleKind::OneShot).expect("serialise"),
            r#""OneShot""#
        );
    }
}
