//! Recorder write-path gates (P21 mandatory-admission migration).
//!
//! Every protected-action entry now requires a sealed admission permit
//! bound to the same action; the legacy free-form entry is gone.

mod common;

use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::recorder::{
    AuditRecorder, CrashPoint, PolicyGateDecision, PreActionRequest, ProjectionOutcome,
    RecorderWritePath,
};
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use common::AdmissionFixture;

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", "recorder", "retain-standard").unwrap()
}

/// P32: protected pre-action commits run through a single aggregate owner.
fn fresh_state() -> ProtectedAppendState {
    ProtectedAppendState::new(
        AuditStream::new(key()),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    )
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &hex).unwrap()
}

fn permit_for(action: &str) -> af_audit_runtime::admission::ActionAdmissionPermit {
    let mut fixture = AdmissionFixture::new(action);
    fixture.issue_permit()
}

#[test]
fn write_path_vocabulary_is_stable() {
    assert_eq!(
        RecorderWritePath::PrimaryEvidenceSufficient.as_str(),
        "primary_evidence_sufficient"
    );
    assert_eq!(
        RecorderWritePath::PreActionDurable.as_str(),
        "pre_action_durable"
    );
}

#[test]
fn primary_evidence_projection_appends_and_can_repair() {
    let mut recorder = AuditRecorder::new();
    let mut stream = AuditStream::new(key());
    let outcome = recorder
        .record_projection(
            &mut stream,
            None,
            "writer",
            "grant-issuance",
            "idem-1",
            vec![reference("g1")],
        )
        .unwrap();
    match outcome {
        ProjectionOutcome::Projected { seq } => assert_eq!(seq, 1),
        ProjectionOutcome::RepairNeeded { .. } => panic!("available recorder must project"),
    }

    recorder.take_offline();
    let head = stream.head();
    let outcome = recorder
        .record_projection(
            &mut stream,
            head.as_ref(),
            "writer",
            "grant-issuance",
            "idem-2",
            vec![reference("g2")],
        )
        .unwrap();
    match outcome {
        ProjectionOutcome::RepairNeeded { idempotency_key } => {
            assert_eq!(idempotency_key, "idem-2");
        }
        ProjectionOutcome::Projected { .. } => panic!("offline recorder cannot project"),
    }
    assert_eq!(
        stream.len(),
        1,
        "primary evidence is not modified by outage"
    );
}

#[test]
fn projection_without_evidence_is_refused() {
    let mut recorder = AuditRecorder::new();
    let mut stream = AuditStream::new(key());
    let error = recorder
        .record_projection(&mut stream, None, "w", "n", "k", vec![])
        .unwrap_err();
    assert_eq!(error.code(), "AUV-002");
}

#[test]
fn pre_action_durable_commits_before_the_action() {
    let mut recorder = AuditRecorder::new();
    let mut state = fresh_state();
    let permit = permit_for("recovery-capsule-access");
    let outcome = recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: None,
                writer_identity: "break-glass",
                protected_action: "recovery-capsule-access",
                idempotency_key: "pa-1",
                policy: PolicyGateDecision::Permit,
                evidence_refs: vec![reference("g1")],
                crash: CrashPoint::AfterAck,
            },
            &permit,
        )
        .unwrap();
    match outcome {
        af_audit_runtime::recorder::ProtectedActionOutcome::ActionStarted { seq } => {
            assert_eq!(seq, 1);
        }
        af_audit_runtime::recorder::ProtectedActionOutcome::CommitLostAck { .. } => {
            panic!("expected action start");
        }
    }
    assert_eq!(recorder.protected_action_count(), 1);
    assert_eq!(recorder.durable_witness().len(), 1);
}

#[test]
fn permit_bound_to_another_action_is_rejected() {
    let mut recorder = AuditRecorder::new();
    let mut state = fresh_state();
    let permit = permit_for("some-other-action");
    let error = recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: None,
                writer_identity: "break-glass",
                protected_action: "privileged-export",
                idempotency_key: "pa-0",
                policy: PolicyGateDecision::Permit,
                evidence_refs: vec![reference("g1")],
                crash: CrashPoint::AfterAck,
            },
            &permit,
        )
        .unwrap_err();
    assert_eq!(error.code(), "AUV-012");
    assert_eq!(recorder.protected_action_count(), 0);
}

#[test]
fn recorder_unavailable_fails_closed_with_zero_actions() {
    let mut recorder = AuditRecorder::new();
    recorder.take_offline();
    let mut state = fresh_state();
    let permit = permit_for("privileged-export");
    let error = recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: None,
                writer_identity: "break-glass",
                protected_action: "privileged-export",
                idempotency_key: "pa-2",
                policy: PolicyGateDecision::Permit,
                evidence_refs: vec![reference("g1")],
                crash: CrashPoint::AfterAck,
            },
            &permit,
        )
        .unwrap_err();
    assert_eq!(error.code(), "AUV-011");
    assert_eq!(recorder.protected_action_count(), 0);
    assert!(state.stream().is_empty());
}

#[test]
fn policy_denial_is_distinct_from_unavailability() {
    let mut recorder = AuditRecorder::new();
    let mut state = fresh_state();
    let permit = permit_for("debugger-access");
    let error = recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: None,
                writer_identity: "break-glass",
                protected_action: "debugger-access",
                idempotency_key: "pa-3",
                policy: PolicyGateDecision::Deny,
                evidence_refs: vec![reference("g1")],
                crash: CrashPoint::AfterAck,
            },
            &permit,
        )
        .unwrap_err();
    assert_eq!(error.code(), "AUV-012");
    assert_eq!(recorder.protected_action_count(), 0);
}

#[test]
fn crash_before_commit_blocks_the_action() {
    let mut recorder = AuditRecorder::new();
    let mut state = fresh_state();
    let permit = permit_for("break-glass");
    let error = recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: None,
                writer_identity: "break-glass",
                protected_action: "break-glass",
                idempotency_key: "pa-4",
                policy: PolicyGateDecision::Permit,
                evidence_refs: vec![reference("g1")],
                crash: CrashPoint::BeforeCommit,
            },
            &permit,
        )
        .unwrap_err();
    assert_eq!(error.code(), "AUV-011");
    assert_eq!(recorder.protected_action_count(), 0);
    assert!(state.stream().is_empty());
}

#[test]
fn commit_ack_loss_redelivers_idempotently_without_double_action() {
    let mut recorder = AuditRecorder::new();
    let mut state = fresh_state();
    let permit = permit_for("break-glass");
    let first = recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: None,
                writer_identity: "break-glass",
                protected_action: "break-glass",
                idempotency_key: "pa-5",
                policy: PolicyGateDecision::Permit,
                evidence_refs: vec![reference("g1")],
                crash: CrashPoint::AfterCommitBeforeAck,
            },
            &permit,
        )
        .unwrap();
    let seq = match first {
        af_audit_runtime::recorder::ProtectedActionOutcome::CommitLostAck { seq } => seq,
        af_audit_runtime::recorder::ProtectedActionOutcome::ActionStarted { .. } => {
            panic!("expected lost-ack outcome")
        }
    };
    assert_eq!(
        recorder.protected_action_count(),
        0,
        "action never confirmed"
    );

    let head = state.stream().head().unwrap();
    let redelivered = recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: Some(&head),
                writer_identity: "break-glass",
                protected_action: "break-glass",
                idempotency_key: "pa-5",
                policy: PolicyGateDecision::Permit,
                evidence_refs: vec![reference("g1")],
                crash: CrashPoint::AfterAck,
            },
            &permit,
        )
        .unwrap();
    match redelivered {
        af_audit_runtime::recorder::ProtectedActionOutcome::ActionStarted { seq: again } => {
            assert_eq!(again, seq);
        }
        af_audit_runtime::recorder::ProtectedActionOutcome::CommitLostAck { .. } => {
            panic!("expected single action start")
        }
    }
    assert_eq!(
        state.stream().len(),
        1,
        "redelivery must not create a second record"
    );
    assert_eq!(recorder.protected_action_count(), 1);
}
