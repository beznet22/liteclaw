# ADR-07: Scheduler Trait Shape

## Status

Accepted, 2026-06-12.

## Context

ZeroClaw has a full cron subsystem at
`zeroclaw/crates/zeroclaw-runtime/src/cron/`. The central type is
`CronJob` (`cron/types.rs:143-180`) with 17 fields (id, expression,
schedule, command, prompt, name, job_type, session_target, model,
agent_alias, enabled, delivery, delete_after_run, allowed_tools,
uses_memory, source, created_at, next_run, last_run, last_status,
last_output). The subsystem also exposes 7 tool surfaces in
`hermes-agent/tools/cronjob_tools.py` and a tokio-internal scheduler
loop that fires jobs on a cron-expression schedule.

Hermes has a parallel cron feature documented at
`hermes-agent/website/docs/user-guide/features/cron.md` with the
same shape: job persistence, catchup windows, file locks, and
delivery to messaging platforms.

The question: does Liteclaw copy ZeroClaw's cron subsystem into
the kernel, or expose a host-driven trait?

## Decision

Liteclaw exposes a host-driven `Scheduler` trait at
`crates/liteclaw-api/src/scheduler.rs:323-450` with 6 methods:

```rust
#[async_trait]
pub trait Scheduler: Send + Sync {
    fn name(&self) -> &str;

    async fn add_job(&self, job: JobSpec) -> Result<JobId, SchedulerError>;
    async fn remove_job(&self, id: JobId) -> Result<(), SchedulerError>;
    async fn update_job(&self, id: JobId, patch: JobPatch) -> Result<(), SchedulerError>;
    async fn list_jobs(&self) -> Result<Vec<JobSpec>, SchedulerError>;

    /// Default no-op. Hosts that want cron-style firing implement
    /// this and call it from their own timer (tokio interval, OS
    /// scheduler, systemd timer, etc.).
    async fn tick(&self, now: SystemTime) {}
}
```

Liteclaw does **not** spawn a tokio task. The host invokes
`tick(now)` on its own cadence (every second, every minute, every
5 minutes, whatever). The trait's `tick()` default is no-op so a
host that just wants a job store without firing can use the trait
as a pure CRUD surface.

## Rationale

- **Liteclaw's design philosophy is "library, not platform".** Per
  `docs/architecture.md` §1, the host owns the event loop.
  Spawning a tokio-internal scheduler takes over the event loop
  and forces the host to coordinate with it (start, stop,
  shutdown, error handling, multiple-runtime conflict). A
  host-driven `tick(now)` is the minimal contract that lets every
  host pick its own timer.
- **A tokio-internal scheduler violates the "library, not
  platform" rule.** Once Liteclaw spawns tasks, it has opinions
  about runtime, cancellation, and graceful shutdown. Hosts that
  don't use tokio (e.g. async-std, embassy, WASM with
  `wasm-bindgen-futures`) cannot host Liteclaw. The trait keeps
  Liteclaw runtime-agnostic.
- **A 6-method trait with a default no-op `tick()` is zero-cost
  when not used.** A host that only wants the CRUD methods
  (add / remove / update / list) pays nothing for the `tick()`
  surface; the default no-op is monomorphized away. Hosts that
  want firing implement `tick()` once and call it from a
  one-line loop.
- **Hosts that want ZeroClaw's full cron can implement the trait
  and provide a tokio-internal loop in their own crate.** A
  reference implementation (`liteclaw-cron-tokio` or similar) is
  the natural follow-up; the trait is the kernel-level contract
  that reference impls satisfy.
- **`JobSpec` / `JobPatch` / `JobId` are minimal.** The 17-field
  `CronJob` from ZeroClaw encodes scheduling, delivery,
  attribution, and policy in one struct. Liteclaw's `JobSpec`
  splits scheduling (cron expression, next_run) from
  attribution (the host's `Identity` / agent alias) and from
  delivery (a `Vec<DeliveryTarget>`). Smaller types, clearer
  per-field evolution.

## Alternatives Considered

| Alternative | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **Copy ZeroClaw's cron subsystem** (the `CronJob` struct, the tokio loop, the 7 tool surfaces) | Feature parity with ZeroClaw out of the box. | Takes over the host event loop. Forces tokio on every host. Hard-codes 17 fields, including platform-specific delivery and agent-alias concepts. Makes Liteclaw a platform, not a library. | Rejected. |
| **Callback-based API** (`fn register(handler: Box<dyn Fn(Job)>)`) | Lighter-weight; no trait. | Not object-safe (`Box<dyn Fn>` cannot downcast). Cannot store multiple schedulers in a `Vec<Box<dyn Scheduler>>`. Loses the typed `JobSpec` / `JobPatch` evolution story. | Rejected. |
| **Trait with 20+ methods** mirroring `CronJob` field-by-field | Strict parity. | A 20-method trait is a poor extension surface. Most fields are not methods (they are fields on `JobSpec`); the 6 methods above cover the operations, not the data. | Rejected. |
| **Use ZeroClaw's `CronJob` struct verbatim as the `JobSpec` type** | Saves defining a new type. | `CronJob` carries `agent_alias: String` and `session_target: SessionTarget` — concepts that don't exist in Liteclaw's identity model. Reusing the struct would force Liteclaw to ship ZeroClaw's identity layer. | Rejected. |

## Consequences

| Enables | Forecloses |
| --- | --- |
| Clean library/host separation: the host picks the timer (tokio interval, OS cron, systemd timer, browser `setTimeout`, WASM `gloo-timers`). | Hosts that want a batteries-included scheduler must provide one (or use a reference impl like `liteclaw-cron-tokio`). This is a feature, not a bug — the kernel does not impose a timer. |
| Runtime-agnostic kernel: Liteclaw compiles and runs on tokio, async-std, embassy, or `wasm-bindgen-futures` hosts. | Hosts that want strict parity with ZeroClaw's cron behavior must opt in to a reference impl; the kernel does not ship it. |
| `tick()` with a default no-op means the CRUD-only use case has zero overhead. | — |
| Smaller `JobSpec` / `JobPatch` types evolve independently; adding a field is a kernel ABI minor bump, not a 17-field struct refactor. | — |
| Object-safe trait (`let _: Box<dyn Scheduler> = ...;` compiles per `docs/architecture.md` §5). | — |

## Citations

- `crates/liteclaw-api/src/scheduler.rs:323-450` — the `Scheduler`
  trait (planned location).
- `zeroclaw/crates/zeroclaw-runtime/src/cron/types.rs:143-180` — the
  `CronJob` struct we explicitly do not copy verbatim.
- `zeroclaw/crates/zeroclaw-runtime/src/cron/` — the tokio-internal
  scheduler loop we explicitly do not port.
- `hermes-agent/website/docs/user-guide/features/cron.md` — the
  Hermes cron user-facing docs; Liteclaw matches the semantics,
  not the structure.
- `hermes-agent/tools/cronjob_tools.py` — the 7 tool surfaces in
  Hermes (list / add / edit / pause / resume / run / remove);
  Liteclaw maps these to `Scheduler` trait methods.
- `docs/architecture.md` §1 — "host owns the event loop", the
  core reason a tokio-internal scheduler is rejected.
- `docs/architecture.md` §5 — object-safety requirement that the
  trait must satisfy.
- The same host-driven cadence pattern is applied to the
  learning trait's idle event.
