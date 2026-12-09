//! P28 vocabulary and matrix stability tests (PAV-001..030,
//! P28-F01..F28, P28-T01..T20).

use af_audit_runtime::p28_matrix::{p28_fault_matrix, p28_threat_matrix};
use af_audit_runtime::pav::ProtectedAppendValidationError;

#[test]
fn pav_vocabulary_covers_thirty_stable_codes() {
    let first = ProtectedAppendValidationError::ArbitraryReferencePermitRejected;
    let last = ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened;
    assert_eq!(first.code(), "PAV-001");
    assert_eq!(last.code(), "PAV-030");
    let all = [
        ProtectedAppendValidationError::ArbitraryReferencePermitRejected,
        ProtectedAppendValidationError::TestOnlyPermitCannotElevate,
        ProtectedAppendValidationError::PermitLiteralConstructionRefused,
        ProtectedAppendValidationError::UnrecognizedPermitIssuer,
        ProtectedAppendValidationError::PermitProvenanceMissing,
        ProtectedAppendValidationError::PermitProvenanceConflated,
        ProtectedAppendValidationError::PermitOperationBindingMissing,
        ProtectedAppendValidationError::PermitCategoryMismatch,
        ProtectedAppendValidationError::ForeignOperationPermit,
        ProtectedAppendValidationError::ForeignStreamPermit,
        ProtectedAppendValidationError::ForeignProofPermit,
        ProtectedAppendValidationError::ForeignRunEpochPermit,
        ProtectedAppendValidationError::StaleRevisionPermitReplay,
        ProtectedAppendValidationError::EncodingWithoutBinding,
        ProtectedAppendValidationError::CommitmentBindingMismatch,
        ProtectedAppendValidationError::RecordCoreMismatch,
        ProtectedAppendValidationError::VerifiedObjectCrossRecordReuse,
        ProtectedAppendValidationError::CommitTargetMismatch,
        ProtectedAppendValidationError::LegacyCommitmentAtProtectedCommit,
        ProtectedAppendValidationError::AppendIdentityBindingMismatch,
        ProtectedAppendValidationError::CommitFactMasqueradesWitness,
        ProtectedAppendValidationError::WitnessMasqueradesAdmission,
        ProtectedAppendValidationError::GeneralEntryProtectedCommitRejected,
        ProtectedAppendValidationError::StagedRecordWithoutFullValidation,
        ProtectedAppendValidationError::ReplayWithoutCommittedIdentity,
        ProtectedAppendValidationError::DurableContractMasqueradesBackend,
        ProtectedAppendValidationError::ProductionAuthorityRootRequested,
        ProtectedAppendValidationError::CrossProcessAuthorityUnsupported,
        ProtectedAppendValidationError::FrozenGovernanceTamper,
        ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened,
    ];
    let codes: std::collections::BTreeSet<&str> = all
        .iter()
        .map(ProtectedAppendValidationError::code)
        .collect();
    assert_eq!(codes.len(), 30);
    for index in 1..=30u8 {
        assert!(codes.contains(format!("PAV-{index:03}").as_str()));
    }
    // Kinds are stable snake-case tokens.
    assert_eq!(
        ProtectedAppendValidationError::ForeignStreamPermit.kind(),
        "foreign_stream_permit"
    );
}

#[test]
fn fault_matrix_has_28_fully_attributed_rows() {
    let faults = p28_fault_matrix();
    assert_eq!(faults.len(), 28);
    let ids: std::collections::BTreeSet<&str> = faults.iter().map(|row| row.fault_id).collect();
    assert_eq!(ids.len(), 28);
    for row in &faults {
        assert!(row.expected_diagnostic.starts_with("PAV-"));
        // All 13 attributes populated.
        assert!(!row.preconditions.is_empty());
        assert!(!row.operation_category.is_empty());
        assert!(!row.authority_source.is_empty());
        assert!(!row.permit_provenance.is_empty());
        assert!(!row.record_identity.is_empty());
        assert!(!row.commit_boundary.is_empty());
        assert!(!row.forbidden_transition.is_empty());
        assert!(!row.state_mutation_expectation.is_empty());
        assert!(!row.test_reference.is_empty());
        assert!(!row.oracle_reference.is_empty());
        assert!(!row.residual_risk.is_empty());
    }
}

#[test]
fn threat_matrix_has_20_model_verified_rows() {
    let threats = p28_threat_matrix();
    assert_eq!(threats.len(), 20);
    let ids: std::collections::BTreeSet<&str> = threats.iter().map(|row| row.threat_id).collect();
    assert_eq!(ids.len(), 20);
    assert!(
        threats
            .iter()
            .all(|row| row.evidence_level == "MODEL_VERIFIED")
    );
    // T20 keeps the in-process execution boundary honest.
    assert!(threats.iter().any(|row| {
        row.residual_risk
            .contains("not defensible inside one process")
    }));
}

#[test]
fn historical_matrices_remain_unchanged() {
    assert_eq!(af_audit_runtime::p27_matrix::p27_fault_matrix().len(), 24);
    assert_eq!(af_audit_runtime::p27_matrix::p27_threat_matrix().len(), 18);
    assert_eq!(af_audit_runtime::p26_matrix::p26_fault_matrix().len(), 24);
}
