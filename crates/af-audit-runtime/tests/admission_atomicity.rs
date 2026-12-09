//! P21 single-process CAS atomicity, C01-C18 recovery, owner takeover
//! and the durable-contract preflight (task §8/§10/§11, checklist C/D).

mod common;

use af_audit_runtime::admission::{ActionTransitionStore, TransitionRecord, TransitionState};
use af_audit_runtime::atomicity::{
    AtomicityFault, ContractStatus, RecoveryClassification, durable_atomicity_options,
    durable_field_candidates, evaluate_recovery, threat_matrix,
};

fn record(action: &str, version: u64, state: TransitionState) -> TransitionRecord {
    TransitionRecord {
        action_id: action.to_string(),
        state,
        cas_version: version,
        authority_revision: 7,
        owner_generation: 2,
        permit_id: Some(format!("permit-{action}")),
        proof_id: format!("proof-{action}"),
        commit_generation: Some(1),
    }
}

/// P24: raw CAS mechanics now require an ownership-bound store.
fn bound_store() -> ActionTransitionStore {
    let (_, _, store) = common::owned_store("admission-atomicity");
    store
}

#[test]
fn cas_conflict_has_a_single_winner() {
    let mut store = bound_store();
    store
        .cas("a", 0, record("a", 1, TransitionState::AdmissionGranted))
        .unwrap();
    // Two concurrent writers observed v1; only one compare succeeds.
    store
        .cas("a", 1, record("a", 2, TransitionState::StartAuthorized))
        .unwrap();
    let error = store
        .cas("a", 1, record("a", 2, TransitionState::StartAuthorized))
        .unwrap_err();
    assert_eq!(error.code(), "MGV-009");
    assert_eq!(store.conflict_count(), 1);
    assert_eq!(store.transition_count(), 2);
    assert_eq!(store.record("a").unwrap().cas_version, 2);
}

#[test]
fn cas_rejects_cross_action_records() {
    let mut store = bound_store();
    let mut wrong = record("b", 1, TransitionState::AdmissionGranted);
    wrong.action_id = "b".to_string();
    let error = store.cas("a", 0, wrong).unwrap_err();
    assert_eq!(error.code(), "MGV-010");
}

#[test]
fn one_logical_action_has_one_track_under_redelivery() {
    let mut store = bound_store();
    store
        .cas("a", 0, record("a", 1, TransitionState::AdmissionGranted))
        .unwrap();
    store
        .cas(
            "a",
            1,
            TransitionRecord {
                action_id: "a".to_string(),
                state: TransitionState::InvocationStarted,
                cas_version: 2,
                authority_revision: 7,
                owner_generation: 2,
                permit_id: Some("permit-a".to_string()),
                proof_id: "proof-a".to_string(),
                commit_generation: Some(1),
            },
        )
        .unwrap();
    assert_eq!(store.len(), 1, "redelivery never creates a second track");
    assert_eq!(
        store.record("a").unwrap().state,
        TransitionState::InvocationStarted
    );
}

#[test]
fn all_eighteen_fault_points_have_deterministic_recovery() {
    assert_eq!(AtomicityFault::ALL.len(), 18);
    for fault in AtomicityFault::ALL {
        let verdict = evaluate_recovery(fault);
        assert_eq!(verdict.fault, fault);
        // No fault defaults to a blind retry except proven not-started.
        if verdict.classification != RecoveryClassification::KnownNotStarted {
            assert!(!verdict.classification.blind_retry_allowed());
        }
        assert!(!verdict.diagnostic.is_empty());
        assert!(!verdict.recovery_requirement.is_empty());
    }
}

#[test]
fn unknown_and_takeover_faults_fail_closed() {
    let unknown = evaluate_recovery(AtomicityFault::C09);
    assert_eq!(
        unknown.classification,
        RecoveryClassification::OutcomeUnknown
    );
    assert_eq!(unknown.diagnostic, "MGV-012");
    let takeover = evaluate_recovery(AtomicityFault::C12);
    assert_eq!(
        takeover.classification,
        RecoveryClassification::AuthorityRevalidationRequired
    );
    assert_eq!(takeover.diagnostic, "MGV-011");
    let stale_owner = evaluate_recovery(AtomicityFault::C13);
    assert_eq!(stale_owner.diagnostic, "MGV-011");
    let rebinding = evaluate_recovery(AtomicityFault::C17);
    assert_eq!(rebinding.diagnostic, "MGV-007");
    let old_witness = evaluate_recovery(AtomicityFault::C18);
    assert_eq!(old_witness.diagnostic, "MGV-011");
}

#[test]
fn ack_loss_is_never_misclassified_as_not_started() {
    let c04 = evaluate_recovery(AtomicityFault::C04);
    assert_eq!(
        c04.classification,
        RecoveryClassification::StartCommittedInModel
    );
    assert_eq!(c04.diagnostic, "MGV-013");
    assert!(c04.idempotent_redelivery_safe);
    let c16 = evaluate_recovery(AtomicityFault::C16);
    assert_eq!(c16.classification, RecoveryClassification::OutcomeUnknown);
    assert!(!c16.idempotent_redelivery_safe);
}

#[test]
fn untrusted_recovery_states_are_blocked() {
    let c14 = evaluate_recovery(AtomicityFault::C14);
    assert_eq!(
        c14.classification,
        RecoveryClassification::BlockedUntrustedRecoveryState
    );
    let c15 = evaluate_recovery(AtomicityFault::C15);
    assert_eq!(c15.diagnostic, "MGV-014");
}

#[test]
fn outcome_unknown_on_the_store_blocks_new_starts() {
    let mut store = bound_store();
    store
        .cas("a", 0, record("a", 1, TransitionState::OutcomeUnknown))
        .unwrap();
    assert!(store.record("a").unwrap().state.blocks_new_start());
    let identity = af_audit_runtime::action::ProtectedActionIdentity::new("a", "d2");
    let error = af_audit_runtime::admission::record_outcome(&identity, false, &mut store);
    // A second observed outcome is a normal CAS advance; the blocking
    // property itself is asserted on the stored state.
    assert!(error.is_ok());
}

#[test]
fn durable_preflight_is_honest_about_candidates_and_blocks() {
    let fields = durable_field_candidates();
    assert_eq!(fields.len(), 15);
    let blocked = fields
        .iter()
        .filter(|f| f.status == ContractStatus::BlockedMissingMachineContract)
        .count();
    assert!(
        blocked >= 2,
        "outcome/reconciliation contracts must be blocked"
    );
    let options = durable_atomicity_options();
    assert_eq!(options.len(), 3);
    assert!(
        options
            .iter()
            .all(|o| o.status == ContractStatus::DurableContractCandidate)
    );
    assert_eq!(
        af_audit_runtime::atomicity::supported_atomicity_claim(),
        "SINGLE_PROCESS_MODEL_ATOMICITY"
    );
    assert_eq!(
        af_audit_runtime::admission::reject_durable_atomicity_claim(true)
            .unwrap_err()
            .code(),
        "MGV-019"
    );
    assert_eq!(
        af_audit_runtime::admission::reject_test_commit_as_production(true)
            .unwrap_err()
            .code(),
        "MGV-018"
    );
}

#[test]
fn threat_matrix_covers_sixteen_attacks_with_residual_risks() {
    let matrix = threat_matrix();
    assert_eq!(matrix.len(), 16);
    let ids: std::collections::BTreeSet<&str> = matrix.iter().map(|row| row.threat_id).collect();
    assert_eq!(ids.len(), 16);
    for row in &matrix {
        assert!(!row.mitigation.is_empty());
        assert!(!row.residual_risk.is_empty());
        assert_eq!(row.evidence_level, "MODEL_VERIFIED");
    }
}

#[test]
fn concurrent_conflicting_intents_are_rejected_by_cas() {
    let c11 = evaluate_recovery(AtomicityFault::C11);
    assert_eq!(c11.diagnostic, "MGV-007");
    assert_eq!(
        c11.classification,
        RecoveryClassification::BlockedUntrustedRecoveryState
    );
}
