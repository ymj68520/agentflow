//! P26 execution closure violations (ECV-001..024).
//!
//! Stable machine tokens proving that every release-reachable protected
//! entry enforces commit freshness, the single transactional repair path,
//! canonical commitment production and commit-time grant/policy authority.
//! The family is additive: AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV codes remain
//! valid and are never renumbered.

use std::fmt;

/// All P26 execution closure violations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionClosureError {
    /// ECV-001: a protected commit was attempted without a freshness expectation.
    MissingCommitFreshness {
        /// Detail.
        detail: String,
    },
    /// ECV-002: the prepare-time authority revision is stale at commit.
    StaleAuthorityRevision {
        /// Detail.
        detail: String,
    },
    /// ECV-003: the run-owner fence moved between prepare and commit.
    StaleOwnerFence {
        /// Detail.
        detail: String,
    },
    /// ECV-004: the expected CAS revision lost against the live track.
    CasRevisionConflict {
        /// Detail.
        detail: String,
    },
    /// ECV-005: the ledger owner changed between prepare and commit.
    LedgerOwnerMismatch {
        /// Detail.
        detail: String,
    },
    /// ECV-006: a protected transaction id was redelivered with other material.
    ConflictingRedelivery {
        /// Detail.
        detail: String,
    },
    /// ECV-007: the grant/policy object source cannot be resolved.
    GrantPolicySourceMissing {
        /// Detail.
        detail: String,
    },
    /// ECV-008: the bound grant was revoked before commit.
    GrantRevokedAtCommit {
        /// Detail.
        detail: String,
    },
    /// ECV-009: the bound policy scope was narrowed before commit.
    PolicyNarrowedAtCommit {
        /// Detail.
        detail: String,
    },
    /// ECV-010: a required authority source has no machine contract yet.
    BlockedMissingAuthoritySource {
        /// Detail.
        detail: String,
    },
    /// ECV-011: the legacy flat repair entry was used for a successful append.
    LegacyRepairEntryUsed {
        /// Detail.
        detail: String,
    },
    /// ECV-012: a repair left an observable consumed-without-commit state.
    RepairHalfTransaction {
        /// Detail.
        detail: String,
    },
    /// ECV-013: a repair proof was consumed by a second operation.
    DuplicateProofConsumption {
        /// Detail.
        detail: String,
    },
    /// ECV-014: the repair append ACK is unknown; query instead of re-appending.
    RepairAckUnknown {
        /// Detail.
        detail: String,
    },
    /// ECV-015: repair recovery state is untrusted or incomplete.
    RepairRecoveryUntrusted {
        /// Detail.
        detail: String,
    },
    /// ECV-016: a committable record used a non-canonical commitment key.
    NoncanonicalCommitmentProducer {
        /// Detail.
        detail: String,
    },
    /// ECV-017: a legacy truncated commitment was presented for new authority.
    LegacyCommitmentAuthorization {
        /// Detail.
        detail: String,
    },
    /// ECV-018: an unknown commitment version was presented.
    UnknownCommitmentVersion {
        /// Detail.
        detail: String,
    },
    /// ECV-019: a witness was issued without a canonical committed key.
    WitnessWithoutCanonicalKey {
        /// Detail.
        detail: String,
    },
    /// ECV-020: a missing receipt was inferred as "not executed".
    IllegalStateInference {
        /// Detail.
        detail: String,
    },
    /// ECV-021: an UNKNOWN outcome was retried without reconciliation.
    UnknownAutoRetry {
        /// Detail.
        detail: String,
    },
    /// ECV-022: recovery evidence is insufficient for the claimed state.
    RecoveryEvidenceInsufficient {
        /// Detail.
        detail: String,
    },
    /// ECV-023: model evidence was presented as durable production evidence.
    DurabilityOverclaim {
        /// Detail.
        detail: String,
    },
    /// ECV-024: the release gate was reported open while blockers remain.
    ReleaseGateIncorrectlyOpened {
        /// Detail.
        detail: String,
    },
}

impl ExecutionClosureError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingCommitFreshness { .. } => "ECV-001",
            Self::StaleAuthorityRevision { .. } => "ECV-002",
            Self::StaleOwnerFence { .. } => "ECV-003",
            Self::CasRevisionConflict { .. } => "ECV-004",
            Self::LedgerOwnerMismatch { .. } => "ECV-005",
            Self::ConflictingRedelivery { .. } => "ECV-006",
            Self::GrantPolicySourceMissing { .. } => "ECV-007",
            Self::GrantRevokedAtCommit { .. } => "ECV-008",
            Self::PolicyNarrowedAtCommit { .. } => "ECV-009",
            Self::BlockedMissingAuthoritySource { .. } => "ECV-010",
            Self::LegacyRepairEntryUsed { .. } => "ECV-011",
            Self::RepairHalfTransaction { .. } => "ECV-012",
            Self::DuplicateProofConsumption { .. } => "ECV-013",
            Self::RepairAckUnknown { .. } => "ECV-014",
            Self::RepairRecoveryUntrusted { .. } => "ECV-015",
            Self::NoncanonicalCommitmentProducer { .. } => "ECV-016",
            Self::LegacyCommitmentAuthorization { .. } => "ECV-017",
            Self::UnknownCommitmentVersion { .. } => "ECV-018",
            Self::WitnessWithoutCanonicalKey { .. } => "ECV-019",
            Self::IllegalStateInference { .. } => "ECV-020",
            Self::UnknownAutoRetry { .. } => "ECV-021",
            Self::RecoveryEvidenceInsufficient { .. } => "ECV-022",
            Self::DurabilityOverclaim { .. } => "ECV-023",
            Self::ReleaseGateIncorrectlyOpened { .. } => "ECV-024",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::MissingCommitFreshness { .. } => "missing_commit_freshness",
            Self::StaleAuthorityRevision { .. } => "stale_authority_revision",
            Self::StaleOwnerFence { .. } => "stale_owner_fence",
            Self::CasRevisionConflict { .. } => "cas_revision_conflict",
            Self::LedgerOwnerMismatch { .. } => "ledger_owner_mismatch",
            Self::ConflictingRedelivery { .. } => "conflicting_redelivery",
            Self::GrantPolicySourceMissing { .. } => "grant_policy_source_missing",
            Self::GrantRevokedAtCommit { .. } => "grant_revoked_at_commit",
            Self::PolicyNarrowedAtCommit { .. } => "policy_narrowed_at_commit",
            Self::BlockedMissingAuthoritySource { .. } => "blocked_missing_authority_source",
            Self::LegacyRepairEntryUsed { .. } => "legacy_repair_entry_used",
            Self::RepairHalfTransaction { .. } => "repair_half_transaction",
            Self::DuplicateProofConsumption { .. } => "duplicate_proof_consumption",
            Self::RepairAckUnknown { .. } => "repair_ack_unknown",
            Self::RepairRecoveryUntrusted { .. } => "repair_recovery_untrusted",
            Self::NoncanonicalCommitmentProducer { .. } => "noncanonical_commitment_producer",
            Self::LegacyCommitmentAuthorization { .. } => "legacy_commitment_authorization",
            Self::UnknownCommitmentVersion { .. } => "unknown_commitment_version",
            Self::WitnessWithoutCanonicalKey { .. } => "witness_without_canonical_key",
            Self::IllegalStateInference { .. } => "illegal_state_inference",
            Self::UnknownAutoRetry { .. } => "unknown_auto_retry",
            Self::RecoveryEvidenceInsufficient { .. } => "recovery_evidence_insufficient",
            Self::DurabilityOverclaim { .. } => "durability_overclaim",
            Self::ReleaseGateIncorrectlyOpened { .. } => "release_gate_incorrectly_opened",
        }
    }
}

impl fmt::Display for ExecutionClosureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for ExecutionClosureError {}
