//! P45 cleanup provenance diagnostics (CPV-001..056).
//!
//! # Prefix audit (AF-PHASE-P45-EXECUTION@1 §12)
//!
//! Before registration the whole repository was scanned for the proposed
//! prefix. The bare token `CPV-` and the name `CleanupProvenanceViolation`
//! appeared nowhere in `crates/`, `docs/`, `tools/` or `spec/`, so the
//! spec-proposed prefix is used without substitution. The visually similar
//! `PCV-` prefix is a different, already-registered P29 family
//! (permit/capability consumption in `pcv.rs`); `CPV-` and `PCV-` never
//! overlap. Every earlier family
//! (GNV/GHV/EBV/BOV/RQV/HRV/DTI/KLV/DLV/LCR/GAV/MSV/...) is retained and
//! never renumbered.
//!
//! A CPV code names a condition of the P45 *cleanup provenance* boundary:
//! a store may be cleaned only after an affirmative provenance
//! classification backed by integrity-verified evidence, deletion
//! eligibility must be revalidated against current file/directory identity
//! immediately before the unlink, and unknown, partial or corrupted stores
//! fail closed rather than defaulting to the broad legacy cleanup branch.
//!
//! CPV variants classify real runtime rejections, machine-validator
//! verdicts and governance non-claims. A variant is marked verified only
//! when a runtime path or a machine validator actually exhibits the
//! behavior; no CPV code is emitted from a constant alone. Cooperative
//! local identity revalidation is never upgraded into hostile same-UID
//! isolation, production authority or power-loss durability
//! (CPV-054..056 name those limits).
//!
//! Ranges (AF-PHASE-P45-EXECUTION@1 §12.1):
//! - CPV-001..008: cleanup entry / authority;
//! - CPV-009..016: store provenance;
//! - CPV-017..024: genesis / legacy classification;
//! - CPV-025..032: path / file identity;
//! - CPV-033..040: retention / unlink;
//! - CPV-041..048: recovery / cross-process;
//! - CPV-049..053: evidence / dependency integrity;
//! - CPV-054..056: governance / overclaim.

use std::fmt;

/// P45 cleanup provenance violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CleanupProvenanceViolation {
    // CPV-001..008 cleanup entry / authority.
    /// CPV-001: cleanup entry without an owner marker is rejected.
    CleanupEntryRequiresOwnerMarker,
    /// CPV-002: cleanup entry with a foreign owner marker is rejected.
    CleanupEntryOwnerMismatch,
    /// CPV-003: a writer guard alone is not cleanup/deletion authority.
    CleanupAuthorityDistinctFromStoreAuthority,
    /// CPV-004: store commit authority cannot delete the genesis proof.
    StoreAuthorityCannotDeleteGenesis,
    /// CPV-005: a cleanup owner cannot rewrite the commit pointer.
    CleanupOwnerCannotRewritePointer,
    /// CPV-006: a reclamation plan built for another store is rejected.
    ForeignReclamationPlanRejected,
    /// CPV-007: recovery cleanup cannot delete a published business generation.
    RecoveryCleanupCannotDeletePublishedGeneration,
    /// CPV-008: the testkit fixture builder refuses to overwrite a protected store.
    TestkitOverwriteOfProtectedStoreRejected,
    // CPV-009..016 store provenance.
    /// CPV-009: cleanup requires an affirmative provenance classification.
    ProvenanceClassificationRequired,
    /// CPV-010: a store whose provenance cannot be established fails closed.
    UnknownProvenanceFailClosed,
    /// CPV-011: the available evidence is insufficient to classify the store.
    ProvenanceEvidenceInsufficient,
    /// CPV-012: an owner marker string alone does not establish provenance.
    OwnerMarkerIsNotProvenance,
    /// CPV-013: magic bytes alone do not grant a cleanup classification.
    MagicBytesAreNotClassification,
    /// CPV-014: pointer existence alone does not establish provenance.
    PointerExistenceIsNotProvenance,
    /// CPV-015: a file name or layout convention alone does not establish provenance.
    FileNameIsNotProvenance,
    /// CPV-016: the frame store identity conflicts with the pointer/request identity.
    StoreIdentityConflictDetected,
    // CPV-017..024 genesis / legacy classification.
    /// CPV-017: a missing generation-1 with a live pointer is not a fresh store.
    MissingGenesisClassifiedFreshRejected,
    /// CPV-018: a corrupted genesis frame must not be classified as legacy V0.
    CorruptedGenesisClassifiedLegacyRejected,
    /// CPV-019: a frame carrying only a magic header has no verifiable body.
    MagicOnlyGenesisFrameRejected,
    /// CPV-020: a frame whose magic was altered is corrupted, not legacy.
    MagicAlteredFrameRejected,
    /// CPV-021: a partially published genesis candidate blocks cleanup.
    PartialGenesisStoreDetected,
    /// CPV-022: an integrity-verified V1 genesis-lineage store.
    VerifiedGenesisV1Classification,
    /// CPV-023: an integrity-verified legacy V0 store under the P33 contract.
    VerifiedLegacyV0Classification,
    /// CPV-024: a legacy V1 store without a genesis proof, verified but unpromoted.
    LegacyV1WithoutGenesisClassified,
    // CPV-025..032 path / file identity.
    /// CPV-025: a path string identity is distinct from the operated file object.
    PathIdentityDistinctFromFileIdentity,
    /// CPV-026: protected-file eligibility is revalidated immediately before the unlink.
    PreUnlinkInodeRevalidationRequired,
    /// CPV-027: the target file's (device, inode) changed after planning.
    TargetInodeChangedRejected,
    /// CPV-028: the parent directory's (device, inode) changed after planning.
    ParentDirectoryInodeChangedRejected,
    /// CPV-029: a target that became a symlink is rejected fail-closed.
    TargetBecameSymlinkRejected,
    /// CPV-030: a parent directory that became a symlink is rejected fail-closed.
    ParentBecameSymlinkRejected,
    /// CPV-031: a lock object sharing a name but not an inode is a different object.
    LockInodeChangedRejected,
    /// CPV-032: a hardlink alias to a protected target is rejected.
    HardlinkAliasDetectedRejected,
    // CPV-033..040 retention / unlink.
    /// CPV-033: unlinking the unique genesis proof is refused.
    GenesisProofUnlinkRejected,
    /// CPV-034: unlinking the current pointer-referenced head is refused.
    CurrentHeadUnlinkRejected,
    /// CPV-035: unlinking a reader-pinned generation is refused.
    ReaderPinnedGenerationUnlinkRejected,
    /// CPV-036: a reclamation plan stale at execute time is refused.
    StaleReclamationPlanRejected,
    /// CPV-037: maintenance against a moved disk head is refused.
    StaleDiskHeadMaintenanceRejected,
    /// CPV-038: files of unknown ownership are preserved.
    UnknownOwnerFilePreserved,
    /// CPV-039: files belonging to a foreign store are preserved.
    ForeignStoreFilePreserved,
    /// CPV-040: unknown snapshot files are preserved pending recovery.
    UnknownSnapshotFilePreserved,
    // CPV-041..048 recovery / cross-process.
    /// CPV-041: the only evidence of an UNKNOWN recovery is preserved.
    RecoveryEvidencePreservedUnknown,
    /// CPV-042: unknown pending transaction evidence is preserved.
    PendingTransactionEvidencePreserved,
    /// CPV-043: a store identity change observed across processes rejects cleanup.
    CrossProcessStoreIdentityChangeRejected,
    /// CPV-044: cleanup while a reader is active rejects the pinned generation.
    CrossProcessCleanupWhileReaderActiveRejected,
    /// CPV-045: a corrupted genesis observed cross-process fails closed.
    CrossProcessCorruptedGenesisFailClosed,
    /// CPV-046: cross-process cleanup requires the cooperative lock protocol.
    CooperativeLockProtocolRequired,
    /// CPV-047: controlled child termination stays behind its experiment gate.
    ControlledTerminationGated,
    /// CPV-048: every cross-process cleanup observation records a run-level ledger entry.
    CrossProcessLedgerObservationRecorded,
    // CPV-049..053 evidence / dependency integrity.
    /// CPV-049: closure fields must be internally consistent machine evidence.
    InventoryConsistencyRequired,
    /// CPV-050: a hardcoded CLOSED disposition contradicting real classification is rejected.
    HardcodedClosureDispositionRejected,
    /// CPV-051: a process case requires a real run-level observation record.
    ProcessCaseRequiresRunEvidence,
    /// CPV-052: every historical projection delta needs a documented replacement contract.
    HistoricalProjectionDeltaAccounted,
    /// CPV-053: the testkit never enters the runtime normal/build dependency graph.
    TestkitNormalReleaseDependencyAbsent,
    // CPV-054..056 governance / overclaim.
    /// CPV-054: hostile same-UID full-file replacement protection remains unverified.
    HostileSameUidProtectionUnverified,
    /// CPV-055: local provenance is not production durable authority; release stays blocked.
    ProductionAuthorityOverclaimBlocked,
    /// CPV-056: local checks are not power-loss/host-crash durability evidence.
    PowerLossDurabilityOverclaimBlocked,
}

impl CleanupProvenanceViolation {
    /// Every variant in declaration order (CPV-001..056).
    pub const ALL: [Self; 56] = [
        Self::CleanupEntryRequiresOwnerMarker,
        Self::CleanupEntryOwnerMismatch,
        Self::CleanupAuthorityDistinctFromStoreAuthority,
        Self::StoreAuthorityCannotDeleteGenesis,
        Self::CleanupOwnerCannotRewritePointer,
        Self::ForeignReclamationPlanRejected,
        Self::RecoveryCleanupCannotDeletePublishedGeneration,
        Self::TestkitOverwriteOfProtectedStoreRejected,
        Self::ProvenanceClassificationRequired,
        Self::UnknownProvenanceFailClosed,
        Self::ProvenanceEvidenceInsufficient,
        Self::OwnerMarkerIsNotProvenance,
        Self::MagicBytesAreNotClassification,
        Self::PointerExistenceIsNotProvenance,
        Self::FileNameIsNotProvenance,
        Self::StoreIdentityConflictDetected,
        Self::MissingGenesisClassifiedFreshRejected,
        Self::CorruptedGenesisClassifiedLegacyRejected,
        Self::MagicOnlyGenesisFrameRejected,
        Self::MagicAlteredFrameRejected,
        Self::PartialGenesisStoreDetected,
        Self::VerifiedGenesisV1Classification,
        Self::VerifiedLegacyV0Classification,
        Self::LegacyV1WithoutGenesisClassified,
        Self::PathIdentityDistinctFromFileIdentity,
        Self::PreUnlinkInodeRevalidationRequired,
        Self::TargetInodeChangedRejected,
        Self::ParentDirectoryInodeChangedRejected,
        Self::TargetBecameSymlinkRejected,
        Self::ParentBecameSymlinkRejected,
        Self::LockInodeChangedRejected,
        Self::HardlinkAliasDetectedRejected,
        Self::GenesisProofUnlinkRejected,
        Self::CurrentHeadUnlinkRejected,
        Self::ReaderPinnedGenerationUnlinkRejected,
        Self::StaleReclamationPlanRejected,
        Self::StaleDiskHeadMaintenanceRejected,
        Self::UnknownOwnerFilePreserved,
        Self::ForeignStoreFilePreserved,
        Self::UnknownSnapshotFilePreserved,
        Self::RecoveryEvidencePreservedUnknown,
        Self::PendingTransactionEvidencePreserved,
        Self::CrossProcessStoreIdentityChangeRejected,
        Self::CrossProcessCleanupWhileReaderActiveRejected,
        Self::CrossProcessCorruptedGenesisFailClosed,
        Self::CooperativeLockProtocolRequired,
        Self::ControlledTerminationGated,
        Self::CrossProcessLedgerObservationRecorded,
        Self::InventoryConsistencyRequired,
        Self::HardcodedClosureDispositionRejected,
        Self::ProcessCaseRequiresRunEvidence,
        Self::HistoricalProjectionDeltaAccounted,
        Self::TestkitNormalReleaseDependencyAbsent,
        Self::HostileSameUidProtectionUnverified,
        Self::ProductionAuthorityOverclaimBlocked,
        Self::PowerLossDurabilityOverclaimBlocked,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::CleanupEntryRequiresOwnerMarker => "CPV-001",
            Self::CleanupEntryOwnerMismatch => "CPV-002",
            Self::CleanupAuthorityDistinctFromStoreAuthority => "CPV-003",
            Self::StoreAuthorityCannotDeleteGenesis => "CPV-004",
            Self::CleanupOwnerCannotRewritePointer => "CPV-005",
            Self::ForeignReclamationPlanRejected => "CPV-006",
            Self::RecoveryCleanupCannotDeletePublishedGeneration => "CPV-007",
            Self::TestkitOverwriteOfProtectedStoreRejected => "CPV-008",
            Self::ProvenanceClassificationRequired => "CPV-009",
            Self::UnknownProvenanceFailClosed => "CPV-010",
            Self::ProvenanceEvidenceInsufficient => "CPV-011",
            Self::OwnerMarkerIsNotProvenance => "CPV-012",
            Self::MagicBytesAreNotClassification => "CPV-013",
            Self::PointerExistenceIsNotProvenance => "CPV-014",
            Self::FileNameIsNotProvenance => "CPV-015",
            Self::StoreIdentityConflictDetected => "CPV-016",
            Self::MissingGenesisClassifiedFreshRejected => "CPV-017",
            Self::CorruptedGenesisClassifiedLegacyRejected => "CPV-018",
            Self::MagicOnlyGenesisFrameRejected => "CPV-019",
            Self::MagicAlteredFrameRejected => "CPV-020",
            Self::PartialGenesisStoreDetected => "CPV-021",
            Self::VerifiedGenesisV1Classification => "CPV-022",
            Self::VerifiedLegacyV0Classification => "CPV-023",
            Self::LegacyV1WithoutGenesisClassified => "CPV-024",
            Self::PathIdentityDistinctFromFileIdentity => "CPV-025",
            Self::PreUnlinkInodeRevalidationRequired => "CPV-026",
            Self::TargetInodeChangedRejected => "CPV-027",
            Self::ParentDirectoryInodeChangedRejected => "CPV-028",
            Self::TargetBecameSymlinkRejected => "CPV-029",
            Self::ParentBecameSymlinkRejected => "CPV-030",
            Self::LockInodeChangedRejected => "CPV-031",
            Self::HardlinkAliasDetectedRejected => "CPV-032",
            Self::GenesisProofUnlinkRejected => "CPV-033",
            Self::CurrentHeadUnlinkRejected => "CPV-034",
            Self::ReaderPinnedGenerationUnlinkRejected => "CPV-035",
            Self::StaleReclamationPlanRejected => "CPV-036",
            Self::StaleDiskHeadMaintenanceRejected => "CPV-037",
            Self::UnknownOwnerFilePreserved => "CPV-038",
            Self::ForeignStoreFilePreserved => "CPV-039",
            Self::UnknownSnapshotFilePreserved => "CPV-040",
            Self::RecoveryEvidencePreservedUnknown => "CPV-041",
            Self::PendingTransactionEvidencePreserved => "CPV-042",
            Self::CrossProcessStoreIdentityChangeRejected => "CPV-043",
            Self::CrossProcessCleanupWhileReaderActiveRejected => "CPV-044",
            Self::CrossProcessCorruptedGenesisFailClosed => "CPV-045",
            Self::CooperativeLockProtocolRequired => "CPV-046",
            Self::ControlledTerminationGated => "CPV-047",
            Self::CrossProcessLedgerObservationRecorded => "CPV-048",
            Self::InventoryConsistencyRequired => "CPV-049",
            Self::HardcodedClosureDispositionRejected => "CPV-050",
            Self::ProcessCaseRequiresRunEvidence => "CPV-051",
            Self::HistoricalProjectionDeltaAccounted => "CPV-052",
            Self::TestkitNormalReleaseDependencyAbsent => "CPV-053",
            Self::HostileSameUidProtectionUnverified => "CPV-054",
            Self::ProductionAuthorityOverclaimBlocked => "CPV-055",
            Self::PowerLossDurabilityOverclaimBlocked => "CPV-056",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::CleanupEntryRequiresOwnerMarker => "cleanup_entry_requires_owner_marker",
            Self::CleanupEntryOwnerMismatch => "cleanup_entry_owner_mismatch",
            Self::CleanupAuthorityDistinctFromStoreAuthority => {
                "cleanup_authority_distinct_from_store_authority"
            }
            Self::StoreAuthorityCannotDeleteGenesis => "store_authority_cannot_delete_genesis",
            Self::CleanupOwnerCannotRewritePointer => "cleanup_owner_cannot_rewrite_pointer",
            Self::ForeignReclamationPlanRejected => "foreign_reclamation_plan_rejected",
            Self::RecoveryCleanupCannotDeletePublishedGeneration => {
                "recovery_cleanup_cannot_delete_published_generation"
            }
            Self::TestkitOverwriteOfProtectedStoreRejected => {
                "testkit_overwrite_of_protected_store_rejected"
            }
            Self::ProvenanceClassificationRequired => "provenance_classification_required",
            Self::UnknownProvenanceFailClosed => "unknown_provenance_fail_closed",
            Self::ProvenanceEvidenceInsufficient => "provenance_evidence_insufficient",
            Self::OwnerMarkerIsNotProvenance => "owner_marker_is_not_provenance",
            Self::MagicBytesAreNotClassification => "magic_bytes_are_not_classification",
            Self::PointerExistenceIsNotProvenance => "pointer_existence_is_not_provenance",
            Self::FileNameIsNotProvenance => "file_name_is_not_provenance",
            Self::StoreIdentityConflictDetected => "store_identity_conflict_detected",
            Self::MissingGenesisClassifiedFreshRejected => {
                "missing_genesis_classified_fresh_rejected"
            }
            Self::CorruptedGenesisClassifiedLegacyRejected => {
                "corrupted_genesis_classified_legacy_rejected"
            }
            Self::MagicOnlyGenesisFrameRejected => "magic_only_genesis_frame_rejected",
            Self::MagicAlteredFrameRejected => "magic_altered_frame_rejected",
            Self::PartialGenesisStoreDetected => "partial_genesis_store_detected",
            Self::VerifiedGenesisV1Classification => "verified_genesis_v1_classification",
            Self::VerifiedLegacyV0Classification => "verified_legacy_v0_classification",
            Self::LegacyV1WithoutGenesisClassified => "legacy_v1_without_genesis_classified",
            Self::PathIdentityDistinctFromFileIdentity => {
                "path_identity_distinct_from_file_identity"
            }
            Self::PreUnlinkInodeRevalidationRequired => "pre_unlink_inode_revalidation_required",
            Self::TargetInodeChangedRejected => "target_inode_changed_rejected",
            Self::ParentDirectoryInodeChangedRejected => "parent_directory_inode_changed_rejected",
            Self::TargetBecameSymlinkRejected => "target_became_symlink_rejected",
            Self::ParentBecameSymlinkRejected => "parent_became_symlink_rejected",
            Self::LockInodeChangedRejected => "lock_inode_changed_rejected",
            Self::HardlinkAliasDetectedRejected => "hardlink_alias_detected_rejected",
            Self::GenesisProofUnlinkRejected => "genesis_proof_unlink_rejected",
            Self::CurrentHeadUnlinkRejected => "current_head_unlink_rejected",
            Self::ReaderPinnedGenerationUnlinkRejected => {
                "reader_pinned_generation_unlink_rejected"
            }
            Self::StaleReclamationPlanRejected => "stale_reclamation_plan_rejected",
            Self::StaleDiskHeadMaintenanceRejected => "stale_disk_head_maintenance_rejected",
            Self::UnknownOwnerFilePreserved => "unknown_owner_file_preserved",
            Self::ForeignStoreFilePreserved => "foreign_store_file_preserved",
            Self::UnknownSnapshotFilePreserved => "unknown_snapshot_file_preserved",
            Self::RecoveryEvidencePreservedUnknown => "recovery_evidence_preserved_unknown",
            Self::PendingTransactionEvidencePreserved => "pending_transaction_evidence_preserved",
            Self::CrossProcessStoreIdentityChangeRejected => {
                "cross_process_store_identity_change_rejected"
            }
            Self::CrossProcessCleanupWhileReaderActiveRejected => {
                "cross_process_cleanup_while_reader_active_rejected"
            }
            Self::CrossProcessCorruptedGenesisFailClosed => {
                "cross_process_corrupted_genesis_fail_closed"
            }
            Self::CooperativeLockProtocolRequired => "cooperative_lock_protocol_required",
            Self::ControlledTerminationGated => "controlled_termination_gated",
            Self::CrossProcessLedgerObservationRecorded => {
                "cross_process_ledger_observation_recorded"
            }
            Self::InventoryConsistencyRequired => "inventory_consistency_required",
            Self::HardcodedClosureDispositionRejected => "hardcoded_closure_disposition_rejected",
            Self::ProcessCaseRequiresRunEvidence => "process_case_requires_run_evidence",
            Self::HistoricalProjectionDeltaAccounted => "historical_projection_delta_accounted",
            Self::TestkitNormalReleaseDependencyAbsent => {
                "testkit_normal_release_dependency_absent"
            }
            Self::HostileSameUidProtectionUnverified => "hostile_same_uid_protection_unverified",
            Self::ProductionAuthorityOverclaimBlocked => "production_authority_overclaim_blocked",
            Self::PowerLossDurabilityOverclaimBlocked => "power_loss_durability_overclaim_blocked",
        }
    }

    /// Documented result of the pre-implementation full-repository prefix audit.
    #[must_use]
    pub const fn prefix_audit_note() -> &'static str {
        "CPV prefix free at P45 start: no CPV- code or CleanupProvenanceViolation existed across the prior diagnostic families; CPV-001..056 registered per AF-PHASE-P45-EXECUTION@1 section 12"
    }

    /// The governance code that keeps release readiness blocked.
    #[must_use]
    pub const fn release_blocked_code() -> Self {
        Self::ProductionAuthorityOverclaimBlocked
    }

    /// The code naming the fail-closed unknown-provenance principle.
    #[must_use]
    pub const fn unknown_provenance_fail_closed_code() -> Self {
        Self::UnknownProvenanceFailClosed
    }

    /// The code naming pre-unlink identity revalidation.
    #[must_use]
    pub const fn pre_unlink_revalidation_code() -> Self {
        Self::PreUnlinkInodeRevalidationRequired
    }
}

impl fmt::Display for CleanupProvenanceViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for CleanupProvenanceViolation {}

#[cfg(test)]
mod tests {
    use super::CleanupProvenanceViolation as CPV;

    #[test]
    fn cpv_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = CPV::ALL.iter().map(|cpv| cpv.code()).collect();
        assert_eq!(codes.len(), 56);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 56, "CPV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("CPV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn cpv_family_stays_distinct_from_earlier_families() {
        assert_ne!(CPV::UnknownProvenanceFailClosed.code(), "MSV-032");
        assert_ne!(CPV::GenesisProofUnlinkRejected.code(), "GAV-026");
        assert!(CPV::prefix_audit_note().contains("CPV prefix free"));
    }

    #[test]
    fn rejection_constructors_stay_stable() {
        assert_eq!(CPV::unknown_provenance_fail_closed_code().code(), "CPV-010");
        assert_eq!(CPV::pre_unlink_revalidation_code().code(), "CPV-026");
        assert_eq!(CPV::release_blocked_code().code(), "CPV-055");
    }
}
