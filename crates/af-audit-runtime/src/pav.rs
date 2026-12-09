//! P28 Protected Append Validation diagnostics (PAV-001..030).
//!
//! Additive family: AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV codes are all
//! retained and never renumbered. PAV names the two P28 closure layers:
//! protected-permit provenance/operation binding and full-binding model
//! commit validation.

use std::fmt;

/// All P28 protected append validation errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectedAppendValidationError {
    // PAV-001..007: permit source, test constructor and authorization level.
    /// PAV-001: a non-empty string cannot mint protected write qualification.
    ArbitraryReferencePermitRejected,
    /// PAV-002: a TEST_ONLY permit cannot be presented as production authority.
    TestOnlyPermitCannotElevate,
    /// PAV-003: permit literal construction is refused at compile time.
    PermitLiteralConstructionRefused,
    /// PAV-004: the permit issuer is not a recognized authority path.
    UnrecognizedPermitIssuer,
    /// PAV-005: permit provenance evidence is missing.
    PermitProvenanceMissing,
    /// PAV-006: authority-issued and test-only permits were conflated.
    PermitProvenanceConflated,
    /// PAV-007: the permit carries no operation binding.
    PermitOperationBindingMissing,
    // PAV-008..013: cross-category, cross-operation, cross-stream reuse.
    /// PAV-008: permit category does not match the record category.
    PermitCategoryMismatch,
    /// PAV-009: the permit is reused for a foreign operation.
    ForeignOperationPermit,
    /// PAV-010: the permit is bound to another stream.
    ForeignStreamPermit,
    /// PAV-011: the permit proof does not match the repair operation.
    ForeignProofPermit,
    /// PAV-012: the permit was issued under another run/epoch.
    ForeignRunEpochPermit,
    /// PAV-013: a stale-revision permit was replayed.
    StaleRevisionPermitReplay,
    // PAV-014..020: canonical/full binding at the model commit.
    /// PAV-014: encoding-valid key without an authorization binding.
    EncodingWithoutBinding,
    /// PAV-015: the embedded commitment belongs to another binding.
    CommitmentBindingMismatch,
    /// PAV-016: the record core differs from the verified material.
    RecordCoreMismatch,
    /// PAV-017: the verified object was reused for another record.
    VerifiedObjectCrossRecordReuse,
    /// PAV-018: the commit names a different stream/seq/head.
    CommitTargetMismatch,
    /// PAV-019: a legacy truncated commitment reached a new protected commit.
    LegacyCommitmentAtProtectedCommit,
    /// PAV-020: the append identity does not match the binding.
    AppendIdentityBindingMismatch,
    // PAV-021..025: commit/witness/admission facts and recovery.
    /// PAV-021: a commit fact was presented as a witness.
    CommitFactMasqueradesWitness,
    /// PAV-022: a witness was presented as an admission.
    WitnessMasqueradesAdmission,
    /// PAV-023: a protected commit used the general entry without full binding.
    GeneralEntryProtectedCommitRejected,
    /// PAV-024: a staged record cannot become a fact without full validation.
    StagedRecordWithoutFullValidation,
    /// PAV-025: replay requires the original committed identity, not re-issue.
    ReplayWithoutCommittedIdentity,
    // PAV-026..028: durable prototype / authority source.
    /// PAV-026: a durable prototype contract cannot claim a backend.
    DurableContractMasqueradesBackend,
    /// PAV-027: a production authority root was requested in the model.
    ProductionAuthorityRootRequested,
    /// PAV-028: cross-process authority remains unsupported.
    CrossProcessAuthorityUnsupported,
    // PAV-029..030: frozen governance / release readiness.
    /// PAV-029: frozen vocabulary or registry was touched.
    FrozenGovernanceTamper,
    /// PAV-030: the release gate was reported open without evidence.
    ReleaseGateIncorrectlyOpened,
}

impl ProtectedAppendValidationError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ArbitraryReferencePermitRejected => "PAV-001",
            Self::TestOnlyPermitCannotElevate => "PAV-002",
            Self::PermitLiteralConstructionRefused => "PAV-003",
            Self::UnrecognizedPermitIssuer => "PAV-004",
            Self::PermitProvenanceMissing => "PAV-005",
            Self::PermitProvenanceConflated => "PAV-006",
            Self::PermitOperationBindingMissing => "PAV-007",
            Self::PermitCategoryMismatch => "PAV-008",
            Self::ForeignOperationPermit => "PAV-009",
            Self::ForeignStreamPermit => "PAV-010",
            Self::ForeignProofPermit => "PAV-011",
            Self::ForeignRunEpochPermit => "PAV-012",
            Self::StaleRevisionPermitReplay => "PAV-013",
            Self::EncodingWithoutBinding => "PAV-014",
            Self::CommitmentBindingMismatch => "PAV-015",
            Self::RecordCoreMismatch => "PAV-016",
            Self::VerifiedObjectCrossRecordReuse => "PAV-017",
            Self::CommitTargetMismatch => "PAV-018",
            Self::LegacyCommitmentAtProtectedCommit => "PAV-019",
            Self::AppendIdentityBindingMismatch => "PAV-020",
            Self::CommitFactMasqueradesWitness => "PAV-021",
            Self::WitnessMasqueradesAdmission => "PAV-022",
            Self::GeneralEntryProtectedCommitRejected => "PAV-023",
            Self::StagedRecordWithoutFullValidation => "PAV-024",
            Self::ReplayWithoutCommittedIdentity => "PAV-025",
            Self::DurableContractMasqueradesBackend => "PAV-026",
            Self::ProductionAuthorityRootRequested => "PAV-027",
            Self::CrossProcessAuthorityUnsupported => "PAV-028",
            Self::FrozenGovernanceTamper => "PAV-029",
            Self::ReleaseGateIncorrectlyOpened => "PAV-030",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::ArbitraryReferencePermitRejected => "arbitrary_reference_permit_rejected",
            Self::TestOnlyPermitCannotElevate => "test_only_permit_cannot_elevate",
            Self::PermitLiteralConstructionRefused => "permit_literal_construction_refused",
            Self::UnrecognizedPermitIssuer => "unrecognized_permit_issuer",
            Self::PermitProvenanceMissing => "permit_provenance_missing",
            Self::PermitProvenanceConflated => "permit_provenance_conflated",
            Self::PermitOperationBindingMissing => "permit_operation_binding_missing",
            Self::PermitCategoryMismatch => "permit_category_mismatch",
            Self::ForeignOperationPermit => "foreign_operation_permit",
            Self::ForeignStreamPermit => "foreign_stream_permit",
            Self::ForeignProofPermit => "foreign_proof_permit",
            Self::ForeignRunEpochPermit => "foreign_run_epoch_permit",
            Self::StaleRevisionPermitReplay => "stale_revision_permit_replay",
            Self::EncodingWithoutBinding => "encoding_without_binding",
            Self::CommitmentBindingMismatch => "commitment_binding_mismatch",
            Self::RecordCoreMismatch => "record_core_mismatch",
            Self::VerifiedObjectCrossRecordReuse => "verified_object_cross_record_reuse",
            Self::CommitTargetMismatch => "commit_target_mismatch",
            Self::LegacyCommitmentAtProtectedCommit => "legacy_commitment_at_protected_commit",
            Self::AppendIdentityBindingMismatch => "append_identity_binding_mismatch",
            Self::CommitFactMasqueradesWitness => "commit_fact_masquerades_witness",
            Self::WitnessMasqueradesAdmission => "witness_masquerades_admission",
            Self::GeneralEntryProtectedCommitRejected => "general_entry_protected_commit_rejected",
            Self::StagedRecordWithoutFullValidation => "staged_record_without_full_validation",
            Self::ReplayWithoutCommittedIdentity => "replay_without_committed_identity",
            Self::DurableContractMasqueradesBackend => "durable_contract_masquerades_backend",
            Self::ProductionAuthorityRootRequested => "production_authority_root_requested",
            Self::CrossProcessAuthorityUnsupported => "cross_process_authority_unsupported",
            Self::FrozenGovernanceTamper => "frozen_governance_tamper",
            Self::ReleaseGateIncorrectlyOpened => "release_gate_incorrectly_opened",
        }
    }
}

impl fmt::Display for ProtectedAppendValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for ProtectedAppendValidationError {}
