//! P22 commitment/permit-closure stable diagnostics (CPC-001..023).
//!
//! Codes are stable machine tokens shared by the spec validator, the
//! independent oracle and the tests. The family covers commitment
//! integrity, store-scoped permit consumption, legacy authority closure,
//! recovery-fact separation and durable-claim rejection.

use std::fmt;

/// All P22 closure errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClosureError {
    /// CPC-001: a truncated commitment is presented as a full-width one.
    TruncatedCommitment {
        /// Detail.
        detail: String,
    },
    /// CPC-002: ambiguous field framing in commitment material.
    CommitmentEncodingAmbiguity {
        /// Detail.
        detail: String,
    },
    /// CPC-003: a legacy draft commitment impersonates the V2 full-width.
    LegacyCommitmentImpersonation {
        /// Detail.
        detail: String,
    },
    /// CPC-004: post-commit rebinding attempt.
    PostCommitRebinding {
        /// Detail.
        detail: String,
    },
    /// CPC-005: a witness lacks the underlying committed material.
    WitnessWithoutCommittedMaterial {
        /// Detail.
        detail: String,
    },
    /// CPC-006: a permit presented to a foreign store.
    ForeignStorePermit {
        /// Detail.
        detail: String,
    },
    /// CPC-007: a permit consumed more than once.
    PermitDoubleConsumption {
        /// Detail.
        detail: String,
    },
    /// CPC-008: consumption ledgers disagree across owners.
    InconsistentConsumptionLedger {
        /// Detail.
        detail: String,
    },
    /// CPC-009: gate and recorder state diverged.
    GateRecorderInconsistency {
        /// Detail.
        detail: String,
    },
    /// CPC-010: gate and action machine state diverged.
    GateMachineInconsistency {
        /// Detail.
        detail: String,
    },
    /// CPC-011: stale owner fence.
    StaleOwnerFence {
        /// Detail.
        detail: String,
    },
    /// CPC-012: legacy correction string used as sufficient authority.
    LegacyCorrectionBypass {
        /// Detail.
        detail: String,
    },
    /// CPC-013: self-attested hold credential without a trusted source.
    HoldSelfAttestation {
        /// Detail.
        detail: String,
    },
    /// CPC-014: generic incident verdict without identity binding.
    IncidentGenericVerdict {
        /// Detail.
        detail: String,
    },
    /// CPC-015: repair without context-bound authorization.
    RepairContextAuthorizationMissing {
        /// Detail.
        detail: String,
    },
    /// CPC-016: audit commit conflated with action start.
    AuditStartConflation {
        /// Detail.
        detail: String,
    },
    /// CPC-017: ACK type conflation across fact planes.
    AckTypeConflation {
        /// Detail.
        detail: String,
    },
    /// CPC-018: UNKNOWN downgraded without reconciliation evidence.
    UnknownDowngrade {
        /// Detail.
        detail: String,
    },
    /// CPC-019: split-store atomicity overstated.
    SplitStoreAtomicityOverclaim {
        /// Detail.
        detail: String,
    },
    /// CPC-020: model durable evidence presented as production.
    ModelDurableMasquerade {
        /// Detail.
        detail: String,
    },
    /// CPC-021: invalid oracle provenance.
    InvalidOracleProvenance {
        /// Detail.
        detail: String,
    },
    /// CPC-022: unauthorized RATIFIED/ABI/golden claim.
    UnauthorizedMaturityClaim {
        /// Detail.
        detail: String,
    },
    /// CPC-023: release gate reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
}

impl ClosureError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            ClosureError::TruncatedCommitment { .. } => "CPC-001",
            ClosureError::CommitmentEncodingAmbiguity { .. } => "CPC-002",
            ClosureError::LegacyCommitmentImpersonation { .. } => "CPC-003",
            ClosureError::PostCommitRebinding { .. } => "CPC-004",
            ClosureError::WitnessWithoutCommittedMaterial { .. } => "CPC-005",
            ClosureError::ForeignStorePermit { .. } => "CPC-006",
            ClosureError::PermitDoubleConsumption { .. } => "CPC-007",
            ClosureError::InconsistentConsumptionLedger { .. } => "CPC-008",
            ClosureError::GateRecorderInconsistency { .. } => "CPC-009",
            ClosureError::GateMachineInconsistency { .. } => "CPC-010",
            ClosureError::StaleOwnerFence { .. } => "CPC-011",
            ClosureError::LegacyCorrectionBypass { .. } => "CPC-012",
            ClosureError::HoldSelfAttestation { .. } => "CPC-013",
            ClosureError::IncidentGenericVerdict { .. } => "CPC-014",
            ClosureError::RepairContextAuthorizationMissing { .. } => "CPC-015",
            ClosureError::AuditStartConflation { .. } => "CPC-016",
            ClosureError::AckTypeConflation { .. } => "CPC-017",
            ClosureError::UnknownDowngrade { .. } => "CPC-018",
            ClosureError::SplitStoreAtomicityOverclaim { .. } => "CPC-019",
            ClosureError::ModelDurableMasquerade { .. } => "CPC-020",
            ClosureError::InvalidOracleProvenance { .. } => "CPC-021",
            ClosureError::UnauthorizedMaturityClaim { .. } => "CPC-022",
            ClosureError::ReleaseGateOpened { .. } => "CPC-023",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            ClosureError::TruncatedCommitment { .. } => "truncated_commitment",
            ClosureError::CommitmentEncodingAmbiguity { .. } => "commitment_encoding_ambiguity",
            ClosureError::LegacyCommitmentImpersonation { .. } => "legacy_commitment_impersonation",
            ClosureError::PostCommitRebinding { .. } => "post_commit_rebinding",
            ClosureError::WitnessWithoutCommittedMaterial { .. } => {
                "witness_without_committed_material"
            }
            ClosureError::ForeignStorePermit { .. } => "foreign_store_permit",
            ClosureError::PermitDoubleConsumption { .. } => "permit_double_consumption",
            ClosureError::InconsistentConsumptionLedger { .. } => "inconsistent_consumption_ledger",
            ClosureError::GateRecorderInconsistency { .. } => "gate_recorder_inconsistency",
            ClosureError::GateMachineInconsistency { .. } => "gate_machine_inconsistency",
            ClosureError::StaleOwnerFence { .. } => "stale_owner_fence",
            ClosureError::LegacyCorrectionBypass { .. } => "legacy_correction_bypass",
            ClosureError::HoldSelfAttestation { .. } => "hold_self_attestation",
            ClosureError::IncidentGenericVerdict { .. } => "incident_generic_verdict",
            ClosureError::RepairContextAuthorizationMissing { .. } => {
                "repair_context_authorization_missing"
            }
            ClosureError::AuditStartConflation { .. } => "audit_start_conflation",
            ClosureError::AckTypeConflation { .. } => "ack_type_conflation",
            ClosureError::UnknownDowngrade { .. } => "unknown_downgrade",
            ClosureError::SplitStoreAtomicityOverclaim { .. } => "split_store_atomicity_overclaim",
            ClosureError::ModelDurableMasquerade { .. } => "model_durable_masquerade",
            ClosureError::InvalidOracleProvenance { .. } => "invalid_oracle_provenance",
            ClosureError::UnauthorizedMaturityClaim { .. } => "unauthorized_maturity_claim",
            ClosureError::ReleaseGateOpened { .. } => "release_gate_opened",
        }
    }
}

impl fmt::Display for ClosureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for ClosureError {}

/// The commitment version embedded in bound idempotency keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitmentVersion {
    /// P21 truncated 16-hex-char (64-bit) draft; readable but never
    /// sufficient for new action authorization.
    LegacyTruncated,
    /// P22 full-width 64-hex-char (256-bit) draft commitment.
    FullWidthV2,
    /// Version cannot be determined from the material.
    Unknown,
}

impl CommitmentVersion {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            CommitmentVersion::LegacyTruncated => "P21_TRUNCATED_OR_LEGACY_DRAFT",
            CommitmentVersion::FullWidthV2 => "P22_FULL_WIDTH_DRAFT",
            CommitmentVersion::Unknown => "UNKNOWN_COMMITMENT_VERSION",
        }
    }

    /// Classifies a bound idempotency key by its structural prefix.
    #[must_use]
    pub fn classify_key(key: &str) -> CommitmentVersion {
        if key.starts_with(crate::precommit::BOUND_V2_KEY_PREFIX) {
            CommitmentVersion::FullWidthV2
        } else if key.starts_with(crate::precommit::BOUND_KEY_PREFIX) {
            CommitmentVersion::LegacyTruncated
        } else {
            CommitmentVersion::Unknown
        }
    }
}
