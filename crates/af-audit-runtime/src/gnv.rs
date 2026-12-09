//! P41 store genesis admission diagnostics (GNV-001..056).
//!
//! # Prefix audit (AF-PHASE-P41-EXECUTION@1 §14)
//!
//! Before any code was written, a full-repository audit enumerated every
//! three-letter diagnostic prefix already in use (`AEV, AHV, AUV, BOV, CPC,
//! DLV, DTI, EBV, ECV, FTV, HRV, KLV, LCR, LIV, LSV, MGV, OCV, PAV, PBV, PCV,
//! RCV, RQV, RRV, SAV, SHA, TBV, TIV` — 27 families). Neither a `GNV-` code
//! nor a bare `GNV` token appeared anywhere in `crates/`, `docs/`, `tools/`
//! or `spec/`. The family therefore keeps the spec-proposed prefix without
//! substitution. Every earlier family (including P40 EBV) is retained and
//! never renumbered.
//!
//! A GNV code names a condition of *first* store creation and the recovery of
//! an interrupted initialization: separating observational empty/prepared
//! hints from genuine genesis authority, establishing one stable lock object
//! per namespace, publishing the first authoritative state as one coherent
//! genesis transaction, keeping genesis replay idempotent, and refusing to
//! manufacture genesis history for legacy V0/V1 stores.
//!
//! A GNV code never turns a cooperative advisory `flock` plus `O_EXCL`
//! creation into hostile same-UID isolation, production trust, power-loss
//! durability or release readiness (GNV-054..056 name those limits).
//!
//! Ranges (AF-PHASE-P41-EXECUTION@1 §14.1):
//! - GNV-001..008: genesis admission;
//! - GNV-009..016: lock / namespace identity;
//! - GNV-017..024: candidate / publication;
//! - GNV-025..032: genesis recovery / ACK;
//! - GNV-033..040: replay / conflict;
//! - GNV-041..048: legacy / classification;
//! - GNV-049..053: sandbox / resource;
//! - GNV-054..056: governance / overclaim.

use std::fmt;

/// P41 store genesis namespace violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GenesisNamespaceViolation {
    // GNV-001..008 genesis admission.
    /// GNV-001: an empty/prepared observational hint was used as genesis authority.
    EmptyObservationNotGenesisAuthority,
    /// GNV-002: initialization was requested without a verified fresh-namespace admission.
    FreshNamespaceAdmissionRequired,
    /// GNV-003: the sandbox root/owner/run admission was not approved.
    SandboxAdmissionNotApproved,
    /// GNV-004: the store namespace is outside the approved experiment.
    StoreNamespaceNotApproved,
    /// GNV-005: a parent-directory traversal escaped the admitted root.
    PathTraversalRejected,
    /// GNV-006: a symlink alias escaped the admitted root.
    SymlinkEscapeRejected,
    /// GNV-007: unexplained durable material blocks a fresh-namespace claim.
    UnknownDurableMaterialPresent,
    /// GNV-008: a sealed genesis admission was forged outside the admission gate.
    GenesisAdmissionForged,
    // GNV-009..016 lock / namespace identity.
    /// GNV-009: genesis lock establishment must use O_EXCL first creation.
    LockObjectCreateNewRequired,
    /// GNV-010: O_EXCL creation failed because the stable lock object already exists.
    LockObjectAlreadyExists,
    /// GNV-011: the existing lock object identity does not match this namespace.
    LockObjectReuseIdentityMismatch,
    /// GNV-012: unlinking/overwriting an existing lock to self-create a domain is refused.
    LockObjectOverwriteRejected,
    /// GNV-013: the held lock descriptor inode differs from the path inode.
    LockInodeMismatch,
    /// GNV-014: two distinct lock objects were established for one namespace.
    LockDomainSplit,
    /// GNV-015: a committed or partial store has no stable lock object.
    LockObjectMissingForRecovery,
    /// GNV-016: the lock object is retained on normal release, never unlinked.
    LockNotUnlinkedOnRelease,
    // GNV-017..024 candidate / publication.
    /// GNV-017: the genesis candidate is missing bound identity material.
    GenesisCandidateIncomplete,
    /// GNV-018: encoding the initial authoritative snapshot failed.
    GenesisSnapshotEncodeFailed,
    /// GNV-019: writing the private genesis candidate failed.
    GenesisCandidateWriteFailed,
    /// GNV-020: syncing the genesis candidate file failed.
    GenesisFileSyncFailed,
    /// GNV-021: publishing the initial generation file failed.
    GenerationPublicationFailed,
    /// GNV-022: publishing the initial commit pointer failed.
    PointerPublicationFailed,
    /// GNV-023: the final root directory sync failed.
    FinalDirectorySyncFailed,
    /// GNV-024: identity material and the authoritative state were not published as one unit.
    GenesisPublicationNotAtomic,
    // GNV-025..032 genesis recovery / ACK.
    /// GNV-025: a partially initialized store must never be treated as a fresh empty one.
    PartialGenesisNotFresh,
    /// GNV-026: a missing pointer must not be read as "never initialized".
    MissingPointerNotNeverInitialized,
    /// GNV-027: an existing lock file must not be read as "genesis committed".
    LockExistsNotGenesisCommitted,
    /// GNV-028: an available lock must not be read as safe-to-initialize.
    LockAvailableNotSafeToInitialize,
    /// GNV-029: an owner marker alone is not initialization authority.
    OwnerMarkerNotAuthority,
    /// GNV-030: a missing ACK must not be read as "genesis not applied".
    AckMissingNotNotApplied,
    /// GNV-031: a prepared candidate must not be read as an empty new store.
    PreparedCandidateNotEmptyStore,
    /// GNV-032: a success genesis ACK returned before the required syncs completed.
    GenesisAckBeforeSyncRejected,
    // GNV-033..040 replay / conflict.
    /// GNV-033: a second distinct genesis identity was requested for one namespace.
    DuplicateGenesisIdentity,
    /// GNV-034: the same genesis request identity was bound to different material.
    SameGenesisDifferentMaterialConflict,
    /// GNV-035: the genesis request is missing its deterministic identity.
    GenesisRequestIdentityMissing,
    /// GNV-036: a different genesis request targeted an already initialized store.
    DifferentRequestSameStoreConflict,
    /// GNV-037: two concurrent initializers could not both establish a domain; one is excluded.
    ConcurrentInitializerExcluded,
    /// GNV-038: a foreign owner marker was presented during genesis replay.
    ForeignOwnerMarkerRejected,
    /// GNV-039: an idempotent replay returned the same genesis identity without a new store.
    GenesisReplayReturnsSameIdentity,
    /// GNV-040: the recovered genesis receipt identity does not match the request.
    GenesisReceiptIdentityMismatch,
    // GNV-041..048 legacy / classification.
    /// GNV-041: fabricating genesis evidence for a legacy V0 store is refused.
    LegacyV0GenesisFabricationRejected,
    /// GNV-042: implicitly migrating a legacy V1 store to verified-genesis is refused.
    LegacyV1ImplicitMigrationRejected,
    /// GNV-043: reinitializing a legacy V0 store on a missing index is refused.
    LegacyV0ReinitRejected,
    /// GNV-044: replacing damaged history with an empty index is refused.
    EmptyIndexFabricationRejected,
    /// GNV-045: a legacy store stays on the read-only compatibility boundary.
    LegacyStoreReadOnlyBoundary,
    /// GNV-046: a stale classifier hint was reused as current authority.
    StaleClassifierReuseRejected,
    /// GNV-047: an existing valid legacy store is distinguished from a verified genesis store.
    ExistingValidLegacyStoreDistinguished,
    /// GNV-048: unknown genesis history requires explicit recovery, never a fresh rebuild.
    GenesisHistoryUnknownRecoveryRequired,
    // GNV-049..053 sandbox / resource.
    /// GNV-049: the per-run sandbox byte budget was exceeded.
    SandboxByteBudgetExceeded,
    /// GNV-050: the per-run file-count budget was exceeded.
    SandboxFileBudgetExceeded,
    /// GNV-051: the single-snapshot size budget was exceeded.
    SnapshotSizeBudgetExceeded,
    /// GNV-052: the write-transaction budget was exceeded.
    TransactionBudgetExceeded,
    /// GNV-053: a capacity failure never returns a success genesis ACK.
    CapacityFailureNoSuccessAck,
    // GNV-054..056 governance / overclaim.
    /// GNV-054: a local genesis identity is not production trust or an external identity.
    LocalGenesisNotProductionTrust,
    /// GNV-055: observed local genesis ordering is not power-loss durability.
    PowerLossGenesisDurabilityOverclaim,
    /// GNV-056: cooperative initialization is not hostile same-UID protection; release stays blocked.
    HostileSameUidGenesisProtectionOverclaim,
}

impl GenesisNamespaceViolation {
    /// Every variant in declaration order (GNV-001..056).
    pub const ALL: [Self; 56] = [
        Self::EmptyObservationNotGenesisAuthority,
        Self::FreshNamespaceAdmissionRequired,
        Self::SandboxAdmissionNotApproved,
        Self::StoreNamespaceNotApproved,
        Self::PathTraversalRejected,
        Self::SymlinkEscapeRejected,
        Self::UnknownDurableMaterialPresent,
        Self::GenesisAdmissionForged,
        Self::LockObjectCreateNewRequired,
        Self::LockObjectAlreadyExists,
        Self::LockObjectReuseIdentityMismatch,
        Self::LockObjectOverwriteRejected,
        Self::LockInodeMismatch,
        Self::LockDomainSplit,
        Self::LockObjectMissingForRecovery,
        Self::LockNotUnlinkedOnRelease,
        Self::GenesisCandidateIncomplete,
        Self::GenesisSnapshotEncodeFailed,
        Self::GenesisCandidateWriteFailed,
        Self::GenesisFileSyncFailed,
        Self::GenerationPublicationFailed,
        Self::PointerPublicationFailed,
        Self::FinalDirectorySyncFailed,
        Self::GenesisPublicationNotAtomic,
        Self::PartialGenesisNotFresh,
        Self::MissingPointerNotNeverInitialized,
        Self::LockExistsNotGenesisCommitted,
        Self::LockAvailableNotSafeToInitialize,
        Self::OwnerMarkerNotAuthority,
        Self::AckMissingNotNotApplied,
        Self::PreparedCandidateNotEmptyStore,
        Self::GenesisAckBeforeSyncRejected,
        Self::DuplicateGenesisIdentity,
        Self::SameGenesisDifferentMaterialConflict,
        Self::GenesisRequestIdentityMissing,
        Self::DifferentRequestSameStoreConflict,
        Self::ConcurrentInitializerExcluded,
        Self::ForeignOwnerMarkerRejected,
        Self::GenesisReplayReturnsSameIdentity,
        Self::GenesisReceiptIdentityMismatch,
        Self::LegacyV0GenesisFabricationRejected,
        Self::LegacyV1ImplicitMigrationRejected,
        Self::LegacyV0ReinitRejected,
        Self::EmptyIndexFabricationRejected,
        Self::LegacyStoreReadOnlyBoundary,
        Self::StaleClassifierReuseRejected,
        Self::ExistingValidLegacyStoreDistinguished,
        Self::GenesisHistoryUnknownRecoveryRequired,
        Self::SandboxByteBudgetExceeded,
        Self::SandboxFileBudgetExceeded,
        Self::SnapshotSizeBudgetExceeded,
        Self::TransactionBudgetExceeded,
        Self::CapacityFailureNoSuccessAck,
        Self::LocalGenesisNotProductionTrust,
        Self::PowerLossGenesisDurabilityOverclaim,
        Self::HostileSameUidGenesisProtectionOverclaim,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::EmptyObservationNotGenesisAuthority => "GNV-001",
            Self::FreshNamespaceAdmissionRequired => "GNV-002",
            Self::SandboxAdmissionNotApproved => "GNV-003",
            Self::StoreNamespaceNotApproved => "GNV-004",
            Self::PathTraversalRejected => "GNV-005",
            Self::SymlinkEscapeRejected => "GNV-006",
            Self::UnknownDurableMaterialPresent => "GNV-007",
            Self::GenesisAdmissionForged => "GNV-008",
            Self::LockObjectCreateNewRequired => "GNV-009",
            Self::LockObjectAlreadyExists => "GNV-010",
            Self::LockObjectReuseIdentityMismatch => "GNV-011",
            Self::LockObjectOverwriteRejected => "GNV-012",
            Self::LockInodeMismatch => "GNV-013",
            Self::LockDomainSplit => "GNV-014",
            Self::LockObjectMissingForRecovery => "GNV-015",
            Self::LockNotUnlinkedOnRelease => "GNV-016",
            Self::GenesisCandidateIncomplete => "GNV-017",
            Self::GenesisSnapshotEncodeFailed => "GNV-018",
            Self::GenesisCandidateWriteFailed => "GNV-019",
            Self::GenesisFileSyncFailed => "GNV-020",
            Self::GenerationPublicationFailed => "GNV-021",
            Self::PointerPublicationFailed => "GNV-022",
            Self::FinalDirectorySyncFailed => "GNV-023",
            Self::GenesisPublicationNotAtomic => "GNV-024",
            Self::PartialGenesisNotFresh => "GNV-025",
            Self::MissingPointerNotNeverInitialized => "GNV-026",
            Self::LockExistsNotGenesisCommitted => "GNV-027",
            Self::LockAvailableNotSafeToInitialize => "GNV-028",
            Self::OwnerMarkerNotAuthority => "GNV-029",
            Self::AckMissingNotNotApplied => "GNV-030",
            Self::PreparedCandidateNotEmptyStore => "GNV-031",
            Self::GenesisAckBeforeSyncRejected => "GNV-032",
            Self::DuplicateGenesisIdentity => "GNV-033",
            Self::SameGenesisDifferentMaterialConflict => "GNV-034",
            Self::GenesisRequestIdentityMissing => "GNV-035",
            Self::DifferentRequestSameStoreConflict => "GNV-036",
            Self::ConcurrentInitializerExcluded => "GNV-037",
            Self::ForeignOwnerMarkerRejected => "GNV-038",
            Self::GenesisReplayReturnsSameIdentity => "GNV-039",
            Self::GenesisReceiptIdentityMismatch => "GNV-040",
            Self::LegacyV0GenesisFabricationRejected => "GNV-041",
            Self::LegacyV1ImplicitMigrationRejected => "GNV-042",
            Self::LegacyV0ReinitRejected => "GNV-043",
            Self::EmptyIndexFabricationRejected => "GNV-044",
            Self::LegacyStoreReadOnlyBoundary => "GNV-045",
            Self::StaleClassifierReuseRejected => "GNV-046",
            Self::ExistingValidLegacyStoreDistinguished => "GNV-047",
            Self::GenesisHistoryUnknownRecoveryRequired => "GNV-048",
            Self::SandboxByteBudgetExceeded => "GNV-049",
            Self::SandboxFileBudgetExceeded => "GNV-050",
            Self::SnapshotSizeBudgetExceeded => "GNV-051",
            Self::TransactionBudgetExceeded => "GNV-052",
            Self::CapacityFailureNoSuccessAck => "GNV-053",
            Self::LocalGenesisNotProductionTrust => "GNV-054",
            Self::PowerLossGenesisDurabilityOverclaim => "GNV-055",
            Self::HostileSameUidGenesisProtectionOverclaim => "GNV-056",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::EmptyObservationNotGenesisAuthority => "empty_observation_not_genesis_authority",
            Self::FreshNamespaceAdmissionRequired => "fresh_namespace_admission_required",
            Self::SandboxAdmissionNotApproved => "sandbox_admission_not_approved",
            Self::StoreNamespaceNotApproved => "store_namespace_not_approved",
            Self::PathTraversalRejected => "path_traversal_rejected",
            Self::SymlinkEscapeRejected => "symlink_escape_rejected",
            Self::UnknownDurableMaterialPresent => "unknown_durable_material_present",
            Self::GenesisAdmissionForged => "genesis_admission_forged",
            Self::LockObjectCreateNewRequired => "lock_object_create_new_required",
            Self::LockObjectAlreadyExists => "lock_object_already_exists",
            Self::LockObjectReuseIdentityMismatch => "lock_object_reuse_identity_mismatch",
            Self::LockObjectOverwriteRejected => "lock_object_overwrite_rejected",
            Self::LockInodeMismatch => "lock_inode_mismatch",
            Self::LockDomainSplit => "lock_domain_split",
            Self::LockObjectMissingForRecovery => "lock_object_missing_for_recovery",
            Self::LockNotUnlinkedOnRelease => "lock_not_unlinked_on_release",
            Self::GenesisCandidateIncomplete => "genesis_candidate_incomplete",
            Self::GenesisSnapshotEncodeFailed => "genesis_snapshot_encode_failed",
            Self::GenesisCandidateWriteFailed => "genesis_candidate_write_failed",
            Self::GenesisFileSyncFailed => "genesis_file_sync_failed",
            Self::GenerationPublicationFailed => "generation_publication_failed",
            Self::PointerPublicationFailed => "pointer_publication_failed",
            Self::FinalDirectorySyncFailed => "final_directory_sync_failed",
            Self::GenesisPublicationNotAtomic => "genesis_publication_not_atomic",
            Self::PartialGenesisNotFresh => "partial_genesis_not_fresh",
            Self::MissingPointerNotNeverInitialized => "missing_pointer_not_never_initialized",
            Self::LockExistsNotGenesisCommitted => "lock_exists_not_genesis_committed",
            Self::LockAvailableNotSafeToInitialize => "lock_available_not_safe_to_initialize",
            Self::OwnerMarkerNotAuthority => "owner_marker_not_authority",
            Self::AckMissingNotNotApplied => "ack_missing_not_not_applied",
            Self::PreparedCandidateNotEmptyStore => "prepared_candidate_not_empty_store",
            Self::GenesisAckBeforeSyncRejected => "genesis_ack_before_sync_rejected",
            Self::DuplicateGenesisIdentity => "duplicate_genesis_identity",
            Self::SameGenesisDifferentMaterialConflict => {
                "same_genesis_different_material_conflict"
            }
            Self::GenesisRequestIdentityMissing => "genesis_request_identity_missing",
            Self::DifferentRequestSameStoreConflict => "different_request_same_store_conflict",
            Self::ConcurrentInitializerExcluded => "concurrent_initializer_excluded",
            Self::ForeignOwnerMarkerRejected => "foreign_owner_marker_rejected",
            Self::GenesisReplayReturnsSameIdentity => "genesis_replay_returns_same_identity",
            Self::GenesisReceiptIdentityMismatch => "genesis_receipt_identity_mismatch",
            Self::LegacyV0GenesisFabricationRejected => "legacy_v0_genesis_fabrication_rejected",
            Self::LegacyV1ImplicitMigrationRejected => "legacy_v1_implicit_migration_rejected",
            Self::LegacyV0ReinitRejected => "legacy_v0_reinit_rejected",
            Self::EmptyIndexFabricationRejected => "empty_index_fabrication_rejected",
            Self::LegacyStoreReadOnlyBoundary => "legacy_store_read_only_boundary",
            Self::StaleClassifierReuseRejected => "stale_classifier_reuse_rejected",
            Self::ExistingValidLegacyStoreDistinguished => {
                "existing_valid_legacy_store_distinguished"
            }
            Self::GenesisHistoryUnknownRecoveryRequired => {
                "genesis_history_unknown_recovery_required"
            }
            Self::SandboxByteBudgetExceeded => "sandbox_byte_budget_exceeded",
            Self::SandboxFileBudgetExceeded => "sandbox_file_budget_exceeded",
            Self::SnapshotSizeBudgetExceeded => "snapshot_size_budget_exceeded",
            Self::TransactionBudgetExceeded => "transaction_budget_exceeded",
            Self::CapacityFailureNoSuccessAck => "capacity_failure_no_success_ack",
            Self::LocalGenesisNotProductionTrust => "local_genesis_not_production_trust",
            Self::PowerLossGenesisDurabilityOverclaim => "power_loss_genesis_durability_overclaim",
            Self::HostileSameUidGenesisProtectionOverclaim => {
                "hostile_same_uid_genesis_protection_overclaim"
            }
        }
    }

    /// Documented result of the pre-implementation full-repository prefix audit.
    #[must_use]
    pub const fn prefix_audit_note() -> &'static str {
        "GNV prefix free at P41 start: no GNV- code or bare GNV token existed across 27 prior families; GNV-001..056 registered per AF-PHASE-P41-EXECUTION@1 section 14"
    }

    /// The rejection code naming an observational empty hint promoted to authority.
    #[must_use]
    pub const fn empty_hint_promotion_code() -> Self {
        Self::EmptyObservationNotGenesisAuthority
    }

    /// The rejection code naming partial-genesis treated as fresh.
    #[must_use]
    pub const fn partial_genesis_fresh_code() -> Self {
        Self::PartialGenesisNotFresh
    }

    /// The idempotent-replay fact code.
    #[must_use]
    pub const fn idempotent_replay_code() -> Self {
        Self::GenesisReplayReturnsSameIdentity
    }

    /// The governance code keeping release readiness blocked.
    #[must_use]
    pub const fn release_blocked_code() -> Self {
        Self::HostileSameUidGenesisProtectionOverclaim
    }
}

impl fmt::Display for GenesisNamespaceViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for GenesisNamespaceViolation {}

#[cfg(test)]
mod tests {
    use super::GenesisNamespaceViolation as GNV;

    #[test]
    fn gnv_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = GNV::ALL.iter().map(|gnv| gnv.code()).collect();
        assert_eq!(codes.len(), 56);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 56, "GNV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("GNV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn gnv_family_stays_distinct_from_earlier_families() {
        assert_ne!(GNV::EmptyObservationNotGenesisAuthority.code(), "EBV-018");
        assert_ne!(GNV::PartialGenesisNotFresh.code(), "EBV-025");
        assert!(GNV::prefix_audit_note().contains("GNV prefix free"));
    }

    #[test]
    fn rejection_constructors_stay_stable() {
        assert_eq!(GNV::empty_hint_promotion_code().code(), "GNV-001");
        assert_eq!(GNV::partial_genesis_fresh_code().code(), "GNV-025");
        assert_eq!(GNV::idempotent_replay_code().code(), "GNV-039");
        assert_eq!(GNV::release_blocked_code().code(), "GNV-056");
    }
}
