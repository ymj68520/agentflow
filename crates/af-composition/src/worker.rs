//! The Round23-B bounded in-process execution facility.
//!
//! One global facility moves already-admitted deferred adapter executions off
//! the driving thread, under the exact ceilings of grant
//! `AF-R23B-WORKER-GRANT-001`: one facility, at most four `std::thread`
//! workers, at most one live lease per run, at most 32 unsettled jobs, and
//! 64 KiB per job request/result with 2 MiB total reserves. Workers consume
//! only immutable admitted execution snapshots ([`PreparedExecution`]); they
//! never touch reducer, project or handler bookkeeping state. Results re-enter
//! only through the facility's lease-gated completion channel and are parked
//! into the existing [`DeferredEffectQueue`] inbox by the owning handler, so
//! completion fact admission stays exactly where it was.
//!
//! Honest-termination rules: a queued lease is revocable (guaranteed
//! non-execution), an executing lease only receives the cooperative cancel
//! flag and stays Unknown, a worker that cannot exit inside the shutdown join
//! window is detached — never presented as stopped — and the surviving
//! `CleanupPending` record stays queryable. Worker panics are caught at the
//! lease boundary and surface as classified adapter failures; they never
//! poison the queue lock.
//!
//! Lock order (single direction, no cycles): facility state lock first, then
//! the deferred queue lock. No path takes them in the opposite order.

use crate::adapter::{DeferredEffectQueue, ModelResponse, PreparedExecution, RawExecution};
use crate::error::CompositionError;
use crate::execute::CancelDisposition;
use crate::invocation::MonotonicClock;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// The grant this facility was authorized under. Every lease records it.
pub const WORKER_GRANT_ID: &str = "AF-R23B-WORKER-GRANT-001";

/// Hard ceiling: exactly one live facility per process.
pub const MAX_GLOBAL_FACILITIES: usize = 1;
/// Hard ceiling: at most four workers, fixed at construction.
pub const MAX_WORKERS: usize = 4;
/// Hard ceiling: at most one live lease per run at any instant.
pub const MAX_LEASES_PER_RUN: usize = 1;
/// Hard ceiling: at most 32 unsettled jobs (queued + executing + completed
/// but not yet drained).
pub const MAX_UNSETTLED_JOBS: usize = 32;
/// Hard ceiling: one job's request must fit 64 KiB.
pub const MAX_JOB_REQUEST_BYTES: usize = 64 * 1024;
/// Hard ceiling: one job's result must fit 64 KiB.
pub const MAX_JOB_RESULT_BYTES: usize = 64 * 1024;
/// Hard ceiling: unsettled request bytes across all jobs.
pub const MAX_TOTAL_REQUEST_BYTES: usize = 2 * 1024 * 1024;
/// Hard ceiling: unsettled result bytes across all jobs.
pub const MAX_TOTAL_RESULT_BYTES: usize = 2 * 1024 * 1024;

/// The reason a lease was refused before any execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseRefusal {
    /// The facility is closed and issues no new leases.
    Closed,
    /// The global unsettled-job ceiling is exhausted.
    UnsettledCapacity,
    /// The run already holds a live lease.
    RunLeaseHeld,
    /// The attempt key already owns a lease bound to different request
    /// content (conflicting identity), or is retired.
    DuplicateLease,
    /// The attempt key's lifecycle already ended (settled or revoked); the
    /// lease id is spent and can never be re-issued.
    RetiredLease,
    /// The request exceeds the per-job or total request byte reserve.
    RequestBytes,
}

impl LeaseRefusal {
    /// Stable evidence token used in adapter-call outcome rows.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "worker_lease_refused_closed",
            Self::UnsettledCapacity => "worker_lease_refused_capacity",
            Self::RunLeaseHeld => "worker_lease_refused_run_lease",
            Self::DuplicateLease => "worker_lease_refused_duplicate",
            Self::RetiredLease => "worker_lease_refused_retired",
            Self::RequestBytes => "worker_lease_refused_request_bytes",
        }
    }
}

/// The outcome of a successful [`ExecutionFacility::issue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaseIssueOutcome {
    /// A fresh lease was issued and its job enqueued.
    Issued,
    /// The identity already owns a live lease carrying the same request
    /// digest: the submission is an idempotent re-affirmation of the same
    /// job, never a second enqueue.
    AlreadyLive,
}

/// The lifecycle state of one lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseState {
    /// Admitted; a worker has not picked the job up yet.
    Queued,
    /// A worker owns the job and has stamped the real execution start.
    Executing,
    /// The worker finished; the completion waits for the owning handler.
    Completed,
    /// Revoked before any execution: provably never reached the transport.
    Revoked,
    /// Settled: the owning handler drained the completion (or dropped it as
    /// an orphan after the dispatch was already closed).
    Settled,
}

impl LeaseState {
    /// Stable evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Executing => "executing",
            Self::Completed => "completed",
            Self::Revoked => "revoked",
            Self::Settled => "settled",
        }
    }
}

/// R32 execution authority carried by a real Worker lease. These fields are
/// evidence of the already-persisted dispatch permit; they are not a new
/// semantic generation or journal/hash domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerExecutionAuthoritySeal {
    pub run_id: String,
    pub epoch: u64,
    pub owner_generation: u64,
    pub command_dispatch_generation: u64,
    pub attempt_execution_generation: u64,
    pub command_id_hex: String,
    pub command_payload_digest_hex: String,
    pub execution_grant_id: String,
    pub occupancy_digest_hex: String,
    pub dispatch_digest_hex: String,
}

/// Thread-safe revalidation performed after Worker pickup and immediately
/// before the business adapter call. Implementations read current durable
/// ownership, not merely an in-process atomic or caller-supplied fence.
pub(crate) trait JobExecutionAuthority: std::fmt::Debug + Send + Sync {
    fn validate(&self) -> Result<(), String>;
}

/// One execution lease: the facility's ownership record of one admitted job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    /// Length-prefixed attempt key (occurrence, node, attempt) — lease id.
    pub lease_id: String,
    /// Run-scoped queue key of the job.
    pub scoped_key: String,
    /// Owning run.
    pub run_id: String,
    /// Composition component.
    pub component: String,
    /// Authoring node id.
    pub node_id: String,
    /// Reducer occurrence key.
    pub occurrence: String,
    /// Reducer attempt ordinal.
    pub attempt: u32,
    /// Resolved request digest at admission.
    pub request_digest: String,
    /// Adapter seal: the adapter id that will serve the call.
    pub adapter_id: String,
    /// Adapter seal: the implementation digest at admission.
    pub implementation_digest: String,
    /// Adapter seal: the governing profile digest, when sealed.
    pub profile_digest: Option<String>,
    /// The node's invocation policy digest, when configured.
    pub policy_digest: Option<String>,
    /// The execution grant this lease was issued under.
    pub grant_id: String,
    /// Full R32 fence/permit binding, absent for legacy non-R32 jobs.
    pub execution_seal: Option<WorkerExecutionAuthoritySeal>,
    /// Last durable pickup refusal, retained for cleanup/recovery evidence.
    pub authority_refusal: Option<String>,
    /// Admitted request bytes of the job.
    pub request_bytes: usize,
    /// Lifecycle state.
    pub state: LeaseState,
    /// Whether the owning handler has settled the attempt's budget
    /// reservation (released or conservatively consumed) for this lease.
    /// A second cancel after the settlement is `NotPending`, never a
    /// second release or consumption.
    pub budget_settled: bool,
    /// Real monotonic instant a worker stamped execution start.
    pub started_at_ms: Option<u64>,
    /// Real monotonic instant the adapter call finished.
    pub completed_at_ms: Option<u64>,
    /// The worker index that executed (or is executing) the job.
    pub worker: Option<usize>,
}

/// What the worker produced for one job.
pub(crate) struct JobCompletion {
    /// Lease id (attempt key).
    lease_id: String,
    /// Run-scoped queue key.
    scoped_key: String,
    /// Owning run id.
    run_id: String,
    /// The immutable execution snapshot, returned to the owning handler for
    /// its driver-thread bookkeeping.
    prepared: PreparedExecution,
    /// The raw adapter outcome, or a not-executed/over-limit classification.
    outcome: CompletionOutcome,
    /// Real monotonic execution start stamped by the worker.
    started_at_ms: u64,
    /// Real monotonic completion instant stamped by the worker.
    completed_at_ms: u64,
    /// Admitted request bytes (reserve released when the row is drained).
    request_bytes: usize,
    /// Result bytes reserved by this row.
    result_bytes: usize,
}

/// Classification of one worker's outcome.
pub(crate) enum CompletionOutcome {
    /// The adapter call ran; the raw result is carried.
    Executed(RawExecution),
    /// The result envelope exceeded the per-job result byte reserve; the
    /// payload was dropped and the job settles as an output-limit refusal.
    OverLimit,
    /// The cancel path won before the transport call: provably nothing
    /// executed.
    CancelledBeforeStart,
    /// The adapter call panicked; the lease boundary classified it as a
    /// failed attempt whose side effects stay unknown.
    Panicked,
}

impl std::fmt::Debug for CompletionOutcome {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Executed(raw) => formatter.write_fmt(format_args!("Executed({raw:?})")),
            Self::OverLimit => formatter.write_str("OverLimit"),
            Self::CancelledBeforeStart => formatter.write_str("CancelledBeforeStart"),
            Self::Panicked => formatter.write_str("Panicked"),
        }
    }
}

/// Read-only observation of one facility worker thread (Round38): its fixed
/// slot index, real thread name, whether the loop has signalled its final
/// exit, and the real count of jobs that thread executed. Every field is a
/// direct facility observation — never a derived or defaulted value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkerThreadView {
    /// Fixed worker slot index (0..MAX_WORKERS).
    pub index: usize,
    /// Real spawned thread name (`af-worker-{index}`).
    pub name: String,
    /// Whether this thread has left its loop and signalled the final exit.
    pub finished: bool,
    /// Jobs this worker thread actually executed (lifetime counter).
    pub executed_jobs: u64,
}

/// Read-only observation of the facility, taken under the facility lock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FacilityView {
    /// Whether this snapshot carries real facility state. `false` means the
    /// facility lock was poisoned at observation time: every numeric field in
    /// this view is MISSING, not zero, and observation consumers must present
    /// it as unavailable instead of reading the counts (Round38: a missing
    /// observation is never reported as a zero observation).
    pub observation_available: bool,
    /// The grant the facility was constructed under.
    pub grant_id: String,
    /// Fixed worker count.
    pub max_workers: usize,
    /// Workers that have signalled their final exit.
    pub exited_workers: usize,
    /// Workers whose handles were detached at shutdown.
    pub detached_workers: usize,
    /// Whether the facility is closed for new leases.
    pub closed: bool,
    /// The surviving cleanup record of a shutdown that could not join every
    /// worker, when one exists.
    pub cleanup_pending: Option<CleanupPendingView>,
    /// Leases still queued (a worker has not picked them up).
    pub queued_leases: usize,
    /// Leases currently executing on a worker.
    pub executing_leases: usize,
    /// Completions waiting for their owning handler to drain them.
    pub completed_undrained: usize,
    /// Total unsettled jobs (queued + executing + completed undrained).
    pub unsettled_jobs: usize,
    /// Unsettled request bytes currently reserved.
    pub unsettled_request_bytes: usize,
    /// Unsettled result bytes currently reserved.
    pub unsettled_result_bytes: usize,
    /// Per-lease observation in lease-id order.
    pub leases: Vec<Lease>,
    /// Real per-thread observation of every grant-named worker slot.
    pub worker_threads: Vec<WorkerThreadView>,
    /// Lifetime counters.
    pub totals: FacilityTotals,
}

/// Read-only observation of the surviving cleanup record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupPendingView {
    /// When the shutdown gave up joining.
    pub recorded_at_ms: u64,
    /// Workers that were detached instead of joined.
    pub detached_workers: Vec<usize>,
    /// Lease ids whose jobs were still executing at detach time.
    pub executing_lease_ids: Vec<String>,
    /// Undrained completion count left in the channel.
    pub undrained_completions: usize,
}

/// Lifetime counters of the facility. Observation only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FacilityTotals {
    /// Leases issued.
    pub issued: u64,
    /// Completions drained by owning handlers.
    pub drained: u64,
    /// Completions dropped as orphans (dispatch already closed).
    pub orphans_dropped: u64,
    /// Leases revoked before a worker picked them up.
    pub revoked: u64,
    /// Lease issuances refused, per reason.
    pub refused: BTreeMap<String, u64>,
    /// Worker panics caught at the lease boundary.
    pub panics: u64,
    /// Results refused for exceeding the result byte reserve.
    pub over_limit_results: u64,
}

/// The facility's shared core: the state every worker and every driver
/// thread synchronizes on. Workers hold a strong count; the facility's own
/// lifetime is governed by close() and the global slot, never by worker
/// exit.
struct FacilityCore {
    state: Mutex<FacilityState>,
    /// Workers wait here for jobs; close() wakes them.
    job_signal: Condvar,
}

struct FacilityState {
    /// Live lease records (every state) by lease id.
    leases: BTreeMap<String, Lease>,
    /// Cancel flags by lease id; the worker job holds a clone.
    cancel_flags: BTreeMap<String, Arc<AtomicBool>>,
    /// Bounded job queue in admission order.
    jobs: VecDeque<Job>,
    /// Bounded completion channel in completion order.
    completions: VecDeque<JobCompletion>,
    /// Unsettled request bytes reserved.
    request_bytes: usize,
    /// Unsettled result bytes reserved by undrained completions.
    result_bytes: usize,
    /// Closed for new leases.
    closed: bool,
    /// Workers exit after their current job.
    closing: bool,
    /// Per-worker exit signals (the observable truth, even after detach).
    worker_done: Vec<Arc<AtomicBool>>,
    /// Per-worker handles; taken (forgotten) on detach.
    worker_handles: Vec<Option<std::thread::JoinHandle<()>>>,
    /// Per-worker executed counters.
    worker_executed: Vec<AtomicU64>,
    /// Workers detached at shutdown.
    detached: BTreeSet<usize>,
    /// The surviving cleanup record, when a join window expired.
    cleanup_pending: Option<CleanupPendingView>,
    /// Lifetime counters.
    totals: FacilityTotals,
}

impl std::fmt::Debug for JobCompletion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JobCompletion")
            .field("lease_id", &self.lease_id)
            .field("scoped_key", &self.scoped_key)
            .field("run_id", &self.run_id)
            .field("outcome", &self.outcome)
            .field("started_at_ms", &self.started_at_ms)
            .field("completed_at_ms", &self.completed_at_ms)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for FacilityCore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("FacilityCore")
    }
}

/// One queued job handed to a worker.
pub(crate) struct Job {
    lease_id: String,
    scoped_key: String,
    run_id: String,
    prepared: PreparedExecution,
    queue: Arc<Mutex<DeferredEffectQueue>>,
    clock: MonotonicClock,
    cancel_flag: Arc<AtomicBool>,
    request_bytes: usize,
    execution_authority: Option<Arc<dyn JobExecutionAuthority>>,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Job")
            .field("lease_id", &self.lease_id)
            .field("scoped_key", &self.scoped_key)
            .field("run_id", &self.run_id)
            .finish_non_exhaustive()
    }
}

/// The single global bounded in-process execution facility.
#[derive(Debug)]
pub struct ExecutionFacility {
    core: Arc<FacilityCore>,
    /// The facility's shared monotonic clock (the same instance the owning
    /// runs and the deferred host observe).
    clock: MonotonicClock,
}

impl ExecutionFacility {
    /// Returns the live global facility, when one is installed.
    #[must_use]
    pub fn global() -> Option<Arc<ExecutionFacility>> {
        let slot = global_slot().lock().ok()?;
        slot.as_ref().map(Arc::clone)
    }

    /// Authority-sensitive global discovery. Unlike observational `global`, a
    /// poisoned slot is an error and can never be treated as no Worker owner.
    pub(crate) fn global_checked() -> Result<Option<Arc<ExecutionFacility>>, CompositionError> {
        let slot = global_slot().lock().map_err(|_| {
            CompositionError::new("worker_facility_poisoned", "global facility lock poisoned")
        })?;
        Ok(slot.as_ref().map(Arc::clone))
    }

    /// Installs the global facility under the grant ceilings. Refused while a
    /// previous facility is still installed and not fully shut down — one
    /// facility at a time, and never while any of its workers may still run.
    ///
    /// # Errors
    /// [`CompositionError`] when a live facility already exists.
    pub fn install_global(
        clock: MonotonicClock,
    ) -> Result<Arc<ExecutionFacility>, CompositionError> {
        let mut slot = global_slot().lock().map_err(|_| {
            CompositionError::new("worker_facility_poisoned", "global facility lock poisoned")
        })?;
        if let Some(existing) = slot.as_ref()
            && !existing.is_fully_shutdown()
        {
            return Err(CompositionError::new(
                "worker_facility_exists",
                "the single authorized worker facility is already installed",
            ));
        }
        // Build while uniquely owned so the workers can be spawned with the
        // final Arc before the facility becomes globally visible.
        let mut facility = Arc::new(Self {
            core: Arc::new(FacilityCore {
                state: Mutex::new(FacilityState {
                    leases: BTreeMap::new(),
                    cancel_flags: BTreeMap::new(),
                    jobs: VecDeque::new(),
                    completions: VecDeque::new(),
                    request_bytes: 0,
                    result_bytes: 0,
                    closed: false,
                    closing: false,
                    worker_done: (0..MAX_WORKERS)
                        .map(|_| Arc::new(AtomicBool::new(false)))
                        .collect(),
                    worker_handles: Vec::new(),
                    worker_executed: (0..MAX_WORKERS).map(|_| AtomicU64::new(0)).collect(),
                    detached: BTreeSet::new(),
                    cleanup_pending: None,
                    totals: FacilityTotals::default(),
                }),
                job_signal: Condvar::new(),
            }),
            clock,
        });
        if let Some(inner) = Arc::get_mut(&mut facility) {
            inner.spawn_workers();
        }
        *slot = Some(Arc::clone(&facility));
        Ok(facility)
    }

    /// Spawns exactly the grant-named worker count. Join handles stay owned
    /// by the facility; nothing is detached here. Called once, while the
    /// facility Arc is still uniquely owned.
    fn spawn_workers(&mut self) {
        let done_handles: Vec<Arc<AtomicBool>> = {
            let state = self.core.state.lock().expect("facility state at spawn");
            state.worker_done.iter().map(Arc::clone).collect()
        };
        for (index, done) in done_handles.iter().enumerate() {
            let core = Arc::clone(&self.core);
            let done = Arc::clone(done);
            let handle = std::thread::Builder::new()
                .name(format!("af-worker-{index}"))
                .spawn(move || worker_loop(index, &core, &done))
                .expect("worker thread spawn");
            self.core
                .state
                .lock()
                .expect("facility state at spawn")
                .worker_handles
                .push(Some(handle));
        }
    }

    /// Whether the facility is closed, every worker has signalled its final
    /// exit, and no cleanup record is outstanding. Only then may another
    /// facility be installed.
    #[must_use]
    pub fn is_fully_shutdown(&self) -> bool {
        let Ok(state) = self.core.state.lock() else {
            return false;
        };
        state.closed
            && state
                .worker_done
                .iter()
                .all(|done| done.load(Ordering::Acquire))
            && state.cleanup_pending.is_none()
    }

    /// Issues one lease and enqueues one immutable execution job. The job
    /// keeps its request reserve (unsettled bytes) until it settles.
    ///
    /// The identity check and the commit share ONE critical section: a lease
    /// that passes admission is inserted, reserved, and enqueued under the
    /// same guard that ran the checks, so two concurrent issuances of the
    /// same identity can never both enqueue (the Round24 double-lock window
    /// is closed structurally, not by retry).
    ///
    /// A duplicate submission of a LIVE identity carrying the same request
    /// digest answers `AlreadyLive` — the existing real state — without
    /// counting a refusal or enqueueing a second job. The same identity with
    /// a different request digest is a conflict and is refused. A retired
    /// (settled or revoked) identity is spent and refuses re-issue.
    ///
    /// # Errors
    /// [`CompositionError`] naming the exact refusal when any grant ceiling
    /// binds or the identity conflicts with an existing lease.
    pub(crate) fn issue(
        &self,
        lease: LeaseSpec,
        prepared: PreparedExecution,
        queue: Arc<Mutex<DeferredEffectQueue>>,
    ) -> Result<LeaseIssueOutcome, CompositionError> {
        let mut state = self.core.state.lock().map_err(|_| {
            CompositionError::new("worker_facility_poisoned", "facility lock poisoned")
        })?;
        let refusal = if state.closed || state.closing {
            Some(LeaseRefusal::Closed)
        } else if let Some(existing) = state.leases.get(&lease.lease_id) {
            if existing.request_digest != lease.request_digest {
                // One lease identity binds exactly one request content.
                Some(LeaseRefusal::DuplicateLease)
            } else if matches!(existing.state, LeaseState::Settled | LeaseState::Revoked) {
                // The identity's lifecycle ended; its job can never run
                // again, so an AlreadyLive answer would park the caller on a
                // completion that will never be drained.
                Some(LeaseRefusal::RetiredLease)
            } else {
                // Live (Queued/Executing/Completed) with the same request:
                // the existing real state already covers this submission.
                return Ok(LeaseIssueOutcome::AlreadyLive);
            }
        } else {
            None
        };
        let refusal = refusal.or_else(|| {
            (state.leases.values().any(|existing| {
                existing.run_id == lease.run_id
                    && matches!(existing.state, LeaseState::Queued | LeaseState::Executing)
            }) || live_leases_of(&state, &lease.run_id) >= MAX_LEASES_PER_RUN)
                .then_some(LeaseRefusal::RunLeaseHeld)
        });
        let refusal = refusal.or_else(|| {
            (unsettled(&state) >= MAX_UNSETTLED_JOBS).then_some(LeaseRefusal::UnsettledCapacity)
        });
        let refusal = refusal.or_else(|| {
            (lease.request_bytes > MAX_JOB_REQUEST_BYTES
                || state.request_bytes.saturating_add(lease.request_bytes)
                    > MAX_TOTAL_REQUEST_BYTES)
                .then_some(LeaseRefusal::RequestBytes)
        });
        let Some(reason) = refusal else {
            let lease_id = lease.lease_id.clone();
            let cancel_flag = Arc::new(AtomicBool::new(false));
            let record = Lease {
                lease_id: lease_id.clone(),
                scoped_key: lease.scoped_key.clone(),
                run_id: lease.run_id.clone(),
                component: lease.component,
                node_id: lease.node_id,
                occurrence: lease.occurrence,
                attempt: lease.attempt,
                request_digest: lease.request_digest,
                adapter_id: lease.adapter_id,
                implementation_digest: lease.implementation_digest,
                profile_digest: lease.profile_digest,
                policy_digest: lease.policy_digest,
                grant_id: lease.execution_seal.as_ref().map_or_else(
                    || WORKER_GRANT_ID.to_owned(),
                    |seal| seal.execution_grant_id.clone(),
                ),
                execution_seal: lease.execution_seal.clone(),
                authority_refusal: None,
                request_bytes: lease.request_bytes,
                state: LeaseState::Queued,
                budget_settled: false,
                started_at_ms: None,
                completed_at_ms: None,
                worker: None,
            };
            state.leases.insert(lease_id.clone(), record);
            state
                .cancel_flags
                .insert(lease_id.clone(), Arc::clone(&cancel_flag));
            state.request_bytes = state.request_bytes.saturating_add(lease.request_bytes);
            state.totals.issued += 1;
            state.jobs.push_back(Job {
                lease_id,
                scoped_key: lease.scoped_key,
                run_id: lease.run_id,
                prepared,
                queue,
                clock: self.clock.clone(),
                cancel_flag,
                request_bytes: lease.request_bytes,
                execution_authority: lease.execution_authority,
            });
            drop(state);
            self.core.job_signal.notify_one();
            return Ok(LeaseIssueOutcome::Issued);
        };
        *state
            .totals
            .refused
            .entry(reason.as_str().to_owned())
            .or_insert(0) += 1;
        drop(state);
        Err(CompositionError::new(
            reason.as_str(),
            format!("the facility refused the lease: {}", reason.as_str()),
        ))
    }

    /// Cancels one lease before its result was drained. A queued lease is
    /// revoked — provably never executed (the revocation and any worker
    /// pickup linearize on the facility lock, so a job is either revoked or
    /// executing, never both). An executing lease only receives the
    /// cooperative cancel flag and stays Unknown. A completed lease is
    /// already outside cancellation. Returns `None` when no lease record
    /// exists, so the caller falls back to the queue's own disposition.
    #[must_use]
    pub(crate) fn cancel_lease(&self, lease_id: &str) -> Option<CancelDisposition> {
        let mut state = self.core.state.lock().ok()?;
        let (current_state, request_bytes, budget_settled) = {
            let lease = state.leases.get(lease_id)?;
            (lease.state, lease.request_bytes, lease.budget_settled)
        };
        let disposition = match current_state {
            LeaseState::Queued | LeaseState::Revoked if !budget_settled => {
                // Provably never executed and the reservation is unsettled:
                // the honest answer is a guaranteed non-delivery.
                CancelDisposition::Cancelled
            }
            LeaseState::Executing => CancelDisposition::Unknown,
            LeaseState::Queued
            | LeaseState::Revoked
            | LeaseState::Completed
            | LeaseState::Settled => CancelDisposition::NotPending,
        };
        match disposition {
            CancelDisposition::Cancelled => {
                // Provably never executed: the lease is revoked and the
                // reserved request bytes are released exactly once — here
                // when the job was still queued, through the worker's
                // CancelledBeforeStart completion when it was already
                // popped.
                let lease = state.leases.get_mut(lease_id)?;
                lease.state = LeaseState::Revoked;
                lease.completed_at_ms = Some(self.clock.now_ms());
                if current_state == LeaseState::Queued {
                    if let Some(index) = state.jobs.iter().position(|job| job.lease_id == lease_id)
                    {
                        state.jobs.remove(index);
                        state.request_bytes = state.request_bytes.saturating_sub(request_bytes);
                    }
                }
                state.totals.revoked += 1;
                state.cancel_flags.remove(lease_id);
                // A Revoked lease whose completion never drains keeps its
                // request reserve until settle; a close()-revoked lease has
                // already released it. Saturating subtraction keeps this
                // honest either way; the drained CancelledBeforeStart row
                // carries the reserve only once.
            }
            CancelDisposition::Unknown => {
                // Termination is not guaranteed: the cooperative cancel flag
                // reaches the worker, which skips the business call if it
                // has not started it yet.
                if let Some(flag) = state.cancel_flags.get(lease_id) {
                    flag.store(true, Ordering::Release);
                }
                state.cancel_flags.remove(lease_id);
            }
            CancelDisposition::NotPending => {}
        }
        Some(disposition)
    }

    /// Marks one lease's budget reservation as settled by the owning
    /// handler. A later cancel of the same attempt is then `NotPending`:
    /// the reservation can never be released or consumed a second time.
    pub(crate) fn mark_budget_settled(&self, lease_id: &str) {
        if let Ok(mut state) = self.core.state.lock()
            && let Some(lease) = state.leases.get_mut(lease_id)
        {
            lease.budget_settled = true;
        }
    }

    /// Read-only cancellation disposition of one lease without changing it.
    #[must_use]
    pub(crate) fn cancel_disposition_of(&self, lease_id: &str) -> Option<CancelDisposition> {
        let state = self.core.state.lock().ok()?;
        match state.leases.get(lease_id)?.state {
            LeaseState::Queued => Some(CancelDisposition::Cancelled),
            LeaseState::Executing => Some(CancelDisposition::Unknown),
            LeaseState::Completed | LeaseState::Revoked | LeaseState::Settled => {
                Some(CancelDisposition::NotPending)
            }
        }
    }

    /// Read-only identity probe of one lease: its lifecycle state and the
    /// request digest it is bound to. The owning handler uses this to answer
    /// a duplicate submission with the existing real state instead of
    /// re-issuing (no refusal storm), and to refuse different request
    /// content under one lease identity.
    #[must_use]
    pub(crate) fn lease_probe(&self, lease_id: &str) -> Option<(LeaseState, String)> {
        let state = self.core.state.lock().ok()?;
        let lease = state.leases.get(lease_id)?;
        Some((lease.state, lease.request_digest.clone()))
    }

    /// Whether this run still owns live facility work: any unsettled lease
    /// (queued, executing or completed-undrained) or any completion row
    /// waiting for this run's drain. Pure wait turns while this holds do not
    /// consume the driver's finite step budget.
    #[must_use]
    pub(crate) fn has_live_work_for(&self, run_id: &str) -> bool {
        self.has_live_work_for_checked(run_id).unwrap_or(true)
    }

    /// Authority-sensitive live-work proof. A poisoned state lock is not an
    /// empty facility and can never authorize OwnerRelease.
    pub(crate) fn has_live_work_for_checked(&self, run_id: &str) -> Result<bool, CompositionError> {
        let state = self.core.state.lock().map_err(|_| {
            CompositionError::new(
                "worker_facility_state_poisoned",
                "cannot prove Run Worker resources are disposed",
            )
        })?;
        Ok(state.leases.values().any(|lease| {
            lease.run_id == run_id
                && matches!(
                    lease.state,
                    LeaseState::Queued | LeaseState::Executing | LeaseState::Completed
                )
        }) || state.completions.iter().any(|row| row.run_id == run_id))
    }

    /// Drains every completion of one run. Rows are removed from the channel
    /// and their leases settle exactly once; the request and result byte
    /// reserves are released here. The owning handler decides per row
    /// whether the dispatch is still live (park the reply into the host
    /// inbox) or an orphan (already closed by cancel or timeout — drop it
    /// without touching any budget) and reports orphans back.
    #[must_use]
    pub(crate) fn take_completions(&self, run_id: &str) -> Vec<DrainedCompletion> {
        let Ok(mut state) = self.core.state.lock() else {
            return Vec::new();
        };

        let mut drained = Vec::new();
        let mut remaining = VecDeque::new();
        while let Some(completion) = state.completions.pop_front() {
            if completion.run_id == run_id {
                if let Some(lease) = state.leases.get_mut(&completion.lease_id)
                    && lease.state == LeaseState::Completed
                {
                    lease.state = LeaseState::Settled;
                }
                state.request_bytes = state.request_bytes.saturating_sub(completion.request_bytes);
                state.result_bytes = state.result_bytes.saturating_sub(completion.result_bytes);
                state.totals.drained += 1;
                drained.push(DrainedCompletion {
                    lease_id: completion.lease_id,
                    scoped_key: completion.scoped_key,
                    outcome: completion.outcome,
                    prepared: completion.prepared,
                    started_at_ms: completion.started_at_ms,
                    completed_at_ms: completion.completed_at_ms,
                });
            } else {
                remaining.push_back(completion);
            }
        }
        state.completions = remaining;
        drained
    }

    /// Records that a drained completion was an orphan: its dispatch was
    /// already closed by cancel or timeout, so the reply is dropped without
    /// touching any budget or inbox.
    pub(crate) fn record_orphan(&self) {
        if let Ok(mut state) = self.core.state.lock() {
            state.totals.orphans_dropped += 1;
        }
    }

    /// Closes the facility: no new leases; every queued job is revoked (it
    /// stays pending in the deferred host for the owner's own deadline or
    /// cancel path — never fabricated); executing jobs finish their current
    /// adapter call; every worker that exits inside the join window is
    /// joined. A worker that does not exit inside the window is detached and
    /// recorded in a queryable `CleanupPending` — detach is never presented
    /// as a stop. Returns the cleanup record when one had to be kept.
    pub fn close(&self, join_window_ms: u64) -> Option<CleanupPendingView> {
        {
            let mut state = self.core.state.lock().ok()?;
            state.closed = true;
            state.closing = true;
            // Revoke every queued lease: workers will never see them, and
            // the owner's own queue-phase deadline or cancel path closes the
            // dispatch honestly.
            let queued: Vec<(String, usize)> = state
                .jobs
                .iter()
                .filter_map(|job| {
                    state.leases.get(&job.lease_id).and_then(|lease| {
                        (lease.state == LeaseState::Queued)
                            .then(|| (job.lease_id.clone(), lease.request_bytes))
                    })
                })
                .collect();
            for (lease_id, request_bytes) in queued {
                if let Some(lease) = state.leases.get_mut(&lease_id)
                    && lease.state == LeaseState::Queued
                {
                    lease.state = LeaseState::Revoked;
                    lease.completed_at_ms = Some(self.clock.now_ms());
                }
                state.totals.revoked += 1;
                state.request_bytes = state.request_bytes.saturating_sub(request_bytes);
                state.jobs.retain(|job| job.lease_id != lease_id);
                state.cancel_flags.remove(&lease_id);
            }
        }
        // Wake every waiting worker; they observe closing and exit after
        // their current job. Workers never wait on the host, so this
        // ordering cannot deadlock.
        self.core.job_signal.notify_all();
        let started = Instant::now();
        let window = Duration::from_millis(join_window_ms.max(1));
        loop {
            let all_done = self.core.state.lock().map_or(true, |state| {
                state
                    .worker_done
                    .iter()
                    .all(|done| done.load(Ordering::Acquire))
            });
            if all_done || started.elapsed() >= window {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut state = self.core.state.lock().ok()?;
        let mut detached = Vec::new();
        let mut executing_leases = Vec::new();
        for index in 0..state.worker_done.len() {
            if state.worker_done[index].load(Ordering::Acquire) {
                // Exit signalled: the join returns immediately.
                if let Some(slot) = state.worker_handles.get_mut(index) {
                    if let Some(handle) = slot.take() {
                        let _ = handle.join();
                    }
                }
            } else {
                // Not exited inside the window: detach honestly and record.
                if let Some(slot) = state.worker_handles.get_mut(index)
                    && let Some(handle) = slot.take()
                {
                    std::mem::forget(handle);
                }
                state.detached.insert(index);
                detached.push(index);
            }
        }
        if detached.is_empty() {
            // Every previously detached worker has now signalled exit and all
            // available handles were joined: the historical cleanup record is
            // no longer a live-resource claim and must not poison later close.
            state.cleanup_pending = None;
            return None;
        }
        for lease in state.leases.values() {
            if lease.state == LeaseState::Executing {
                executing_leases.push(lease.lease_id.clone());
            }
        }
        let record = CleanupPendingView {
            recorded_at_ms: self.clock.now_ms(),
            detached_workers: detached,
            executing_lease_ids: executing_leases,
            undrained_completions: state.completions.len(),
        };
        state.cleanup_pending = Some(record.clone());
        Some(record)
    }

    /// Debug-only deterministic fault seam for the dedicated poisoned-view
    /// integration target. It is absent from release builds and performs no
    /// business execution: the caller uses `catch_unwind` to contain the
    /// poison, then observes the public `view()` boundary.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn poison_observation_lock_for_test(&self) {
        let _held = self.core.state.lock().expect("facility lock before test poison");
        std::panic::panic_any("poison the facility observation lock for integration test");
    }

    /// Read-only observation snapshot.
    ///
    /// A poisoned facility lock yields an UNAVAILABLE view: the numeric
    /// fields keep their default values only as placeholders and
    /// [`FacilityView::observation_available`] is `false`, so no consumer can
    /// mistake missing data for a real zero (Round38 observation contract).
    #[must_use]
    pub fn view(&self) -> FacilityView {
        let Ok(state) = self.core.state.lock() else {
            return FacilityView {
                observation_available: false,
                ..FacilityView::default()
            };
        };
        let exited_workers = state
            .worker_done
            .iter()
            .filter(|done| done.load(Ordering::Acquire))
            .count();
        let worker_threads = (0..state.worker_executed.len())
            .map(|index| WorkerThreadView {
                index,
                name: format!("af-worker-{index}"),
                finished: state
                    .worker_done
                    .get(index)
                    .is_some_and(|done| done.load(Ordering::Acquire)),
                executed_jobs: state.worker_executed[index].load(Ordering::Relaxed),
            })
            .collect();
        FacilityView {
            observation_available: true,
            grant_id: WORKER_GRANT_ID.to_owned(),
            max_workers: MAX_WORKERS,
            worker_threads,
            exited_workers,
            detached_workers: state.detached.len(),
            closed: state.closed,
            cleanup_pending: state.cleanup_pending.clone(),
            queued_leases: state
                .leases
                .values()
                .filter(|lease| lease.state == LeaseState::Queued)
                .count(),
            executing_leases: state
                .leases
                .values()
                .filter(|lease| lease.state == LeaseState::Executing)
                .count(),
            completed_undrained: state.completions.len(),
            unsettled_jobs: unsettled(&state),
            unsettled_request_bytes: state.request_bytes,
            unsettled_result_bytes: state.result_bytes,
            leases: state.leases.values().cloned().collect(),
            totals: state.totals.clone(),
        }
    }

    /// The facility's shared monotonic clock.
    #[must_use]
    pub fn clock(&self) -> &MonotonicClock {
        &self.clock
    }
}

/// The admitted-lease specification the handler presents at issue time.
#[derive(Debug, Clone)]
pub(crate) struct LeaseSpec {
    /// Length-prefixed attempt key (occurrence, node, attempt).
    pub lease_id: String,
    /// Run-scoped queue key.
    pub scoped_key: String,
    /// Owning run.
    pub run_id: String,
    /// Composition component.
    pub component: String,
    /// Authoring node id.
    pub node_id: String,
    /// Reducer occurrence key.
    pub occurrence: String,
    /// Reducer attempt ordinal.
    pub attempt: u32,
    /// Resolved request digest at admission.
    pub request_digest: String,
    /// Adapter seal.
    pub adapter_id: String,
    /// Adapter implementation digest.
    pub implementation_digest: String,
    /// Governing profile digest, when sealed.
    pub profile_digest: Option<String>,
    /// Node policy digest, when configured.
    pub policy_digest: Option<String>,
    /// Full R32 permit seal, when executing under Round32 authority.
    pub execution_seal: Option<WorkerExecutionAuthoritySeal>,
    /// Durable pickup revalidator tied to the same dispatch permit.
    pub execution_authority: Option<Arc<dyn JobExecutionAuthority>>,
    /// Admitted request bytes.
    pub request_bytes: usize,
}

/// One completion handed back to its owning handler by a drain.
pub(crate) struct DrainedCompletion {
    /// Lease id (attempt key).
    pub lease_id: String,
    /// Run-scoped queue key.
    pub scoped_key: String,
    /// The worker's classified outcome.
    pub outcome: CompletionOutcome,
    /// The immutable execution snapshot returned for bookkeeping.
    pub prepared: PreparedExecution,
    /// Real execution start.
    pub started_at_ms: u64,
    /// Real completion instant.
    pub completed_at_ms: u64,
}

impl std::fmt::Debug for DrainedCompletion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DrainedCompletion")
            .field("lease_id", &self.lease_id)
            .field("scoped_key", &self.scoped_key)
            .field("outcome", &self.outcome)
            .field("started_at_ms", &self.started_at_ms)
            .field("completed_at_ms", &self.completed_at_ms)
            .finish_non_exhaustive()
    }
}

fn unsettled(state: &FacilityState) -> usize {
    state
        .leases
        .values()
        .filter(|lease| {
            matches!(
                lease.state,
                LeaseState::Queued | LeaseState::Executing | LeaseState::Completed
            )
        })
        .count()
}

fn live_leases_of(state: &FacilityState, run_id: &str) -> usize {
    state
        .leases
        .values()
        .filter(|lease| {
            lease.run_id == run_id
                && matches!(lease.state, LeaseState::Queued | LeaseState::Executing)
        })
        .count()
}

fn global_slot() -> &'static Mutex<Option<Arc<ExecutionFacility>>> {
    static SLOT: std::sync::OnceLock<Mutex<Option<Arc<ExecutionFacility>>>> =
        std::sync::OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// The worker loop. Takes jobs issued through the facility lock, stamps the
/// real execution start into the deferred host, runs exactly the adapter call
/// of the immutable snapshot, and parks the classified completion in the
/// facility channel. Nothing else: no handler, reducer or project state.
fn worker_loop(index: usize, core: &FacilityCore, done: &AtomicBool) {
    loop {
        let job = {
            let Ok(mut state) = core.state.lock() else {
                break;
            };
            loop {
                if let Some(job) = state.jobs.pop_front() {
                    break Some(job);
                }
                if state.closing {
                    break None;
                }
                state = match core
                    .job_signal
                    .wait_timeout(state, Duration::from_millis(20))
                {
                    Ok((state, _)) => state,
                    Err(_) => break None,
                };
            }
        };
        let Some(job) = job else {
            // Closing with an empty queue: signal the final exit and leave.
            if let Ok(state) = core.state.lock() {
                state.worker_done[index].store(true, Ordering::Release);
            }
            break;
        };
        execute_job(index, core, job);
        if let Ok(state) = core.state.lock() {
            state.worker_executed[index].fetch_add(1, Ordering::Relaxed);
        }
        // Loop again; closing is re-checked on the next empty wait.
    }
    done.store(true, Ordering::Release);
}

/// Atomic pickup of one popped job: transitions exactly `Queued ->
/// Executing` under one facility-lock critical section and answers whether
/// the worker may execute. The Round24 window — Queued check here, Executing
/// migration there, with a cancel able to revoke in between and the worker
/// blindly overwriting `Revoked` back to `Executing` — is closed
/// structurally: a lease revoked in the pop-to-pickup window is never
/// executed and never flipped back; the cancel linearizes either fully
/// before or fully after the pickup on the same mutex.
fn pickup_job(core: &FacilityCore, job: &Job, index: usize, started_at_ms: u64) -> bool {
    let Ok(mut state) = core.state.lock() else {
        return false;
    };
    if !matches!(
        state.leases.get(&job.lease_id).map(|lease| lease.state),
        Some(LeaseState::Queued)
    ) {
        return false;
    }
    if let Some(authority) = &job.execution_authority
        && let Err(reason) = authority.validate()
    {
        if let Some(lease) = state.leases.get_mut(&job.lease_id) {
            lease.state = LeaseState::Revoked;
            lease.completed_at_ms = Some(started_at_ms);
            lease.authority_refusal = Some(reason);
        }
        *state
            .totals
            .refused
            .entry("stale_execution_authority".to_owned())
            .or_insert(0) += 1;
        return false;
    }
    if let Some(lease) = state.leases.get_mut(&job.lease_id) {
        lease.state = LeaseState::Executing;
        lease.started_at_ms = Some(started_at_ms);
        lease.worker = Some(index);
    }
    true
}

/// Executes one job: atomic pickup, real start stamp, cooperative-cancel
/// gate, the adapter call under a panic boundary, real completion stamp,
/// classified push.
fn execute_job(index: usize, core: &FacilityCore, job: Job) {
    let started_at_ms = job.clock.now_ms();
    if !pickup_job(core, &job, index, started_at_ms) {
        push_completion(core, job, 0, 0, CompletionOutcome::CancelledBeforeStart);
        return;
    }
    // Real Started is produced by the worker, not by the dispatching driver.
    if let Ok(mut queue) = job.queue.lock() {
        queue.execution_started(&job.scoped_key, started_at_ms);
    }
    // Cooperative cancel gate before the business call: the flag is only set
    // for leases whose handler already settled the attempt conservatively,
    // so skipping the call cannot produce a second settlement.
    if job.cancel_flag.load(Ordering::Acquire) {
        push_completion(
            core,
            job,
            started_at_ms,
            started_at_ms,
            CompletionOutcome::CancelledBeforeStart,
        );
        return;
    }
    let Ok(raw) = catch_unwind(AssertUnwindSafe(|| perform_execution(&job.prepared))) else {
        // The lease boundary caught the panic: classified, counted, and
        // the worker lives on.
        if let Ok(mut state) = core.state.lock() {
            state.totals.panics += 1;
        }
        push_completion(
            core,
            job,
            started_at_ms,
            started_at_ms,
            CompletionOutcome::Panicked,
        );
        return;
    };
    let completed_at_ms = job.clock.now_ms();
    // Result byte reserve: an over-limit payload never crosses the channel;
    // the job settles as an honest output-limit refusal.
    let outcome = if raw_envelope_bytes(&job.prepared, &raw) > MAX_JOB_RESULT_BYTES {
        if let Ok(mut state) = core.state.lock() {
            state.totals.over_limit_results += 1;
        }
        CompletionOutcome::OverLimit
    } else {
        CompletionOutcome::Executed(raw)
    };
    push_completion(core, job, started_at_ms, completed_at_ms, outcome);
}

/// Parks one classified completion in the bounded channel. The channel holds
/// at most one row per unsettled lease (the grant's job ceiling bounds it),
/// so this push never blocks and never drops.
fn push_completion(
    core: &FacilityCore,
    job: Job,
    started_at_ms: u64,
    completed_at_ms: u64,
    outcome: CompletionOutcome,
) {
    let Ok(mut state) = core.state.lock() else {
        return;
    };
    let result_bytes = match &outcome {
        CompletionOutcome::Executed(raw) => {
            raw_envelope_bytes(&job.prepared, raw).min(MAX_JOB_RESULT_BYTES)
        }
        _ => 0,
    };
    if let Some(lease) = state.leases.get_mut(&job.lease_id)
        && matches!(lease.state, LeaseState::Executing | LeaseState::Queued)
    {
        lease.state = LeaseState::Completed;
        lease.completed_at_ms = Some(completed_at_ms);
    }
    state.result_bytes = state.result_bytes.saturating_add(result_bytes);
    state.completions.push_back(JobCompletion {
        lease_id: job.lease_id,
        scoped_key: job.scoped_key,
        run_id: job.run_id,
        prepared: job.prepared,
        outcome,
        started_at_ms,
        completed_at_ms,
        request_bytes: job.request_bytes,
        result_bytes,
    });
}

/// Runs exactly the adapter call of one immutable snapshot. No handler or
/// reducer state is touched. The only reason this can "fail to produce" a
/// response is a sealed adapter declining profile execution, which the raw
/// carries as `None` for the driver's own classification.
pub(crate) fn perform_execution(prepared: &PreparedExecution) -> RawExecution {
    match prepared {
        PreparedExecution::Model {
            adapter,
            typed,
            sealed,
            tool_executions,
            ..
        } => RawExecution::Model(match sealed {
            Some(profile) => adapter.invoke_with_profile(typed, profile, *tool_executions),
            None => Some(adapter.invoke(typed)),
        }),
        PreparedExecution::Tool { adapter, typed, .. } => {
            RawExecution::Tool(adapter.invoke(typed), typed.tool.clone())
        }
        PreparedExecution::NoCall { .. } => RawExecution::Model(None),
    }
}

/// The wire-envelope size of one raw outcome under its own preparation, for
/// the facility's result-byte reserve.
fn raw_envelope_bytes(prepared: &PreparedExecution, raw: &RawExecution) -> usize {
    match (prepared, raw) {
        (_, RawExecution::Model(Some(ModelResponse::Action(action)))) => action.to_envelope().len(),
        (_, RawExecution::Model(_)) => 0,
        (_, RawExecution::Tool(result, tool)) => result.to_envelope(tool).len(),
    }
}

/// Silence the unused-constant lint for the documented facility ceiling; the
/// single-facility rule is enforced structurally by the global slot.
const _: () = assert!(MAX_GLOBAL_FACILITIES == 1);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{AdapterCall, DeferredEffectQueue, PreparedExecution};
    use crate::execute::{CancelDisposition, InvocationReply};
    use std::sync::Mutex as StdMutex;
    use std::sync::{Arc, Mutex};

    /// Serializes the facility-using tests against the one process-global
    /// facility (the Round23-B/24 pattern).
    static TEST_MUTEX: StdMutex<()> = StdMutex::new(());

    /// Closes the global facility if this test installed one, so the next
    /// serialized test can install its own.
    fn close_global_facility() {
        if let Some(facility) = ExecutionFacility::global() {
            let _ = facility.close(1000);
        }
    }

    fn prepared_no_call(run: &str, index: usize) -> PreparedExecution {
        PreparedExecution::NoCall {
            records: vec![AdapterCall {
                run_id: Some(run.to_owned()),
                occurrence: format!("occ-{index}"),
                invocation_id: crate::adapter::invocation_key(&[
                    &format!("occ-{index}"),
                    "node",
                    "1",
                ]),
                component: "c".to_owned(),
                adapter_id: "a".to_owned(),
                implementation_digest: "d".to_owned(),
                kind: "tool",
                attempt: 1,
                request_digest: format!("req-{index}"),
                profile_digest: None,
                tool_definition: None,
                outcome: "refused-before-dispatch".to_owned(),
            }],
            model_call_on_sync: None,
            reply: InvocationReply::Succeeded {
                output: "unused".to_owned(),
            },
        }
    }

    fn lease_spec(index: usize) -> LeaseSpec {
        LeaseSpec {
            lease_id: format!("lease-{index}"),
            scoped_key: format!("run-{index}|inv-{index}"),
            run_id: format!("run-{index}"),
            component: "c".to_owned(),
            node_id: "node".to_owned(),
            occurrence: format!("occ-{index}"),
            attempt: 1,
            request_digest: format!("req-{index}"),
            adapter_id: "a".to_owned(),
            implementation_digest: "d".to_owned(),
            profile_digest: None,
            policy_digest: None,
            execution_seal: None,
            execution_authority: None,
            request_bytes: 16,
        }
    }

    /// Round24 prerequisite counterexample (goal §三.2): the 33rd unsettled
    /// job is refused at the facility boundary, and neither close semantics
    /// nor budget marking can fake capacity that was never legally released.
    #[test]
    fn unsettled_capacity_refuses_the_thirty_third_job() {
        let _guard = TEST_MUTEX.lock().expect("test mutex");
        let facility = ExecutionFacility::install_global(MonotonicClock::system())
            .expect("single facility install");
        let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
        for index in 0..MAX_UNSETTLED_JOBS {
            facility
                .issue(
                    lease_spec(index),
                    prepared_no_call(&format!("run-{index}"), index),
                    Arc::clone(&queue),
                )
                .expect("issue up to the unsettled capacity");
        }
        let view = facility.view();
        assert_eq!(view.unsettled_jobs, MAX_UNSETTLED_JOBS);
        // The 33rd job is refused by capacity, before any execution.
        let refused = facility.issue(
            lease_spec(MAX_UNSETTLED_JOBS),
            prepared_no_call("run-over", MAX_UNSETTLED_JOBS),
            Arc::clone(&queue),
        );
        let error = refused.expect_err("the 33rd unsettled job is refused");
        assert_eq!(error.code(), "worker_lease_refused_capacity");
        let view = facility.view();
        assert_eq!(view.unsettled_jobs, MAX_UNSETTLED_JOBS);
        // The refusal is recorded exactly once in the facility totals: the
        // capacity boundary held without any close/Unknown/detach trick.
        assert_eq!(
            view.totals.refused.get("worker_lease_refused_capacity"),
            Some(&1)
        );
        // Queued jobs revoke legally on close; completions that their owners
        // never drained keep holding their budget until a legal settlement —
        // which is exactly the capacity semantics the grant requires.
        let _ = facility.close(1000);
    }

    /// Round25 counterexample (goal §四): a duplicate submission of a live
    /// identity with the same request digest answers the existing real
    /// state (AlreadyLive) — exactly one lease and one queued job exist and
    /// no refusal is counted — while different request content under the
    /// same identity is refused as a conflict and leaves the original
    /// lease untouched. This is the deterministic form of the Round24
    /// `worker_lease_refused_duplicate` storm: the handler can never turn a
    /// same-identity retry into a second enqueue.
    #[test]
    fn duplicate_identity_is_idempotent_or_conflict() {
        let _guard = TEST_MUTEX.lock().expect("test mutex");
        let facility = ExecutionFacility::install_global(MonotonicClock::system())
            .expect("single facility install");
        let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
        facility
            .issue(
                lease_spec(1),
                prepared_no_call("run-1", 1),
                Arc::clone(&queue),
            )
            .expect("first issue");
        let again = facility.issue(
            lease_spec(1),
            prepared_no_call("run-1", 1),
            Arc::clone(&queue),
        );
        assert!(
            matches!(again, Ok(LeaseIssueOutcome::AlreadyLive)),
            "a live same-request duplicate answers the existing state"
        );
        let view = facility.view();
        assert_eq!(
            view.unsettled_jobs, 1,
            "exactly one unsettled job exists: no second job was enqueued"
        );
        assert_eq!(view.totals.issued, 1);
        assert!(view.totals.refused.is_empty(), "no refusal was counted");
        let mut conflicting = lease_spec(1);
        conflicting.request_digest = "req-other".to_owned();
        let error = facility
            .issue(
                conflicting,
                prepared_no_call("run-1", 1),
                Arc::clone(&queue),
            )
            .expect_err("different content under one lease identity is refused");
        assert_eq!(error.code(), "worker_lease_refused_duplicate");
        let view = facility.view();
        assert_eq!(
            view.unsettled_jobs, 1,
            "the original job is untouched, whatever its lifecycle stage"
        );
        assert_eq!(view.leases.len(), 1);
        assert_eq!(
            view.totals.refused.get("worker_lease_refused_duplicate"),
            Some(&1)
        );
        let _ = facility.close(1000);
    }

    /// Round25 counterexample (goal §四): a retired identity — revoked
    /// before pickup here — refuses re-issue, because its job can never run
    /// again and an AlreadyLive answer would park the caller on a completion
    /// that will never drain.
    #[test]
    fn retired_identity_refuses_reissue() {
        let _guard = TEST_MUTEX.lock().expect("test mutex");
        let facility = ExecutionFacility::install_global(MonotonicClock::system())
            .expect("single facility install");
        let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
        facility
            .issue(
                lease_spec(2),
                prepared_no_call("run-2", 2),
                Arc::clone(&queue),
            )
            .expect("issue");
        let disposition = facility.cancel_lease("lease-2").expect("lease exists");
        assert_eq!(disposition, CancelDisposition::Cancelled);
        let error = facility
            .issue(
                lease_spec(2),
                prepared_no_call("run-2", 2),
                Arc::clone(&queue),
            )
            .expect_err("a retired identity refuses re-issue");
        assert_eq!(error.code(), "worker_lease_refused_retired");
        let _ = facility.close(1000);
    }

    /// Round25 counterexample (goal §四): the atomic pickup migrates exactly
    /// `Queued -> Executing` in one critical section, refuses a second
    /// pickup, and never flips a lease that a cancel already revoked back to
    /// `Executing`. The Round24 window let that overwrite happen after the
    /// handler had been told "provably never executed".
    #[test]
    fn pickup_transitions_queued_and_never_revives_revoked() {
        let clock = MonotonicClock::system();
        let core = FacilityCore {
            state: Mutex::new(FacilityState {
                leases: BTreeMap::new(),
                cancel_flags: BTreeMap::new(),
                jobs: VecDeque::new(),
                completions: VecDeque::new(),
                request_bytes: 0,
                result_bytes: 0,
                closed: false,
                closing: false,
                worker_done: (0..MAX_WORKERS)
                    .map(|_| Arc::new(AtomicBool::new(false)))
                    .collect(),
                worker_handles: Vec::new(),
                worker_executed: (0..MAX_WORKERS).map(|_| AtomicU64::new(0)).collect(),
                detached: BTreeSet::new(),
                cleanup_pending: None,
                totals: FacilityTotals::default(),
            }),
            job_signal: Condvar::new(),
        };
        let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
        let job_for = |lease_id: &str| Job {
            lease_id: lease_id.to_owned(),
            scoped_key: lease_id.to_owned(),
            run_id: "run-pickup".to_owned(),
            prepared: prepared_no_call("run-pickup", 0),
            queue: Arc::clone(&queue),
            clock: clock.clone(),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            request_bytes: 16,
            execution_authority: None,
        };
        let queued_lease = Lease {
            lease_id: "lease-a".to_owned(),
            scoped_key: "lease-a".to_owned(),
            run_id: "run-pickup".to_owned(),
            component: "c".to_owned(),
            node_id: "node".to_owned(),
            occurrence: "occ".to_owned(),
            attempt: 1,
            request_digest: "req".to_owned(),
            adapter_id: "a".to_owned(),
            implementation_digest: "d".to_owned(),
            profile_digest: None,
            policy_digest: None,
            grant_id: WORKER_GRANT_ID.to_owned(),
            execution_seal: None,
            authority_refusal: None,
            request_bytes: 16,
            state: LeaseState::Queued,
            budget_settled: false,
            started_at_ms: None,
            completed_at_ms: None,
            worker: None,
        };
        core.state
            .lock()
            .expect("state")
            .leases
            .insert("lease-a".to_owned(), queued_lease);
        assert!(pickup_job(&core, &job_for("lease-a"), 1, 42));
        {
            let state = core.state.lock().expect("state");
            let lease = state.leases.get("lease-a").expect("lease");
            assert_eq!(lease.state, LeaseState::Executing);
            assert_eq!(lease.started_at_ms, Some(42));
            assert_eq!(lease.worker, Some(1));
        }
        assert!(
            !pickup_job(&core, &job_for("lease-a"), 2, 43),
            "a second pickup of a non-queued lease is refused"
        );
        {
            let mut state = core.state.lock().expect("state");
            state.leases.get_mut("lease-a").expect("lease").state = LeaseState::Revoked;
        }
        assert!(
            !pickup_job(&core, &job_for("lease-a"), 3, 44),
            "a revoked lease is never picked up"
        );
        let state = core.state.lock().expect("state");
        assert_eq!(
            state.leases.get("lease-a").expect("lease").state,
            LeaseState::Revoked,
            "the pickup never overwrites the revocation"
        );
    }

    /// Round38 observation contract (goal §三.1): a poisoned facility lock
    /// yields an explicitly UNAVAILABLE view. The numeric placeholders are
    /// never publishable as real zeros, and no thread rows are fabricated.
    #[test]
    fn poisoned_observation_is_unavailable_not_zero() {
        let clock = MonotonicClock::system();
        let core = Arc::new(FacilityCore {
            state: Mutex::new(FacilityState {
                leases: BTreeMap::new(),
                cancel_flags: BTreeMap::new(),
                jobs: VecDeque::new(),
                completions: VecDeque::new(),
                request_bytes: 0,
                result_bytes: 0,
                closed: false,
                closing: false,
                worker_done: (0..MAX_WORKERS)
                    .map(|_| Arc::new(AtomicBool::new(false)))
                    .collect(),
                worker_handles: Vec::new(),
                worker_executed: (0..MAX_WORKERS).map(|_| AtomicU64::new(0)).collect(),
                detached: BTreeSet::new(),
                cleanup_pending: None,
                totals: FacilityTotals::default(),
            }),
            job_signal: Condvar::new(),
        });
        let facility = ExecutionFacility {
            core: Arc::clone(&core),
            clock: clock.clone(),
        };
        let healthy = facility.view();
        assert!(
            healthy.observation_available,
            "a healthy observation is available"
        );
        assert_eq!(
            healthy.worker_threads.len(),
            MAX_WORKERS,
            "one real row per grant-named worker slot"
        );
        // Poison the state lock: panic while the guard is held, contained by
        // this test so the poison stays private to the standalone facility
        // (the global facility and its tests are untouched).
        let poison = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let state = core.state.lock().expect("healthy lock before poison");
            let _held = state;
            std::panic::panic_any("poison the facility observation lock");
        }));
        assert!(poison.is_err(), "the contained panic poisons the lock");
        let view = facility.view();
        assert!(
            !view.observation_available,
            "the poisoned observation reports unavailable, never zeros"
        );
        assert_eq!(
            view.worker_threads.len(),
            0,
            "no fabricated thread rows in an unavailable view"
        );
    }
}
