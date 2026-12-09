//! P35 kernel-backed local writer validation diagnostics (KLV-001..048).
//!
//! Additive family: every earlier prefix (AUV..OCV, DLV, LCR) is retained and
//! never renumbered. A full-repository audit before P35 found no prior `KLV-`
//! use. A KLV code names a condition of the cooperative, kernel-assisted
//! local writer-exclusion experiment. It never converts an advisory `flock`
//! into hostile-process prevention, production authority or power-loss
//! durability evidence.
//!
//! Ranges:
//! - KLV-001..008: kernel lock acquisition;
//! - KLV-009..016: lock identity / lifetime;
//! - KLV-017..024: writer epoch / commit fence;
//! - KLV-025..032: takeover / recovery;
//! - KLV-033..038: probe evidence integrity;
//! - KLV-039..044: sandbox / cleanup;
//! - KLV-045..048: governance / overclaim.

use std::fmt;

/// P35 kernel-assisted local writer validation errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KernelLocalWriterViolation {
    // KLV-001..008 kernel lock acquisition.
    /// KLV-001: a different open file description already holds the exclusive lock.
    KernelLockContended,
    /// KLV-002: the stable lock file could not be opened.
    KernelLockOpenFailed,
    /// KLV-003: the acquired lock was not confirmed exclusive.
    KernelLockNotExclusive,
    /// KLV-004: a kernel I/O error occurred while acquiring the lock.
    KernelLockAcquisitionIoFailed,
    /// KLV-005: advisory file locking is unavailable on this platform.
    KernelLockPlatformUnsupported,
    /// KLV-006: a lock admission precondition is missing, so acquisition is blocked.
    KernelLockAdmissionBlocked,
    /// KLV-007: the lock path is outside an approved store sandbox.
    KernelLockPathNotApproved,
    /// KLV-008: the lock request exceeds a configured resource budget.
    KernelLockBudgetExceeded,
    // KLV-009..016 lock identity / lifetime.
    /// KLV-009: the held descriptor's inode no longer matches the lock path.
    LockIdentityInodeMismatch,
    /// KLV-010: the held descriptor's device no longer matches the lock path.
    LockIdentityDeviceMismatch,
    /// KLV-011: the lock file was deleted or replaced while the guard existed.
    LockFileReplaced,
    /// KLV-012: an alias path resolved to a different lock object.
    LockPathAliasRejected,
    /// KLV-013: a commit was attempted without a held lock descriptor.
    LockDescriptorNotHeld,
    /// KLV-014: the lock was released before the commit boundary completed.
    LockReleasedBeforeCommit,
    /// KLV-015: an inherited file descriptor changed the lock ownership unexpectedly.
    LockFdInheritanceUnexpected,
    /// KLV-016: a released guard cannot be re-used to authorize another commit.
    LockReacquisitionAfterReleaseRejected,
    // KLV-017..024 writer epoch / commit fence.
    /// KLV-017: the writer epoch is older than the persisted owner fence.
    KernelStaleWriterEpoch,
    /// KLV-018: the store identity on the commit does not match the lock.
    KernelForeignStoreIdentity,
    /// KLV-019: the current pointer revision moved before the commit.
    KernelPointerRevisionMismatch,
    /// KLV-020: the expected and current pointer revisions disagree.
    KernelExpectedRevisionMismatch,
    /// KLV-021: the transaction binding failed validation.
    KernelTransactionBindingInvalid,
    /// KLV-022: the protected record set is internally inconsistent.
    KernelProtectedRecordInconsistent,
    /// KLV-023: the permit consumption state failed validation.
    KernelPermitStateInvalid,
    /// KLV-024: the current snapshot failed integrity re-validation.
    KernelSnapshotIntegrityFailed,
    // KLV-025..032 takeover / recovery.
    /// KLV-025: takeover proceeded without supervisor-confirmed exit evidence.
    TakeoverExitNotConfirmed,
    /// KLV-026: the takeover evidence does not match the stored lock identity.
    TakeoverIdentityMismatch,
    /// KLV-027: a takeover attempted to regress the writer epoch.
    TakeoverEpochRegression,
    /// KLV-028: a takeover attempted to regress the store generation.
    TakeoverGenerationRegression,
    /// KLV-029: recovery treated a lock file as a transaction fact source.
    RecoveryLockNotAuthoritative,
    /// KLV-030: recovery inferred an outcome from a PID disappearing.
    RecoveryPidInferenceRejected,
    /// KLV-031: an unknown ACK was inferred as not-applied.
    RecoveryAckUnknownNotInferred,
    /// KLV-032: recovery state was incomplete for a committed decision.
    RecoveryStateIncomplete,
    // KLV-033..038 probe evidence integrity.
    /// KLV-033: a release probe produced no diagnostic of its own.
    ProbeLacksIndependentDiagnostic,
    /// KLV-034: a probe's diagnostic span pointed at a different case.
    ProbeErrorSpanForeign,
    /// KLV-035: a probe failed for an environment/dependency reason.
    ProbeEnvironmentFailure,
    /// KLV-036: a warning was offered as a privacy-rejection evidence.
    ProbeWarningAsEvidenceRejected,
    /// KLV-037: the observed error nature did not match the probe expectation.
    ProbeExpectedNatureMismatch,
    /// KLV-038: a sibling probe polluted another probe's type checking.
    ProbePollutionFromSibling,
    // KLV-039..044 sandbox / cleanup.
    /// KLV-039: a cleanup/lock path escaped the admitted sandbox.
    KernelSandboxPathEscapes,
    /// KLV-040: the sandbox owner marker did not match the run.
    KernelSandboxOwnerMismatch,
    /// KLV-041: cleanup ran while a writer lock was still held.
    KernelCleanupBeforeLockRelease,
    /// KLV-042: cleanup ran while a supervised child was still running.
    KernelCleanupChildStillRunning,
    /// KLV-043: a file of unknown ownership was preserved rather than deleted.
    KernelForeignFilePreserved,
    /// KLV-044: the kernel-lock sandbox exceeded its file/byte budget.
    KernelSandboxBudgetExceeded,
    // KLV-045..048 governance / overclaim.
    /// KLV-045: advisory locking was claimed to prevent hostile-process writes.
    KernelLockClaimedAsHostilePrevention,
    /// KLV-046: the cooperative lock was claimed as production authority.
    KernelLockClaimedAsProductionAuthority,
    /// KLV-047: a controlled observation was claimed as power-loss durability.
    KernelLockPowerLossOverclaim,
    /// KLV-048: the release gate was opened while kernel-writer blockers remain.
    KernelReleaseReadinessOpened,
}

impl KernelLocalWriterViolation {
    /// Every variant in declaration order (KLV-001..048).
    pub const ALL: [Self; 48] = [
        Self::KernelLockContended,
        Self::KernelLockOpenFailed,
        Self::KernelLockNotExclusive,
        Self::KernelLockAcquisitionIoFailed,
        Self::KernelLockPlatformUnsupported,
        Self::KernelLockAdmissionBlocked,
        Self::KernelLockPathNotApproved,
        Self::KernelLockBudgetExceeded,
        Self::LockIdentityInodeMismatch,
        Self::LockIdentityDeviceMismatch,
        Self::LockFileReplaced,
        Self::LockPathAliasRejected,
        Self::LockDescriptorNotHeld,
        Self::LockReleasedBeforeCommit,
        Self::LockFdInheritanceUnexpected,
        Self::LockReacquisitionAfterReleaseRejected,
        Self::KernelStaleWriterEpoch,
        Self::KernelForeignStoreIdentity,
        Self::KernelPointerRevisionMismatch,
        Self::KernelExpectedRevisionMismatch,
        Self::KernelTransactionBindingInvalid,
        Self::KernelProtectedRecordInconsistent,
        Self::KernelPermitStateInvalid,
        Self::KernelSnapshotIntegrityFailed,
        Self::TakeoverExitNotConfirmed,
        Self::TakeoverIdentityMismatch,
        Self::TakeoverEpochRegression,
        Self::TakeoverGenerationRegression,
        Self::RecoveryLockNotAuthoritative,
        Self::RecoveryPidInferenceRejected,
        Self::RecoveryAckUnknownNotInferred,
        Self::RecoveryStateIncomplete,
        Self::ProbeLacksIndependentDiagnostic,
        Self::ProbeErrorSpanForeign,
        Self::ProbeEnvironmentFailure,
        Self::ProbeWarningAsEvidenceRejected,
        Self::ProbeExpectedNatureMismatch,
        Self::ProbePollutionFromSibling,
        Self::KernelSandboxPathEscapes,
        Self::KernelSandboxOwnerMismatch,
        Self::KernelCleanupBeforeLockRelease,
        Self::KernelCleanupChildStillRunning,
        Self::KernelForeignFilePreserved,
        Self::KernelSandboxBudgetExceeded,
        Self::KernelLockClaimedAsHostilePrevention,
        Self::KernelLockClaimedAsProductionAuthority,
        Self::KernelLockPowerLossOverclaim,
        Self::KernelReleaseReadinessOpened,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::KernelLockContended => "KLV-001",
            Self::KernelLockOpenFailed => "KLV-002",
            Self::KernelLockNotExclusive => "KLV-003",
            Self::KernelLockAcquisitionIoFailed => "KLV-004",
            Self::KernelLockPlatformUnsupported => "KLV-005",
            Self::KernelLockAdmissionBlocked => "KLV-006",
            Self::KernelLockPathNotApproved => "KLV-007",
            Self::KernelLockBudgetExceeded => "KLV-008",
            Self::LockIdentityInodeMismatch => "KLV-009",
            Self::LockIdentityDeviceMismatch => "KLV-010",
            Self::LockFileReplaced => "KLV-011",
            Self::LockPathAliasRejected => "KLV-012",
            Self::LockDescriptorNotHeld => "KLV-013",
            Self::LockReleasedBeforeCommit => "KLV-014",
            Self::LockFdInheritanceUnexpected => "KLV-015",
            Self::LockReacquisitionAfterReleaseRejected => "KLV-016",
            Self::KernelStaleWriterEpoch => "KLV-017",
            Self::KernelForeignStoreIdentity => "KLV-018",
            Self::KernelPointerRevisionMismatch => "KLV-019",
            Self::KernelExpectedRevisionMismatch => "KLV-020",
            Self::KernelTransactionBindingInvalid => "KLV-021",
            Self::KernelProtectedRecordInconsistent => "KLV-022",
            Self::KernelPermitStateInvalid => "KLV-023",
            Self::KernelSnapshotIntegrityFailed => "KLV-024",
            Self::TakeoverExitNotConfirmed => "KLV-025",
            Self::TakeoverIdentityMismatch => "KLV-026",
            Self::TakeoverEpochRegression => "KLV-027",
            Self::TakeoverGenerationRegression => "KLV-028",
            Self::RecoveryLockNotAuthoritative => "KLV-029",
            Self::RecoveryPidInferenceRejected => "KLV-030",
            Self::RecoveryAckUnknownNotInferred => "KLV-031",
            Self::RecoveryStateIncomplete => "KLV-032",
            Self::ProbeLacksIndependentDiagnostic => "KLV-033",
            Self::ProbeErrorSpanForeign => "KLV-034",
            Self::ProbeEnvironmentFailure => "KLV-035",
            Self::ProbeWarningAsEvidenceRejected => "KLV-036",
            Self::ProbeExpectedNatureMismatch => "KLV-037",
            Self::ProbePollutionFromSibling => "KLV-038",
            Self::KernelSandboxPathEscapes => "KLV-039",
            Self::KernelSandboxOwnerMismatch => "KLV-040",
            Self::KernelCleanupBeforeLockRelease => "KLV-041",
            Self::KernelCleanupChildStillRunning => "KLV-042",
            Self::KernelForeignFilePreserved => "KLV-043",
            Self::KernelSandboxBudgetExceeded => "KLV-044",
            Self::KernelLockClaimedAsHostilePrevention => "KLV-045",
            Self::KernelLockClaimedAsProductionAuthority => "KLV-046",
            Self::KernelLockPowerLossOverclaim => "KLV-047",
            Self::KernelReleaseReadinessOpened => "KLV-048",
        }
    }
}

impl fmt::Display for KernelLocalWriterViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(test)]
mod tests {
    use super::KernelLocalWriterViolation as KLV;

    #[test]
    fn klv_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = KLV::ALL.iter().map(|v| v.code()).collect();
        assert_eq!(codes.len(), 48);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 48, "KLV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("KLV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }
}
