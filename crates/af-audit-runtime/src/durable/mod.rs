//! P33 restricted local durable prototype.
//!
//! This experimental subsystem performs real, sandbox-confined file I/O to
//! persist and recover the single-owner [`ProtectedAppendState`] proven in
//! P32. It is explicitly TEST_ONLY/LOCAL_PROTOTYPE: it can never mint a
//! production durable ACK, witness or admission, and observed local
//! persistence is not power-loss, process-abort or multi-process linearization
//! evidence (INV-P33-06/07).

mod authority;
mod bootstrap;
mod capacity;
pub mod crash;
mod exclusion;
pub mod genesis;
mod identity;
pub mod legacy_format;
mod provenance;
mod quiescence;
mod read_session;
mod reclamation;
mod recovery;
mod retention;
mod rollback;
mod snapshot;
mod snapshot_v1;
mod static_classification;
mod store;
mod tx_index;
mod tx_store;

pub use authority::{
    LOCAL_STORE_AUTHORITY_PROVENANCE, VerifiedLocalStoreAuthority, resolve_local_store_authority,
};
// P44 pure (non-mutating) legacy frame constructors for the isolated testkit;
// re-exported so external callers can encode bytes but never publish a frame.
pub use exclusion::{
    CleanupExclusionGuard, CleanupLinearizationOutcome, CleanupLockObservation, CleanupOutcomeKind,
};
pub use identity::{
    FileIdentity, PlannedIdentity, identity_of, parent_identity_of, revalidate_candidate,
};
pub use legacy_format::{
    LegacyV0Frame, LegacyV1Frame, encode_historical_v0_frame, encode_historical_v1_frame,
};
pub use provenance::{StoreProvenance, StoreProvenanceReport, classify_store_provenance};
pub use recovery::{LocalRecoveryOutcome, LocalRecoveryVerdict};
pub use store::{
    LocalCommitAckStage, LocalCommitReceipt, LocalDurableFaultPoint as LocalDurableFaultPointImpl,
    LocalDurableMachineAdmission, LocalFileTransactionStorePrototype, MAX_SANDBOX_BYTES,
    safe_cleanup, safe_cleanup_linearized,
};
pub use tx_store::{
    DurableCommitOutcome, DurableRecoveryVerdict, DurableTransactionError, DurableTransactionQuery,
    DurableTransactionReceipt, DurableTransactionRecoveryOutcome, LocalDurableTransactionStore,
};

// P37 history retention, safe reclamation, capacity and rollback evidence.
pub use capacity::{
    CapacityCounters, CapacityReservation, evaluate_budget_pressure, evaluate_commit_capacity,
    forbidden_history_deletion_code, observe_counters,
};
pub use reclamation::{
    HistoryRetentionError, LocalHistoryMaintenance, MaintenanceFaultPoint, MaintenanceOutcome,
    ReclamationReport,
};
pub use retention::{
    DurableRetentionRootSet, FileReferenceRecord, ReclamationEligibility, SandboxFileClass,
    SandboxFileInventory, VerifiedReclamationPlan, build_retention_root_set, evaluate_eligibility,
    inspect_inventory,
};
pub use rollback::{
    FORBIDDEN_ROLLBACK_CLAIMS, HistoryContinuityVerdict, LocalObservedHeadEvidence,
    RollbackEvidenceLevel, evaluate_continuity,
};

// P38 reader/reclamation coordination: shared reader guard, protected read
// sessions, quiescence evidence and non-blocking maintenance deferral.
pub use quiescence::{
    MaintenanceAccessVerdict, MaintenanceWaitOutcome, ReaderQuiescenceEvidence,
    assert_same_lock_domain, classify_maintenance_access, classify_wait_outcome, deferred_outcome,
    prove_reader_quiescence, unsafe_reader_pressure_code,
};
pub use read_session::phase as reader_phase;
pub use read_session::{
    ReadSessionError, ReaderReadReceipt, ReaderSnapshotView, VerifiedGenerationHandle,
    VerifiedLocalReadSession,
};

// P39 protected bootstrap: lock-before-pointer current-head recovery,
// read-only lock admission and bounded non-blocking classification.
pub use bootstrap::phase as bootstrap_phase;
pub use bootstrap::{
    BootstrapAccessVerdict, BootstrapAdmission, BootstrapError, BootstrapLockMode,
    BootstrapOutcome, BootstrapReadReceipt, BootstrapSnapshotView, BootstrapVersion,
    ProtectedBootstrapObservation, VerifiedLocalBootstrapSession,
    assert_same_bootstrap_lock_domain, classify_bootstrap_access, classify_bootstrap_admission,
    protected_bootstrap,
};

// P40 strict, authority-free legacy static classification. Returns only
// observational facts; it can never produce a store handle or protected state.
pub use static_classification::{LegacyStaticObservation, classify_v0_static, classify_v1_static};

/// Reader-pin set type re-exported for maintenance callers.
pub type ReaderPins = std::collections::BTreeSet<u64>;

// P38: in-crate shared constants for the reader guard and quiescence modules,
// which live outside the private `store` module.
pub(crate) use store::OWNER_MARKER;
#[cfg(test)]
pub(crate) use store::{GEN_DIR, TMP_DIR};

/// Re-exported fault point under the spec's shorter name.
pub type LocalDurableFaultPoint = LocalDurableFaultPointImpl;
