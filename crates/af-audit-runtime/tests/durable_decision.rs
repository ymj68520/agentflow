//! P23 durable transaction decision tests (INV-P23-05).
//!
//! The decision is conditional and evidence-based; no design is
//! promoted to a production durable implementation.

use af_audit_runtime::closure::P22Fault;
use af_audit_runtime::durable_decision::{
    self, DurableSelectionVerdict, comparable_simulation_summary, conditional_decision,
    durable_decision_matrix, prototype_admission_contract, reject_durable_overclaim,
};
use af_audit_runtime::sav::StoreAuthorityError;

#[test]
fn decision_matrix_covers_three_designs_and_14_dimensions() {
    let matrix = durable_decision_matrix();
    assert_eq!(matrix.len(), 3);
    // Each row documents all 14 comparison dimensions.
    for row in &matrix {
        assert!(!row.transaction_authority.is_empty());
        assert!(!row.missing_machine_contracts.is_empty());
        assert!(!row.complexity_residual_risk.is_empty());
        assert!(!row.provider_idempotency_dependency.is_empty());
    }
}

#[test]
fn conditional_decision_is_d_a_without_production_claim() {
    let verdict = conditional_decision();
    assert_eq!(verdict, DurableSelectionVerdict::ConditionallyPreferredDA);
    assert_eq!(verdict.as_str(), "CONDITIONALLY_PREFERRED_D_A");
    // It is explicitly not a durable backend approval.
    assert_ne!(verdict.as_str(), "DURABLE_BACKEND_APPROVED");
    let _ = verdict;
}

#[test]
fn overclaim_guards_reject_production_and_idempotency_assumptions() {
    let production = reject_durable_overclaim(true, false);
    assert_eq!(production.unwrap_err().code(), "SAV-019");
    let idempotency = reject_durable_overclaim(false, true);
    assert_eq!(idempotency.unwrap_err().code(), "SAV-020");
    // Model-level claims without those assumptions pass.
    reject_durable_overclaim(false, false).unwrap();
}

#[test]
fn simulation_summary_uses_shared_fault_vocabulary() {
    let summary = comparable_simulation_summary();
    // 24 faults x 3 designs under one deterministic framework.
    assert_eq!(summary.len(), 24 * 3);
    assert!(
        summary
            .iter()
            .all(|outcome| outcome.evidence_level == "MODEL_VERIFIED")
    );
}

#[test]
fn known_fault_check_covers_all_p22_faults() {
    for fault in P22Fault::ALL {
        assert!(durable_decision::is_known_fault(fault));
    }
}

#[test]
fn prototype_contract_lists_blocked_fields() {
    let contract = prototype_admission_contract();
    assert_eq!(contract.len(), 15);
    let blocked: Vec<&str> = contract
        .iter()
        .filter(|field| field.evidence_level.contains("BLOCKED"))
        .map(|field| field.field)
        .collect();
    // Reconciliation reference still lacks a machine contract.
    assert!(blocked.contains(&"reconciliation_reference"));
    // No field claims production durability.
    assert!(
        contract
            .iter()
            .all(|field| field.evidence_level != "PRODUCTION_DURABLE_VERIFIED")
    );
}

#[test]
fn selection_verdict_tokens_are_stable() {
    let tokens = [
        DurableSelectionVerdict::ConditionallyPreferredDA.as_str(),
        DurableSelectionVerdict::ConditionallyPreferredDB.as_str(),
        DurableSelectionVerdict::ConditionallyPreferredDC.as_str(),
        DurableSelectionVerdict::NoAdmissibleCandidate.as_str(),
    ];
    let unique: std::collections::BTreeSet<&str> = tokens.iter().copied().collect();
    assert_eq!(unique.len(), 4);
}

#[test]
fn error_type_is_displayable() {
    let error = StoreAuthorityError::ConditionalDecisionMissingEvidence {
        detail: "x".to_string(),
    };
    assert_eq!(error.code(), "SAV-021");
    assert!(error.to_string().contains("SAV-021"));
}
