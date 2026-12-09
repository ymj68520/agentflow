//! P27 trusted-boundary violations (TBV-001..028).
//!
//! Stable machine tokens proving that authority snapshots cannot
//! self-attest, repair transaction identity is unique across every success
//! path, canonical binding is verified before a model commit fact exists,
//! and the seven security facts stay distinct planes. The family is
//! additive: AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV codes remain valid and
//! are never renumbered or re-interpreted.

use std::fmt;

/// All P27 trusted-boundary violations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustedBoundaryError {
    /// TBV-001: a caller-supplied snapshot was presented as trusted.
    CallerSuppliedSnapshotNotTrusted {
        /// Detail.
        detail: String,
    },
    /// TBV-002: self-consistent fields were treated as authoritative.
    SelfConsistentNotAuthoritative {
        /// Detail.
        detail: String,
    },
    /// TBV-003: the snapshot is not registered in the authority source.
    SnapshotNotRegistered {
        /// Detail.
        detail: String,
    },
    /// TBV-004: the caller self-bumped the snapshot revision.
    RevisionSelfBumped {
        /// Detail.
        detail: String,
    },
    /// TBV-005: a superseded (stale) snapshot handle was presented.
    StaleSnapshotHandle {
        /// Detail.
        detail: String,
    },
    /// TBV-006: the handle originates from another authority source.
    ForeignAuthoritySource {
        /// Detail.
        detail: String,
    },
    /// TBV-007: a production authority root has no constructor in this crate.
    ProductionAuthorityRootUnreachable {
        /// Detail.
        detail: String,
    },
    /// TBV-008: the current source revision is newer than the prepared one.
    CurrentRevisionAdvanced {
        /// Detail.
        detail: String,
    },
    /// TBV-009: the authority source identity changed between prepare and commit.
    SourceIdentityChanged {
        /// Detail.
        detail: String,
    },
    /// TBV-010: store owner/fence is not bound to the snapshot authority source.
    StoreSourceBindingMismatch {
        /// Detail.
        detail: String,
    },
    /// TBV-011: a well-formed proof was presented without a trusted source.
    ProofWithoutTrustedSource {
        /// Detail.
        detail: String,
    },
    /// TBV-012: a required machine contract is missing.
    BlockedMissingMachineContract {
        /// Detail.
        detail: String,
    },
    /// TBV-013: a repair commit was attempted without a transaction identity.
    RepairWithoutTransactionIdentity {
        /// Detail.
        detail: String,
    },
    /// TBV-014: the same transaction identity was redelivered with other material.
    RepairIdentityConflict {
        /// Detail.
        detail: String,
    },
    /// TBV-015: the same proof was presented under another transaction identity.
    ProofReusedAcrossTransaction {
        /// Detail.
        detail: String,
    },
    /// TBV-016: a repair commit bypassed the unified committed index.
    RepairCommittedIndexBypassed {
        /// Detail.
        detail: String,
    },
    /// TBV-017: proof consumption was recorded without a matching repair commit.
    DirectProofUseWithoutCommit {
        /// Detail.
        detail: String,
    },
    /// TBV-018: a protected repair-category record was appended without authority.
    DirectProtectedAppend {
        /// Detail.
        detail: String,
    },
    /// TBV-019: a non-canonical commitment reached the pre-commit gate.
    NoncanonicalPreCommit {
        /// Detail.
        detail: String,
    },
    /// TBV-020: a legacy truncated commitment was used for new authorization.
    LegacyPreCommitAuthorization {
        /// Detail.
        detail: String,
    },
    /// TBV-021: an unknown commitment version was presented pre-commit.
    UnknownPreCommitVersion {
        /// Detail.
        detail: String,
    },
    /// TBV-022: the record core does not match the presented key.
    PreCommitRecordKeyMismatch {
        /// Detail.
        detail: String,
    },
    /// TBV-023: a post-commit rebinding was attempted.
    PostCommitRebindingAttempt {
        /// Detail.
        detail: String,
    },
    /// TBV-024: an audit commit fact was presented as an admission commit.
    AuditCommitMasqueradesAdmission {
        /// Detail.
        detail: String,
    },
    /// TBV-025: an UNKNOWN outcome was downgraded to NOT_APPLIED.
    UnknownDowngradedToNotApplied {
        /// Detail.
        detail: String,
    },
    /// TBV-026: recovery evidence is insufficient for the claimed fact.
    RecoveryFactInsufficient {
        /// Detail.
        detail: String,
    },
    /// TBV-027: the durable prototype overclaimed production evidence.
    DurablePrototypeOverclaim {
        /// Detail.
        detail: String,
    },
    /// TBV-028: the release gate was reported open while blockers remain.
    ReleaseGateIncorrectlyOpened {
        /// Detail.
        detail: String,
    },
}

impl TrustedBoundaryError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::CallerSuppliedSnapshotNotTrusted { .. } => "TBV-001",
            Self::SelfConsistentNotAuthoritative { .. } => "TBV-002",
            Self::SnapshotNotRegistered { .. } => "TBV-003",
            Self::RevisionSelfBumped { .. } => "TBV-004",
            Self::StaleSnapshotHandle { .. } => "TBV-005",
            Self::ForeignAuthoritySource { .. } => "TBV-006",
            Self::ProductionAuthorityRootUnreachable { .. } => "TBV-007",
            Self::CurrentRevisionAdvanced { .. } => "TBV-008",
            Self::SourceIdentityChanged { .. } => "TBV-009",
            Self::StoreSourceBindingMismatch { .. } => "TBV-010",
            Self::ProofWithoutTrustedSource { .. } => "TBV-011",
            Self::BlockedMissingMachineContract { .. } => "TBV-012",
            Self::RepairWithoutTransactionIdentity { .. } => "TBV-013",
            Self::RepairIdentityConflict { .. } => "TBV-014",
            Self::ProofReusedAcrossTransaction { .. } => "TBV-015",
            Self::RepairCommittedIndexBypassed { .. } => "TBV-016",
            Self::DirectProofUseWithoutCommit { .. } => "TBV-017",
            Self::DirectProtectedAppend { .. } => "TBV-018",
            Self::NoncanonicalPreCommit { .. } => "TBV-019",
            Self::LegacyPreCommitAuthorization { .. } => "TBV-020",
            Self::UnknownPreCommitVersion { .. } => "TBV-021",
            Self::PreCommitRecordKeyMismatch { .. } => "TBV-022",
            Self::PostCommitRebindingAttempt { .. } => "TBV-023",
            Self::AuditCommitMasqueradesAdmission { .. } => "TBV-024",
            Self::UnknownDowngradedToNotApplied { .. } => "TBV-025",
            Self::RecoveryFactInsufficient { .. } => "TBV-026",
            Self::DurablePrototypeOverclaim { .. } => "TBV-027",
            Self::ReleaseGateIncorrectlyOpened { .. } => "TBV-028",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::CallerSuppliedSnapshotNotTrusted { .. } => "caller_supplied_snapshot_not_trusted",
            Self::SelfConsistentNotAuthoritative { .. } => "self_consistent_not_authoritative",
            Self::SnapshotNotRegistered { .. } => "snapshot_not_registered",
            Self::RevisionSelfBumped { .. } => "revision_self_bumped",
            Self::StaleSnapshotHandle { .. } => "stale_snapshot_handle",
            Self::ForeignAuthoritySource { .. } => "foreign_authority_source",
            Self::ProductionAuthorityRootUnreachable { .. } => {
                "production_authority_root_unreachable"
            }
            Self::CurrentRevisionAdvanced { .. } => "current_revision_advanced",
            Self::SourceIdentityChanged { .. } => "source_identity_changed",
            Self::StoreSourceBindingMismatch { .. } => "store_source_binding_mismatch",
            Self::ProofWithoutTrustedSource { .. } => "proof_without_trusted_source",
            Self::BlockedMissingMachineContract { .. } => "blocked_missing_machine_contract",
            Self::RepairWithoutTransactionIdentity { .. } => "repair_without_transaction_identity",
            Self::RepairIdentityConflict { .. } => "repair_identity_conflict",
            Self::ProofReusedAcrossTransaction { .. } => "proof_reused_across_transaction",
            Self::RepairCommittedIndexBypassed { .. } => "repair_committed_index_bypassed",
            Self::DirectProofUseWithoutCommit { .. } => "direct_proof_use_without_commit",
            Self::DirectProtectedAppend { .. } => "direct_protected_append",
            Self::NoncanonicalPreCommit { .. } => "noncanonical_pre_commit",
            Self::LegacyPreCommitAuthorization { .. } => "legacy_pre_commit_authorization",
            Self::UnknownPreCommitVersion { .. } => "unknown_pre_commit_version",
            Self::PreCommitRecordKeyMismatch { .. } => "pre_commit_record_key_mismatch",
            Self::PostCommitRebindingAttempt { .. } => "post_commit_rebinding_attempt",
            Self::AuditCommitMasqueradesAdmission { .. } => "audit_commit_masquerades_admission",
            Self::UnknownDowngradedToNotApplied { .. } => "unknown_downgraded_to_not_applied",
            Self::RecoveryFactInsufficient { .. } => "recovery_fact_insufficient",
            Self::DurablePrototypeOverclaim { .. } => "durable_prototype_overclaim",
            Self::ReleaseGateIncorrectlyOpened { .. } => "release_gate_incorrectly_opened",
        }
    }
}

impl fmt::Display for TrustedBoundaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for TrustedBoundaryError {}
