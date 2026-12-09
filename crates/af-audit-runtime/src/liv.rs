//! P31 linearization and integrity diagnostics (LIV-001..036).
//!
//! Additive family: AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV/PCV/TIV and
//! the af-spec oracle OCV-* codes are all retained and never renumbered. A
//! full-repository audit (grep over `crates/`, `tools/`, `docs/`) found no
//! prior `LIV-` diagnostic prefix, so the execution spec's suggested prefix
//! is registered as-is. LIV covers the P31 *release-reachable transaction
//! closure* boundaries: single authoritative publication of one aggregate,
//! unified witness entry authority, current-at-commit freshness of the
//! sealed authority revision, recovery/idempotency integrity, the storage
//! contract and durable-prototype admission, and governance/release
//! readiness. Historical binding rejections keep their PCV/PBV codes; the
//! P30 TIV structural family stays frozen and is reused where it already
//! names the same condition.
//!
//! Ranges:
//! - LIV-001..008: single publication / state ownership;
//! - LIV-009..015: witness entry / capability domain;
//! - LIV-016..022: authority current-at-commit;
//! - LIV-023..028: recovery / idempotency / fact integrity;
//! - LIV-029..033: storage contract / durable admission;
//! - LIV-034..036: governance / release readiness.
//!
//! Every code names a real in-crate rejection or a hard validator assertion.
//! A code that only existed in a draft or the independent oracle would not
//! satisfy the P31 diagnostic contract.

use std::fmt;

/// All P31 linearization and integrity errors. Structural variants are unit
/// variants with stable machine codes. The family is intentionally narrow:
/// ordinary binding rules keep their historical PCV/PBV vocabulary, and the
/// P30 transaction codes remain in [`crate::tiv`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinearizationIntegrityError {
    // LIV-001..008: single publication / state ownership.
    /// LIV-001: a protected write was presented through two independent
    /// formal-state owners instead of the single aggregate owner.
    SplitOwnerPublication,
    /// LIV-002: the aggregate candidate failed its cross-plane validation.
    AggregateCandidateValidationFailed,
    /// LIV-003: publication was rejected before the single aggregate swap.
    AggregatePublicationRejected,
    /// LIV-004: a legacy two-reference entry was used outside its documented
    /// compatibility boundary.
    LegacyEntryOutsideAggregate,
    /// LIV-005: the protected append aggregate failed its corruption check.
    AggregateStateCorrupted,
    /// LIV-006: the stream and ledger inside one aggregate disagree on identity.
    StreamLedgerOwnerMismatch,
    /// LIV-007: a candidate swap would not be linear with the current head.
    CandidateSwapNotLinear,
    /// LIV-008: a mutation became observable through more than one publication.
    SinglePublicationBoundaryViolation,
    // LIV-009..015: witness entry / capability domain.
    /// LIV-009: the legacy witness issuer was reached for a protected fact.
    LegacyWitnessEntryForProtectedFact,
    /// LIV-010: a protected fact reached witness issuance without a domain.
    ProtectedFactDomainMissingAtWitness,
    /// LIV-011: the protected index points at a generation with no fact.
    ProtectedIndexForeignFact,
    /// LIV-012: a witness request carried an incomplete action binding.
    WitnessBindingIncomplete,
    /// LIV-013: the witness transaction identity does not match the fact.
    WitnessTransactionMismatch,
    /// LIV-014: a TEST_ONLY witness was presented as a production witness.
    TestOnlyWitnessMasqueradesProduction,
    /// LIV-015: admission advanced without a guarded witness.
    AdmissionWithoutGuardedWitness,
    // LIV-016..022: authority current-at-commit.
    /// LIV-016: the sealed revision was stale at the final commit fence.
    StaleRevisionAtFinalCommit,
    /// LIV-017: the registry advanced between prepare and the commit fence.
    RegistryAdvancedAfterPrepare,
    /// LIV-018: a foreign authority source resolved at the commit fence.
    ForeignAuthoritySourceAtCommit,
    /// LIV-019: the authority source identity changed after prepare.
    AuthoritySourceReplaced,
    /// LIV-020: the store owner generation was superseded by a takeover.
    StoreOwnerTakeoverAtCommit,
    /// LIV-021: the final validate-to-publish freshness fence failed.
    FinalFreshnessFenceFailed,
    /// LIV-022: a sealed authority credential was reused across transactions.
    CredentialReusedAcrossTransaction,
    // LIV-023..028: recovery / idempotency / fact integrity.
    /// LIV-023: the same transaction identity was redelivered with new material.
    ConflictingIdempotencyMaterial,
    /// LIV-024: the recovery lineage references a missing fact plane.
    RecoveryLineageBroken,
    /// LIV-025: a committed fact lost its recovery index entry.
    RecoveryIndexMissing,
    /// LIV-026: a fact and its side index disagree inside one working set.
    FactIndexInconsistent,
    /// LIV-027: an ACK-loss outcome was misclassified as NOT_APPLIED.
    AckLostMisclassifiedNotApplied,
    /// LIV-028: volatile in-memory loss was presented as durable recovery.
    VolatileLossClaimedDurable,
    // LIV-029..033: storage contract / durable admission.
    /// LIV-029: the store does not support the requested durability capability.
    DurableCapabilityUnsupported,
    /// LIV-030: a store candidate lost its revision compare-and-swap.
    StoreCasConflict,
    /// LIV-031: the owner fence presented to the store was rejected.
    StoreOwnerFenceRejected,
    /// LIV-032: an in-memory commit was claimed as a durable commit.
    InMemoryCommitMasqueradesDurable,
    /// LIV-033: an adapter would introduce a second state owner/machine.
    DuplicateStateMachineRejected,
    // LIV-034..036: governance / release readiness.
    /// LIV-034: a durable-backend approval was claimed without authorization.
    DurableBackendApprovalOverclaim,
    /// LIV-035: a frozen protocol/registry surface was modified.
    FrozenSurfaceModified,
    /// LIV-036: the release readiness gate was opened without evidence.
    ReleaseReadinessIncorrectlyOpened,
}

impl LinearizationIntegrityError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            // LIV-001..008
            Self::SplitOwnerPublication => "LIV-001",
            Self::AggregateCandidateValidationFailed => "LIV-002",
            Self::AggregatePublicationRejected => "LIV-003",
            Self::LegacyEntryOutsideAggregate => "LIV-004",
            Self::AggregateStateCorrupted => "LIV-005",
            Self::StreamLedgerOwnerMismatch => "LIV-006",
            Self::CandidateSwapNotLinear => "LIV-007",
            Self::SinglePublicationBoundaryViolation => "LIV-008",
            // LIV-009..015
            Self::LegacyWitnessEntryForProtectedFact => "LIV-009",
            Self::ProtectedFactDomainMissingAtWitness => "LIV-010",
            Self::ProtectedIndexForeignFact => "LIV-011",
            Self::WitnessBindingIncomplete => "LIV-012",
            Self::WitnessTransactionMismatch => "LIV-013",
            Self::TestOnlyWitnessMasqueradesProduction => "LIV-014",
            Self::AdmissionWithoutGuardedWitness => "LIV-015",
            // LIV-016..022
            Self::StaleRevisionAtFinalCommit => "LIV-016",
            Self::RegistryAdvancedAfterPrepare => "LIV-017",
            Self::ForeignAuthoritySourceAtCommit => "LIV-018",
            Self::AuthoritySourceReplaced => "LIV-019",
            Self::StoreOwnerTakeoverAtCommit => "LIV-020",
            Self::FinalFreshnessFenceFailed => "LIV-021",
            Self::CredentialReusedAcrossTransaction => "LIV-022",
            // LIV-023..028
            Self::ConflictingIdempotencyMaterial => "LIV-023",
            Self::RecoveryLineageBroken => "LIV-024",
            Self::RecoveryIndexMissing => "LIV-025",
            Self::FactIndexInconsistent => "LIV-026",
            Self::AckLostMisclassifiedNotApplied => "LIV-027",
            Self::VolatileLossClaimedDurable => "LIV-028",
            // LIV-029..033
            Self::DurableCapabilityUnsupported => "LIV-029",
            Self::StoreCasConflict => "LIV-030",
            Self::StoreOwnerFenceRejected => "LIV-031",
            Self::InMemoryCommitMasqueradesDurable => "LIV-032",
            Self::DuplicateStateMachineRejected => "LIV-033",
            // LIV-034..036
            Self::DurableBackendApprovalOverclaim => "LIV-034",
            Self::FrozenSurfaceModified => "LIV-035",
            Self::ReleaseReadinessIncorrectlyOpened => "LIV-036",
        }
    }

    /// Snake-case machine kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::SplitOwnerPublication => "split_owner_publication",
            Self::AggregateCandidateValidationFailed => "aggregate_candidate_validation_failed",
            Self::AggregatePublicationRejected => "aggregate_publication_rejected",
            Self::LegacyEntryOutsideAggregate => "legacy_entry_outside_aggregate",
            Self::AggregateStateCorrupted => "aggregate_state_corrupted",
            Self::StreamLedgerOwnerMismatch => "stream_ledger_owner_mismatch",
            Self::CandidateSwapNotLinear => "candidate_swap_not_linear",
            Self::SinglePublicationBoundaryViolation => "single_publication_boundary_violation",
            Self::LegacyWitnessEntryForProtectedFact => "legacy_witness_entry_for_protected_fact",
            Self::ProtectedFactDomainMissingAtWitness => "protected_fact_domain_missing_at_witness",
            Self::ProtectedIndexForeignFact => "protected_index_foreign_fact",
            Self::WitnessBindingIncomplete => "witness_binding_incomplete",
            Self::WitnessTransactionMismatch => "witness_transaction_mismatch",
            Self::TestOnlyWitnessMasqueradesProduction => {
                "test_only_witness_masquerades_production"
            }
            Self::AdmissionWithoutGuardedWitness => "admission_without_guarded_witness",
            Self::StaleRevisionAtFinalCommit => "stale_revision_at_final_commit",
            Self::RegistryAdvancedAfterPrepare => "registry_advanced_after_prepare",
            Self::ForeignAuthoritySourceAtCommit => "foreign_authority_source_at_commit",
            Self::AuthoritySourceReplaced => "authority_source_replaced",
            Self::StoreOwnerTakeoverAtCommit => "store_owner_takeover_at_commit",
            Self::FinalFreshnessFenceFailed => "final_freshness_fence_failed",
            Self::CredentialReusedAcrossTransaction => "credential_reused_across_transaction",
            Self::ConflictingIdempotencyMaterial => "conflicting_idempotency_material",
            Self::RecoveryLineageBroken => "recovery_lineage_broken",
            Self::RecoveryIndexMissing => "recovery_index_missing",
            Self::FactIndexInconsistent => "fact_index_inconsistent",
            Self::AckLostMisclassifiedNotApplied => "ack_lost_misclassified_not_applied",
            Self::VolatileLossClaimedDurable => "volatile_loss_claimed_durable",
            Self::DurableCapabilityUnsupported => "durable_capability_unsupported",
            Self::StoreCasConflict => "store_cas_conflict",
            Self::StoreOwnerFenceRejected => "store_owner_fence_rejected",
            Self::InMemoryCommitMasqueradesDurable => "in_memory_commit_masquerades_durable",
            Self::DuplicateStateMachineRejected => "duplicate_state_machine_rejected",
            Self::DurableBackendApprovalOverclaim => "durable_backend_approval_overclaim",
            Self::FrozenSurfaceModified => "frozen_surface_modified",
            Self::ReleaseReadinessIncorrectlyOpened => "release_readiness_incorrectly_opened",
        }
    }

    /// Whether the rejection is guaranteed to land before any publication.
    /// ACK-loss and durable-overclaim conditions describe committed state or
    /// unsupported claims, not a pre-publication abort.
    #[must_use]
    pub const fn is_pre_publication(&self) -> bool {
        !matches!(
            self,
            Self::AckLostMisclassifiedNotApplied
                | Self::VolatileLossClaimedDurable
                | Self::InMemoryCommitMasqueradesDurable
        )
    }
}

impl fmt::Display for LinearizationIntegrityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code(), self.kind())
    }
}

impl std::error::Error for LinearizationIntegrityError {}
