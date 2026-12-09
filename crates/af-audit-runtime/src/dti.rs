//! P36 durable transaction integrity diagnostics (DTI-001..048).
//!
//! Additive family: every earlier prefix (AUV..OCV, DLV, LCR, KLV) is retained
//! and never renumbered. A full-repository scan before P36 found no prior
//! `DTI-` use. A DTI code names a condition of the restricted local
//! durable-transaction experiment: transaction identity binding, durable
//! idempotency, disk-head compare-and-swap, ACK-unknown recovery, snapshot/
//! index integrity and internal format compatibility.
//!
//! A DTI code never converts an advisory `flock`, a local SHA-256 content
//! digest or a single-host replay observation into hostile-process
//! prevention, power-loss durability, production authority or external
//! exactly-once evidence (DTI-044..048 name those overclaims explicitly).
//!
//! Ranges (AF-PHASE-P36-EXECUTION@1 §10):
//! - DTI-001..008: transaction identity / material binding;
//! - DTI-009..016: durable idempotency / conflict;
//! - DTI-017..024: disk head CAS / stale handle;
//! - DTI-025..032: ACK UNKNOWN / recovery;
//! - DTI-033..038: snapshot / index integrity;
//! - DTI-039..043: compatibility / format version;
//! - DTI-044..048: governance / overclaim.

use std::fmt;

/// P36 durable transaction integrity errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DurableTransactionIntegrityViolation {
    // DTI-001..008 transaction identity / material.
    /// DTI-001: a commit was offered without a transaction identity.
    TransactionIdentityMissing,
    /// DTI-002: the transaction identity is malformed or outside its bounds.
    TransactionIdentityMalformed,
    /// DTI-003: no canonical material digest could be derived for the commit.
    MaterialDigestUnavailable,
    /// DTI-004: the candidate material digest does not match the bound payload.
    MaterialDigestMismatch,
    /// DTI-005: the transaction carried no record or protected fact binding.
    TransactionMaterialEmpty,
    /// DTI-006: a record identity inside the candidate is not internally consistent.
    RecordIdentityBindingInvalid,
    /// DTI-007: a permit identity inside the candidate is not internally consistent.
    PermitIdentityBindingInvalid,
    /// DTI-008: the operation identity does not match the bound material.
    OperationIdentityMismatch,
    // DTI-009..016 durable idempotency / conflict.
    /// DTI-009: the durable transaction index is absent where one is required.
    TransactionIndexAbsent,
    /// DTI-010: the same transaction identity is already bound to different material.
    SameTransactionDifferentMaterialConflict,
    /// DTI-011: a replay created a second protected fact for one logical transaction.
    ReplayCreatedDuplicateProtectedFact,
    /// DTI-012: the same permit was consumed under two transaction identities.
    PermitReuseAcrossTransaction,
    /// DTI-013: an index entry points at a record that does not exist in the snapshot.
    IndexRecordReferenceDangling,
    /// DTI-014: an index entry points at a permit consumption that does not exist.
    IndexPermitReferenceDangling,
    /// DTI-015: a new generation was published where the index required the existing commit.
    NewGenerationInsteadOfIdempotentReturn,
    /// DTI-016: the transaction index disposition is not one of the admitted states.
    IndexDispositionInvalid,
    // DTI-017..024 disk head CAS / stale handle.
    /// DTI-017: the handle's remembered generation is older than the disk pointer.
    StaleMemoryGeneration,
    /// DTI-018: the handle's remembered revision is older than the disk pointer.
    StaleMemoryRevision,
    /// DTI-019: the disk pointer moved between the two under-lock reads.
    DiskHeadChangedBetweenChecks,
    /// DTI-020: a commit proceeded against an in-memory revision without a disk read.
    CommitWithoutDiskHeadRevalidation,
    /// DTI-021: the disk pointer names a generation whose snapshot is missing.
    DiskPointerSnapshotMissing,
    /// DTI-022: the disk pointer store identity does not match the opened store.
    DiskPointerForeignStore,
    /// DTI-023: a stale handle published a pointer over a newer generation.
    StaleHandleOverwroteNewerHead,
    /// DTI-024: the candidate expected revision does not equal the current disk revision.
    ExpectedRevisionDiskMismatch,
    // DTI-025..032 ACK UNKNOWN / recovery.
    /// DTI-025: an unknown ACK was inferred as not-applied.
    AckUnknownInferredNotApplied,
    /// DTI-026: recovery could not locate the transaction in the durable index.
    RecoveredTransactionNotFound,
    /// DTI-027: the ACK-loss query returned evidence without a durable transaction fact.
    AckQueryWithoutTransactionFact,
    /// DTI-028: recovery used the lock file as a transaction fact source.
    LockFileTreatedAsTransactionFact,
    /// DTI-029: recovery advanced a generation on evidence that only proves preparation.
    PreparedOnlyAdvancedAsCommitted,
    /// DTI-030: a takeover reset the committed generation, epoch or consumption history.
    TakeoverResetCommittedHistory,
    /// DTI-031: recovery required reconciliation but was silently treated as success.
    RecoveryRequiredSuppressed,
    /// DTI-032: an old commit receipt queried a transaction whose material no longer matches.
    StaleReceiptMaterialDrift,
    // DTI-033..038 snapshot / index integrity.
    /// DTI-033: the persisted transaction index fails its integrity digest.
    TransactionIndexDigestMismatch,
    /// DTI-034: the index and the protected state disagree on the record set.
    IndexSnapshotRecordInconsistency,
    /// DTI-035: the index and the ledger disagree on the consumption set.
    IndexSnapshotPermitInconsistency,
    /// DTI-036: a snapshot generation is lower than its predecessor.
    SnapshotGenerationRollback,
    /// DTI-037: two recoverable candidates conflict for one pointer position.
    ConflictingRecoverableCandidates,
    /// DTI-038: the snapshot content is complete but its logical identity does not bind.
    SnapshotLogicalIdentityMismatch,
    // DTI-039..043 compatibility / format version.
    /// DTI-039: a V0 snapshot was assumed to carry a V1 transaction index.
    LegacyV0AssumedCompleteIndex,
    /// DTI-040: a V0 store was asked to prove a replay it cannot evidence.
    LegacyV0ReplayNotProvable,
    /// DTI-041: an unknown snapshot format version was encountered.
    SnapshotFormatVersionUnknown,
    /// DTI-042: an implicit migration attempted to rewrite a historical V0 snapshot.
    ImplicitV0MigrationRejected,
    /// DTI-043: an empty transaction index was silently created for damaged history.
    EmptyIndexFabricationRejected,
    // DTI-044..048 governance / overclaim.
    /// DTI-044: local replay safety was claimed as external exactly-once.
    LocalReplayClaimedExternalExactlyOnce,
    /// DTI-045: a local durable ACK was claimed as a production durable ACK.
    LocalAckClaimedProductionDurable,
    /// DTI-046: a controlled child termination was claimed as power-loss evidence.
    ControlledTerminationClaimedPowerLoss,
    /// DTI-047: an advisory lock was claimed as hostile same-UID prevention.
    AdvisoryLockClaimedHostilePrevention,
    /// DTI-048: the release gate was opened while durable-transaction blockers remain.
    DurableReleaseReadinessOpened,
}

impl DurableTransactionIntegrityViolation {
    /// Every variant in declaration order (DTI-001..048).
    pub const ALL: [Self; 48] = [
        Self::TransactionIdentityMissing,
        Self::TransactionIdentityMalformed,
        Self::MaterialDigestUnavailable,
        Self::MaterialDigestMismatch,
        Self::TransactionMaterialEmpty,
        Self::RecordIdentityBindingInvalid,
        Self::PermitIdentityBindingInvalid,
        Self::OperationIdentityMismatch,
        Self::TransactionIndexAbsent,
        Self::SameTransactionDifferentMaterialConflict,
        Self::ReplayCreatedDuplicateProtectedFact,
        Self::PermitReuseAcrossTransaction,
        Self::IndexRecordReferenceDangling,
        Self::IndexPermitReferenceDangling,
        Self::NewGenerationInsteadOfIdempotentReturn,
        Self::IndexDispositionInvalid,
        Self::StaleMemoryGeneration,
        Self::StaleMemoryRevision,
        Self::DiskHeadChangedBetweenChecks,
        Self::CommitWithoutDiskHeadRevalidation,
        Self::DiskPointerSnapshotMissing,
        Self::DiskPointerForeignStore,
        Self::StaleHandleOverwroteNewerHead,
        Self::ExpectedRevisionDiskMismatch,
        Self::AckUnknownInferredNotApplied,
        Self::RecoveredTransactionNotFound,
        Self::AckQueryWithoutTransactionFact,
        Self::LockFileTreatedAsTransactionFact,
        Self::PreparedOnlyAdvancedAsCommitted,
        Self::TakeoverResetCommittedHistory,
        Self::RecoveryRequiredSuppressed,
        Self::StaleReceiptMaterialDrift,
        Self::TransactionIndexDigestMismatch,
        Self::IndexSnapshotRecordInconsistency,
        Self::IndexSnapshotPermitInconsistency,
        Self::SnapshotGenerationRollback,
        Self::ConflictingRecoverableCandidates,
        Self::SnapshotLogicalIdentityMismatch,
        Self::LegacyV0AssumedCompleteIndex,
        Self::LegacyV0ReplayNotProvable,
        Self::SnapshotFormatVersionUnknown,
        Self::ImplicitV0MigrationRejected,
        Self::EmptyIndexFabricationRejected,
        Self::LocalReplayClaimedExternalExactlyOnce,
        Self::LocalAckClaimedProductionDurable,
        Self::ControlledTerminationClaimedPowerLoss,
        Self::AdvisoryLockClaimedHostilePrevention,
        Self::DurableReleaseReadinessOpened,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::TransactionIdentityMissing => "DTI-001",
            Self::TransactionIdentityMalformed => "DTI-002",
            Self::MaterialDigestUnavailable => "DTI-003",
            Self::MaterialDigestMismatch => "DTI-004",
            Self::TransactionMaterialEmpty => "DTI-005",
            Self::RecordIdentityBindingInvalid => "DTI-006",
            Self::PermitIdentityBindingInvalid => "DTI-007",
            Self::OperationIdentityMismatch => "DTI-008",
            Self::TransactionIndexAbsent => "DTI-009",
            Self::SameTransactionDifferentMaterialConflict => "DTI-010",
            Self::ReplayCreatedDuplicateProtectedFact => "DTI-011",
            Self::PermitReuseAcrossTransaction => "DTI-012",
            Self::IndexRecordReferenceDangling => "DTI-013",
            Self::IndexPermitReferenceDangling => "DTI-014",
            Self::NewGenerationInsteadOfIdempotentReturn => "DTI-015",
            Self::IndexDispositionInvalid => "DTI-016",
            Self::StaleMemoryGeneration => "DTI-017",
            Self::StaleMemoryRevision => "DTI-018",
            Self::DiskHeadChangedBetweenChecks => "DTI-019",
            Self::CommitWithoutDiskHeadRevalidation => "DTI-020",
            Self::DiskPointerSnapshotMissing => "DTI-021",
            Self::DiskPointerForeignStore => "DTI-022",
            Self::StaleHandleOverwroteNewerHead => "DTI-023",
            Self::ExpectedRevisionDiskMismatch => "DTI-024",
            Self::AckUnknownInferredNotApplied => "DTI-025",
            Self::RecoveredTransactionNotFound => "DTI-026",
            Self::AckQueryWithoutTransactionFact => "DTI-027",
            Self::LockFileTreatedAsTransactionFact => "DTI-028",
            Self::PreparedOnlyAdvancedAsCommitted => "DTI-029",
            Self::TakeoverResetCommittedHistory => "DTI-030",
            Self::StaleReceiptMaterialDrift => "DTI-031",
            Self::RecoveryRequiredSuppressed => "DTI-032",
            Self::TransactionIndexDigestMismatch => "DTI-033",
            Self::IndexSnapshotRecordInconsistency => "DTI-034",
            Self::IndexSnapshotPermitInconsistency => "DTI-035",
            Self::SnapshotGenerationRollback => "DTI-036",
            Self::ConflictingRecoverableCandidates => "DTI-037",
            Self::SnapshotLogicalIdentityMismatch => "DTI-038",
            Self::LegacyV0AssumedCompleteIndex => "DTI-039",
            Self::LegacyV0ReplayNotProvable => "DTI-040",
            Self::SnapshotFormatVersionUnknown => "DTI-041",
            Self::ImplicitV0MigrationRejected => "DTI-042",
            Self::EmptyIndexFabricationRejected => "DTI-043",
            Self::LocalReplayClaimedExternalExactlyOnce => "DTI-044",
            Self::LocalAckClaimedProductionDurable => "DTI-045",
            Self::ControlledTerminationClaimedPowerLoss => "DTI-046",
            Self::AdvisoryLockClaimedHostilePrevention => "DTI-047",
            Self::DurableReleaseReadinessOpened => "DTI-048",
        }
    }
}

impl fmt::Display for DurableTransactionIntegrityViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(test)]
mod tests {
    use super::DurableTransactionIntegrityViolation as DTI;

    #[test]
    fn dti_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = DTI::ALL.iter().map(|v| v.code()).collect();
        assert_eq!(codes.len(), 48);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 48, "DTI codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("DTI-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }
}
