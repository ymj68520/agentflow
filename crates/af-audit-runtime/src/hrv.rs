//! P37 history retention violation diagnostics (HRV-001..056).
//!
//! Additive family: every earlier prefix (AUV..OCV, DLV, LCR, KLV, DTI) is
//! retained and never renumbered. A full-repository scan before P37 found no
//! prior `HRV-` use. An HRV code names a condition of the restricted local
//! history-retention / generation-reclamation experiment: file reference
//! classification, retention root sets, reclamation eligibility, replay-safe
//! compaction, capacity closure, post-reclamation recovery, rollback evidence
//! boundaries and maintenance overclaims.
//!
//! An HRV code never converts advisory `flock`, a local SHA-256 content digest,
//! a controlled child termination or a single-host reclamation into hostile
//! rollback protection, power-loss durability, production durability or
//! release readiness (HRV-054..056 name those overclaims explicitly).
//!
//! Ranges (AF-PHASE-P37-EXECUTION@1 §12.1):
//! - HRV-001..008: file reference / retention root set;
//! - HRV-009..016: reclamation eligibility;
//! - HRV-017..024: compaction / logical history;
//! - HRV-025..032: budget / capacity;
//! - HRV-033..040: recovery / ACK / replay after reclamation;
//! - HRV-041..048: rollback evidence;
//! - HRV-049..053: sandbox / maintenance fault;
//! - HRV-054..056: governance / overclaim.

use std::fmt;

/// P37 history retention violation errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HistoryRetentionViolation {
    // HRV-001..008 file reference / retention root set.
    /// HRV-001: a sandbox entry cannot be classified into a known file class.
    ReclamationUnknownFileEncountered,
    /// HRV-002: a file or pointer carries a foreign store identity.
    ReclamationForeignStoreIdentity,
    /// HRV-003: the owner marker does not match the maintenance caller.
    ReclamationForeignOwnerMarker,
    /// HRV-004: the retention root set cannot be proven complete.
    RetentionRootSetIncomplete,
    /// HRV-005: maintenance requires a current pointer but none is present.
    ReclamationMissingCurrentPointer,
    /// HRV-006: the pointer names a generation whose snapshot is absent.
    ReclamationCurrentGenerationUnresolved,
    /// HRV-007: a reference graph edge points at a generation that does not exist.
    ReclamationReferenceDangling,
    /// HRV-008: a candidate path escapes the admitted sandbox containment.
    ReclamationPathEscapesSandbox,
    // HRV-009..016 reclamation eligibility.
    /// HRV-009: the current authoritative generation was offered for reclamation.
    CurrentGenerationReclamationRejected,
    /// HRV-010: maintenance tried to mutate the recoverable set without a kernel guard.
    ReclamationWithoutKernelGuardRejected,
    /// HRV-011: the disk head moved between plan formation and execution.
    StaleReclamationPlanRejected,
    /// HRV-012: a reader-pinned generation was offered for reclamation.
    ReaderPinnedGenerationReclamationRejected,
    /// HRV-013: an unknown-owner generation was offered for reclamation.
    UnknownOwnerGenerationReclamationRejected,
    /// HRV-014: a pending/unknown transaction still depends on the candidate.
    PendingTransactionDependencyRejected,
    /// HRV-015: the candidate is the sole recovery evidence and cannot be removed.
    RecoveryEvidenceGenerationReclamationRejected,
    /// HRV-016: the held lock identity failed validation during maintenance.
    LockIdentityInvalidForMaintenance,
    // HRV-017..024 compaction / logical history.
    /// HRV-017: an operation attempted to prune committed index entries.
    TransactionIndexPruningRejected,
    /// HRV-018: a committed transaction became absent after a compaction attempt.
    TransactionTombstoneForgotten,
    /// HRV-019: permit single-use history was offered for pruning.
    PermitHistoryPruningRejected,
    /// HRV-020: a commit receipt identity was offered for pruning.
    ReceiptIdentityPruningRejected,
    /// HRV-021: a proposed logical compaction loses protected facts.
    LogicalHistoryCompactionLossy,
    /// HRV-022: a probabilistic structure was offered as the sole identity authority.
    ProbabilisticDedupRejected,
    /// HRV-023: full history was offered replacement by summary counters.
    CounterOnlyHistoryRejected,
    /// HRV-024: no lossless logical compaction is available for the current head.
    LogicalCompactionUnavailable,
    // HRV-025..032 budget / capacity.
    /// HRV-025: the next snapshot would exceed the 4 MiB snapshot budget.
    SnapshotByteBudgetExhausted,
    /// HRV-026: the sandbox would exceed the 64 MiB total byte budget.
    SandboxByteBudgetExhausted,
    /// HRV-027: the run would exceed the 128-file budget.
    FileCountBudgetExhausted,
    /// HRV-028: the run would exceed the 1000-transaction budget.
    TransactionCountBudgetExhausted,
    /// HRV-029: the capacity precheck could not prove the next commit fits.
    CapacityPrecheckFailed,
    /// HRV-030: quota exhaustion was handled by deleting protected history.
    CapacityExhaustedHistoryDeletionRejected,
    /// HRV-031: persisted and recomputed capacity accounting disagree.
    ReclamationBudgetAccountingDrift,
    /// HRV-032: no safely reclaimable candidate exists under budget pressure.
    NoReclaimableCandidateUnderBudget,
    // HRV-033..040 recovery / ACK / replay after reclamation.
    /// HRV-033: reopen after reclamation failed to recover the head.
    ReopenAfterReclamationFailed,
    /// HRV-034: a replay after GC created a new generation or protected fact.
    ReplayAfterGcCreatedNewFact,
    /// HRV-035: a different-material retake was accepted after GC.
    ConflictAfterGcForgotten,
    /// HRV-036: an ACK UNKNOWN was inferred as NOT_APPLIED after GC.
    AckUnknownInferredNotAppliedAfterGc,
    /// HRV-037: permit consumption history reset after reclamation.
    PermitConsumptionResetAfterGc,
    /// HRV-038: partial maintenance requires an explicit recovery classification.
    MaintenancePartialRecoveryRequired,
    /// HRV-039: the maintenance outcome cannot be classified from available evidence.
    MaintenanceOutcomeUnknown,
    /// HRV-040: maintenance attempted to create a business commit fact.
    MaintenanceInterferedWithBusinessCommit,
    // HRV-041..048 rollback evidence.
    /// HRV-041: a locally observed high-water mark regressed on disk.
    ObservedHeadRegressionDetected,
    /// HRV-042: the pointer references a generation that no longer exists.
    RollbackPointerSnapshotMissing,
    /// HRV-043: a rolled-back store identity no longer matches the observer.
    RollbackStoreIdentityMismatch,
    /// HRV-044: bytes validate but the transaction history they carry is incomplete.
    ValidBytesButHistoryIncomplete,
    /// HRV-045: a complete self-consistent store replacement is undetectable locally.
    CompleteStoreReplacementUndetectable,
    /// HRV-046: a valid snapshot is not the current authoritative head.
    SnapshotValidButNotCurrentHead,
    /// HRV-047: insufficient evidence exists to adjudicate continuity.
    RollbackEvidenceInsufficient,
    /// HRV-048: a content digest was claimed as cryptographic authentication.
    HashIntegrityClaimedAsAuthentication,
    // HRV-049..053 sandbox / maintenance fault.
    /// HRV-049: injected fault before retention root enumeration.
    MaintenanceFaultBeforeRootEnumeration,
    /// HRV-050: injected fault after reclamation plan formation.
    MaintenanceFaultAfterPlan,
    /// HRV-051: injected fault during a file removal step.
    MaintenanceFaultDuringRemoval,
    /// HRV-052: injected fault during the maintenance directory sync.
    MaintenanceFaultDuringDirectorySync,
    /// HRV-053: injected fault before the maintenance ACK was recorded.
    MaintenanceFaultBeforeAck,
    // HRV-054..056 governance / overclaim.
    /// HRV-054: local maintenance was claimed as production durability.
    LocalMaintenanceClaimedProductionDurable,
    /// HRV-055: local observation was claimed as hostile rollback protection.
    LocalObservationClaimedHostileRollbackProtection,
    /// HRV-056: release readiness was opened while retention blockers remain.
    HistoryRetentionReleaseReadinessOpened,
}

impl HistoryRetentionViolation {
    /// Every variant in declaration order (HRV-001..056).
    pub const ALL: [Self; 56] = [
        Self::ReclamationUnknownFileEncountered,
        Self::ReclamationForeignStoreIdentity,
        Self::ReclamationForeignOwnerMarker,
        Self::RetentionRootSetIncomplete,
        Self::ReclamationMissingCurrentPointer,
        Self::ReclamationCurrentGenerationUnresolved,
        Self::ReclamationReferenceDangling,
        Self::ReclamationPathEscapesSandbox,
        Self::CurrentGenerationReclamationRejected,
        Self::ReclamationWithoutKernelGuardRejected,
        Self::StaleReclamationPlanRejected,
        Self::ReaderPinnedGenerationReclamationRejected,
        Self::UnknownOwnerGenerationReclamationRejected,
        Self::PendingTransactionDependencyRejected,
        Self::RecoveryEvidenceGenerationReclamationRejected,
        Self::LockIdentityInvalidForMaintenance,
        Self::TransactionIndexPruningRejected,
        Self::TransactionTombstoneForgotten,
        Self::PermitHistoryPruningRejected,
        Self::ReceiptIdentityPruningRejected,
        Self::LogicalHistoryCompactionLossy,
        Self::ProbabilisticDedupRejected,
        Self::CounterOnlyHistoryRejected,
        Self::LogicalCompactionUnavailable,
        Self::SnapshotByteBudgetExhausted,
        Self::SandboxByteBudgetExhausted,
        Self::FileCountBudgetExhausted,
        Self::TransactionCountBudgetExhausted,
        Self::CapacityPrecheckFailed,
        Self::CapacityExhaustedHistoryDeletionRejected,
        Self::ReclamationBudgetAccountingDrift,
        Self::NoReclaimableCandidateUnderBudget,
        Self::ReopenAfterReclamationFailed,
        Self::ReplayAfterGcCreatedNewFact,
        Self::ConflictAfterGcForgotten,
        Self::AckUnknownInferredNotAppliedAfterGc,
        Self::PermitConsumptionResetAfterGc,
        Self::MaintenancePartialRecoveryRequired,
        Self::MaintenanceOutcomeUnknown,
        Self::MaintenanceInterferedWithBusinessCommit,
        Self::ObservedHeadRegressionDetected,
        Self::RollbackPointerSnapshotMissing,
        Self::RollbackStoreIdentityMismatch,
        Self::ValidBytesButHistoryIncomplete,
        Self::CompleteStoreReplacementUndetectable,
        Self::SnapshotValidButNotCurrentHead,
        Self::RollbackEvidenceInsufficient,
        Self::HashIntegrityClaimedAsAuthentication,
        Self::MaintenanceFaultBeforeRootEnumeration,
        Self::MaintenanceFaultAfterPlan,
        Self::MaintenanceFaultDuringRemoval,
        Self::MaintenanceFaultDuringDirectorySync,
        Self::MaintenanceFaultBeforeAck,
        Self::LocalMaintenanceClaimedProductionDurable,
        Self::LocalObservationClaimedHostileRollbackProtection,
        Self::HistoryRetentionReleaseReadinessOpened,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ReclamationUnknownFileEncountered => "HRV-001",
            Self::ReclamationForeignStoreIdentity => "HRV-002",
            Self::ReclamationForeignOwnerMarker => "HRV-003",
            Self::RetentionRootSetIncomplete => "HRV-004",
            Self::ReclamationMissingCurrentPointer => "HRV-005",
            Self::ReclamationCurrentGenerationUnresolved => "HRV-006",
            Self::ReclamationReferenceDangling => "HRV-007",
            Self::ReclamationPathEscapesSandbox => "HRV-008",
            Self::CurrentGenerationReclamationRejected => "HRV-009",
            Self::ReclamationWithoutKernelGuardRejected => "HRV-010",
            Self::StaleReclamationPlanRejected => "HRV-011",
            Self::ReaderPinnedGenerationReclamationRejected => "HRV-012",
            Self::UnknownOwnerGenerationReclamationRejected => "HRV-013",
            Self::PendingTransactionDependencyRejected => "HRV-014",
            Self::RecoveryEvidenceGenerationReclamationRejected => "HRV-015",
            Self::LockIdentityInvalidForMaintenance => "HRV-016",
            Self::TransactionIndexPruningRejected => "HRV-017",
            Self::TransactionTombstoneForgotten => "HRV-018",
            Self::PermitHistoryPruningRejected => "HRV-019",
            Self::ReceiptIdentityPruningRejected => "HRV-020",
            Self::LogicalHistoryCompactionLossy => "HRV-021",
            Self::ProbabilisticDedupRejected => "HRV-022",
            Self::CounterOnlyHistoryRejected => "HRV-023",
            Self::LogicalCompactionUnavailable => "HRV-024",
            Self::SnapshotByteBudgetExhausted => "HRV-025",
            Self::SandboxByteBudgetExhausted => "HRV-026",
            Self::FileCountBudgetExhausted => "HRV-027",
            Self::TransactionCountBudgetExhausted => "HRV-028",
            Self::CapacityPrecheckFailed => "HRV-029",
            Self::CapacityExhaustedHistoryDeletionRejected => "HRV-030",
            Self::ReclamationBudgetAccountingDrift => "HRV-031",
            Self::NoReclaimableCandidateUnderBudget => "HRV-032",
            Self::ReopenAfterReclamationFailed => "HRV-033",
            Self::ReplayAfterGcCreatedNewFact => "HRV-034",
            Self::ConflictAfterGcForgotten => "HRV-035",
            Self::AckUnknownInferredNotAppliedAfterGc => "HRV-036",
            Self::PermitConsumptionResetAfterGc => "HRV-037",
            Self::MaintenancePartialRecoveryRequired => "HRV-038",
            Self::MaintenanceOutcomeUnknown => "HRV-039",
            Self::MaintenanceInterferedWithBusinessCommit => "HRV-040",
            Self::ObservedHeadRegressionDetected => "HRV-041",
            Self::RollbackPointerSnapshotMissing => "HRV-042",
            Self::RollbackStoreIdentityMismatch => "HRV-043",
            Self::ValidBytesButHistoryIncomplete => "HRV-044",
            Self::CompleteStoreReplacementUndetectable => "HRV-045",
            Self::SnapshotValidButNotCurrentHead => "HRV-046",
            Self::RollbackEvidenceInsufficient => "HRV-047",
            Self::HashIntegrityClaimedAsAuthentication => "HRV-048",
            Self::MaintenanceFaultBeforeRootEnumeration => "HRV-049",
            Self::MaintenanceFaultAfterPlan => "HRV-050",
            Self::MaintenanceFaultDuringRemoval => "HRV-051",
            Self::MaintenanceFaultDuringDirectorySync => "HRV-052",
            Self::MaintenanceFaultBeforeAck => "HRV-053",
            Self::LocalMaintenanceClaimedProductionDurable => "HRV-054",
            Self::LocalObservationClaimedHostileRollbackProtection => "HRV-055",
            Self::HistoryRetentionReleaseReadinessOpened => "HRV-056",
        }
    }
}

impl fmt::Display for HistoryRetentionViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for HistoryRetentionViolation {}

#[cfg(test)]
mod tests {
    use super::HistoryRetentionViolation as HRV;

    #[test]
    fn hrv_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = HRV::ALL.iter().map(|v| v.code()).collect();
        assert_eq!(codes.len(), 56);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 56, "HRV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("HRV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn hrv_family_does_not_collide_with_dti_range() {
        // Governance codes of the two families must remain distinct strings.
        assert_ne!(
            HRV::HistoryRetentionReleaseReadinessOpened.code(),
            crate::dti::DurableTransactionIntegrityViolation::DurableReleaseReadinessOpened.code()
        );
    }
}
