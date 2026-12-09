//! P25 durable prototype admission contract tests. No storage backend
//! is implemented; the suite validates the contract structure, honest
//! partial verdict and overclaim rejection (INV-P25-05).

use af_audit_runtime::durable_prototype::{
    LocalDurablePrototypeAdmissionCandidate, PrototypeAdmissionVerdict,
    evaluate_prototype_admission, minimum_durable_state_candidates, reject_durable_overclaim,
    transaction_contract_answers,
};

#[test]
fn minimum_durable_state_covers_twenty_fields() {
    let rows = minimum_durable_state_candidates();
    assert_eq!(rows.len(), 20);
    let names: std::collections::BTreeSet<&str> = rows.iter().map(|row| row.field).collect();
    assert_eq!(names.len(), 20);
    assert!(
        rows.iter()
            .any(|row| row.field == "store_authority_provenance")
    );
    assert!(rows.iter().any(|row| !row.blocker.is_empty()));
}

#[test]
fn fifteen_contract_questions_are_answered() {
    let answers = transaction_contract_answers();
    assert_eq!(answers.len(), 15);
    for index in 1..=15u8 {
        assert!(answers.iter().any(|row| row.question == index));
    }
    assert!(answers.iter().all(|row| !row.answer.is_empty()));
}

#[test]
fn admission_verdict_is_honest_partial_not_approved() {
    let verdict = evaluate_prototype_admission();
    // Durable machine sources are missing, so an approval is unreachable.
    assert_eq!(verdict, PrototypeAdmissionVerdict::PrototypeContractPartial);
    assert_ne!(
        verdict.as_str(),
        "DURABLE_BACKEND_APPROVED",
        "production verdicts must be structurally unreachable"
    );
    let all = [
        PrototypeAdmissionVerdict::PrototypeContractReadyForReview,
        PrototypeAdmissionVerdict::PrototypeContractPartial,
        PrototypeAdmissionVerdict::PrototypeBlocked,
    ];
    let tokens: std::collections::BTreeSet<&str> =
        all.iter().map(|verdict| verdict.as_str()).collect();
    assert_eq!(tokens.len(), 3);
}

#[test]
fn candidate_is_contract_only_without_backend_implementation() {
    let candidate = LocalDurablePrototypeAdmissionCandidate::constrained_candidate();
    assert!(
        candidate
            .storage_backend_candidate
            .contains("not implemented")
    );
    assert!(!candidate.external_dependency_required);
    assert!(
        candidate
            .forbidden_production_uses
            .contains(&"production durability claim")
    );
    assert!(
        candidate.atomic_commit_requirement.contains("fsync")
            || candidate.sync_fsync_requirement.contains("fsync")
    );
    assert!(candidate.crash_restart_scope.contains("process restart"));
}

#[test]
fn durable_overclaim_is_rejected_with_ftv020() {
    assert!(reject_durable_overclaim(false).is_ok());
    let error = reject_durable_overclaim(true).unwrap_err();
    assert_eq!(error.code(), "FTV-020");
}
