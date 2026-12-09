//! P43 global store authority enforcement diagnostics (GAV-001..056).
//!
//! # Prefix audit (AF-PHASE-P43-EXECUTION@1 §12)
//!
//! Before any code was written, a full-repository audit enumerated every
//! diagnostic prefix already in use. P42 left 29 registered families (the 28
//! present at P42 plus the P42 GHV family). Neither a `GAV-` code nor a bare
//! `GAV` token appeared anywhere in `crates/`, `docs/`, `tools/` or `spec/`.
//! The family therefore keeps the spec-proposed prefix without substitution.
//! Every earlier family (including P41 GNV and P42 GHV) is retained and never
//! renumbered.
//!
//! A GAV code names a condition of the *global* enforcement boundary P43 adds:
//! protected facts can no longer be created through any release-reachable
//! entry without a sealed local store authority derived from a verified
//! genesis, and the unique generation-1 genesis proof can no longer be removed
//! through any release-reachable reclamation entry, including the raw P37
//! engine, because the check now lives at the unlink boundary rather than in a
//! caller-chosen wrapper.
//!
//! A GAV code never turns cooperative local `flock` plus SHA-256 content
//! checks into hostile same-UID isolation, production durable authority,
//! distributed exactly-once or real power-loss durability (GAV-054..056 name
//! those limits).
//!
//! Ranges (AF-PHASE-P43-EXECUTION@1 §12.1):
//! - GAV-001..008: legacy first-commit bypass;
//! - GAV-009..016: commit authority / genesis;
//! - GAV-017..024: lock / store / disk head;
//! - GAV-025..032: genesis retention / raw GC;
//! - GAV-033..040: recovery / replay / ACK;
//! - GAV-041..048: compatibility / release reachability;
//! - GAV-049..053: sandbox / evidence;
//! - GAV-054..056: governance / overclaim.

use std::fmt;

/// P43 global store authority violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlobalAuthorityViolation {
    // GAV-001..008 legacy first-commit bypass.
    /// GAV-001: the retired V1 public commit entry was used without a sealed store authority.
    LegacyV1CommitEntryRequiresAuthority,
    /// GAV-002: the retired V0 prototype commit entry was used without any genesis authority.
    LegacyV0CommitEntryRequiresAuthority,
    /// GAV-003: a legacy V1 `admit` handle was treated as store authority.
    LegacyV1AdmitIsNotStoreAuthority,
    /// GAV-004: a legacy V0 `admit` handle was treated as store authority.
    LegacyV0AdmitIsNotStoreAuthority,
    /// GAV-005: a first protected commit was attempted without a verified authority token.
    FirstCommitWithoutAuthorityRejected,
    /// GAV-006: legacy sandbox admission alone attempted to authorize a protected commit.
    SandboxAdmissionIsNotStoreAuthority,
    /// GAV-007: a writer guard alone attempted to authorize a first protected commit.
    WriterGuardAloneFirstCommitRejected,
    /// GAV-008: an observational verdict was used to construct store authority.
    ObservationCannotConstructStoreAuthority,
    // GAV-009..016 commit authority / genesis.
    /// GAV-009: a sealed store authority token was forged outside the resolver gate.
    StoreAuthorityTokenForged,
    /// GAV-010: a commit presented authority whose genesis lineage no longer verifies.
    CommitAuthorityLineageInvalid,
    /// GAV-011: a commit presented authority whose generation-1 proof is missing.
    CommitAuthorityGenesisProofMissing,
    /// GAV-012: a commit presented authority whose generation-1 proof is corrupted.
    CommitAuthorityGenesisProofCorrupted,
    /// GAV-013: a commit presented authority bound to a different genesis identity.
    CommitAuthorityGenesisIdentityMismatch,
    /// GAV-014: a commit presented authority bound to a different request identity.
    CommitAuthorityRequestIdentityMismatch,
    /// GAV-015: a subsequent protected commit skipped genesis lineage validation.
    SubsequentCommitWithoutLineageRejected,
    /// GAV-016: pre-publication authority revalidation failed inside the exclusive boundary.
    CommitAuthorityRevalidationFailed,
    // GAV-017..024 lock / store / disk head.
    /// GAV-017: a commit observed a store identity conflict against its authority binding.
    StoreIdentityConflictAtCommit,
    /// GAV-018: a commit observed a lock object identity conflict against its authority binding.
    LockIdentityConflictAtCommit,
    /// GAV-019: a commit observed a writer epoch/fence conflict against its authority binding.
    WriterEpochConflictAtCommit,
    /// GAV-020: a commit observed a stale disk head against the authoritative pointer.
    StaleDiskHeadAtAuthorizedCommit,
    /// GAV-021: an authority token was presented against a different sandbox root.
    AuthorityStoreRootMismatch,
    /// GAV-022: the held lock object no longer matches the authority's stable lock inode.
    AuthorityLockInodeMismatch,
    /// GAV-023: the disk head advanced between authority resolution and publication.
    AuthorityHeadAdvancedBeforeCommit,
    /// GAV-024: a kernel writer guard was incorrectly treated as store authority.
    WriterGuardIsNotStoreAuthority,
    // GAV-025..032 genesis retention / raw GC.
    /// GAV-025: a raw reclamation plan proposed the generation-1 genesis proof for removal.
    RawReclamationPlanNamesGenesisProof,
    /// GAV-026: the unlink boundary refused to remove the generation-1 genesis proof.
    RawReclamationExecuteGenesisUnlinkRejected,
    /// GAV-027: generation 1 is a permanent retention root on every protected store.
    GenesisProofPermanentRetentionRoot,
    /// GAV-028: unlink-time authority revalidation against current store state failed.
    UnlinkBoundaryAuthorityRevalidationFailed,
    /// GAV-029: a stale reclamation plan was re-guarded against the live genesis root.
    StalePlanGenesisProtectionReapplied,
    /// GAV-030: a raw maintenance entry reached the engine without bypassing genesis protection.
    RawMaintenanceEntryIsEngineGuarded,
    /// GAV-031: the generation-1 proof digest changed before an authorized unlink decision.
    GenesisProofDigestChangedBeforeUnlink,
    /// GAV-032: a corrupted generation-1 proof was preserved, not reclaimed or rebuilt.
    CorruptedGenesisProofNotReclaimed,
    // GAV-033..040 recovery / replay / ACK.
    /// GAV-033: an unknown recovery state was incorrectly inferred to be a fresh store.
    RecoveryUnknownNotInferredFresh,
    /// GAV-034: recovery without a verifiable genesis failed closed.
    RecoveryWithoutGenesisFailsClosed,
    /// GAV-035: a replay was attempted without the retained genesis proof.
    ReplayRequiresGenesisProof,
    /// GAV-036: an ACK-unknown observation was incorrectly inferred as not-applied.
    AckUnknownNotInferredNotApplied,
    /// GAV-037: a retry attempted to commit without re-presenting store authority.
    RetryWithoutAuthorityRejected,
    /// GAV-038: recreating a missing genesis was refused instead of silently re-initialized.
    GenesisMissingRecreateRejected,
    /// GAV-039: a transaction replay attempted to append a duplicate protected fact.
    TransactionReplayDuplicateFactBlocked,
    /// GAV-040: a permit was presented for consumption a second time.
    PermitReconsumptionRejected,
    // GAV-041..048 compatibility / release reachability.
    /// GAV-041: V0 legacy write compatibility is retired; only restricted reads remain.
    LegacyV0WriteCompatibilityRetired,
    /// GAV-042: V1 legacy write compatibility is retired behind the authority entry.
    LegacyV1WriteCompatibilityRetired,
    /// GAV-043: legacy read compatibility is restricted to historical recovery, never authority.
    LegacyReadCompatibilityRestricted,
    /// GAV-044: implicit migration of a V0 store into genesis lineage was refused.
    ImplicitV0GenesisMigrationRejected,
    /// GAV-045: implicit migration of a V1 store into genesis lineage was refused.
    ImplicitV1GenesisMigrationRejected,
    /// GAV-046: an internal compatibility helper escaped the test-only boundary.
    CompatibilityHelperNotReleaseReachable,
    /// GAV-047: no `--all-features`/release build reopens a legacy write success path.
    AllFeaturesNoLegacyWriteEscape,
    /// GAV-048: a test-only helper was presented as release-reachable authority.
    TestHelperLeakageRejected,
    // GAV-049..053 sandbox / evidence.
    /// GAV-049: the operation escaped its admitted sandbox root.
    SandboxRootNotApproved,
    /// GAV-050: a parent-directory traversal escaped the admitted sandbox.
    SandboxPathTraversalRejected,
    /// GAV-051: a symlink alias escaped the admitted sandbox.
    SandboxSymlinkEscapeRejected,
    /// GAV-052: a RUNTIME case was offered without real execution evidence.
    RuntimeCaseMissingExecutionEvidence,
    /// GAV-053: a RUNTIME_PROCESS case was offered without an independent child process.
    ProcessCaseMissingChildEvidence,
    // GAV-054..056 governance / overclaim.
    /// GAV-054: local global enforcement is not a production durable authority.
    LocalEnforcementNotProductionAuthority,
    /// GAV-055: local ordering is not real power-loss/host-crash durability.
    LocalEnforcementNotPowerLossDurability,
    /// GAV-056: cooperative flock is not hostile same-UID protection; release stays blocked.
    HostileSameUidEnforcementOverclaim,
}

impl GlobalAuthorityViolation {
    /// Every variant in declaration order (GAV-001..056).
    pub const ALL: [Self; 56] = [
        Self::LegacyV1CommitEntryRequiresAuthority,
        Self::LegacyV0CommitEntryRequiresAuthority,
        Self::LegacyV1AdmitIsNotStoreAuthority,
        Self::LegacyV0AdmitIsNotStoreAuthority,
        Self::FirstCommitWithoutAuthorityRejected,
        Self::SandboxAdmissionIsNotStoreAuthority,
        Self::WriterGuardAloneFirstCommitRejected,
        Self::ObservationCannotConstructStoreAuthority,
        Self::StoreAuthorityTokenForged,
        Self::CommitAuthorityLineageInvalid,
        Self::CommitAuthorityGenesisProofMissing,
        Self::CommitAuthorityGenesisProofCorrupted,
        Self::CommitAuthorityGenesisIdentityMismatch,
        Self::CommitAuthorityRequestIdentityMismatch,
        Self::SubsequentCommitWithoutLineageRejected,
        Self::CommitAuthorityRevalidationFailed,
        Self::StoreIdentityConflictAtCommit,
        Self::LockIdentityConflictAtCommit,
        Self::WriterEpochConflictAtCommit,
        Self::StaleDiskHeadAtAuthorizedCommit,
        Self::AuthorityStoreRootMismatch,
        Self::AuthorityLockInodeMismatch,
        Self::AuthorityHeadAdvancedBeforeCommit,
        Self::WriterGuardIsNotStoreAuthority,
        Self::RawReclamationPlanNamesGenesisProof,
        Self::RawReclamationExecuteGenesisUnlinkRejected,
        Self::GenesisProofPermanentRetentionRoot,
        Self::UnlinkBoundaryAuthorityRevalidationFailed,
        Self::StalePlanGenesisProtectionReapplied,
        Self::RawMaintenanceEntryIsEngineGuarded,
        Self::GenesisProofDigestChangedBeforeUnlink,
        Self::CorruptedGenesisProofNotReclaimed,
        Self::RecoveryUnknownNotInferredFresh,
        Self::RecoveryWithoutGenesisFailsClosed,
        Self::ReplayRequiresGenesisProof,
        Self::AckUnknownNotInferredNotApplied,
        Self::RetryWithoutAuthorityRejected,
        Self::GenesisMissingRecreateRejected,
        Self::TransactionReplayDuplicateFactBlocked,
        Self::PermitReconsumptionRejected,
        Self::LegacyV0WriteCompatibilityRetired,
        Self::LegacyV1WriteCompatibilityRetired,
        Self::LegacyReadCompatibilityRestricted,
        Self::ImplicitV0GenesisMigrationRejected,
        Self::ImplicitV1GenesisMigrationRejected,
        Self::CompatibilityHelperNotReleaseReachable,
        Self::AllFeaturesNoLegacyWriteEscape,
        Self::TestHelperLeakageRejected,
        Self::SandboxRootNotApproved,
        Self::SandboxPathTraversalRejected,
        Self::SandboxSymlinkEscapeRejected,
        Self::RuntimeCaseMissingExecutionEvidence,
        Self::ProcessCaseMissingChildEvidence,
        Self::LocalEnforcementNotProductionAuthority,
        Self::LocalEnforcementNotPowerLossDurability,
        Self::HostileSameUidEnforcementOverclaim,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::LegacyV1CommitEntryRequiresAuthority => "GAV-001",
            Self::LegacyV0CommitEntryRequiresAuthority => "GAV-002",
            Self::LegacyV1AdmitIsNotStoreAuthority => "GAV-003",
            Self::LegacyV0AdmitIsNotStoreAuthority => "GAV-004",
            Self::FirstCommitWithoutAuthorityRejected => "GAV-005",
            Self::SandboxAdmissionIsNotStoreAuthority => "GAV-006",
            Self::WriterGuardAloneFirstCommitRejected => "GAV-007",
            Self::ObservationCannotConstructStoreAuthority => "GAV-008",
            Self::StoreAuthorityTokenForged => "GAV-009",
            Self::CommitAuthorityLineageInvalid => "GAV-010",
            Self::CommitAuthorityGenesisProofMissing => "GAV-011",
            Self::CommitAuthorityGenesisProofCorrupted => "GAV-012",
            Self::CommitAuthorityGenesisIdentityMismatch => "GAV-013",
            Self::CommitAuthorityRequestIdentityMismatch => "GAV-014",
            Self::SubsequentCommitWithoutLineageRejected => "GAV-015",
            Self::CommitAuthorityRevalidationFailed => "GAV-016",
            Self::StoreIdentityConflictAtCommit => "GAV-017",
            Self::LockIdentityConflictAtCommit => "GAV-018",
            Self::WriterEpochConflictAtCommit => "GAV-019",
            Self::StaleDiskHeadAtAuthorizedCommit => "GAV-020",
            Self::AuthorityStoreRootMismatch => "GAV-021",
            Self::AuthorityLockInodeMismatch => "GAV-022",
            Self::AuthorityHeadAdvancedBeforeCommit => "GAV-023",
            Self::WriterGuardIsNotStoreAuthority => "GAV-024",
            Self::RawReclamationPlanNamesGenesisProof => "GAV-025",
            Self::RawReclamationExecuteGenesisUnlinkRejected => "GAV-026",
            Self::GenesisProofPermanentRetentionRoot => "GAV-027",
            Self::UnlinkBoundaryAuthorityRevalidationFailed => "GAV-028",
            Self::StalePlanGenesisProtectionReapplied => "GAV-029",
            Self::RawMaintenanceEntryIsEngineGuarded => "GAV-030",
            Self::GenesisProofDigestChangedBeforeUnlink => "GAV-031",
            Self::CorruptedGenesisProofNotReclaimed => "GAV-032",
            Self::RecoveryUnknownNotInferredFresh => "GAV-033",
            Self::RecoveryWithoutGenesisFailsClosed => "GAV-034",
            Self::ReplayRequiresGenesisProof => "GAV-035",
            Self::AckUnknownNotInferredNotApplied => "GAV-036",
            Self::RetryWithoutAuthorityRejected => "GAV-037",
            Self::GenesisMissingRecreateRejected => "GAV-038",
            Self::TransactionReplayDuplicateFactBlocked => "GAV-039",
            Self::PermitReconsumptionRejected => "GAV-040",
            Self::LegacyV0WriteCompatibilityRetired => "GAV-041",
            Self::LegacyV1WriteCompatibilityRetired => "GAV-042",
            Self::LegacyReadCompatibilityRestricted => "GAV-043",
            Self::ImplicitV0GenesisMigrationRejected => "GAV-044",
            Self::ImplicitV1GenesisMigrationRejected => "GAV-045",
            Self::CompatibilityHelperNotReleaseReachable => "GAV-046",
            Self::AllFeaturesNoLegacyWriteEscape => "GAV-047",
            Self::TestHelperLeakageRejected => "GAV-048",
            Self::SandboxRootNotApproved => "GAV-049",
            Self::SandboxPathTraversalRejected => "GAV-050",
            Self::SandboxSymlinkEscapeRejected => "GAV-051",
            Self::RuntimeCaseMissingExecutionEvidence => "GAV-052",
            Self::ProcessCaseMissingChildEvidence => "GAV-053",
            Self::LocalEnforcementNotProductionAuthority => "GAV-054",
            Self::LocalEnforcementNotPowerLossDurability => "GAV-055",
            Self::HostileSameUidEnforcementOverclaim => "GAV-056",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::LegacyV1CommitEntryRequiresAuthority => {
                "legacy_v1_commit_entry_requires_authority"
            }
            Self::LegacyV0CommitEntryRequiresAuthority => {
                "legacy_v0_commit_entry_requires_authority"
            }
            Self::LegacyV1AdmitIsNotStoreAuthority => "legacy_v1_admit_is_not_store_authority",
            Self::LegacyV0AdmitIsNotStoreAuthority => "legacy_v0_admit_is_not_store_authority",
            Self::FirstCommitWithoutAuthorityRejected => "first_commit_without_authority_rejected",
            Self::SandboxAdmissionIsNotStoreAuthority => "sandbox_admission_is_not_store_authority",
            Self::WriterGuardAloneFirstCommitRejected => "writer_guard_alone_first_commit_rejected",
            Self::ObservationCannotConstructStoreAuthority => {
                "observation_cannot_construct_store_authority"
            }
            Self::StoreAuthorityTokenForged => "store_authority_token_forged",
            Self::CommitAuthorityLineageInvalid => "commit_authority_lineage_invalid",
            Self::CommitAuthorityGenesisProofMissing => "commit_authority_genesis_proof_missing",
            Self::CommitAuthorityGenesisProofCorrupted => {
                "commit_authority_genesis_proof_corrupted"
            }
            Self::CommitAuthorityGenesisIdentityMismatch => {
                "commit_authority_genesis_identity_mismatch"
            }
            Self::CommitAuthorityRequestIdentityMismatch => {
                "commit_authority_request_identity_mismatch"
            }
            Self::SubsequentCommitWithoutLineageRejected => {
                "subsequent_commit_without_lineage_rejected"
            }
            Self::CommitAuthorityRevalidationFailed => "commit_authority_revalidation_failed",
            Self::StoreIdentityConflictAtCommit => "store_identity_conflict_at_commit",
            Self::LockIdentityConflictAtCommit => "lock_identity_conflict_at_commit",
            Self::WriterEpochConflictAtCommit => "writer_epoch_conflict_at_commit",
            Self::StaleDiskHeadAtAuthorizedCommit => "stale_disk_head_at_authorized_commit",
            Self::AuthorityStoreRootMismatch => "authority_store_root_mismatch",
            Self::AuthorityLockInodeMismatch => "authority_lock_inode_mismatch",
            Self::AuthorityHeadAdvancedBeforeCommit => "authority_head_advanced_before_commit",
            Self::WriterGuardIsNotStoreAuthority => "writer_guard_is_not_store_authority",
            Self::RawReclamationPlanNamesGenesisProof => "raw_reclamation_plan_names_genesis_proof",
            Self::RawReclamationExecuteGenesisUnlinkRejected => {
                "raw_reclamation_execute_genesis_unlink_rejected"
            }
            Self::GenesisProofPermanentRetentionRoot => "genesis_proof_permanent_retention_root",
            Self::UnlinkBoundaryAuthorityRevalidationFailed => {
                "unlink_boundary_authority_revalidation_failed"
            }
            Self::StalePlanGenesisProtectionReapplied => "stale_plan_genesis_protection_reapplied",
            Self::RawMaintenanceEntryIsEngineGuarded => "raw_maintenance_entry_is_engine_guarded",
            Self::GenesisProofDigestChangedBeforeUnlink => {
                "genesis_proof_digest_changed_before_unlink"
            }
            Self::CorruptedGenesisProofNotReclaimed => "corrupted_genesis_proof_not_reclaimed",
            Self::RecoveryUnknownNotInferredFresh => "recovery_unknown_not_inferred_fresh",
            Self::RecoveryWithoutGenesisFailsClosed => "recovery_without_genesis_fails_closed",
            Self::ReplayRequiresGenesisProof => "replay_requires_genesis_proof",
            Self::AckUnknownNotInferredNotApplied => "ack_unknown_not_inferred_not_applied",
            Self::RetryWithoutAuthorityRejected => "retry_without_authority_rejected",
            Self::GenesisMissingRecreateRejected => "genesis_missing_recreate_rejected",
            Self::TransactionReplayDuplicateFactBlocked => {
                "transaction_replay_duplicate_fact_blocked"
            }
            Self::PermitReconsumptionRejected => "permit_reconsumption_rejected",
            Self::LegacyV0WriteCompatibilityRetired => "legacy_v0_write_compatibility_retired",
            Self::LegacyV1WriteCompatibilityRetired => "legacy_v1_write_compatibility_retired",
            Self::LegacyReadCompatibilityRestricted => "legacy_read_compatibility_restricted",
            Self::ImplicitV0GenesisMigrationRejected => "implicit_v0_genesis_migration_rejected",
            Self::ImplicitV1GenesisMigrationRejected => "implicit_v1_genesis_migration_rejected",
            Self::CompatibilityHelperNotReleaseReachable => {
                "compatibility_helper_not_release_reachable"
            }
            Self::AllFeaturesNoLegacyWriteEscape => "all_features_no_legacy_write_escape",
            Self::TestHelperLeakageRejected => "test_helper_leakage_rejected",
            Self::SandboxRootNotApproved => "sandbox_root_not_approved",
            Self::SandboxPathTraversalRejected => "sandbox_path_traversal_rejected",
            Self::SandboxSymlinkEscapeRejected => "sandbox_symlink_escape_rejected",
            Self::RuntimeCaseMissingExecutionEvidence => "runtime_case_missing_execution_evidence",
            Self::ProcessCaseMissingChildEvidence => "process_case_missing_child_evidence",
            Self::LocalEnforcementNotProductionAuthority => {
                "local_enforcement_not_production_authority"
            }
            Self::LocalEnforcementNotPowerLossDurability => {
                "local_enforcement_not_power_loss_durability"
            }
            Self::HostileSameUidEnforcementOverclaim => "hostile_same_uid_enforcement_overclaim",
        }
    }

    /// Documented result of the pre-implementation full-repository prefix audit.
    #[must_use]
    pub const fn prefix_audit_note() -> &'static str {
        "GAV prefix free at P43 start: no GAV- code or bare GAV token existed across 29 prior families; GAV-001..056 registered per AF-PHASE-P43-EXECUTION@1 section 12"
    }

    /// The rejection code naming the retired V1 legacy commit entry.
    #[must_use]
    pub const fn legacy_v1_commit_entry_code() -> Self {
        Self::LegacyV1CommitEntryRequiresAuthority
    }

    /// The rejection code naming the retired V0 legacy commit entry.
    #[must_use]
    pub const fn legacy_v0_commit_entry_code() -> Self {
        Self::LegacyV0CommitEntryRequiresAuthority
    }

    /// The rejection code naming a raw unlink of the generation-1 proof.
    #[must_use]
    pub const fn raw_unlink_rejection_code() -> Self {
        Self::RawReclamationExecuteGenesisUnlinkRejected
    }

    /// The condition naming a writer guard that is not store authority.
    #[must_use]
    pub const fn writer_guard_not_authority_code() -> Self {
        Self::WriterGuardIsNotStoreAuthority
    }

    /// The governance code keeping release readiness blocked.
    #[must_use]
    pub const fn release_blocked_code() -> Self {
        Self::HostileSameUidEnforcementOverclaim
    }
}

impl fmt::Display for GlobalAuthorityViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for GlobalAuthorityViolation {}

#[cfg(test)]
mod tests {
    use super::GlobalAuthorityViolation as GAV;

    #[test]
    fn gav_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = GAV::ALL.iter().map(|gav| gav.code()).collect();
        assert_eq!(codes.len(), 56);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 56, "GAV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("GAV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn gav_family_stays_distinct_from_earlier_families() {
        assert_ne!(GAV::LegacyV1CommitEntryRequiresAuthority.code(), "GHV-001");
        assert_ne!(
            GAV::RawReclamationExecuteGenesisUnlinkRejected.code(),
            "GHV-029"
        );
        assert!(GAV::prefix_audit_note().contains("GAV prefix free"));
    }

    #[test]
    fn rejection_constructors_stay_stable() {
        assert_eq!(GAV::legacy_v1_commit_entry_code().code(), "GAV-001");
        assert_eq!(GAV::legacy_v0_commit_entry_code().code(), "GAV-002");
        assert_eq!(GAV::raw_unlink_rejection_code().code(), "GAV-026");
        assert_eq!(GAV::writer_guard_not_authority_code().code(), "GAV-024");
        assert_eq!(GAV::release_blocked_code().code(), "GAV-056");
    }
}
