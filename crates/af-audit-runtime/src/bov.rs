//! P39 bootstrap read consistency violation diagnostics (BOV-001..056).
//!
//! # Prefix audit (AF-PHASE-P39-EXECUTION@1 §11)
//!
//! Before any code was written, a full-repository audit enumerated every
//! three-letter diagnostic prefix already in use (`AEV, AHV, AUV, CPC, DLV,
//! DTI, ECV, FTV, HRV, KLV, LCR, LIV, LSV, MGV, OCV, PAV, PBV, PCV, RCV,
//! RQV, RRV, SAV, SHA, TBV, TIV`). The proposed `BOV-` prefix appeared only
//! as a substring of the English word "above" in prose; no `BOV-NNN` code
//! existed. The family therefore keeps the spec-proposed prefix without
//! substitution. Every earlier family is retained and never renumbered.
//!
//! A BOV code names a condition of the restricted local bootstrap/current-head
//! recovery experiment: bootstrap admission, stable lock object identity,
//! lock-before-pointer observation, read-only lock admission,
//! bootstrap/writer/GC races, recovered-handle lifetime and bounded
//! non-blocking admission.
//!
//! A BOV code never converts advisory `flock`, a controlled child termination
//! or a single-host shared-lock observation into hostile same-UID isolation,
//! production read linearization, power-loss durability or release readiness
//! (BOV-053..056 name those overclaims explicitly).
//!
//! Ranges (AF-PHASE-P39-EXECUTION@1 §11.1):
//! - BOV-001..008: bootstrap entry / admission;
//! - BOV-009..016: lock object / identity;
//! - BOV-017..024: pointer / generation read;
//! - BOV-025..032: read-only permission / capability;
//! - BOV-033..040: bootstrap / writer / GC race;
//! - BOV-041..046: handle lifecycle / recovery;
//! - BOV-047..052: bounded admission / liveness;
//! - BOV-053..056: governance / overclaim.

use std::fmt;

/// P39 bootstrap read consistency violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BootstrapObservationViolation {
    // BOV-001..008 bootstrap entry / admission.
    /// BOV-001: bootstrap was requested before sandbox admission completed.
    BootstrapAdmissionNotApproved,
    /// BOV-002: a protected bootstrap was attempted without a held reader guard.
    BootstrapWithoutGuardRejected,
    /// BOV-003: the admitted sandbox carries no owner marker.
    BootstrapOwnerMarkerMissing,
    /// BOV-004: the sandbox owner marker does not match the bootstrap record.
    BootstrapOwnerMarkerForeign,
    /// BOV-005: the bootstrap reader record is missing or malformed.
    BootstrapRecordInvalid,
    /// BOV-006: the bootstrap record carries a foreign store identity.
    BootstrapStoreIdentityMismatch,
    /// BOV-007: a released bootstrap session was asked to protect another read.
    BootstrapSessionReleased,
    /// BOV-008: the requested bootstrap capability mode is not supported.
    BootstrapCapabilityModeInvalid,
    // BOV-009..016 lock object / identity.
    /// BOV-009: an existing store has no stable lock object to coordinate on.
    BootstrapLockObjectMissing,
    /// BOV-010: the lock object at the path was replaced after acquisition.
    BootstrapLockObjectReplaced,
    /// BOV-011: held descriptor and path disagree on device identity.
    BootstrapLockDeviceMismatch,
    /// BOV-012: held descriptor and path disagree on inode identity.
    BootstrapLockInodeMismatch,
    /// BOV-013: a reader must not create the stable lock object itself.
    BootstrapReaderCreatedLockForbidden,
    /// BOV-014: the shared lock was refused because an exclusive holder exists.
    BootstrapSharedLockContended,
    /// BOV-015: the shared lock acquisition hit an I/O failure.
    BootstrapLockAcquisitionIoFailed,
    /// BOV-016: the resolved lock path escapes the admitted sandbox or is a symlink.
    BootstrapLockPathNotApproved,
    // BOV-017..024 pointer / generation read.
    /// BOV-017: a pointer was consumed outside the held guard (rejection constant).
    BootstrapPointerReadBeforeGuard,
    /// BOV-018: no authoritative pointer exists for the protected bootstrap.
    BootstrapPointerMissing,
    /// BOV-019: the pointer names a foreign store identity.
    BootstrapPointerForeignStore,
    /// BOV-020: the pointer bytes are malformed.
    BootstrapPointerCorrupt,
    /// BOV-021: the pointer names a generation whose snapshot is absent.
    BootstrapHeadSnapshotMissing,
    /// BOV-022: the snapshot bytes could not be decoded or digest-validated.
    BootstrapSnapshotDecodeFailed,
    /// BOV-023: the carried index failed cross-validation against the payload.
    BootstrapIndexIntegrityFailed,
    /// BOV-024: the pointer moved between lock acquisition and the in-lock read.
    BootstrapPointerChangedUnderLock,
    // BOV-025..032 read-only permission / capability.
    /// BOV-025: read-only admission opens an existing object; none exists.
    ReadOnlyLockRequiresExistingObject,
    /// BOV-026: the filesystem denied opening the lock with read-only access.
    ReadOnlyLockPermissionDenied,
    /// BOV-027: the filesystem denied reading the protected store state.
    ReadOnlyStoreAccessPermissionDenied,
    /// BOV-028: a read-only open failure must never degrade to unlocked reads.
    ReadOnlyUnlockedFallbackForbidden,
    /// BOV-029: a read-only bootstrap handle cannot commit.
    ReadOnlyHandleCommitRejected,
    /// BOV-030: a read-only bootstrap handle cannot run maintenance.
    ReadOnlyHandleMaintenanceRejected,
    /// BOV-031: read-only admission has no create/open-write capability.
    ReadOnlyLockCannotCreateObject,
    /// BOV-032: elevating a read-only observation into write authority is rejected.
    ReadOnlyCapabilityElevationRejected,
    // BOV-033..040 bootstrap / writer / GC race.
    /// BOV-033: bootstrap lost the non-blocking race against an active writer.
    BootstrapBlockedByActiveWriter,
    /// BOV-034: bootstrap lost the non-blocking race against active maintenance.
    BootstrapBlockedByActiveMaintenance,
    /// BOV-035: a writer/maintenance attempt was refused while a bootstrap reader held the shared lock.
    WriterBlockedByActiveBootstrap,
    /// BOV-036: maintenance/GC attempted inside an active bootstrap observation.
    BootstrapGcWindowRejected,
    /// BOV-037: the named generation was unlinked before the protected open completed.
    BootstrapGenerationUnlinkedBeforeOpen,
    /// BOV-038: decoding through a file opened after guard release is rejected.
    BootstrapDecodeAfterUnlockRejected,
    /// BOV-039: upgrading a shared lock to an exclusive one in place is rejected (deadlock avoidance).
    BootstrapLockUpgradeDeadlockRejected,
    /// BOV-040: bootstrap and writer coordinated on different lock inodes.
    BootstrapWriterLockDomainSplit,
    // BOV-041..046 handle lifecycle / recovery.
    /// BOV-041: a stale bootstrap handle was rejected by the disk-head CAS at commit.
    StaleBootstrapHandleCommitRejected,
    /// BOV-042: a bootstrap observation is not guaranteed to remain the current head.
    BootstrapHeadObservationNotCurrentGuarantee,
    /// BOV-043: substituting another snapshot version for a missing one is rejected.
    BootstrapSnapshotVersionFallbackRejected,
    /// BOV-044: reopening by path after the inode was unlinked is rejected.
    BootstrapReopenByPathAfterUnlinkRejected,
    /// BOV-045: an ACK UNKNOWN must never be inferred as NOT_APPLIED on the bootstrap path.
    BootstrapAckUnknownInferenceRejected,
    /// BOV-046: a failed bootstrap must never silently become an empty new store.
    BootstrapFailureNotEmptyStoreFallback,
    // BOV-047..052 bounded admission / liveness.
    /// BOV-047: the bounded retry budget was exhausted; the caller may retry once.
    BootstrapRetryRequired,
    /// BOV-048: the contention was observed without blocking and has a stable verdict.
    BootstrapNonBlockingContention,
    /// BOV-049: an unbounded automatic retry loop was rejected.
    BootstrapInfiniteRetryRejected,
    /// BOV-050: lock contention must never fall back to an unlocked read.
    BootstrapUnsafeLockFallbackRejected,
    /// BOV-051: capacity pressure never forces GC past an active bootstrap reader.
    BootstrapCapacityPressureNoForceGc,
    /// BOV-052: writer progress under indefinite reader pressure is an accepted, honestly labelled liveness limit.
    BootstrapWriterProgressLivenessLimited,
    // BOV-053..056 governance / overclaim.
    /// BOV-053: cooperative shared locking was claimed as hostile same-UID protection.
    HostileSameUidProtectionOverclaim,
    /// BOV-054: local bootstrap consistency was claimed as production read linearization.
    ProductionReadLinearizationOverclaim,
    /// BOV-055: a controlled local observation was claimed as power-loss durability.
    PowerLossDurabilityOverclaim,
    /// BOV-056: release readiness was opened while bootstrap blockers remain.
    BootstrapReleaseReadinessOpened,
}

impl BootstrapObservationViolation {
    /// Every variant in declaration order (BOV-001..056).
    pub const ALL: [Self; 56] = [
        Self::BootstrapAdmissionNotApproved,
        Self::BootstrapWithoutGuardRejected,
        Self::BootstrapOwnerMarkerMissing,
        Self::BootstrapOwnerMarkerForeign,
        Self::BootstrapRecordInvalid,
        Self::BootstrapStoreIdentityMismatch,
        Self::BootstrapSessionReleased,
        Self::BootstrapCapabilityModeInvalid,
        Self::BootstrapLockObjectMissing,
        Self::BootstrapLockObjectReplaced,
        Self::BootstrapLockDeviceMismatch,
        Self::BootstrapLockInodeMismatch,
        Self::BootstrapReaderCreatedLockForbidden,
        Self::BootstrapSharedLockContended,
        Self::BootstrapLockAcquisitionIoFailed,
        Self::BootstrapLockPathNotApproved,
        Self::BootstrapPointerReadBeforeGuard,
        Self::BootstrapPointerMissing,
        Self::BootstrapPointerForeignStore,
        Self::BootstrapPointerCorrupt,
        Self::BootstrapHeadSnapshotMissing,
        Self::BootstrapSnapshotDecodeFailed,
        Self::BootstrapIndexIntegrityFailed,
        Self::BootstrapPointerChangedUnderLock,
        Self::ReadOnlyLockRequiresExistingObject,
        Self::ReadOnlyLockPermissionDenied,
        Self::ReadOnlyStoreAccessPermissionDenied,
        Self::ReadOnlyUnlockedFallbackForbidden,
        Self::ReadOnlyHandleCommitRejected,
        Self::ReadOnlyHandleMaintenanceRejected,
        Self::ReadOnlyLockCannotCreateObject,
        Self::ReadOnlyCapabilityElevationRejected,
        Self::BootstrapBlockedByActiveWriter,
        Self::BootstrapBlockedByActiveMaintenance,
        Self::WriterBlockedByActiveBootstrap,
        Self::BootstrapGcWindowRejected,
        Self::BootstrapGenerationUnlinkedBeforeOpen,
        Self::BootstrapDecodeAfterUnlockRejected,
        Self::BootstrapLockUpgradeDeadlockRejected,
        Self::BootstrapWriterLockDomainSplit,
        Self::StaleBootstrapHandleCommitRejected,
        Self::BootstrapHeadObservationNotCurrentGuarantee,
        Self::BootstrapSnapshotVersionFallbackRejected,
        Self::BootstrapReopenByPathAfterUnlinkRejected,
        Self::BootstrapAckUnknownInferenceRejected,
        Self::BootstrapFailureNotEmptyStoreFallback,
        Self::BootstrapRetryRequired,
        Self::BootstrapNonBlockingContention,
        Self::BootstrapInfiniteRetryRejected,
        Self::BootstrapUnsafeLockFallbackRejected,
        Self::BootstrapCapacityPressureNoForceGc,
        Self::BootstrapWriterProgressLivenessLimited,
        Self::HostileSameUidProtectionOverclaim,
        Self::ProductionReadLinearizationOverclaim,
        Self::PowerLossDurabilityOverclaim,
        Self::BootstrapReleaseReadinessOpened,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::BootstrapAdmissionNotApproved => "BOV-001",
            Self::BootstrapWithoutGuardRejected => "BOV-002",
            Self::BootstrapOwnerMarkerMissing => "BOV-003",
            Self::BootstrapOwnerMarkerForeign => "BOV-004",
            Self::BootstrapRecordInvalid => "BOV-005",
            Self::BootstrapStoreIdentityMismatch => "BOV-006",
            Self::BootstrapSessionReleased => "BOV-007",
            Self::BootstrapCapabilityModeInvalid => "BOV-008",
            Self::BootstrapLockObjectMissing => "BOV-009",
            Self::BootstrapLockObjectReplaced => "BOV-010",
            Self::BootstrapLockDeviceMismatch => "BOV-011",
            Self::BootstrapLockInodeMismatch => "BOV-012",
            Self::BootstrapReaderCreatedLockForbidden => "BOV-013",
            Self::BootstrapSharedLockContended => "BOV-014",
            Self::BootstrapLockAcquisitionIoFailed => "BOV-015",
            Self::BootstrapLockPathNotApproved => "BOV-016",
            Self::BootstrapPointerReadBeforeGuard => "BOV-017",
            Self::BootstrapPointerMissing => "BOV-018",
            Self::BootstrapPointerForeignStore => "BOV-019",
            Self::BootstrapPointerCorrupt => "BOV-020",
            Self::BootstrapHeadSnapshotMissing => "BOV-021",
            Self::BootstrapSnapshotDecodeFailed => "BOV-022",
            Self::BootstrapIndexIntegrityFailed => "BOV-023",
            Self::BootstrapPointerChangedUnderLock => "BOV-024",
            Self::ReadOnlyLockRequiresExistingObject => "BOV-025",
            Self::ReadOnlyLockPermissionDenied => "BOV-026",
            Self::ReadOnlyStoreAccessPermissionDenied => "BOV-027",
            Self::ReadOnlyUnlockedFallbackForbidden => "BOV-028",
            Self::ReadOnlyHandleCommitRejected => "BOV-029",
            Self::ReadOnlyHandleMaintenanceRejected => "BOV-030",
            Self::ReadOnlyLockCannotCreateObject => "BOV-031",
            Self::ReadOnlyCapabilityElevationRejected => "BOV-032",
            Self::BootstrapBlockedByActiveWriter => "BOV-033",
            Self::BootstrapBlockedByActiveMaintenance => "BOV-034",
            Self::WriterBlockedByActiveBootstrap => "BOV-035",
            Self::BootstrapGcWindowRejected => "BOV-036",
            Self::BootstrapGenerationUnlinkedBeforeOpen => "BOV-037",
            Self::BootstrapDecodeAfterUnlockRejected => "BOV-038",
            Self::BootstrapLockUpgradeDeadlockRejected => "BOV-039",
            Self::BootstrapWriterLockDomainSplit => "BOV-040",
            Self::StaleBootstrapHandleCommitRejected => "BOV-041",
            Self::BootstrapHeadObservationNotCurrentGuarantee => "BOV-042",
            Self::BootstrapSnapshotVersionFallbackRejected => "BOV-043",
            Self::BootstrapReopenByPathAfterUnlinkRejected => "BOV-044",
            Self::BootstrapAckUnknownInferenceRejected => "BOV-045",
            Self::BootstrapFailureNotEmptyStoreFallback => "BOV-046",
            Self::BootstrapRetryRequired => "BOV-047",
            Self::BootstrapNonBlockingContention => "BOV-048",
            Self::BootstrapInfiniteRetryRejected => "BOV-049",
            Self::BootstrapUnsafeLockFallbackRejected => "BOV-050",
            Self::BootstrapCapacityPressureNoForceGc => "BOV-051",
            Self::BootstrapWriterProgressLivenessLimited => "BOV-052",
            Self::HostileSameUidProtectionOverclaim => "BOV-053",
            Self::ProductionReadLinearizationOverclaim => "BOV-054",
            Self::PowerLossDurabilityOverclaim => "BOV-055",
            Self::BootstrapReleaseReadinessOpened => "BOV-056",
        }
    }

    /// Documented result of the pre-implementation full-repository prefix audit.
    #[must_use]
    pub const fn prefix_audit_note() -> &'static str {
        "BOV prefix free at P39 start: only substring hits were the word 'above' in prose; BOV-001..056 registered per AF-PHASE-P39-EXECUTION@1 section 11"
    }

    /// The fail-closed code naming a guardless bootstrap attempt. Producer of
    /// the gate's `pointer_read_before_guard_successes = 0` invariant.
    #[must_use]
    pub const fn unprotected_bootstrap_code() -> Self {
        Self::BootstrapWithoutGuardRejected
    }

    /// The fail-closed code naming any unlocked fallback under contention.
    #[must_use]
    pub const fn unsafe_fallback_code() -> Self {
        Self::BootstrapUnsafeLockFallbackRejected
    }

    /// The rejection code naming a stale-handle commit against an advanced head.
    #[must_use]
    pub const fn stale_handle_code() -> Self {
        Self::StaleBootstrapHandleCommitRejected
    }

    /// The rejection code naming an ACK-UNKNOWN -> NOT_APPLIED inference.
    #[must_use]
    pub const fn ack_unknown_inference_code() -> Self {
        Self::BootstrapAckUnknownInferenceRejected
    }

    /// The rejection code naming the forbidden failed-bootstrap -> empty-store fallback.
    #[must_use]
    pub const fn empty_store_fallback_code() -> Self {
        Self::BootstrapFailureNotEmptyStoreFallback
    }

    /// The honest liveness-limit code under indefinite reader pressure.
    #[must_use]
    pub const fn writer_liveness_limit_code() -> Self {
        Self::BootstrapWriterProgressLivenessLimited
    }
}

impl fmt::Display for BootstrapObservationViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// The forbidden verdict strings the bootstrap surface must never emit.
/// Gate 31 and the independent oracle assert the codebase contains no
/// producer for these claims; they exist only as rejection constants.
pub const FORBIDDEN_BOOTSTRAP_CLAIMS: [&str; 3] = [
    "HOSTILE_SAME_UID_PROTECTION_VERIFIED",
    "PRODUCTION_READ_LINEARIZABILITY_VERIFIED",
    "POWER_LOSS_DURABILITY_VERIFIED",
];

impl std::error::Error for BootstrapObservationViolation {}

#[cfg(test)]
mod tests {
    use super::{BootstrapObservationViolation as BOV, FORBIDDEN_BOOTSTRAP_CLAIMS};

    #[test]
    fn bov_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = BOV::ALL.iter().map(|v| v.code()).collect();
        assert_eq!(codes.len(), 56);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 56, "BOV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("BOV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn bov_family_stays_distinct_from_rqv_and_other_families() {
        assert_ne!(BOV::BootstrapWithoutGuardRejected.code(), "RQV-008");
        assert_ne!(
            BOV::BootstrapReleaseReadinessOpened.code(),
            crate::rrv::ReaderReclamationViolation::ReaderCoordinationReleaseReadinessOpened.code()
        );
        assert!(BOV::prefix_audit_note().contains("BOV prefix free"));
    }

    #[test]
    fn forbidden_bootstrap_claims_remain_unreachable_tokens() {
        assert_eq!(FORBIDDEN_BOOTSTRAP_CLAIMS.len(), 3);
        for token in FORBIDDEN_BOOTSTRAP_CLAIMS {
            assert!(BOV::ALL.iter().all(|bov| bov.code() != token));
        }
        // Rejection constructors stay stable for gate/oracle pinning.
        assert_eq!(BOV::unprotected_bootstrap_code().code(), "BOV-002");
        assert_eq!(BOV::unsafe_fallback_code().code(), "BOV-050");
        assert_eq!(BOV::stale_handle_code().code(), "BOV-041");
        assert_eq!(BOV::ack_unknown_inference_code().code(), "BOV-045");
        assert_eq!(BOV::empty_store_fallback_code().code(), "BOV-046");
        assert_eq!(BOV::writer_liveness_limit_code().code(), "BOV-052");
    }
}
