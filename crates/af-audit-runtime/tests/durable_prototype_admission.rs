//! P27 durable prototype admission review tests (spec §12): six-state
//! evidence labels, the fwq emergency_ro history as explicit environment
//! input, and an unchanged PARTIAL verdict. No backend is implemented.

use af_audit_runtime::durable_prototype::{
    PrototypeAdmissionVerdict, PrototypeApprovals, PrototypeEnvironmentEvidence,
    PrototypeEvidenceLabel, PrototypeFilesystemHistory, PrototypeMountState,
    evaluate_prototype_admission, reject_prototype_overclaim, review_durable_state_fields,
    review_prototype_admission, review_resource_constraints, review_transaction_contracts,
};

#[test]
fn six_evidence_labels_have_stable_tokens() {
    let labels = [
        PrototypeEvidenceLabel::ModelVerified,
        PrototypeEvidenceLabel::ContractDefined,
        PrototypeEvidenceLabel::MachineSourceMissing,
        PrototypeEvidenceLabel::ResourceApprovalMissing,
        PrototypeEvidenceLabel::EnvironmentEvidenceMissing,
        PrototypeEvidenceLabel::ProductionEvidenceBlocked,
    ];
    let tokens: std::collections::BTreeSet<&str> =
        labels.iter().map(|label| label.as_str()).collect();
    assert_eq!(tokens.len(), 6);
}

#[test]
fn twenty_fields_and_fifteen_contracts_keep_their_review_rows() {
    let fields = review_durable_state_fields();
    assert_eq!(fields.len(), 20);
    assert!(
        fields
            .iter()
            .any(|row| row.label == PrototypeEvidenceLabel::ModelVerified)
    );
    assert!(
        fields
            .iter()
            .any(|row| row.label == PrototypeEvidenceLabel::MachineSourceMissing)
    );
    let contracts = review_transaction_contracts();
    assert_eq!(contracts.len(), 15);
}

#[test]
fn default_environment_carries_the_emergency_ro_history() {
    // The current rw mount does not erase the P25 emergency_ro event.
    let environment = PrototypeEnvironmentEvidence::default();
    assert_eq!(environment.mount, PrototypeMountState::Writable);
    assert_eq!(
        environment.history,
        PrototypeFilesystemHistory::EmergencyRoObserved
    );
    let constraints = review_resource_constraints(environment);
    assert_eq!(constraints.len(), 12);
    assert!(
        constraints
            .iter()
            .any(|row| row.label == PrototypeEvidenceLabel::EnvironmentEvidenceMissing)
    );
}

#[test]
fn clean_history_without_approvals_stays_resource_blocked() {
    let environment = PrototypeEnvironmentEvidence {
        mount: PrototypeMountState::Writable,
        history: PrototypeFilesystemHistory::Clean,
        approvals: PrototypeApprovals::default(),
    };
    let constraints = review_resource_constraints(environment);
    assert!(
        constraints
            .iter()
            .any(|row| row.label == PrototypeEvidenceLabel::ResourceApprovalMissing)
    );
}

#[test]
fn review_verdict_stays_partial_and_never_approves() {
    let (verdict, rows) = review_prototype_admission(PrototypeEnvironmentEvidence::default());
    assert_eq!(verdict, PrototypeAdmissionVerdict::PrototypeContractPartial);
    assert!(rows.len() > 20);
    // The P25 evaluator is unchanged and also returns PARTIAL.
    assert_eq!(
        evaluate_prototype_admission(),
        PrototypeAdmissionVerdict::PrototypeContractPartial
    );
}

#[test]
fn durable_overclaim_is_rejected_with_tbv_027() {
    let error = reject_prototype_overclaim(true).unwrap_err();
    assert_eq!(error.code(), "TBV-027");
    reject_prototype_overclaim(false).unwrap();
}
