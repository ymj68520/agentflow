//! P29 permit/capability consumption diagnostics (PCV-001..032).
//!
//! Additive family: AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV and the
//! af-spec oracle OCV-* codes are all retained and never renumbered. The
//! execution spec suggested `OCV`, but that prefix is already occupied by
//! `af-spec::runtime_oracle::OracleValidationError` (OCV-001..008, field
//! closure gate); per the spec's collision rule this family is registered
//! as PCV (Permit/Capability Consumption Violation).
//!
//! Ranges:
//! - PCV-001..006: TEST_ONLY capability domain isolation;
//! - PCV-007..012: permit source / authority provenance;
//! - PCV-013..020: operation / proof / record binding at consumption;
//! - PCV-021..025: commit target freshness / replay;
//! - PCV-026..029: recovery / UNKNOWN discipline;
//! - PCV-030..032: durable readiness / governance.

use std::fmt;

/// All P29 permit/capability consumption errors. Unit variants only: every
/// rejection is a stable code, never a caller-shaped payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermitConsumptionError {
    // PCV-001..006: TEST_ONLY capability domain.
    /// PCV-001: a TEST_ONLY capability was presented for production authority.
    TestCapabilityElevation,
    /// PCV-002: a test permit was used outside the test model owner boundary.
    TestPermitOutsideTestOwner,
    /// PCV-003: a test permit requires a live registry resolution at consumption.
    TestRegistryResolutionRequired,
    /// PCV-004: a caller-declared domain string/enum cannot grant a capability.
    CapabilityDomainSelfDeclaration,
    /// PCV-005: a test-domain fact was presented as an authority-issued fact.
    TestFactMasqueradesAuthority,
    /// PCV-006: the production capability domain has no constructor.
    ProductionDomainUnreachable,
    // PCV-007..012: permit source / authority provenance.
    /// PCV-007: the handle originates from a foreign authority registry.
    ForeignRegistryHandle,
    /// PCV-008: the handle revision is superseded by a newer publication.
    StaleAuthorityHandle,
    /// PCV-009: the permit carries no recognizable provenance marker.
    PermitProvenanceUnknown,
    /// PCV-010: the authority reference does not match the current authority.
    AuthorityReferenceMismatch,
    /// PCV-011: the permit was not minted by the current state owner's issuer.
    IssuerStateOwnerMismatch,
    /// PCV-012: the permit/handle is not bound to the consuming registry.
    HandleRegistryBindingMissing,
    // PCV-013..020: operation / proof / record binding at consumption.
    /// PCV-013: the request operation id differs from the bound permit (OB-01).
    OperationIdentityMismatch,
    /// PCV-014: operation enum and record category disagree.
    OperationCategoryMismatch,
    /// PCV-015: the proof identity does not match the operation (OB-02).
    ForeignProofIdentity,
    /// PCV-016: the record material differs from the permit binding (OB-03).
    RecordMaterialMismatch,
    /// PCV-017: the authority revision moved after permit issuance (OB-04/14).
    StaleAuthorityRevision,
    /// PCV-018: the run/epoch context differs from the bound permit (OB-05).
    RunEpochMismatch,
    /// PCV-019: one permit was presented with another append identity (OB-06).
    AppendIdentityMismatch,
    /// PCV-020: the stream identity or expected head does not match (OB-07/08).
    ForeignStreamOrHead,
    // PCV-021..025: commit target freshness / replay.
    /// PCV-021: a commit target was reused across transaction identities.
    CommitTargetReusedAcrossTransaction,
    /// PCV-022: the authority revision changed after target verification.
    CommitTargetRevisionMoved,
    /// PCV-023: the live record material changed after target verification.
    CommitTargetMaterialChanged,
    /// PCV-024: the same identity carries conflicting committed material.
    DuplicateCommitFactConflict,
    /// PCV-025: the target head advanced and the request is not an idempotent query.
    CommitTargetHeadAdvanced,
    // PCV-026..029: recovery / UNKNOWN.
    /// PCV-026: replay without a queryable consumption ledger entry.
    PermitReplayWithoutLedger,
    /// PCV-027: missing evidence requires an explicit UNKNOWN/recovery verdict.
    UnknownRecoveryVerdictRequired,
    /// PCV-028: the in-memory consumption ledger was destroyed.
    VolatileStateLost,
    /// PCV-029: ACK loss permits a query only, never re-execution.
    AckLostQueryOnly,
    // PCV-030..032: durable readiness / governance.
    /// PCV-030: the durable preflight review does not authorize a backend.
    DurablePreflightNotAuthorization,
    /// PCV-031: frozen vocabulary or registry was touched.
    FrozenGovernanceTamper,
    /// PCV-032: the release gate was reported open without evidence.
    ReleaseGateIncorrectlyOpened,
    /// P32 LSV-001 (cross-family): a protected append was attempted through
    /// the historical two-`&mut` ledger entry after ownership migration.
    /// The symbol is retained for compatibility but can no longer create a
    /// protected record; use the `ProtectedAppendState` aggregate entry.
    /// The emitted code is LSV-001 (see `lsv.rs`), not a new PCV number.
    LegacyDualOwnerProtectedWriteRejected,
}

impl PermitConsumptionError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TestCapabilityElevation => "PCV-001",
            Self::TestPermitOutsideTestOwner => "PCV-002",
            Self::TestRegistryResolutionRequired => "PCV-003",
            Self::CapabilityDomainSelfDeclaration => "PCV-004",
            Self::TestFactMasqueradesAuthority => "PCV-005",
            Self::ProductionDomainUnreachable => "PCV-006",
            Self::ForeignRegistryHandle => "PCV-007",
            Self::StaleAuthorityHandle => "PCV-008",
            Self::PermitProvenanceUnknown => "PCV-009",
            Self::AuthorityReferenceMismatch => "PCV-010",
            Self::IssuerStateOwnerMismatch => "PCV-011",
            Self::HandleRegistryBindingMissing => "PCV-012",
            Self::OperationIdentityMismatch => "PCV-013",
            Self::OperationCategoryMismatch => "PCV-014",
            Self::ForeignProofIdentity => "PCV-015",
            Self::RecordMaterialMismatch => "PCV-016",
            Self::StaleAuthorityRevision => "PCV-017",
            Self::RunEpochMismatch => "PCV-018",
            Self::AppendIdentityMismatch => "PCV-019",
            Self::ForeignStreamOrHead => "PCV-020",
            Self::CommitTargetReusedAcrossTransaction => "PCV-021",
            Self::CommitTargetRevisionMoved => "PCV-022",
            Self::CommitTargetMaterialChanged => "PCV-023",
            Self::DuplicateCommitFactConflict => "PCV-024",
            Self::CommitTargetHeadAdvanced => "PCV-025",
            Self::PermitReplayWithoutLedger => "PCV-026",
            Self::UnknownRecoveryVerdictRequired => "PCV-027",
            Self::VolatileStateLost => "PCV-028",
            Self::AckLostQueryOnly => "PCV-029",
            Self::DurablePreflightNotAuthorization => "PCV-030",
            Self::FrozenGovernanceTamper => "PCV-031",
            Self::ReleaseGateIncorrectlyOpened => "PCV-032",
            // Cross-family code: the P32 legacy-ownership rejection is named
            // by LSV-001, following the AuditError -> TBV-018 precedent where
            // one enum emits another family's stable code.
            Self::LegacyDualOwnerProtectedWriteRejected => "LSV-001",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::TestCapabilityElevation => "test_capability_elevation",
            Self::TestPermitOutsideTestOwner => "test_permit_outside_test_owner",
            Self::TestRegistryResolutionRequired => "test_registry_resolution_required",
            Self::CapabilityDomainSelfDeclaration => "capability_domain_self_declaration",
            Self::TestFactMasqueradesAuthority => "test_fact_masquerades_authority",
            Self::ProductionDomainUnreachable => "production_domain_unreachable",
            Self::ForeignRegistryHandle => "foreign_registry_handle",
            Self::StaleAuthorityHandle => "stale_authority_handle",
            Self::PermitProvenanceUnknown => "permit_provenance_unknown",
            Self::AuthorityReferenceMismatch => "authority_reference_mismatch",
            Self::IssuerStateOwnerMismatch => "issuer_state_owner_mismatch",
            Self::HandleRegistryBindingMissing => "handle_registry_binding_missing",
            Self::OperationIdentityMismatch => "operation_identity_mismatch",
            Self::OperationCategoryMismatch => "operation_category_mismatch",
            Self::ForeignProofIdentity => "foreign_proof_identity",
            Self::RecordMaterialMismatch => "record_material_mismatch",
            Self::StaleAuthorityRevision => "stale_authority_revision",
            Self::RunEpochMismatch => "run_epoch_mismatch",
            Self::AppendIdentityMismatch => "append_identity_mismatch",
            Self::ForeignStreamOrHead => "foreign_stream_or_head",
            Self::CommitTargetReusedAcrossTransaction => "commit_target_reused_across_transaction",
            Self::CommitTargetRevisionMoved => "commit_target_revision_moved",
            Self::CommitTargetMaterialChanged => "commit_target_material_changed",
            Self::DuplicateCommitFactConflict => "duplicate_commit_fact_conflict",
            Self::CommitTargetHeadAdvanced => "commit_target_head_advanced",
            Self::PermitReplayWithoutLedger => "permit_replay_without_ledger",
            Self::UnknownRecoveryVerdictRequired => "unknown_recovery_verdict_required",
            Self::VolatileStateLost => "volatile_state_lost",
            Self::AckLostQueryOnly => "ack_lost_query_only",
            Self::DurablePreflightNotAuthorization => "durable_preflight_not_authorization",
            Self::FrozenGovernanceTamper => "frozen_governance_tamper",
            Self::ReleaseGateIncorrectlyOpened => "release_gate_incorrectly_opened",
            Self::LegacyDualOwnerProtectedWriteRejected => {
                "legacy_dual_owner_protected_write_rejected"
            }
        }
    }
}

impl fmt::Display for PermitConsumptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for PermitConsumptionError {}
