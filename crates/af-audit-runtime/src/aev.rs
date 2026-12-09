//! P24 authority-enforcement diagnostics (AEV-001..026).
//!
//! Stable machine tokens for mandatory store-authority enforcement,
//! repair-issuer provenance, commitment encoding compatibility, oracle
//! independence review, the D-A single-authority model transaction and
//! its crash/recovery boundaries. The family is cumulative: AUV/AHV/PBV/
//! MGV/CPC/SAV codes remain valid and are never renumbered.

use std::fmt;

/// All P24 authority-enforcement errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorityEnforcementError {
    /// AEV-001: a sensitive entry ran without registry-verified store authority.
    StoreAuthorityNotEnforced {
        /// Detail.
        detail: String,
    },
    /// AEV-002: identical deterministic identity presented as shared ownership.
    SharedIdentityWithoutOwnership {
        /// Detail.
        detail: String,
    },
    /// AEV-003: the authority source does not match the resolved object.
    AuthoritySourceMismatch {
        /// Detail.
        detail: String,
    },
    /// AEV-004: the presented store generation is stale.
    StaleStoreGeneration {
        /// Detail.
        detail: String,
    },
    /// AEV-005: the ledger owner differs from the state owner.
    LedgerOwnerMismatch {
        /// Detail.
        detail: String,
    },
    /// AEV-006: a stale owner generation/fence drives a transition.
    StaleOwnerFence {
        /// Detail.
        detail: String,
    },
    /// AEV-007: a TEST_ONLY authority is presented as production authority.
    TestOnlyAuthorityOverreach {
        /// Detail.
        detail: String,
    },
    /// AEV-008: a repair proof is requested from caller-supplied material only.
    RepairSelfIssuance {
        /// Detail.
        detail: String,
    },
    /// AEV-009: the repair evidence never reached an authoritative resolution.
    RepairEvidenceNotAuthoritative {
        /// Detail.
        detail: String,
    },
    /// AEV-010: the proof does not bind the requested repair operation.
    RepairOperationMismatch {
        /// Detail.
        detail: String,
    },
    /// AEV-011: the proof was valid at issuance but failed re-execution checks.
    RepairProofInvalidatedBeforeExecution {
        /// Detail.
        detail: String,
    },
    /// AEV-012: the commitment parser cannot disambiguate the key.
    CommitmentParserAmbiguity {
        /// Detail.
        detail: String,
    },
    /// AEV-013: a canonical commitment failed the round-trip property.
    CommitmentRoundTripFailure {
        /// Detail.
        detail: String,
    },
    /// AEV-014: a legacy/unknown commitment is upgraded in authority level.
    LegacyVersionUpgradeAttempt {
        /// Detail.
        detail: String,
    },
    /// AEV-015: an oracle expectation lacks an independent derivation basis.
    OracleExpectationWithoutBasis {
        /// Detail.
        detail: String,
    },
    /// AEV-016: an oracle expectation was back-fitted to the Rust output.
    OracleExpectedBackfitActual {
        /// Detail.
        detail: String,
    },
    /// AEV-017: a D-A transaction lost the CAS compare against another writer.
    TransactionCasConflict {
        /// Detail.
        detail: String,
    },
    /// AEV-018: an admission transaction left an explainable partial state.
    TransactionPartialState {
        /// Detail.
        detail: String,
    },
    /// AEV-019: a commit ACK loss is misread as "not committed".
    CommitAckLossMisclassified {
        /// Detail.
        detail: String,
    },
    /// AEV-020: the transaction state backing a recovery decision is untrusted.
    UntrustedTransactionState {
        /// Detail.
        detail: String,
    },
    /// AEV-021: an UNKNOWN action is retried without reconciliation.
    UnknownAutoRetry {
        /// Detail.
        detail: String,
    },
    /// AEV-022: a D-B split commit is presented as an atomic transaction.
    SplitCommitAtomicityOverclaim {
        /// Detail.
        detail: String,
    },
    /// AEV-023: D-C redelivery proceeds without a provider idempotency contract.
    ProviderIdempotencyMissing {
        /// Detail.
        detail: String,
    },
    /// AEV-024: the in-memory model transaction is presented as durable production.
    ModelTransactionDurableOverclaim {
        /// Detail.
        detail: String,
    },
    /// AEV-025: an unauthorized ABI/registry/golden maturity change is claimed.
    UnauthorizedRegistryClaim {
        /// Detail.
        detail: String,
    },
    /// AEV-026: the release gate is reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
}

impl AuthorityEnforcementError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::StoreAuthorityNotEnforced { .. } => "AEV-001",
            Self::SharedIdentityWithoutOwnership { .. } => "AEV-002",
            Self::AuthoritySourceMismatch { .. } => "AEV-003",
            Self::StaleStoreGeneration { .. } => "AEV-004",
            Self::LedgerOwnerMismatch { .. } => "AEV-005",
            Self::StaleOwnerFence { .. } => "AEV-006",
            Self::TestOnlyAuthorityOverreach { .. } => "AEV-007",
            Self::RepairSelfIssuance { .. } => "AEV-008",
            Self::RepairEvidenceNotAuthoritative { .. } => "AEV-009",
            Self::RepairOperationMismatch { .. } => "AEV-010",
            Self::RepairProofInvalidatedBeforeExecution { .. } => "AEV-011",
            Self::CommitmentParserAmbiguity { .. } => "AEV-012",
            Self::CommitmentRoundTripFailure { .. } => "AEV-013",
            Self::LegacyVersionUpgradeAttempt { .. } => "AEV-014",
            Self::OracleExpectationWithoutBasis { .. } => "AEV-015",
            Self::OracleExpectedBackfitActual { .. } => "AEV-016",
            Self::TransactionCasConflict { .. } => "AEV-017",
            Self::TransactionPartialState { .. } => "AEV-018",
            Self::CommitAckLossMisclassified { .. } => "AEV-019",
            Self::UntrustedTransactionState { .. } => "AEV-020",
            Self::UnknownAutoRetry { .. } => "AEV-021",
            Self::SplitCommitAtomicityOverclaim { .. } => "AEV-022",
            Self::ProviderIdempotencyMissing { .. } => "AEV-023",
            Self::ModelTransactionDurableOverclaim { .. } => "AEV-024",
            Self::UnauthorizedRegistryClaim { .. } => "AEV-025",
            Self::ReleaseGateOpened { .. } => "AEV-026",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::StoreAuthorityNotEnforced { .. } => "store_authority_not_enforced",
            Self::SharedIdentityWithoutOwnership { .. } => "shared_identity_without_ownership",
            Self::AuthoritySourceMismatch { .. } => "authority_source_mismatch",
            Self::StaleStoreGeneration { .. } => "stale_store_generation",
            Self::LedgerOwnerMismatch { .. } => "ledger_owner_mismatch",
            Self::StaleOwnerFence { .. } => "stale_owner_fence",
            Self::TestOnlyAuthorityOverreach { .. } => "test_only_authority_overreach",
            Self::RepairSelfIssuance { .. } => "repair_self_issuance",
            Self::RepairEvidenceNotAuthoritative { .. } => "repair_evidence_not_authoritative",
            Self::RepairOperationMismatch { .. } => "repair_operation_mismatch",
            Self::RepairProofInvalidatedBeforeExecution { .. } => {
                "repair_proof_invalidated_before_execution"
            }
            Self::CommitmentParserAmbiguity { .. } => "commitment_parser_ambiguity",
            Self::CommitmentRoundTripFailure { .. } => "commitment_round_trip_failure",
            Self::LegacyVersionUpgradeAttempt { .. } => "legacy_version_upgrade_attempt",
            Self::OracleExpectationWithoutBasis { .. } => "oracle_expectation_without_basis",
            Self::OracleExpectedBackfitActual { .. } => "oracle_expected_backfit_actual",
            Self::TransactionCasConflict { .. } => "transaction_cas_conflict",
            Self::TransactionPartialState { .. } => "transaction_partial_state",
            Self::CommitAckLossMisclassified { .. } => "commit_ack_loss_misclassified",
            Self::UntrustedTransactionState { .. } => "untrusted_transaction_state",
            Self::UnknownAutoRetry { .. } => "unknown_auto_retry",
            Self::SplitCommitAtomicityOverclaim { .. } => "split_commit_atomicity_overclaim",
            Self::ProviderIdempotencyMissing { .. } => "provider_idempotency_missing",
            Self::ModelTransactionDurableOverclaim { .. } => "model_transaction_durable_overclaim",
            Self::UnauthorizedRegistryClaim { .. } => "unauthorized_registry_claim",
            Self::ReleaseGateOpened { .. } => "release_gate_opened",
        }
    }
}

impl fmt::Display for AuthorityEnforcementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for AuthorityEnforcementError {}
