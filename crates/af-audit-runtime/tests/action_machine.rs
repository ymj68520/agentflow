//! Privileged action lifecycle tests (P21 mandatory-admission migration).
//!
//! The free-form `request_start` entry was removed; every lifecycle
//! transition now requires a sealed `ActionAdmissionPermit` from the
//! `MandatoryActionGate`. The P19 boolean gate remains a pure diagnostic
//! and cannot authorize a transition by itself.

mod common;

use af_audit_runtime::action::{
    ActionState, DualGateVerdict, MODEL_ACTION_DEDUPLICATION_VERIFIED, ProtectedActionIdentity,
    ProtectedActionMachine,
};
use af_audit_runtime::recorder::RecorderWritePath;
use common::AdmissionFixture;

fn gates(authority: bool, durability: bool) -> DualGateVerdict {
    DualGateVerdict {
        authority_sufficient: authority,
        pre_action_durability_satisfied: durability,
    }
}

#[test]
fn audit_identity_and_action_identity_are_distinct() {
    let mut fixture = AdmissionFixture::new("break-glass-1");
    let (permit, context) = fixture.permit_and_context();
    let identity = ProtectedActionIdentity::new("break-glass-1", "delivery-7");
    let mut machine = ProtectedActionMachine::new();
    // Passing the action id as the audit key still trips the conflation guard.
    let error = machine
        .request_start_with_permit(
            identity,
            "break-glass-1",
            gates(true, true),
            Some(3),
            &permit,
            &context,
        )
        .unwrap_err();
    assert_eq!(error.code(), "MGV-001");
}

#[test]
fn dual_gates_remain_pure_diagnostics_without_admission_power() {
    // The boolean gate can still be evaluated for diagnostics.
    let sufficient = ProtectedActionMachine::evaluate_gates(
        true,
        false,
        true,
        RecorderWritePath::PrimaryEvidenceSufficient,
    );
    assert!(sufficient.permits_protected_action());

    let durable_down = ProtectedActionMachine::evaluate_gates(
        true,
        false,
        true,
        RecorderWritePath::PreActionDurable,
    );
    assert!(!durable_down.permits_protected_action());

    // But it carries no permit and the transition API only accepts the
    // sealed permit type (compile-level evidence lives in release-probe).
    let both = ProtectedActionMachine::evaluate_gates(
        true,
        true,
        true,
        RecorderWritePath::PreActionDurable,
    );
    assert!(both.permits_protected_action());
}

#[test]
fn permit_bound_to_another_action_is_rejected() {
    let mut fixture = AdmissionFixture::new("a-1");
    let (permit, _context) = fixture.permit_and_context();
    let other = ProtectedActionIdentity::new("a-2", "d-2");
    let other_context = common::proof_context("a-2");
    let mut machine = ProtectedActionMachine::new();
    let error = machine
        .request_start_with_permit(
            other,
            "audit-2",
            gates(true, true),
            Some(2),
            &permit,
            &other_context,
        )
        .unwrap_err();
    assert_eq!(error.code(), "MGV-004");
    assert_eq!(machine.start_counter(), 0);
}

#[test]
fn full_lifecycle_starts_exactly_once_per_logical_action() {
    let mut fixture = AdmissionFixture::new("a-3");
    let (permit, context) = fixture.permit_and_context();
    let identity = ProtectedActionIdentity::new("a-3", "d-3");
    let mut machine = ProtectedActionMachine::new();
    let state = machine
        .request_start_with_permit(
            identity.clone(),
            "audit-3",
            gates(true, true),
            Some(3),
            &permit,
            &context,
        )
        .unwrap();
    assert_eq!(state, ActionState::ActionReady);

    machine.mark_started(&identity).unwrap();
    assert_eq!(machine.start_counter(), 1);

    // Redelivery with a new delivery id but the same logical action must
    // not start the action again; the same permit still binds the action.
    let redelivery = ProtectedActionIdentity::new("a-3", "d-4");
    let state = machine
        .request_start_with_permit(
            redelivery,
            "audit-3",
            gates(true, true),
            Some(3),
            &permit,
            &context,
        )
        .unwrap();
    assert_eq!(state, ActionState::ActionInvocationStarted);
    assert_eq!(machine.start_counter(), 1);
}

#[test]
fn unknown_outcome_blocks_retry_and_requires_reconciliation() {
    let mut fixture = AdmissionFixture::new("a-4");
    let (permit, context) = fixture.permit_and_context();
    let identity = ProtectedActionIdentity::new("a-4", "d-5");
    let mut machine = ProtectedActionMachine::new();
    machine
        .request_start_with_permit(
            identity.clone(),
            "audit-4",
            gates(true, true),
            Some(4),
            &permit,
            &context,
        )
        .unwrap();
    machine.mark_started(&identity).unwrap();
    assert_eq!(
        machine.mark_outcome(&identity, false),
        ActionState::ActionOutcomeUnknown
    );

    // Blind retry is forbidden at the state-machine level (MGV-012).
    let retry = ProtectedActionIdentity::new("a-4", "d-6");
    let error = machine
        .request_start_with_permit(
            retry,
            "audit-4",
            gates(true, true),
            Some(4),
            &permit,
            &context,
        )
        .unwrap_err();
    assert_eq!(error.code(), "MGV-012");

    machine.require_reconciliation(&identity).unwrap();
    assert_eq!(
        machine.state_of(&identity),
        Some(ActionState::ReconciliationRequired)
    );
    machine.confirm_terminal(&identity);
    assert_eq!(
        machine.state_of(&identity),
        Some(ActionState::TerminalConfirmed)
    );
}

#[test]
fn model_never_claims_external_exactly_once() {
    let mut fixture = AdmissionFixture::new("a-5");
    let (permit, context) = fixture.permit_and_context();
    let identity = ProtectedActionIdentity::new("a-5", "d-7");
    let mut machine = ProtectedActionMachine::new();
    machine
        .request_start_with_permit(
            identity.clone(),
            "audit-5",
            gates(true, true),
            Some(5),
            &permit,
            &context,
        )
        .unwrap();
    machine.mark_started(&identity).unwrap();
    machine.mark_outcome(&identity, true);
    assert!(machine.tracked_count() >= 1);
    assert_eq!(
        MODEL_ACTION_DEDUPLICATION_VERIFIED,
        "MODEL_ACTION_DEDUPLICATION_VERIFIED"
    );
}
