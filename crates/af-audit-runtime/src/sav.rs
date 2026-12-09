//! P23 store-authority provenance diagnostics (SAV-001..024).
//!
//! Stable machine tokens for store identity provenance, generation
//! fencing, ledger ownership, operation-scoped repair authority,
//! commitment canonicalization and durable-decision overclaims.

use std::fmt;

/// All P23 store-authority errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreAuthorityError {
    /// SAV-001: a store label is presented as trusted authority.
    LabelImpersonatesAuthority {
        /// Detail.
        detail: String,
    },
    /// SAV-002: duplicate logical store identity without provenance.
    DuplicateLogicalStoreIdentity {
        /// Detail.
        detail: String,
    },
    /// SAV-003: a permit presented to a foreign store.
    ForeignStorePermit {
        /// Detail.
        detail: String,
    },
    /// SAV-004: an expired store generation.
    StaleStoreGeneration {
        /// Detail.
        detail: String,
    },
    /// SAV-005: ledger owner does not match the state owner.
    LedgerOwnerMismatch {
        /// Detail.
        detail: String,
    },
    /// SAV-006: admission attempted while the ledger is unavailable.
    LedgerLostFailClosed {
        /// Detail.
        detail: String,
    },
    /// SAV-007: stale owner/fence.
    StaleOwnerFence {
        /// Detail.
        detail: String,
    },
    /// SAV-008: a permit consumed more than once.
    PermitDoubleConsumption {
        /// Detail.
        detail: String,
    },
    /// SAV-009: consumption state diverges from the action track.
    ConsumptionTransitionInconsistency {
        /// Detail.
        detail: String,
    },
    /// SAV-010: a repair proof is missing.
    RepairProofMissing {
        /// Detail.
        detail: String,
    },
    /// SAV-011: a repair proof is reused for another operation.
    RepairProofCrossOperation {
        /// Detail.
        detail: String,
    },
    /// SAV-012: repair evidence or stream does not match the proof.
    RepairEvidenceStreamMismatch {
        /// Detail.
        detail: String,
    },
    /// SAV-013: an expired repair authority revision.
    RepairRevisionStale {
        /// Detail.
        detail: String,
    },
    /// SAV-014: legal hold self-attestation beyond the test boundary.
    LegalHoldSelfAttestationOverreach {
        /// Detail.
        detail: String,
    },
    /// SAV-015: a hold proof used across security scopes.
    LegalHoldCrossScope {
        /// Detail.
        detail: String,
    },
    /// SAV-016: a commitment key with non-canonical encoding.
    CommitmentNonCanonicalEncoding {
        /// Detail.
        detail: String,
    },
    /// SAV-017: an unknown commitment version.
    CommitmentUnknownVersion {
        /// Detail.
        detail: String,
    },
    /// SAV-018: a legacy commitment used to authorize a new action.
    LegacyCommitmentAuthorization {
        /// Detail.
        detail: String,
    },
    /// SAV-019: a durable candidate overstated beyond model evidence.
    DurableCandidateOverclaim {
        /// Detail.
        detail: String,
    },
    /// SAV-020: a blind retry without a provider idempotency contract.
    ProviderIdempotencyMissing {
        /// Detail.
        detail: String,
    },
    /// SAV-021: a conditional decision made without supporting evidence.
    ConditionalDecisionMissingEvidence {
        /// Detail.
        detail: String,
    },
    /// SAV-022: invalid oracle provenance.
    InvalidOracleProvenance {
        /// Detail.
        detail: String,
    },
    /// SAV-023: unauthorized RATIFIED/ABI/golden change.
    UnauthorizedMaturityClaim {
        /// Detail.
        detail: String,
    },
    /// SAV-024: release gate reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
}

impl StoreAuthorityError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::LabelImpersonatesAuthority { .. } => "SAV-001",
            Self::DuplicateLogicalStoreIdentity { .. } => "SAV-002",
            Self::ForeignStorePermit { .. } => "SAV-003",
            Self::StaleStoreGeneration { .. } => "SAV-004",
            Self::LedgerOwnerMismatch { .. } => "SAV-005",
            Self::LedgerLostFailClosed { .. } => "SAV-006",
            Self::StaleOwnerFence { .. } => "SAV-007",
            Self::PermitDoubleConsumption { .. } => "SAV-008",
            Self::ConsumptionTransitionInconsistency { .. } => "SAV-009",
            Self::RepairProofMissing { .. } => "SAV-010",
            Self::RepairProofCrossOperation { .. } => "SAV-011",
            Self::RepairEvidenceStreamMismatch { .. } => "SAV-012",
            Self::RepairRevisionStale { .. } => "SAV-013",
            Self::LegalHoldSelfAttestationOverreach { .. } => "SAV-014",
            Self::LegalHoldCrossScope { .. } => "SAV-015",
            Self::CommitmentNonCanonicalEncoding { .. } => "SAV-016",
            Self::CommitmentUnknownVersion { .. } => "SAV-017",
            Self::LegacyCommitmentAuthorization { .. } => "SAV-018",
            Self::DurableCandidateOverclaim { .. } => "SAV-019",
            Self::ProviderIdempotencyMissing { .. } => "SAV-020",
            Self::ConditionalDecisionMissingEvidence { .. } => "SAV-021",
            Self::InvalidOracleProvenance { .. } => "SAV-022",
            Self::UnauthorizedMaturityClaim { .. } => "SAV-023",
            Self::ReleaseGateOpened { .. } => "SAV-024",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::LabelImpersonatesAuthority { .. } => "label_impersonates_authority",
            Self::DuplicateLogicalStoreIdentity { .. } => "duplicate_logical_store_identity",
            Self::ForeignStorePermit { .. } => "foreign_store_permit",
            Self::StaleStoreGeneration { .. } => "stale_store_generation",
            Self::LedgerOwnerMismatch { .. } => "ledger_owner_mismatch",
            Self::LedgerLostFailClosed { .. } => "ledger_lost_fail_closed",
            Self::StaleOwnerFence { .. } => "stale_owner_fence",
            Self::PermitDoubleConsumption { .. } => "permit_double_consumption",
            Self::ConsumptionTransitionInconsistency { .. } => {
                "consumption_transition_inconsistency"
            }
            Self::RepairProofMissing { .. } => "repair_proof_missing",
            Self::RepairProofCrossOperation { .. } => "repair_proof_cross_operation",
            Self::RepairEvidenceStreamMismatch { .. } => "repair_evidence_stream_mismatch",
            Self::RepairRevisionStale { .. } => "repair_revision_stale",
            Self::LegalHoldSelfAttestationOverreach { .. } => {
                "legal_hold_self_attestation_overreach"
            }
            Self::LegalHoldCrossScope { .. } => "legal_hold_cross_scope",
            Self::CommitmentNonCanonicalEncoding { .. } => "commitment_non_canonical_encoding",
            Self::CommitmentUnknownVersion { .. } => "commitment_unknown_version",
            Self::LegacyCommitmentAuthorization { .. } => "legacy_commitment_authorization",
            Self::DurableCandidateOverclaim { .. } => "durable_candidate_overclaim",
            Self::ProviderIdempotencyMissing { .. } => "provider_idempotency_missing",
            Self::ConditionalDecisionMissingEvidence { .. } => {
                "conditional_decision_missing_evidence"
            }
            Self::InvalidOracleProvenance { .. } => "invalid_oracle_provenance",
            Self::UnauthorizedMaturityClaim { .. } => "unauthorized_maturity_claim",
            Self::ReleaseGateOpened { .. } => "release_gate_opened",
        }
    }
}

impl fmt::Display for StoreAuthorityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for StoreAuthorityError {}
