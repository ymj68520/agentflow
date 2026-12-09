//! P33 durable-local diagnostics (DLV-001..048).
//!
//! Additive family: every earlier prefix is retained and never renumbered.
//! A full-repository audit found no prior `DLV-` use. These codes name the
//! restricted local-file durable prototype conditions. A plain payload digest
//! is an integrity check only — never a signature, external anchor or
//! production authority proof, and no new HashV1 domain is registered.
//!
//! Ranges:
//! - DLV-001..006: local sandbox admission;
//! - DLV-007..014: snapshot encode / integrity;
//! - DLV-015..024: file commit / sync / rename;
//! - DLV-025..034: recovery / replay / corruption;
//! - DLV-035..040: path / budget / ownership;
//! - DLV-041..045: durability claim boundary;
//! - DLV-046..048: governance / release.

use std::fmt;

/// P33 restricted local durable prototype errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DurableLocalViolation {
    // DLV-001..006 sandbox admission.
    /// DLV-001: the sandbox root is outside the approved experiment area.
    SandboxRootNotApproved,
    /// DLV-002: the sandbox root escapes via a path traversal segment.
    SandboxPathTraversal,
    /// DLV-003: the sandbox path resolves through an unapproved symlink.
    SandboxSymlinkEscape,
    /// DLV-004: the run owner marker is missing or foreign.
    SandboxOwnerMismatch,
    /// DLV-005: free space or inode budget is below the contract minimum.
    SandboxCapacityInsufficient,
    /// DLV-006: a single-writer contract violation was detected.
    SandboxSingleWriterViolation,
    // DLV-007..014 snapshot encode / integrity.
    /// DLV-007: the snapshot magic does not match LocalDurableSnapshotV0.
    SnapshotMagicMismatch,
    /// DLV-008: the snapshot format version is unsupported.
    SnapshotUnsupportedVersion,
    /// DLV-009: the snapshot store identity does not match the opened store.
    SnapshotForeignStoreIdentity,
    /// DLV-010: the snapshot generation regressed.
    SnapshotGenerationRegression,
    /// DLV-011: the declared payload length is wrong or over budget.
    SnapshotPayloadLengthMismatch,
    /// DLV-012: the payload integrity digest does not verify.
    SnapshotDigestMismatch,
    /// DLV-013: the snapshot was truncated.
    SnapshotTruncated,
    /// DLV-014: an unknown field or state token appears in the snapshot.
    SnapshotUnknownField,
    // DLV-015..024 file commit / sync / rename.
    /// DLV-015: the private temporary candidate could not be created.
    CommitTempCreateFailed,
    /// DLV-016: writing the candidate file failed at the modeled stage.
    CommitTempWriteFailed,
    /// DLV-017: syncing the candidate file failed.
    CommitFileSyncFailed,
    /// DLV-018: publishing the immutable generation file failed.
    CommitGenerationRenameFailed,
    /// DLV-019: syncing the generation directory failed.
    CommitGenerationDirSyncFailed,
    /// DLV-020: writing the commit pointer candidate failed.
    CommitPointerWriteFailed,
    /// DLV-021: syncing the commit pointer failed.
    CommitPointerSyncFailed,
    /// DLV-022: atomically replacing the commit pointer failed.
    CommitPointerRenameFailed,
    /// DLV-023: the final commit-pointer directory sync failed.
    CommitFinalDirSyncFailed,
    /// DLV-024: a durable ACK would be returned before required syncs finish.
    CommitAckBeforeSync,
    // DLV-025..034 recovery / replay / corruption.
    /// DLV-025: the commit pointer is missing.
    RecoveryPointerMissing,
    /// DLV-026: the commit pointer is corrupt.
    RecoveryPointerCorrupt,
    /// DLV-027: the referenced snapshot is missing.
    RecoverySnapshotMissing,
    /// DLV-028: the owner fence in the snapshot does not match.
    RecoveryOwnerFenceMismatch,
    /// DLV-029: the transaction index is inconsistent on recovery.
    RecoveryTransactionIndexConflict,
    /// DLV-030: an orphan generation file was found.
    RecoveryOrphanGeneration,
    /// DLV-031: an orphan candidate file was found.
    RecoveryOrphanCandidate,
    /// DLV-032: the pointer and newest snapshot disagree.
    RecoveryPointerSnapshotMismatch,
    /// DLV-033: replaying the same material produced a second protected fact.
    ReplayCreatedDuplicateFact,
    /// DLV-034: a same-identity different-material replay was accepted.
    ReplayConflictingMaterialAccepted,
    // DLV-035..040 path / budget / ownership.
    /// DLV-035: a path escaped the sandbox during cleanup or write.
    PathEscapesSandbox,
    /// DLV-036: an existing unknown file would be overwritten.
    WouldOverwriteUnknownFile,
    /// DLV-037: the single-snapshot size budget was exceeded.
    SnapshotSizeBudgetExceeded,
    /// DLV-038: the total sandbox byte budget was exceeded.
    SandboxByteBudgetExceeded,
    /// DLV-039: the per-run file count budget was exceeded.
    SandboxFileBudgetExceeded,
    /// DLV-040: a write transaction budget was exceeded.
    SandboxTransactionBudgetExceeded,
    // DLV-041..045 durability claim boundary.
    /// DLV-041: local file persistence was claimed as power-loss durability.
    PowerLossDurabilityOverclaim,
    /// DLV-042: process-abort recovery was claimed without evidence.
    ProcessAbortRecoveryOverclaim,
    /// DLV-043: an in-memory result was promoted to a production durable ACK.
    InMemoryPromotedToProductionAck,
    /// DLV-044: a production witness was derived from the experimental store.
    ExperimentalStoreMintedProductionWitness,
    /// DLV-045: multi-process linearization was claimed for a local store.
    MultiProcessLinearizationOverclaim,
    // DLV-046..048 governance / release.
    /// DLV-046: a historical frozen corpus/projection would be mutated.
    HistoricalArtifactMutationRejected,
    /// DLV-047: the experimental backend was used as a production authority.
    ExperimentalBackendAsProductionAuthority,
    /// DLV-048: the release gate was opened while durable blockers remain.
    ReleaseReadinessIncorrectlyOpened,
    /// P40: the V0 legacy recovery entry retired. This tuple variant carries
    /// the authoritative EBV diagnostic; its [`Self::code`] emits the EBV
    /// code string rather than a new `DLV-NNN`, so the DLV vocabulary stays
    /// pinned at DLV-001..048 (AF-PHASE-P40 §11).
    LegacyBootstrapEntry(crate::ebv::EntryBootstrapViolation),
    /// P43: the V0 prototype write entry retired behind global store
    /// authority. This tuple variant carries the authoritative GAV
    /// diagnostic; its [`Self::code`] emits the GAV code string rather than a
    /// new `DLV-NNN`, so the DLV vocabulary stays pinned at DLV-001..048
    /// (AF-PHASE-P43 §10/§12).
    GlobalAuthorityEntry(crate::gav::GlobalAuthorityViolation),
    /// P45: a cleanup provenance or unlink-time identity rejection. This
    /// tuple variant carries the authoritative CPV diagnostic; its
    /// [`Self::code`] emits the CPV code string rather than a new
    /// `DLV-NNN`, so the DLV vocabulary stays pinned at DLV-001..048
    /// (AF-PHASE-P45 §12).
    CleanupProvenanceEntry(crate::cpv::CleanupProvenanceViolation),
    /// P46: a cleanup mutation linearization or evidence-provenance rejection.
    /// This tuple variant carries the authoritative CMV diagnostic; its
    /// [`Self::code`] emits the CMV code string rather than a new `DLV-NNN`,
    /// so the DLV vocabulary stays pinned at DLV-001..048
    /// (AF-PHASE-P46 §12).
    CleanupMutationEntry(crate::cmv::CleanupMutationViolation),
}

impl DurableLocalViolation {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::SandboxRootNotApproved => "DLV-001",
            Self::SandboxPathTraversal => "DLV-002",
            Self::SandboxSymlinkEscape => "DLV-003",
            Self::SandboxOwnerMismatch => "DLV-004",
            Self::SandboxCapacityInsufficient => "DLV-005",
            Self::SandboxSingleWriterViolation => "DLV-006",
            Self::SnapshotMagicMismatch => "DLV-007",
            Self::SnapshotUnsupportedVersion => "DLV-008",
            Self::SnapshotForeignStoreIdentity => "DLV-009",
            Self::SnapshotGenerationRegression => "DLV-010",
            Self::SnapshotPayloadLengthMismatch => "DLV-011",
            Self::SnapshotDigestMismatch => "DLV-012",
            Self::SnapshotTruncated => "DLV-013",
            Self::SnapshotUnknownField => "DLV-014",
            Self::CommitTempCreateFailed => "DLV-015",
            Self::CommitTempWriteFailed => "DLV-016",
            Self::CommitFileSyncFailed => "DLV-017",
            Self::CommitGenerationRenameFailed => "DLV-018",
            Self::CommitGenerationDirSyncFailed => "DLV-019",
            Self::CommitPointerWriteFailed => "DLV-020",
            Self::CommitPointerSyncFailed => "DLV-021",
            Self::CommitPointerRenameFailed => "DLV-022",
            Self::CommitFinalDirSyncFailed => "DLV-023",
            Self::CommitAckBeforeSync => "DLV-024",
            Self::RecoveryPointerMissing => "DLV-025",
            Self::RecoveryPointerCorrupt => "DLV-026",
            Self::RecoverySnapshotMissing => "DLV-027",
            Self::RecoveryOwnerFenceMismatch => "DLV-028",
            Self::RecoveryTransactionIndexConflict => "DLV-029",
            Self::RecoveryOrphanGeneration => "DLV-030",
            Self::RecoveryOrphanCandidate => "DLV-031",
            Self::RecoveryPointerSnapshotMismatch => "DLV-032",
            Self::ReplayCreatedDuplicateFact => "DLV-033",
            Self::ReplayConflictingMaterialAccepted => "DLV-034",
            Self::PathEscapesSandbox => "DLV-035",
            Self::WouldOverwriteUnknownFile => "DLV-036",
            Self::SnapshotSizeBudgetExceeded => "DLV-037",
            Self::SandboxByteBudgetExceeded => "DLV-038",
            Self::SandboxFileBudgetExceeded => "DLV-039",
            Self::SandboxTransactionBudgetExceeded => "DLV-040",
            Self::PowerLossDurabilityOverclaim => "DLV-041",
            Self::ProcessAbortRecoveryOverclaim => "DLV-042",
            Self::InMemoryPromotedToProductionAck => "DLV-043",
            Self::ExperimentalStoreMintedProductionWitness => "DLV-044",
            Self::MultiProcessLinearizationOverclaim => "DLV-045",
            Self::HistoricalArtifactMutationRejected => "DLV-046",
            Self::ExperimentalBackendAsProductionAuthority => "DLV-047",
            Self::ReleaseReadinessIncorrectlyOpened => "DLV-048",
            // The retired legacy entry surfaces its authoritative EBV code.
            Self::LegacyBootstrapEntry(ebv) => ebv.code(),
            // The retired V0 write entry surfaces its authoritative GAV code.
            Self::GlobalAuthorityEntry(gav) => gav.code(),
            // P45 cleanup provenance rejections surface their CPV code.
            Self::CleanupProvenanceEntry(cpv) => cpv.code(),
            // P46 mutation linearization rejections surface their CMV code.
            Self::CleanupMutationEntry(cmv) => cmv.code(),
        }
    }

    /// Snake-case machine kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::SandboxRootNotApproved => "sandbox_root_not_approved",
            Self::SandboxPathTraversal => "sandbox_path_traversal",
            Self::SandboxSymlinkEscape => "sandbox_symlink_escape",
            Self::SandboxOwnerMismatch => "sandbox_owner_mismatch",
            Self::SandboxCapacityInsufficient => "sandbox_capacity_insufficient",
            Self::SandboxSingleWriterViolation => "sandbox_single_writer_violation",
            Self::SnapshotMagicMismatch => "snapshot_magic_mismatch",
            Self::SnapshotUnsupportedVersion => "snapshot_unsupported_version",
            Self::SnapshotForeignStoreIdentity => "snapshot_foreign_store_identity",
            Self::SnapshotGenerationRegression => "snapshot_generation_regression",
            Self::SnapshotPayloadLengthMismatch => "snapshot_payload_length_mismatch",
            Self::SnapshotDigestMismatch => "snapshot_digest_mismatch",
            Self::SnapshotTruncated => "snapshot_truncated",
            Self::SnapshotUnknownField => "snapshot_unknown_field",
            Self::CommitTempCreateFailed => "commit_temp_create_failed",
            Self::CommitTempWriteFailed => "commit_temp_write_failed",
            Self::CommitFileSyncFailed => "commit_file_sync_failed",
            Self::CommitGenerationRenameFailed => "commit_generation_rename_failed",
            Self::CommitGenerationDirSyncFailed => "commit_generation_dir_sync_failed",
            Self::CommitPointerWriteFailed => "commit_pointer_write_failed",
            Self::CommitPointerSyncFailed => "commit_pointer_sync_failed",
            Self::CommitPointerRenameFailed => "commit_pointer_rename_failed",
            Self::CommitFinalDirSyncFailed => "commit_final_dir_sync_failed",
            Self::CommitAckBeforeSync => "commit_ack_before_sync",
            Self::RecoveryPointerMissing => "recovery_pointer_missing",
            Self::RecoveryPointerCorrupt => "recovery_pointer_corrupt",
            Self::RecoverySnapshotMissing => "recovery_snapshot_missing",
            Self::RecoveryOwnerFenceMismatch => "recovery_owner_fence_mismatch",
            Self::RecoveryTransactionIndexConflict => "recovery_transaction_index_conflict",
            Self::RecoveryOrphanGeneration => "recovery_orphan_generation",
            Self::RecoveryOrphanCandidate => "recovery_orphan_candidate",
            Self::RecoveryPointerSnapshotMismatch => "recovery_pointer_snapshot_mismatch",
            Self::ReplayCreatedDuplicateFact => "replay_created_duplicate_fact",
            Self::ReplayConflictingMaterialAccepted => "replay_conflicting_material_accepted",
            Self::PathEscapesSandbox => "path_escapes_sandbox",
            Self::WouldOverwriteUnknownFile => "would_overwrite_unknown_file",
            Self::SnapshotSizeBudgetExceeded => "snapshot_size_budget_exceeded",
            Self::SandboxByteBudgetExceeded => "sandbox_byte_budget_exceeded",
            Self::SandboxFileBudgetExceeded => "sandbox_file_budget_exceeded",
            Self::SandboxTransactionBudgetExceeded => "sandbox_transaction_budget_exceeded",
            Self::PowerLossDurabilityOverclaim => "power_loss_durability_overclaim",
            Self::ProcessAbortRecoveryOverclaim => "process_abort_recovery_overclaim",
            Self::InMemoryPromotedToProductionAck => "in_memory_promoted_to_production_ack",
            Self::ExperimentalStoreMintedProductionWitness => {
                "experimental_store_minted_production_witness"
            }
            Self::MultiProcessLinearizationOverclaim => "multi_process_linearization_overclaim",
            Self::HistoricalArtifactMutationRejected => "historical_artifact_mutation_rejected",
            Self::ExperimentalBackendAsProductionAuthority => {
                "experimental_backend_as_production_authority"
            }
            Self::ReleaseReadinessIncorrectlyOpened => "release_readiness_incorrectly_opened",
            Self::LegacyBootstrapEntry(_) => "legacy_bootstrap_entry",
            Self::GlobalAuthorityEntry(_) => "global_authority_entry",
            Self::CleanupProvenanceEntry(_) => "cleanup_provenance_entry",
            Self::CleanupMutationEntry(_) => "cleanup_mutation_entry",
        }
    }
}

impl std::error::Error for DurableLocalViolation {}

impl fmt::Display for DurableLocalViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code(), self.kind())
    }
}
