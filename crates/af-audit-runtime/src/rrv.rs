//! P38 reader-reclamation coordination violation diagnostics (RQV-001..056).
//!
//! # Prefix substitution (AF-PHASE-P38-EXECUTION@1 §12)
//!
//! The spec proposed the `RRV-` prefix for "Reader Reclamation Violation". A
//! full-repository prefix audit before any code was written found `RRV-`
//! already occupied by `af-spec` registration prerequisite failures
//! (`runtime_registration.rs`, RRV-001..006) and `RCV-` occupied by runtime
//! contract validation (`runtime_contracts.rs`, RCV-001..021). Per the spec's
//! explicit conflict rule ("如存在冲突，采用新的唯一前缀并登记"), this additive
//! family uses the unique prefix `RQV-` (Reader-reclamation Quiescence
//! Violation). Every earlier family (AUV..OCV, DLV, LCR, KLV, DTI, HRV and the
//! pre-existing RRV/RCV) is retained and never renumbered.
//!
//! An RQV code names a condition of the restricted local reader/writer/GC
//! coordination experiment: shared reader guard admission, unified lock
//! identity, protected read sessions, maintenance quiescence, reader
//! termination and descriptor lifetime, capacity under active readers,
//! replay preservation and governance overclaims.
//!
//! An RQV code never converts advisory `flock`, a controlled child termination
//! or a single-host shared-lock observation into hostile same-UID isolation,
//! production read linearization, a distributed lease, power-loss durability
//! or release readiness (RQV-053..056 name those overclaims explicitly).
//!
//! Ranges (AF-PHASE-P38-EXECUTION@1 §12.1):
//! - RQV-001..008: reader guard admission;
//! - RQV-009..016: reader lock identity / lifetime;
//! - RQV-017..024: read session / generation;
//! - RQV-025..032: reader / writer / GC coordination;
//! - RQV-033..040: reader termination / file descriptor;
//! - RQV-041..046: capacity / deferred maintenance;
//! - RQV-047..052: recovery / replay;
//! - RQV-053..056: governance / overclaim.

use std::fmt;

/// P38 reader-reclamation coordination violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReaderReclamationViolation {
    // RQV-001..008 reader guard admission.
    /// RQV-001: a reader guard was requested before sandbox admission completed.
    ReaderGuardAdmissionNotApproved,
    /// RQV-002: the shared lock was refused because an exclusive holder exists.
    ReaderLockContendedByWriter,
    /// RQV-003: the shared lock acquisition hit an I/O failure.
    ReaderLockAcquisitionIoFailed,
    /// RQV-004: the resolved lock path escapes the admitted sandbox.
    ReaderLockPathNotApproved,
    /// RQV-005: a released reader guard was asked to protect another read.
    ReaderGuardAlreadyReleased,
    /// RQV-006: the reader record carries a foreign store identity.
    ReaderGuardForeignStore,
    /// RQV-007: the sandbox owner marker does not match the reader record.
    ReaderGuardForeignOwnerMarker,
    /// RQV-008: a protected read was attempted without a held reader guard.
    ProtectedReadWithoutGuardRejected,
    // RQV-009..016 reader lock identity / lifetime.
    /// RQV-009: held descriptor and path disagree on device identity.
    ReaderLockIdentityDeviceMismatch,
    /// RQV-010: held descriptor and path disagree on inode identity.
    ReaderLockIdentityInodeMismatch,
    /// RQV-011: the lock object at the path was replaced after acquisition.
    ReaderLockFileReplaced,
    /// RQV-012: the guard no longer holds an open lock descriptor.
    ReaderLockDescriptorNotHeld,
    /// RQV-013: the guard ended before the protected read completed.
    ReaderGuardReleasedBeforeReadComplete,
    /// RQV-014: reader and writer/maintenance bound different lock objects.
    ReaderWriterLockIdentitySplit,
    /// RQV-015: a `/proc/<pid>/fd` link inode was mistaken for the open file.
    ProcFdLinkIdentityConfused,
    /// RQV-016: the reader scope/run identity is missing or malformed.
    ReaderScopeIdentityInvalid,
    // RQV-017..024 read session / generation.
    /// RQV-017: no authoritative pointer exists for the protected head read.
    ReadSessionPointerMissing,
    /// RQV-018: the pointer names a foreign store identity.
    ReadSessionPointerForeignStore,
    /// RQV-019: the pointer names a generation whose snapshot is absent.
    ReadSessionHeadSnapshotMissing,
    /// RQV-020: the snapshot bytes could not be decoded or digest-validated.
    ReadSessionSnapshotDecodeFailed,
    /// RQV-021: the carried index failed cross-validation against the payload.
    ReadSessionIndexIntegrityFailed,
    /// RQV-022: the requested historical generation no longer exists.
    HistoricalGenerationUnavailable,
    /// RQV-023: silently substituting another generation for a missing one.
    HistoricalGenerationFallbackRejected,
    /// RQV-024: the pointer moved between lock acquisition and the in-lock read.
    ReadSessionPointerChangedUnderLock,
    // RQV-025..032 reader / writer / GC coordination.
    /// RQV-025: maintenance could not acquire the exclusive lock while readers held shared locks.
    MaintenanceBlockedByActiveReader,
    /// RQV-026: a transaction commit could not acquire the exclusive lock while a reader was active.
    CommitBlockedByActiveReader,
    /// RQV-027: reader quiescence could not be proven from the available evidence.
    ReaderQuiescenceNotProven,
    /// RQV-028: a release-reachable protected read succeeded without a reader guard.
    UnprotectedReleaseReaderDetected,
    /// RQV-029: the declared pin set was empty while a shared lock was actually held.
    EmptyPinSetButSharedLockHeld,
    /// RQV-030: maintenance tried to coordinate without the exclusive lock.
    MaintenanceWithoutExclusiveLockRejected,
    /// RQV-031: coordination crossed two different lock file objects.
    CoordinationLockObjectMismatch,
    /// RQV-032: a generation handle outlived its guard and was reused.
    GenerationHandleLifetimeUnsafe,
    // RQV-033..040 reader termination / file descriptor.
    /// RQV-033: termination recovery was claimed without an owned child to terminate.
    ReaderTerminationEvidenceRequired,
    /// RQV-034: a controlled termination verdict was recorded without real execution.
    ReaderTerminationClaimWithoutExecution,
    /// RQV-035: a duplicated/inherited descriptor keeps the shared lock alive after release.
    InheritedDescriptorRetainsSharedLock,
    /// RQV-036: post-termination lock state cannot be classified from evidence.
    ReaderCrashOutcomeUnknown,
    /// RQV-037: an interrupted read is never classified as a completed protected read.
    IncompleteReadAfterTerminationNotCommitted,
    /// RQV-038: releasing one guard must not unlock another guard's descriptor.
    ForeignGuardUnlockRejected,
    /// RQV-039: a reader pin outlives every known reader session.
    OrphanReaderPinDetected,
    /// RQV-040: a raw file descriptor escaped the guard lifetime.
    FileDescriptorEscapeRejected,
    // RQV-041..046 capacity / deferred maintenance.
    /// RQV-041: maintenance is deferred because a reader is active.
    MaintenanceDeferredReaderActive,
    /// RQV-042: maintenance is deferred because a writer is active.
    MaintenanceDeferredWriterActive,
    /// RQV-043: maintenance is deferred because the lock identity is invalid.
    MaintenanceDeferredLockIdentityInvalid,
    /// RQV-044: capacity is exhausted while an active reader blocks reclamation.
    CapacityExhaustedWithActiveReader,
    /// RQV-045: maintenance is deferred under budget pressure rather than forced.
    MaintenanceDeferredUnderBudgetPressure,
    /// RQV-046: budget pressure must never remove a reader-protected generation.
    UnsafeReclamationUnderReaderPressureRejected,
    // RQV-047..052 recovery / replay.
    /// RQV-047: a replay after reader-blocked GC created a new fact or generation.
    ReplayAfterReaderBlockedGcCreatedFact,
    /// RQV-048: a different-material conflict was forgotten after reader-blocked GC.
    ConflictAfterReaderBlockedGcForgotten,
    /// RQV-049: an ACK UNKNOWN was inferred as NOT_APPLIED on the reader path.
    ReaderAckUnknownInferredNotApplied,
    /// RQV-050: a reopen confused two receipt identities.
    ReceiptIdentityConfusionAfterReopen,
    /// RQV-051: an old descriptor's bytes were presented as the current authority.
    OldDescriptorNotCurrentAuthority,
    /// RQV-052: a path reopen was claimed after the inode was unlinked.
    ReopenByPathAfterUnlinkRejected,
    // RQV-053..056 governance / overclaim.
    /// RQV-053: cooperative shared locking was claimed as hostile reader isolation.
    HostileReaderIsolationOverclaim,
    /// RQV-054: local reader coordination was claimed as production linearization.
    ProductionReadLinearizationOverclaim,
    /// RQV-055: the local lock experiment was claimed as a distributed lease.
    DistributedReaderLeaseOverclaim,
    /// RQV-056: release readiness was opened while reader blockers remain.
    ReaderCoordinationReleaseReadinessOpened,
}

impl ReaderReclamationViolation {
    /// Every variant in declaration order (RQV-001..056).
    pub const ALL: [Self; 56] = [
        Self::ReaderGuardAdmissionNotApproved,
        Self::ReaderLockContendedByWriter,
        Self::ReaderLockAcquisitionIoFailed,
        Self::ReaderLockPathNotApproved,
        Self::ReaderGuardAlreadyReleased,
        Self::ReaderGuardForeignStore,
        Self::ReaderGuardForeignOwnerMarker,
        Self::ProtectedReadWithoutGuardRejected,
        Self::ReaderLockIdentityDeviceMismatch,
        Self::ReaderLockIdentityInodeMismatch,
        Self::ReaderLockFileReplaced,
        Self::ReaderLockDescriptorNotHeld,
        Self::ReaderGuardReleasedBeforeReadComplete,
        Self::ReaderWriterLockIdentitySplit,
        Self::ProcFdLinkIdentityConfused,
        Self::ReaderScopeIdentityInvalid,
        Self::ReadSessionPointerMissing,
        Self::ReadSessionPointerForeignStore,
        Self::ReadSessionHeadSnapshotMissing,
        Self::ReadSessionSnapshotDecodeFailed,
        Self::ReadSessionIndexIntegrityFailed,
        Self::HistoricalGenerationUnavailable,
        Self::HistoricalGenerationFallbackRejected,
        Self::ReadSessionPointerChangedUnderLock,
        Self::MaintenanceBlockedByActiveReader,
        Self::CommitBlockedByActiveReader,
        Self::ReaderQuiescenceNotProven,
        Self::UnprotectedReleaseReaderDetected,
        Self::EmptyPinSetButSharedLockHeld,
        Self::MaintenanceWithoutExclusiveLockRejected,
        Self::CoordinationLockObjectMismatch,
        Self::GenerationHandleLifetimeUnsafe,
        Self::ReaderTerminationEvidenceRequired,
        Self::ReaderTerminationClaimWithoutExecution,
        Self::InheritedDescriptorRetainsSharedLock,
        Self::ReaderCrashOutcomeUnknown,
        Self::IncompleteReadAfterTerminationNotCommitted,
        Self::ForeignGuardUnlockRejected,
        Self::OrphanReaderPinDetected,
        Self::FileDescriptorEscapeRejected,
        Self::MaintenanceDeferredReaderActive,
        Self::MaintenanceDeferredWriterActive,
        Self::MaintenanceDeferredLockIdentityInvalid,
        Self::CapacityExhaustedWithActiveReader,
        Self::MaintenanceDeferredUnderBudgetPressure,
        Self::UnsafeReclamationUnderReaderPressureRejected,
        Self::ReplayAfterReaderBlockedGcCreatedFact,
        Self::ConflictAfterReaderBlockedGcForgotten,
        Self::ReaderAckUnknownInferredNotApplied,
        Self::ReceiptIdentityConfusionAfterReopen,
        Self::OldDescriptorNotCurrentAuthority,
        Self::ReopenByPathAfterUnlinkRejected,
        Self::HostileReaderIsolationOverclaim,
        Self::ProductionReadLinearizationOverclaim,
        Self::DistributedReaderLeaseOverclaim,
        Self::ReaderCoordinationReleaseReadinessOpened,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ReaderGuardAdmissionNotApproved => "RQV-001",
            Self::ReaderLockContendedByWriter => "RQV-002",
            Self::ReaderLockAcquisitionIoFailed => "RQV-003",
            Self::ReaderLockPathNotApproved => "RQV-004",
            Self::ReaderGuardAlreadyReleased => "RQV-005",
            Self::ReaderGuardForeignStore => "RQV-006",
            Self::ReaderGuardForeignOwnerMarker => "RQV-007",
            Self::ProtectedReadWithoutGuardRejected => "RQV-008",
            Self::ReaderLockIdentityDeviceMismatch => "RQV-009",
            Self::ReaderLockIdentityInodeMismatch => "RQV-010",
            Self::ReaderLockFileReplaced => "RQV-011",
            Self::ReaderLockDescriptorNotHeld => "RQV-012",
            Self::ReaderGuardReleasedBeforeReadComplete => "RQV-013",
            Self::ReaderWriterLockIdentitySplit => "RQV-014",
            Self::ProcFdLinkIdentityConfused => "RQV-015",
            Self::ReaderScopeIdentityInvalid => "RQV-016",
            Self::ReadSessionPointerMissing => "RQV-017",
            Self::ReadSessionPointerForeignStore => "RQV-018",
            Self::ReadSessionHeadSnapshotMissing => "RQV-019",
            Self::ReadSessionSnapshotDecodeFailed => "RQV-020",
            Self::ReadSessionIndexIntegrityFailed => "RQV-021",
            Self::HistoricalGenerationUnavailable => "RQV-022",
            Self::HistoricalGenerationFallbackRejected => "RQV-023",
            Self::ReadSessionPointerChangedUnderLock => "RQV-024",
            Self::MaintenanceBlockedByActiveReader => "RQV-025",
            Self::CommitBlockedByActiveReader => "RQV-026",
            Self::ReaderQuiescenceNotProven => "RQV-027",
            Self::UnprotectedReleaseReaderDetected => "RQV-028",
            Self::EmptyPinSetButSharedLockHeld => "RQV-029",
            Self::MaintenanceWithoutExclusiveLockRejected => "RQV-030",
            Self::CoordinationLockObjectMismatch => "RQV-031",
            Self::GenerationHandleLifetimeUnsafe => "RQV-032",
            Self::ReaderTerminationEvidenceRequired => "RQV-033",
            Self::ReaderTerminationClaimWithoutExecution => "RQV-034",
            Self::InheritedDescriptorRetainsSharedLock => "RQV-035",
            Self::ReaderCrashOutcomeUnknown => "RQV-036",
            Self::IncompleteReadAfterTerminationNotCommitted => "RQV-037",
            Self::ForeignGuardUnlockRejected => "RQV-038",
            Self::OrphanReaderPinDetected => "RQV-039",
            Self::FileDescriptorEscapeRejected => "RQV-040",
            Self::MaintenanceDeferredReaderActive => "RQV-041",
            Self::MaintenanceDeferredWriterActive => "RQV-042",
            Self::MaintenanceDeferredLockIdentityInvalid => "RQV-043",
            Self::CapacityExhaustedWithActiveReader => "RQV-044",
            Self::MaintenanceDeferredUnderBudgetPressure => "RQV-045",
            Self::UnsafeReclamationUnderReaderPressureRejected => "RQV-046",
            Self::ReplayAfterReaderBlockedGcCreatedFact => "RQV-047",
            Self::ConflictAfterReaderBlockedGcForgotten => "RQV-048",
            Self::ReaderAckUnknownInferredNotApplied => "RQV-049",
            Self::ReceiptIdentityConfusionAfterReopen => "RQV-050",
            Self::OldDescriptorNotCurrentAuthority => "RQV-051",
            Self::ReopenByPathAfterUnlinkRejected => "RQV-052",
            Self::HostileReaderIsolationOverclaim => "RQV-053",
            Self::ProductionReadLinearizationOverclaim => "RQV-054",
            Self::DistributedReaderLeaseOverclaim => "RQV-055",
            Self::ReaderCoordinationReleaseReadinessOpened => "RQV-056",
        }
    }

    /// The spec-proposed prefix that was found occupied before implementation.
    #[must_use]
    pub const fn substituted_prefix_note() -> &'static str {
        "RRV occupied by af-spec runtime_registration (RRV-001..006); RQV registered per AF-PHASE-P38-EXECUTION@1 section 12"
    }
}

impl fmt::Display for ReaderReclamationViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// The forbidden verdict strings the coordination surface must never emit.
/// Gate 30 and the oracle assert the codebase contains no producer for these
/// claims; they exist only as rejection constants (RQV-053..055).
pub const FORBIDDEN_READER_CLAIMS: [&str; 3] = [
    "HOSTILE_LOCAL_READER_ISOLATION_VERIFIED",
    "PRODUCTION_READ_LINEARIZABILITY_VERIFIED",
    "DISTRIBUTED_READER_LEASE_VERIFIED",
];

impl std::error::Error for ReaderReclamationViolation {}

#[cfg(test)]
mod tests {
    use super::{FORBIDDEN_READER_CLAIMS, ReaderReclamationViolation as RQV};

    #[test]
    fn rqv_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = RQV::ALL.iter().map(|v| v.code()).collect();
        assert_eq!(codes.len(), 56);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 56, "RQV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("RQV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn rqv_family_does_not_collide_with_existing_families() {
        // The substituted prefix must stay distinct from HRV and the pre-existing
        // af-spec RRV registration codes.
        assert_ne!(RQV::ProtectedReadWithoutGuardRejected.code(), "RRV-008");
        assert_ne!(
            RQV::ReaderCoordinationReleaseReadinessOpened.code(),
            crate::hrv::HistoryRetentionViolation::HistoryRetentionReleaseReadinessOpened.code()
        );
        assert!(RQV::substituted_prefix_note().contains("RRV occupied"));
    }

    #[test]
    fn forbidden_reader_claims_remain_unreachable_tokens() {
        assert_eq!(FORBIDDEN_READER_CLAIMS.len(), 3);
        for token in FORBIDDEN_READER_CLAIMS {
            // No RQV code string is itself a forbidden success claim.
            assert!(RQV::ALL.iter().all(|rqv| rqv.code() != token));
        }
    }
}
