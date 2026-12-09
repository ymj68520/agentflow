//! P34 controlled process crash / ACK recovery / single-writer fencing.
//!
//! This experimental subsystem extends the P33 local file prototype to
//! supervised child-process termination, commit/ACK uncertainty and
//! cooperative single-writer fencing. Everything stays TEST_ONLY /
//! LOCAL_PROTOTYPE: a controlled `SIGKILL` of an owned test child is evidence
//! of local crash recovery, never of power-loss durability, host filesystem
//! crash behavior or production authority (INV-P34-06/07).
//!
//! Module map:
//! - [`admission`]: P34-A machine/child safety admission;
//! - [`identity`]: run/child ownership contract and lifecycle states;
//! - [`barrier`]: fifteen deterministic phase barriers and the line protocol;
//! - [`writer`]: cooperative single-writer guard, epoch and takeover;
//! - [`classification`]: the three ACK facts and nine recovery classifications;
//! - [`inventory`]: source-audited commit-pointer crash window rows;
//! - [`store`]: barrier-controlled instrumented P33 commit twin;
//! - [`supervisor`]: owned child spawning, verified termination and evidence;
//! - [`child`]: dedicated child binary entry point;
//! - [`cleanup`]: orphan classification and ownership-verified cleanup;
//! - [`test_model`]: shared TEST_ONLY protected-state fixture.

pub mod admission;
pub mod barrier;
pub mod child;
pub mod classification;
pub mod cleanup;
pub mod identity;
pub mod inventory;
pub mod store;
pub mod supervisor;
pub mod test_model;
pub mod writer;

/// P34 experiment sandbox base (spec §3.1), always under the owned target tree.
pub const CRASH_SANDBOX_BASE: &str = "target/p34-local-crash";
/// Explicit opt-in environment variable for real child termination.
pub const CRASH_EXPERIMENT_ENV: &str = "AF_P34_ENABLE_CRASH_EXPERIMENT";
/// Opt-in token value.
pub const CRASH_EXPERIMENT_ENABLED: &str = "1";

// P34 budgets never exceed the P33 caps (spec §3.1).
/// Per-run sandbox byte budget.
pub const MAX_CRASH_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
/// P33 reference byte cap used by admission comparison.
pub const P33_SANDBOX_BYTES_CAP: u64 = 64 * 1024 * 1024;
/// Per-run file count budget.
pub const MAX_CRASH_FILES: usize = 128;
/// P33 reference file cap.
pub const P33_FILE_CAP: usize = 128;
/// Write transaction budget.
pub const MAX_CRASH_TRANSACTIONS: u64 = 1_000;
/// P33 reference transaction cap.
pub const P33_TRANSACTION_CAP: u64 = 1_000;
/// Maximum controlled termination rounds per run (spec §3.1).
pub const MAX_CRASH_ROUNDS: usize = 64;
/// At most one process may be a termination target at a time.
pub const MAX_CONCURRENT_TERMINATION_TARGETS: usize = 1;

/// Whether the explicit crash-experiment mode is enabled in this process.
#[must_use]
pub fn crash_experiment_enabled() -> bool {
    std::env::var(CRASH_EXPERIMENT_ENV).is_ok_and(|value| value == CRASH_EXPERIMENT_ENABLED)
}

pub use admission::{
    CrashAdmissionCheck, CrashAdmissionVerdict, CrashExperimentAdmission, evaluate_crash_admission,
};
pub use barrier::{BarrierController, BarrierPlacement, CrashPhase, NoBarrier, ProcessBarrier};
pub use child::run_child;
pub use classification::{
    COMMIT_ACK_CASES, CommitAckFacts, LocalCrashRecoveryClassification, OrphanEvidence,
    classify_crash_recovery, commit_ack_case_expectation, reject_missing_ack_as_not_applied,
    reject_pre_sync_durability_claim,
};
pub use cleanup::{
    CrashCleanupReport, SandboxArtifactReport, classify_sandbox_artifacts, crash_safe_cleanup,
};
pub use identity::{CrashChildRole, CrashExperimentRunIdentity, ProcessLifecycleState};
pub use inventory::{
    CrashWindowRow, contract as filesystem_contract, crash_window_inventory, stage_to_barriers,
};
pub use store::{BarrierControlledTransactionStore, CrashCommitError, CrashCommitReceipt};
pub use supervisor::{
    CrashExperimentEvidence, LocalCrashChildHandle, LocalCrashExperimentSupervisor,
};
pub use writer::{
    LocalSingleWriterGuard, LocalWriterAcquisitionVerdict, LocalWriterEpoch,
    SupervisorExitEvidence, WriterLockRecord, check_lock_pointer_consistency,
};
