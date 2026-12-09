//! P30 transaction integrity diagnostics (TIV-001..036).
//!
//! Additive family: AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV/PCV and the
//! af-spec oracle OCV-* codes are all retained and never renumbered. A
//! full-repository audit (grep over `crates/`, `tools/`, `docs/`) found no
//! prior `TIV-` diagnostic prefix, so the execution spec's suggested prefix
//! is registered as-is. TIV covers the P30 *structural* transaction
//! boundaries (candidate publication, aggregate integrity, current-revision
//! provenance, recovery lineage, storage contract, governance); ordinary
//! binding rejections keep their historical PCV codes and are carried
//! through [`TransactionIntegrityError::BindingRejection`].
//!
//! Ranges:
//! - TIV-001..008: consumption / append atomicity;
//! - TIV-009..015: commit fact / domain / index aggregate;
//! - TIV-016..021: current authority / revision provenance;
//! - TIV-022..028: recovery lineage / ACK discipline;
//! - TIV-029..033: storage interface / unsupported durability;
//! - TIV-034..036: governance / release.

use std::fmt;

use crate::pcv::PermitConsumptionError;
use crate::tbv::TrustedBoundaryError;

/// All P30 transaction integrity errors. Structural variants are unit
/// variants with stable codes; a historical binding rejection is carried
/// transparently so no PCV semantics are renumbered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransactionIntegrityError {
    // TIV-001..008: consumption / append atomicity.
    /// TIV-001: a consumption fact is observable without its protected append.
    ConsumptionWithoutAppend,
    /// TIV-002: the append candidate landed but its consumption index is missing.
    AppendWithoutConsumptionIndex,
    /// TIV-003: the complete-candidate validation rejected the transaction.
    CandidateValidationFailed,
    /// TIV-004: publication was rejected before the single model state swap.
    ModelStatePublicationRejected,
    /// TIV-005: the append head CAS conflicted inside the transaction.
    HeadCasConflict,
    /// TIV-006: one permit backs different record material.
    PermitReuseAcrossRecord,
    /// TIV-007: one permit is redelivered under another transaction identity.
    PermitReuseAcrossTransaction,
    /// TIV-008: the append working set failed its corruption check.
    AppendWorkingSetCorrupted,
    // TIV-009..015: commit fact / domain / index aggregate.
    /// TIV-009: a commit fact candidate has no capability domain candidate.
    CommitFactWithoutDomain,
    /// TIV-010: a commit fact candidate has no idempotency index candidate.
    CommitFactWithoutIndex,
    /// TIV-011: the domain generation does not match the commit fact generation.
    DomainGenerationMismatch,
    /// TIV-012: the protected index points at a generation with no fact.
    IndexPointsToMissingFact,
    /// TIV-013: a protected witness was requested while its domain entry is absent.
    ProtectedWitnessDomainMissing,
    /// TIV-014: the commit working-set swap was rejected before publication.
    CommitAggregatePublicationRejected,
    /// TIV-015: the commit working set failed its corruption check.
    CommitWorkingSetCorrupted,
    // TIV-016..021: current authority / revision provenance.
    /// TIV-016: a caller-supplied number was presented as the current revision.
    CallerSuppliedCurrentRevision,
    /// TIV-017: the registry advanced between prepare and the commit point.
    CurrentRevisionAdvanced,
    /// TIV-018: a foreign registry/handle resolved at the commit point.
    ForeignAuthorityAtCommit,
    /// TIV-019: the authority source identity changed after prepare.
    AuthoritySourceReplaced,
    /// TIV-020: the store owner fence was superseded by a takeover.
    StoreOwnerTakeover,
    /// TIV-021: no sealed current-authority revision accompanied the commit.
    CurrentAuthorityResolutionMissing,
    // TIV-022..028: recovery lineage / ACK.
    /// TIV-022: ACK loss was misclassified as NOT_APPLIED.
    AckLostNotNotApplied,
    /// TIV-023: the recovery lineage references a missing fact plane.
    RecoveryLineageBroken,
    /// TIV-024: a recovery snapshot is older than the committed generation.
    RecoverySnapshotStale,
    /// TIV-025: the planes inside one recovery snapshot disagree.
    RecoverySnapshotInconsistent,
    /// TIV-026: volatile state loss was presented as durable recovery.
    VolatileLossClaimedDurable,
    /// TIV-027: an UNKNOWN provider outcome was blindly retried.
    BlindRetryOfUnknownOutcome,
    /// TIV-028: the evidence level cannot support the requested verdict.
    RecoveryEvidenceInsufficient,
    // TIV-029..033: storage interface / unsupported durability.
    /// TIV-029: the store does not support the requested durability capability.
    DurableCapabilityUnsupported,
    /// TIV-030: a store candidate lost its revision CAS.
    StoreCandidateCasConflict,
    /// TIV-031: the owner fence presented to the store was rejected.
    StoreOwnerFenceRejected,
    /// TIV-032: an in-memory commit was claimed as a durable commit.
    InMemoryCommitMasqueradesDurable,
    /// TIV-033: an adapter would introduce a second state owner/machine.
    DuplicateStateMachineRejected,
    // TIV-034..036: governance / release.
    /// TIV-034: a durable-backend approval was claimed without authorization.
    DurableBackendApprovalOverclaim,
    /// TIV-035: a frozen protocol/registry surface was modified.
    FrozenSurfaceModified,
    /// TIV-036: the release readiness gate was opened without evidence.
    ReleaseReadinessIncorrectlyOpened,
    /// A historical P29 binding rejection surfaced inside a P30 transaction.
    BindingRejection(PermitConsumptionError),
}

impl TransactionIntegrityError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            // TIV-001..008
            Self::ConsumptionWithoutAppend => "TIV-001",
            Self::AppendWithoutConsumptionIndex => "TIV-002",
            Self::CandidateValidationFailed => "TIV-003",
            Self::ModelStatePublicationRejected => "TIV-004",
            Self::HeadCasConflict => "TIV-005",
            Self::PermitReuseAcrossRecord => "TIV-006",
            Self::PermitReuseAcrossTransaction => "TIV-007",
            Self::AppendWorkingSetCorrupted => "TIV-008",
            // TIV-009..015
            Self::CommitFactWithoutDomain => "TIV-009",
            Self::CommitFactWithoutIndex => "TIV-010",
            Self::DomainGenerationMismatch => "TIV-011",
            Self::IndexPointsToMissingFact => "TIV-012",
            Self::ProtectedWitnessDomainMissing => "TIV-013",
            Self::CommitAggregatePublicationRejected => "TIV-014",
            Self::CommitWorkingSetCorrupted => "TIV-015",
            // TIV-016..021
            Self::CallerSuppliedCurrentRevision => "TIV-016",
            Self::CurrentRevisionAdvanced => "TIV-017",
            Self::ForeignAuthorityAtCommit => "TIV-018",
            Self::AuthoritySourceReplaced => "TIV-019",
            Self::StoreOwnerTakeover => "TIV-020",
            Self::CurrentAuthorityResolutionMissing => "TIV-021",
            // TIV-022..028
            Self::AckLostNotNotApplied => "TIV-022",
            Self::RecoveryLineageBroken => "TIV-023",
            Self::RecoverySnapshotStale => "TIV-024",
            Self::RecoverySnapshotInconsistent => "TIV-025",
            Self::VolatileLossClaimedDurable => "TIV-026",
            Self::BlindRetryOfUnknownOutcome => "TIV-027",
            Self::RecoveryEvidenceInsufficient => "TIV-028",
            // TIV-029..033
            Self::DurableCapabilityUnsupported => "TIV-029",
            Self::StoreCandidateCasConflict => "TIV-030",
            Self::StoreOwnerFenceRejected => "TIV-031",
            Self::InMemoryCommitMasqueradesDurable => "TIV-032",
            Self::DuplicateStateMachineRejected => "TIV-033",
            // TIV-034..036
            Self::DurableBackendApprovalOverclaim => "TIV-034",
            Self::FrozenSurfaceModified => "TIV-035",
            Self::ReleaseReadinessIncorrectlyOpened => "TIV-036",
            // Historical binding codes stay visible.
            Self::BindingRejection(error) => error.code(),
        }
    }

    /// Snake-case machine kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::ConsumptionWithoutAppend => "consumption_without_append",
            Self::AppendWithoutConsumptionIndex => "append_without_consumption_index",
            Self::CandidateValidationFailed => "candidate_validation_failed",
            Self::ModelStatePublicationRejected => "model_state_publication_rejected",
            Self::HeadCasConflict => "head_cas_conflict",
            Self::PermitReuseAcrossRecord => "permit_reuse_across_record",
            Self::PermitReuseAcrossTransaction => "permit_reuse_across_transaction",
            Self::AppendWorkingSetCorrupted => "append_working_set_corrupted",
            Self::CommitFactWithoutDomain => "commit_fact_without_domain",
            Self::CommitFactWithoutIndex => "commit_fact_without_index",
            Self::DomainGenerationMismatch => "domain_generation_mismatch",
            Self::IndexPointsToMissingFact => "index_points_to_missing_fact",
            Self::ProtectedWitnessDomainMissing => "protected_witness_domain_missing",
            Self::CommitAggregatePublicationRejected => "commit_aggregate_publication_rejected",
            Self::CommitWorkingSetCorrupted => "commit_working_set_corrupted",
            Self::CallerSuppliedCurrentRevision => "caller_supplied_current_revision",
            Self::CurrentRevisionAdvanced => "current_revision_advanced",
            Self::ForeignAuthorityAtCommit => "foreign_authority_at_commit",
            Self::AuthoritySourceReplaced => "authority_source_replaced",
            Self::StoreOwnerTakeover => "store_owner_takeover",
            Self::CurrentAuthorityResolutionMissing => "current_authority_resolution_missing",
            Self::AckLostNotNotApplied => "ack_lost_not_not_applied",
            Self::RecoveryLineageBroken => "recovery_lineage_broken",
            Self::RecoverySnapshotStale => "recovery_snapshot_stale",
            Self::RecoverySnapshotInconsistent => "recovery_snapshot_inconsistent",
            Self::VolatileLossClaimedDurable => "volatile_loss_claimed_durable",
            Self::BlindRetryOfUnknownOutcome => "blind_retry_of_unknown_outcome",
            Self::RecoveryEvidenceInsufficient => "recovery_evidence_insufficient",
            Self::DurableCapabilityUnsupported => "durable_capability_unsupported",
            Self::StoreCandidateCasConflict => "store_candidate_cas_conflict",
            Self::StoreOwnerFenceRejected => "store_owner_fence_rejected",
            Self::InMemoryCommitMasqueradesDurable => "in_memory_commit_masquerades_durable",
            Self::DuplicateStateMachineRejected => "duplicate_state_machine_rejected",
            Self::DurableBackendApprovalOverclaim => "durable_backend_approval_overclaim",
            Self::FrozenSurfaceModified => "frozen_surface_modified",
            Self::ReleaseReadinessIncorrectlyOpened => "release_readiness_incorrectly_opened",
            Self::BindingRejection(_) => "binding_rejection",
        }
    }

    /// Whether this rejection happened before the single publication point.
    #[must_use]
    pub const fn is_pre_publication(&self) -> bool {
        !matches!(
            self,
            Self::AckLostNotNotApplied
                | Self::BlindRetryOfUnknownOutcome
                | Self::VolatileLossClaimedDurable
                | Self::InMemoryCommitMasqueradesDurable
        )
    }
}

impl fmt::Display for TransactionIntegrityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BindingRejection(error) => {
                write!(formatter, "{}: {}", self.code(), error)
            }
            other => write!(formatter, "{}: {}", other.code(), other.kind()),
        }
    }
}

impl std::error::Error for TransactionIntegrityError {}

impl From<PermitConsumptionError> for TransactionIntegrityError {
    fn from(error: PermitConsumptionError) -> Self {
        Self::BindingRejection(error)
    }
}

/// Maps an authority-source resolution failure onto the P30 current-revision
/// vocabulary at the commit boundary. The TBV family is retained unchanged;
/// this only translates the failure for the transaction-integrity surface.
#[must_use]
pub fn map_resolution_to_tiv(error: &TrustedBoundaryError) -> TransactionIntegrityError {
    match error.code() {
        "TBV-005" => TransactionIntegrityError::CurrentRevisionAdvanced,
        "TBV-006" => TransactionIntegrityError::ForeignAuthorityAtCommit,
        "TBV-008" | "TBV-009" => TransactionIntegrityError::AuthoritySourceReplaced,
        "TBV-010" => TransactionIntegrityError::StoreOwnerTakeover,
        // TBV-001/003 and any other provenance gap mean no sealed current
        // revision could be produced.
        _ => TransactionIntegrityError::CurrentAuthorityResolutionMissing,
    }
}
