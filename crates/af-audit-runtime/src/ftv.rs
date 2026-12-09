//! P25 freshness / transaction verdict diagnostics (FTV-001..026).
//!
//! Stable machine tokens for commit-time authority freshness, the
//! transactional repair boundary, commitment producer/parser closure,
//! durable-recovery honesty and governance. The family is additive:
//! AUV/AHV/PBV/MGV/CPC/SAV/AEV codes remain valid and are never renumbered.

use std::fmt;

/// All P25 freshness/transaction verdict errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FreshnessTransactionError {
    /// FTV-001: the authority revision observed at prepare is stale at commit.
    CommitAuthorityRevisionStale {
        /// Detail.
        detail: String,
    },
    /// FTV-002: the store generation changed between prepare and commit.
    StoreGenerationChanged {
        /// Detail.
        detail: String,
    },
    /// FTV-003: the owner fence changed between prepare and commit.
    OwnerFenceChanged {
        /// Detail.
        detail: String,
    },
    /// FTV-004: the ledger owner changed between prepare and commit.
    LedgerOwnerChanged {
        /// Detail.
        detail: String,
    },
    /// FTV-005: the required policy/grant was revoked or narrowed.
    PolicyGrantRevoked {
        /// Detail.
        detail: String,
    },
    /// FTV-006: the prepared action intent no longer matches the current intent.
    PreparedIntentMismatch {
        /// Detail.
        detail: String,
    },
    /// FTV-007: the expected CAS revision lost against the current state.
    CasRevisionConflict {
        /// Detail.
        detail: String,
    },
    /// FTV-008: the ownership token was superseded before commit.
    OldOwnershipToken {
        /// Detail.
        detail: String,
    },
    /// FTV-009: a proof is marked consumed without a committed repair outcome.
    ProofConsumedWithoutCommit {
        /// Detail.
        detail: String,
    },
    /// FTV-010: an audit append exists without its proof-consumption fact.
    RepairAppendWithoutConsumptionFact {
        /// Detail.
        detail: String,
    },
    /// FTV-011: the repair authority is stale at the repair commit point.
    RepairAuthorityStale {
        /// Detail.
        detail: String,
    },
    /// FTV-012: the stream head changed after the repair proof was issued.
    RepairStreamHeadChanged {
        /// Detail.
        detail: String,
    },
    /// FTV-013: a repair transaction conflicts with an in-flight/committed one.
    RepairTransactionConflict {
        /// Detail.
        detail: String,
    },
    /// FTV-014: the repair append ACK is unknown; query instead of re-append.
    RepairAppendAckUnknown {
        /// Detail.
        detail: String,
    },
    /// FTV-015: the repair ledger/stream state backing recovery is untrusted.
    RepairLedgerStateUntrusted {
        /// Detail.
        detail: String,
    },
    /// FTV-016: an append identity rejected by the single legal-domain rule.
    InvalidAppendIdentityAtProducer {
        /// Detail.
        detail: String,
    },
    /// FTV-017: generator and parser disagree on the canonical key domain.
    GeneratorParserDomainMismatch {
        /// Detail.
        detail: String,
    },
    /// FTV-018: a committed key is not in canonical form.
    NoncanonicalCommittedKey {
        /// Detail.
        detail: String,
    },
    /// FTV-019: a legacy/unknown commitment is presented for new authorization.
    LegacyCommitmentAuthorization {
        /// Detail.
        detail: String,
    },
    /// FTV-020: model/volatile recovery is presented as durable production recovery.
    DurableRecoveryOverclaim {
        /// Detail.
        detail: String,
    },
    /// FTV-021: an UNKNOWN outcome is retried without reconciliation.
    UnknownAutoRetry {
        /// Detail.
        detail: String,
    },
    /// FTV-022: a split-store partial commit is presented as atomic.
    SplitStorePartialCommit {
        /// Detail.
        detail: String,
    },
    /// FTV-023: redelivery proceeds without a provider idempotency contract.
    ProviderIdempotencyMissing {
        /// Detail.
        detail: String,
    },
    /// FTV-024: oracle provenance is missing, tampered or back-fitted.
    OracleProvenanceInvalid {
        /// Detail.
        detail: String,
    },
    /// FTV-025: an unauthorized governance/registry/domain change is claimed.
    UnauthorizedGovernanceChange {
        /// Detail.
        detail: String,
    },
    /// FTV-026: the release gate is reported open while blockers remain.
    ReleaseGateIncorrectlyOpened {
        /// Detail.
        detail: String,
    },
}

impl FreshnessTransactionError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::CommitAuthorityRevisionStale { .. } => "FTV-001",
            Self::StoreGenerationChanged { .. } => "FTV-002",
            Self::OwnerFenceChanged { .. } => "FTV-003",
            Self::LedgerOwnerChanged { .. } => "FTV-004",
            Self::PolicyGrantRevoked { .. } => "FTV-005",
            Self::PreparedIntentMismatch { .. } => "FTV-006",
            Self::CasRevisionConflict { .. } => "FTV-007",
            Self::OldOwnershipToken { .. } => "FTV-008",
            Self::ProofConsumedWithoutCommit { .. } => "FTV-009",
            Self::RepairAppendWithoutConsumptionFact { .. } => "FTV-010",
            Self::RepairAuthorityStale { .. } => "FTV-011",
            Self::RepairStreamHeadChanged { .. } => "FTV-012",
            Self::RepairTransactionConflict { .. } => "FTV-013",
            Self::RepairAppendAckUnknown { .. } => "FTV-014",
            Self::RepairLedgerStateUntrusted { .. } => "FTV-015",
            Self::InvalidAppendIdentityAtProducer { .. } => "FTV-016",
            Self::GeneratorParserDomainMismatch { .. } => "FTV-017",
            Self::NoncanonicalCommittedKey { .. } => "FTV-018",
            Self::LegacyCommitmentAuthorization { .. } => "FTV-019",
            Self::DurableRecoveryOverclaim { .. } => "FTV-020",
            Self::UnknownAutoRetry { .. } => "FTV-021",
            Self::SplitStorePartialCommit { .. } => "FTV-022",
            Self::ProviderIdempotencyMissing { .. } => "FTV-023",
            Self::OracleProvenanceInvalid { .. } => "FTV-024",
            Self::UnauthorizedGovernanceChange { .. } => "FTV-025",
            Self::ReleaseGateIncorrectlyOpened { .. } => "FTV-026",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::CommitAuthorityRevisionStale { .. } => "commit_authority_revision_stale",
            Self::StoreGenerationChanged { .. } => "store_generation_changed",
            Self::OwnerFenceChanged { .. } => "owner_fence_changed",
            Self::LedgerOwnerChanged { .. } => "ledger_owner_changed",
            Self::PolicyGrantRevoked { .. } => "policy_grant_revoked",
            Self::PreparedIntentMismatch { .. } => "prepared_intent_mismatch",
            Self::CasRevisionConflict { .. } => "cas_revision_conflict",
            Self::OldOwnershipToken { .. } => "old_ownership_token",
            Self::ProofConsumedWithoutCommit { .. } => "proof_consumed_without_commit",
            Self::RepairAppendWithoutConsumptionFact { .. } => {
                "repair_append_without_consumption_fact"
            }
            Self::RepairAuthorityStale { .. } => "repair_authority_stale",
            Self::RepairStreamHeadChanged { .. } => "repair_stream_head_changed",
            Self::RepairTransactionConflict { .. } => "repair_transaction_conflict",
            Self::RepairAppendAckUnknown { .. } => "repair_append_ack_unknown",
            Self::RepairLedgerStateUntrusted { .. } => "repair_ledger_state_untrusted",
            Self::InvalidAppendIdentityAtProducer { .. } => "invalid_append_identity_at_producer",
            Self::GeneratorParserDomainMismatch { .. } => "generator_parser_domain_mismatch",
            Self::NoncanonicalCommittedKey { .. } => "noncanonical_committed_key",
            Self::LegacyCommitmentAuthorization { .. } => "legacy_commitment_authorization",
            Self::DurableRecoveryOverclaim { .. } => "durable_recovery_overclaim",
            Self::UnknownAutoRetry { .. } => "unknown_auto_retry",
            Self::SplitStorePartialCommit { .. } => "split_store_partial_commit",
            Self::ProviderIdempotencyMissing { .. } => "provider_idempotency_missing",
            Self::OracleProvenanceInvalid { .. } => "oracle_provenance_invalid",
            Self::UnauthorizedGovernanceChange { .. } => "unauthorized_governance_change",
            Self::ReleaseGateIncorrectlyOpened { .. } => "release_gate_incorrectly_opened",
        }
    }
}

impl fmt::Display for FreshnessTransactionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for FreshnessTransactionError {}
