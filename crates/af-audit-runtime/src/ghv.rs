//! P42 genesis handoff continuity diagnostics (GHV-001..056).
//!
//! # Prefix audit (AF-PHASE-P42-EXECUTION@1 §13)
//!
//! Before any code was written, a full-repository audit enumerated every
//! diagnostic prefix already in use. P41 left 28 registered families
//! (`AEV, AHV, AUV, BOV, CPC, DLV, DTI, EBV, ECV, FTV, GNV, HRV, KLV, LCR,
//! LIV, LSV, MGV, OCV, PAV, PBV, PCV, RCV, RQV, RRV, SAV, SHA, TBV, TIV`).
//! Neither a `GHV-` code nor a bare `GHV` token appeared anywhere in
//! `crates/`, `docs/`, `tools/` or `spec/`. The family therefore keeps the
//! spec-proposed prefix without substitution. Every earlier family (including
//! P41 GNV) is retained and never renumbered.
//!
//! A GHV code names a condition of the *continuity* boundary P42 adds on top of
//! P41 genesis: connecting a verified genesis publication to the ordinary
//! protected transaction runtime without re-creating the store, keeping the
//! generation-1 genesis proof alive across ordinary commits and permitted
//! reclamation, replaying the genesis from the retained proof rather than the
//! moving head, resolving a partial genesis only on verified identity, and
//! keeping the genesis receipt distinct from an ordinary commit receipt.
//!
//! A GHV code never turns the local advisory `flock` + SHA-256 lineage checks
//! into hostile same-UID isolation, production durable commit, power-loss
//! durability or release readiness (GHV-053..056 name those limits).
//!
//! Ranges (AF-PHASE-P42-EXECUTION@1 §13.1):
//! - GHV-001..008: first commit / legacy bypass;
//! - GHV-009..016: genesis handoff / identity;
//! - GHV-017..024: lineage / retention root;
//! - GHV-025..032: GC / replay continuity;
//! - GHV-033..040: partial genesis resolution;
//! - GHV-041..046: ACK / receipt / cross-process;
//! - GHV-047..052: sandbox / compatibility;
//! - GHV-053..056: governance / overclaim.

use std::fmt;

/// P42 genesis handoff continuity violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GenesisHandoffViolation {
    // GHV-001..008 first commit / legacy bypass.
    /// GHV-001: a legacy V1 `admit` reached a first protected commit with no genesis authority.
    LegacyV1AdmitFirstCommitWithoutGenesis,
    /// GHV-002: a legacy V0 `admit` reached a first protected commit with no genesis authority.
    LegacyV0AdmitFirstCommitWithoutGenesis,
    /// GHV-003: a first-commit capability was built without a verified genesis handoff.
    FirstCommitCapabilityRequiresHandoff,
    /// GHV-004: legacy sandbox admission was treated as genesis authority.
    LegacySandboxAdmissionNotGenesisAuthority,
    /// GHV-005: a writer guard created a lock object for an identity-incomplete store.
    WriterGuardCreatesLockForIncompleteStore,
    /// GHV-006: a first protected commit lacking handoff authority was rejected.
    UnauthorizedFirstProtectedCommitRejected,
    /// GHV-007: a sealed genesis handoff token was forged outside the handoff gate.
    VerifiedHandoffForged,
    /// GHV-008: an observational verdict was used to construct a handoff capability.
    ObservationCannotConstructHandoff,
    // GHV-009..016 genesis handoff / identity.
    /// GHV-009: the presented genesis identity does not match the generation-1 proof.
    HandoffGenesisIdentityMismatch,
    /// GHV-010: the store identity changed across the handoff.
    HandoffStoreIdentityMismatch,
    /// GHV-011: the stable lock object identity changed across the handoff.
    HandoffLockIdentityMismatch,
    /// GHV-012: the generation-1 genesis proof file is missing.
    HandoffGenesisProofMissing,
    /// GHV-013: the generation-1 genesis proof is not a decodable V1 snapshot.
    HandoffGenesisProofNotV1,
    /// GHV-014: the head generation chain does not link back to generation 1.
    HandoffHeadLineageBroken,
    /// GHV-015: the presented genesis request identity does not match generation 1.
    HandoffRequestIdentityMismatch,
    /// GHV-016: a stale bootstrap handle attempted to overwrite an advanced head.
    StaleBootstrapHandleOverwriteRejected,
    // GHV-017..024 lineage / retention root.
    /// GHV-017: the generation-1 genesis proof was absent from the required retention roots.
    GenesisProofAbsentFromRetentionRoot,
    /// GHV-018: a reclamation plan proposed removing the genesis generation.
    GenesisGenerationReclamationProposed,
    /// GHV-019: an ordinary commit failed to carry genesis lineage to the new head.
    GenesisLineageNotCarriedToHead,
    /// GHV-020: an ordinary transaction minted a second genesis.
    OrdinaryCommitMintedSecondGenesis,
    /// GHV-021: the handoff regenerated the store identity instead of preserving it.
    StoreIdentityRegeneratedAtHandoff,
    /// GHV-022: the genesis identity stopped being verifiable after ordinary transactions.
    GenesisIdentityLostAfterTransaction,
    /// GHV-023: carrying lineage in every snapshot would require a frozen V1 format change.
    LineageFormatExtensionRequiresApproval,
    /// GHV-024: the on-disk location of the genesis proof could not be verified.
    GenesisProofLocationUnverifiable,
    // GHV-025..032 GC / replay continuity.
    /// GHV-025: reclamation of the unique genesis proof generation was refused.
    GenesisOnlyProofReclamationRejected,
    /// GHV-026: a genesis replay after GC could no longer verify the genesis.
    GenesisReplayUnverifiableAfterGc,
    /// GHV-027: a genesis replay was incorrectly bound to the moving head generation.
    GenesisReplayBoundToMovingHead,
    /// GHV-028: a reclamation plan stale against the current head was rejected.
    StaleReclamationPlanRejected,
    /// GHV-029: the pre-unlink double check found a live genesis evidence dependency.
    GenesisUnlinkDoubleCheckFailed,
    /// GHV-030: a business transaction replay appended a duplicate protected fact.
    TransactionReplayDuplicateFact,
    /// GHV-031: a genesis replay re-consumed a business permit.
    GenesisReplayReconsumedPermit,
    /// GHV-032: corrupted genesis history blocked reclamation rather than being rebuilt.
    CorruptedGenesisHistoryBlocksReclamation,
    // GHV-033..040 partial genesis resolution.
    /// GHV-033: a partial genesis was classified as a fresh empty store.
    PartialGenesisInferredFresh,
    /// GHV-034: a forward resume lacked a verifiable identity.
    PartialResumeIdentityInsufficient,
    /// GHV-035: a forward resume presented the wrong owner.
    PartialResumeWrongOwner,
    /// GHV-036: a different request attempted to resume a partial genesis.
    PartialResumeDifferentRequest,
    /// GHV-037: the stable lock object was replaced before a forward resume.
    PartialResumeLockObjectReplaced,
    /// GHV-038: an unconflicted candidate state could not be established for resume.
    PartialResumeCandidateConflict,
    /// GHV-039: unknown partial history requires explicit recovery.
    PartialHistoryUnknownRecoveryRequired,
    /// GHV-040: a forward resume was refused because the genesis material is corrupted.
    PartialResumeMaterialCorrupted,
    // GHV-041..046 ACK / receipt / cross-process.
    /// GHV-041: a genesis receipt was presented as an ordinary commit receipt.
    GenesisReceiptNotCommitReceipt,
    /// GHV-042: an ordinary commit receipt was presented as a genesis receipt.
    CommitReceiptNotGenesisReceipt,
    /// GHV-043: observing a genesis ACK was read as the first business transaction applied.
    GenesisAckDoesNotImplyTransactionApplied,
    /// GHV-044: an ACK-unknown state produced a duplicate genesis on retry.
    AckUnknownCausedDuplicateGenesis,
    /// GHV-045: a cross-process handoff observed drift in a bound identity.
    CrossProcessHandoffIdentityDrift,
    /// GHV-046: a reopened process did not re-verify the genesis before transacting.
    CrossProcessGenesisNotReverified,
    // GHV-047..052 sandbox / compatibility.
    /// GHV-047: the handoff sandbox root/owner/run admission was not approved.
    HandoffSandboxAdmissionNotApproved,
    /// GHV-048: a parent-directory traversal escaped the admitted handoff root.
    HandoffPathTraversalRejected,
    /// GHV-049: a symlink alias escaped the admitted handoff root.
    HandoffSymlinkEscapeRejected,
    /// GHV-050: implicit migration of a legacy V0 store into genesis lineage was refused.
    LegacyV0ImplicitMigrationRejected,
    /// GHV-051: implicit migration of a legacy V1 store into genesis lineage was refused.
    LegacyV1ImplicitGenesisMigrationRejected,
    /// GHV-052: a handoff operation exceeded the sandbox resource budget.
    HandoffSandboxBudgetExceeded,
    // GHV-053..056 governance / overclaim.
    /// GHV-053: a local handoff commit is not a production durable commit.
    LocalHandoffNotProductionDurableCommit,
    /// GHV-054: local genesis continuity is not production authority.
    LocalContinuityNotProductionAuthority,
    /// GHV-055: observed local continuity is not power-loss durability.
    PowerLossContinuityOverclaim,
    /// GHV-056: cooperative continuity is not hostile same-UID protection; release stays blocked.
    HostileSameUidHandoffOverclaim,
}

impl GenesisHandoffViolation {
    /// Every variant in declaration order (GHV-001..056).
    pub const ALL: [Self; 56] = [
        Self::LegacyV1AdmitFirstCommitWithoutGenesis,
        Self::LegacyV0AdmitFirstCommitWithoutGenesis,
        Self::FirstCommitCapabilityRequiresHandoff,
        Self::LegacySandboxAdmissionNotGenesisAuthority,
        Self::WriterGuardCreatesLockForIncompleteStore,
        Self::UnauthorizedFirstProtectedCommitRejected,
        Self::VerifiedHandoffForged,
        Self::ObservationCannotConstructHandoff,
        Self::HandoffGenesisIdentityMismatch,
        Self::HandoffStoreIdentityMismatch,
        Self::HandoffLockIdentityMismatch,
        Self::HandoffGenesisProofMissing,
        Self::HandoffGenesisProofNotV1,
        Self::HandoffHeadLineageBroken,
        Self::HandoffRequestIdentityMismatch,
        Self::StaleBootstrapHandleOverwriteRejected,
        Self::GenesisProofAbsentFromRetentionRoot,
        Self::GenesisGenerationReclamationProposed,
        Self::GenesisLineageNotCarriedToHead,
        Self::OrdinaryCommitMintedSecondGenesis,
        Self::StoreIdentityRegeneratedAtHandoff,
        Self::GenesisIdentityLostAfterTransaction,
        Self::LineageFormatExtensionRequiresApproval,
        Self::GenesisProofLocationUnverifiable,
        Self::GenesisOnlyProofReclamationRejected,
        Self::GenesisReplayUnverifiableAfterGc,
        Self::GenesisReplayBoundToMovingHead,
        Self::StaleReclamationPlanRejected,
        Self::GenesisUnlinkDoubleCheckFailed,
        Self::TransactionReplayDuplicateFact,
        Self::GenesisReplayReconsumedPermit,
        Self::CorruptedGenesisHistoryBlocksReclamation,
        Self::PartialGenesisInferredFresh,
        Self::PartialResumeIdentityInsufficient,
        Self::PartialResumeWrongOwner,
        Self::PartialResumeDifferentRequest,
        Self::PartialResumeLockObjectReplaced,
        Self::PartialResumeCandidateConflict,
        Self::PartialHistoryUnknownRecoveryRequired,
        Self::PartialResumeMaterialCorrupted,
        Self::GenesisReceiptNotCommitReceipt,
        Self::CommitReceiptNotGenesisReceipt,
        Self::GenesisAckDoesNotImplyTransactionApplied,
        Self::AckUnknownCausedDuplicateGenesis,
        Self::CrossProcessHandoffIdentityDrift,
        Self::CrossProcessGenesisNotReverified,
        Self::HandoffSandboxAdmissionNotApproved,
        Self::HandoffPathTraversalRejected,
        Self::HandoffSymlinkEscapeRejected,
        Self::LegacyV0ImplicitMigrationRejected,
        Self::LegacyV1ImplicitGenesisMigrationRejected,
        Self::HandoffSandboxBudgetExceeded,
        Self::LocalHandoffNotProductionDurableCommit,
        Self::LocalContinuityNotProductionAuthority,
        Self::PowerLossContinuityOverclaim,
        Self::HostileSameUidHandoffOverclaim,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::LegacyV1AdmitFirstCommitWithoutGenesis => "GHV-001",
            Self::LegacyV0AdmitFirstCommitWithoutGenesis => "GHV-002",
            Self::FirstCommitCapabilityRequiresHandoff => "GHV-003",
            Self::LegacySandboxAdmissionNotGenesisAuthority => "GHV-004",
            Self::WriterGuardCreatesLockForIncompleteStore => "GHV-005",
            Self::UnauthorizedFirstProtectedCommitRejected => "GHV-006",
            Self::VerifiedHandoffForged => "GHV-007",
            Self::ObservationCannotConstructHandoff => "GHV-008",
            Self::HandoffGenesisIdentityMismatch => "GHV-009",
            Self::HandoffStoreIdentityMismatch => "GHV-010",
            Self::HandoffLockIdentityMismatch => "GHV-011",
            Self::HandoffGenesisProofMissing => "GHV-012",
            Self::HandoffGenesisProofNotV1 => "GHV-013",
            Self::HandoffHeadLineageBroken => "GHV-014",
            Self::HandoffRequestIdentityMismatch => "GHV-015",
            Self::StaleBootstrapHandleOverwriteRejected => "GHV-016",
            Self::GenesisProofAbsentFromRetentionRoot => "GHV-017",
            Self::GenesisGenerationReclamationProposed => "GHV-018",
            Self::GenesisLineageNotCarriedToHead => "GHV-019",
            Self::OrdinaryCommitMintedSecondGenesis => "GHV-020",
            Self::StoreIdentityRegeneratedAtHandoff => "GHV-021",
            Self::GenesisIdentityLostAfterTransaction => "GHV-022",
            Self::LineageFormatExtensionRequiresApproval => "GHV-023",
            Self::GenesisProofLocationUnverifiable => "GHV-024",
            Self::GenesisOnlyProofReclamationRejected => "GHV-025",
            Self::GenesisReplayUnverifiableAfterGc => "GHV-026",
            Self::GenesisReplayBoundToMovingHead => "GHV-027",
            Self::StaleReclamationPlanRejected => "GHV-028",
            Self::GenesisUnlinkDoubleCheckFailed => "GHV-029",
            Self::TransactionReplayDuplicateFact => "GHV-030",
            Self::GenesisReplayReconsumedPermit => "GHV-031",
            Self::CorruptedGenesisHistoryBlocksReclamation => "GHV-032",
            Self::PartialGenesisInferredFresh => "GHV-033",
            Self::PartialResumeIdentityInsufficient => "GHV-034",
            Self::PartialResumeWrongOwner => "GHV-035",
            Self::PartialResumeDifferentRequest => "GHV-036",
            Self::PartialResumeLockObjectReplaced => "GHV-037",
            Self::PartialResumeCandidateConflict => "GHV-038",
            Self::PartialHistoryUnknownRecoveryRequired => "GHV-039",
            Self::PartialResumeMaterialCorrupted => "GHV-040",
            Self::GenesisReceiptNotCommitReceipt => "GHV-041",
            Self::CommitReceiptNotGenesisReceipt => "GHV-042",
            Self::GenesisAckDoesNotImplyTransactionApplied => "GHV-043",
            Self::AckUnknownCausedDuplicateGenesis => "GHV-044",
            Self::CrossProcessHandoffIdentityDrift => "GHV-045",
            Self::CrossProcessGenesisNotReverified => "GHV-046",
            Self::HandoffSandboxAdmissionNotApproved => "GHV-047",
            Self::HandoffPathTraversalRejected => "GHV-048",
            Self::HandoffSymlinkEscapeRejected => "GHV-049",
            Self::LegacyV0ImplicitMigrationRejected => "GHV-050",
            Self::LegacyV1ImplicitGenesisMigrationRejected => "GHV-051",
            Self::HandoffSandboxBudgetExceeded => "GHV-052",
            Self::LocalHandoffNotProductionDurableCommit => "GHV-053",
            Self::LocalContinuityNotProductionAuthority => "GHV-054",
            Self::PowerLossContinuityOverclaim => "GHV-055",
            Self::HostileSameUidHandoffOverclaim => "GHV-056",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::LegacyV1AdmitFirstCommitWithoutGenesis => {
                "legacy_v1_admit_first_commit_without_genesis"
            }
            Self::LegacyV0AdmitFirstCommitWithoutGenesis => {
                "legacy_v0_admit_first_commit_without_genesis"
            }
            Self::FirstCommitCapabilityRequiresHandoff => {
                "first_commit_capability_requires_handoff"
            }
            Self::LegacySandboxAdmissionNotGenesisAuthority => {
                "legacy_sandbox_admission_not_genesis_authority"
            }
            Self::WriterGuardCreatesLockForIncompleteStore => {
                "writer_guard_creates_lock_for_incomplete_store"
            }
            Self::UnauthorizedFirstProtectedCommitRejected => {
                "unauthorized_first_protected_commit_rejected"
            }
            Self::VerifiedHandoffForged => "verified_handoff_forged",
            Self::ObservationCannotConstructHandoff => "observation_cannot_construct_handoff",
            Self::HandoffGenesisIdentityMismatch => "handoff_genesis_identity_mismatch",
            Self::HandoffStoreIdentityMismatch => "handoff_store_identity_mismatch",
            Self::HandoffLockIdentityMismatch => "handoff_lock_identity_mismatch",
            Self::HandoffGenesisProofMissing => "handoff_genesis_proof_missing",
            Self::HandoffGenesisProofNotV1 => "handoff_genesis_proof_not_v1",
            Self::HandoffHeadLineageBroken => "handoff_head_lineage_broken",
            Self::HandoffRequestIdentityMismatch => "handoff_request_identity_mismatch",
            Self::StaleBootstrapHandleOverwriteRejected => {
                "stale_bootstrap_handle_overwrite_rejected"
            }
            Self::GenesisProofAbsentFromRetentionRoot => "genesis_proof_absent_from_retention_root",
            Self::GenesisGenerationReclamationProposed => "genesis_generation_reclamation_proposed",
            Self::GenesisLineageNotCarriedToHead => "genesis_lineage_not_carried_to_head",
            Self::OrdinaryCommitMintedSecondGenesis => "ordinary_commit_minted_second_genesis",
            Self::StoreIdentityRegeneratedAtHandoff => "store_identity_regenerated_at_handoff",
            Self::GenesisIdentityLostAfterTransaction => "genesis_identity_lost_after_transaction",
            Self::LineageFormatExtensionRequiresApproval => {
                "lineage_format_extension_requires_approval"
            }
            Self::GenesisProofLocationUnverifiable => "genesis_proof_location_unverifiable",
            Self::GenesisOnlyProofReclamationRejected => "genesis_only_proof_reclamation_rejected",
            Self::GenesisReplayUnverifiableAfterGc => "genesis_replay_unverifiable_after_gc",
            Self::GenesisReplayBoundToMovingHead => "genesis_replay_bound_to_moving_head",
            Self::StaleReclamationPlanRejected => "stale_reclamation_plan_rejected",
            Self::GenesisUnlinkDoubleCheckFailed => "genesis_unlink_double_check_failed",
            Self::TransactionReplayDuplicateFact => "transaction_replay_duplicate_fact",
            Self::GenesisReplayReconsumedPermit => "genesis_replay_reconsumed_permit",
            Self::CorruptedGenesisHistoryBlocksReclamation => {
                "corrupted_genesis_history_blocks_reclamation"
            }
            Self::PartialGenesisInferredFresh => "partial_genesis_inferred_fresh",
            Self::PartialResumeIdentityInsufficient => "partial_resume_identity_insufficient",
            Self::PartialResumeWrongOwner => "partial_resume_wrong_owner",
            Self::PartialResumeDifferentRequest => "partial_resume_different_request",
            Self::PartialResumeLockObjectReplaced => "partial_resume_lock_object_replaced",
            Self::PartialResumeCandidateConflict => "partial_resume_candidate_conflict",
            Self::PartialHistoryUnknownRecoveryRequired => {
                "partial_history_unknown_recovery_required"
            }
            Self::PartialResumeMaterialCorrupted => "partial_resume_material_corrupted",
            Self::GenesisReceiptNotCommitReceipt => "genesis_receipt_not_commit_receipt",
            Self::CommitReceiptNotGenesisReceipt => "commit_receipt_not_genesis_receipt",
            Self::GenesisAckDoesNotImplyTransactionApplied => {
                "genesis_ack_does_not_imply_transaction_applied"
            }
            Self::AckUnknownCausedDuplicateGenesis => "ack_unknown_caused_duplicate_genesis",
            Self::CrossProcessHandoffIdentityDrift => "cross_process_handoff_identity_drift",
            Self::CrossProcessGenesisNotReverified => "cross_process_genesis_not_reverified",
            Self::HandoffSandboxAdmissionNotApproved => "handoff_sandbox_admission_not_approved",
            Self::HandoffPathTraversalRejected => "handoff_path_traversal_rejected",
            Self::HandoffSymlinkEscapeRejected => "handoff_symlink_escape_rejected",
            Self::LegacyV0ImplicitMigrationRejected => "legacy_v0_implicit_migration_rejected",
            Self::LegacyV1ImplicitGenesisMigrationRejected => {
                "legacy_v1_implicit_genesis_migration_rejected"
            }
            Self::HandoffSandboxBudgetExceeded => "handoff_sandbox_budget_exceeded",
            Self::LocalHandoffNotProductionDurableCommit => {
                "local_handoff_not_production_durable_commit"
            }
            Self::LocalContinuityNotProductionAuthority => {
                "local_continuity_not_production_authority"
            }
            Self::PowerLossContinuityOverclaim => "power_loss_continuity_overclaim",
            Self::HostileSameUidHandoffOverclaim => "hostile_same_uid_handoff_overclaim",
        }
    }

    /// Documented result of the pre-implementation full-repository prefix audit.
    #[must_use]
    pub const fn prefix_audit_note() -> &'static str {
        "GHV prefix free at P42 start: no GHV- code or bare GHV token existed across 28 prior families; GHV-001..056 registered per AF-PHASE-P42-EXECUTION@1 section 13"
    }

    /// The rejection code naming an observational verdict promoted to handoff authority.
    #[must_use]
    pub const fn observation_promotion_code() -> Self {
        Self::ObservationCannotConstructHandoff
    }

    /// The rejection code naming partial genesis treated as fresh.
    #[must_use]
    pub const fn partial_fresh_code() -> Self {
        Self::PartialGenesisInferredFresh
    }

    /// The code naming refusal to reclaim the unique genesis proof.
    #[must_use]
    pub const fn genesis_root_protected_code() -> Self {
        Self::GenesisOnlyProofReclamationRejected
    }

    /// The governance code keeping release readiness blocked.
    #[must_use]
    pub const fn release_blocked_code() -> Self {
        Self::HostileSameUidHandoffOverclaim
    }
}

impl fmt::Display for GenesisHandoffViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for GenesisHandoffViolation {}

#[cfg(test)]
mod tests {
    use super::GenesisHandoffViolation as GHV;

    #[test]
    fn ghv_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = GHV::ALL.iter().map(|ghv| ghv.code()).collect();
        assert_eq!(codes.len(), 56);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 56, "GHV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("GHV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn ghv_family_stays_distinct_from_earlier_families() {
        assert_ne!(
            GHV::LegacyV1AdmitFirstCommitWithoutGenesis.code(),
            "GNV-001"
        );
        assert_ne!(GHV::PartialGenesisInferredFresh.code(), "GNV-025");
        assert!(GHV::prefix_audit_note().contains("GHV prefix free"));
    }

    #[test]
    fn rejection_constructors_stay_stable() {
        assert_eq!(GHV::observation_promotion_code().code(), "GHV-008");
        assert_eq!(GHV::partial_fresh_code().code(), "GHV-033");
        assert_eq!(GHV::genesis_root_protected_code().code(), "GHV-025");
        assert_eq!(GHV::release_blocked_code().code(), "GHV-056");
    }
}
