//! P20 experiment C: dual-proof action start gate (checklist C, items 29-38).
//!
//! Every rejection path leaves the admitted count at zero and carries a
//! stable diagnostic. The pre-action-durable path requires both the
//! action-bound authority proof and a verified action-bound commit witness;
//! the primary-evidence path needs only the proof.

mod common;
use af_audit_runtime::action::{ActionState, ProtectedActionIdentity};
use af_audit_runtime::binding::{
    ActionBoundAuthorityProof, AuthorityProofContext, AuthorityProofIssuer, ProofUseRegistry,
};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::gate::{ActionStartGate, ActionStartRequest};
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::precommit::bound_record_core;
use af_audit_runtime::recorder::{PolicyGateDecision, RecorderWritePath};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::witness::{
    AuditCommitWitness, ExecutionEnvironment, TestCommitAuthority, WitnessBindingRequest,
    WitnessVerificationContext,
};

fn ref_hex(seed: &str) -> String {
    frame_hash("gate-ref", seed.as_bytes()).as_hex().to_string()
}

fn make_ref(seed: &str) -> PrimaryEvidenceRef {
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &ref_hex(seed)).unwrap()
}

fn intent(seed: &str) -> af_audit_runtime::integrity::DraftAuditDigest {
    frame_hash("gate-intent", seed.as_bytes())
}

struct Fixture {
    snapshot: AuthoritySnapshot,
    stream: AuditStream,
    authority: TestCommitAuthority,
    registry: ProofUseRegistry,
    proof: ActionBoundAuthorityProof,
    witness: AuditCommitWitness,
    proof_context: AuthorityProofContext,
    witness_context: WitnessVerificationContext,
}

fn fixture(action: &str) -> Fixture {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: ref_hex("g1"),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    let key = AuditStreamKey::new("boundary-g", "gate", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    // P27: protected records require a sealed append permit and must carry a
    // canonical commitment key to create a model commit fact.
    let binding = PreCommitActionBinding::new(
        action,
        intent(action),
        "run-h",
        1,
        "scope-1",
        "EXECUTE",
        "resource-1",
        "g1",
        7,
        "policy/p1",
        2,
        "append-g1",
    );
    let core = bound_record_core(
        &binding,
        "PRE_ACTION_DURABLE",
        "protected:gate",
        vec![make_ref("g1")],
    );
    common::protected_append(&mut stream, None, "writer-g", core);
    let mut authority = TestCommitAuthority::new();
    let receipt = common::commit_protected(
        &mut authority,
        &stream,
        &binding,
        "append-g1",
        "PRE_ACTION_DURABLE",
        "protected:gate",
        vec![make_ref("g1")],
        AuditSeq::first(),
    );
    let proof_context = AuthorityProofContext::new(
        "EffectGrant",
        "g1",
        "g1",
        7,
        "run-h",
        1,
        "scope-1",
        action,
        intent(action),
        "EXECUTE",
        "resource-1",
        2,
        "policy/p1",
        1,
    );
    let proof = AuthorityProofIssuer::new(&snapshot)
        .issue(&make_ref("g1"), &proof_context)
        .unwrap();
    let witness = authority
        .issue_test_witness(
            &receipt,
            &WitnessBindingRequest {
                action_id: action.to_string(),
                exact_intent_digest: intent(action),
                authority_proof_reference: proof.proof_id().to_string(),
                authority_revision: 7,
                run_id: "run-h".to_string(),
                execution_epoch: 1,
            },
        )
        .unwrap();
    let witness_context = WitnessVerificationContext {
        action_id: action.to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        exact_intent_digest: intent(action),
        expected_authority_revision: 7,
        environment: ExecutionEnvironment::Test,
    };
    Fixture {
        snapshot,
        stream,
        authority,
        registry: ProofUseRegistry::new(),
        proof,
        witness,
        proof_context,
        witness_context,
    }
}

fn request<'a>(
    fixture: &'a mut Fixture,
    identity: &'a ProtectedActionIdentity,
    write_path: RecorderWritePath,
) -> ActionStartRequest<'a> {
    ActionStartRequest {
        identity,
        write_path,
        policy: PolicyGateDecision::Permit,
        recorder_available: true,
        proof: Some(&fixture.proof),
        witness: Some(&fixture.witness),
        proof_context: &fixture.proof_context,
        snapshot: &fixture.snapshot,
        witness_context: &fixture.witness_context,
        commit_authority: &fixture.authority,
        stream: &fixture.stream,
        current_action_state: None,
        prior_intent_digest: None,
        registry: &mut fixture.registry,
    }
}

#[test]
fn c29_missing_proof_keeps_counter_zero() {
    let mut fixture = fixture("action-1");
    let identity = ProtectedActionIdentity::new("action-1", "delivery-1");
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.proof = None;
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "PBV-001");
    assert_eq!(gate.admitted_count(), 0);
    assert_eq!(gate.rejected_count(), 1);
}

#[test]
fn c30_missing_witness_keeps_counter_zero() {
    let mut fixture = fixture("action-2");
    let identity = ProtectedActionIdentity::new("action-2", "delivery-1");
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.witness = None;
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "PBV-008");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn c31_policy_denied_keeps_counter_zero() {
    let mut fixture = fixture("action-3");
    let identity = ProtectedActionIdentity::new("action-3", "delivery-1");
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.policy = PolicyGateDecision::Deny;
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "AUV-012");
    assert_eq!(rejection.family, "AUV");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn c32_recorder_unavailable_keeps_counter_zero() {
    let mut fixture = fixture("action-4");
    let identity = ProtectedActionIdentity::new("action-4", "delivery-1");
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.recorder_available = false;
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "AUV-011");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn c33_stale_authority_keeps_counter_zero() {
    let mut fixture = fixture("action-5");
    let identity = ProtectedActionIdentity::new("action-5", "delivery-1");
    let mut advanced = AuthoritySnapshot::new(2);
    advanced.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: ref_hex("g1"),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.snapshot = &advanced;
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "PBV-006");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn c34_stale_owner_keeps_counter_zero() {
    let mut fixture = fixture("action-6");
    let identity = ProtectedActionIdentity::new("action-6", "delivery-1");
    let mut current = fixture.proof_context.clone();
    current.owner_generation = 3;
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.proof_context = &current;
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "PBV-007");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn c35_wrong_action_witness_keeps_counter_zero() {
    let mut fixture = fixture("action-7");
    let identity = ProtectedActionIdentity::new("action-other", "delivery-1");
    let mut gate = ActionStartGate::new();
    let other_context = WitnessVerificationContext {
        action_id: "action-other".to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        exact_intent_digest: intent("action-other"),
        expected_authority_revision: 7,
        environment: ExecutionEnvironment::Test,
    };
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.witness_context = &other_context;
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "PBV-010");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn c36_unknown_state_blocks_without_increment() {
    let mut fixture = fixture("action-8");
    let identity = ProtectedActionIdentity::new("action-8", "delivery-1");
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.current_action_state = Some(ActionState::ActionOutcomeUnknown);
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "PBV-014");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn c37_identity_separation_and_happy_path() {
    let mut fixture = fixture("action-9");
    let identity = ProtectedActionIdentity::new("action-9", "delivery-1");
    // The audit append identity differs from the protected action id.
    assert_ne!(fixture.witness.audit_append_identity(), identity.action_id);
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    let admission = gate.admit(&mut req).unwrap();
    assert_eq!(admission.state, ActionState::ActionReady);
    assert_eq!(admission.test_commit_seq, Some(1));
    assert_eq!(gate.admitted_count(), 1);
}

#[test]
fn c38_redelivery_does_not_create_a_new_logical_action() {
    let mut fixture = fixture("action-10");
    let mut gate = ActionStartGate::new();
    let first = ProtectedActionIdentity::new("action-10", "delivery-1");
    let admission = gate
        .admit(&mut request(
            &mut fixture,
            &first,
            RecorderWritePath::PreActionDurable,
        ))
        .unwrap();
    assert_eq!(admission.action_id, "action-10");
    // Re-presenting the same proof for the same action is allowed by the
    // registry; the lifecycle machine dedups the actual start.
    let redelivery = ProtectedActionIdentity::new("action-10", "delivery-2");
    let second = gate
        .admit(&mut request(
            &mut fixture,
            &redelivery,
            RecorderWritePath::PreActionDurable,
        ))
        .unwrap();
    assert_eq!(second.action_id, "action-10");
    assert_eq!(second.delivery_id, "delivery-2");
}

#[test]
fn c39_primary_evidence_path_needs_no_witness() {
    let mut fixture = fixture("action-11");
    let identity = ProtectedActionIdentity::new("action-11", "delivery-1");
    let mut gate = ActionStartGate::new();
    let mut req = request(
        &mut fixture,
        &identity,
        RecorderWritePath::PrimaryEvidenceSufficient,
    );
    req.witness = None;
    req.recorder_available = false;
    let admission = gate.admit(&mut req).unwrap();
    assert_eq!(admission.state, ActionState::ActionReady);
    assert_eq!(admission.test_commit_seq, None);
}

#[test]
fn c40_production_environment_rejects_test_witness() {
    let mut fixture = fixture("action-12");
    let identity = ProtectedActionIdentity::new("action-12", "delivery-1");
    let mut production_context = fixture.witness_context.clone();
    production_context.environment = ExecutionEnvironment::Production;
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.witness_context = &production_context;
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "PBV-013");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn c41_conflicting_redelivery_rejected() {
    let mut fixture = fixture("action-13");
    let identity = ProtectedActionIdentity::new("action-13", "delivery-2");
    let conflicting = frame_hash("gate-intent", b"different-material");
    let mut gate = ActionStartGate::new();
    let mut req = request(&mut fixture, &identity, RecorderWritePath::PreActionDurable);
    req.prior_intent_digest = Some(&conflicting);
    let rejection = gate.admit(&mut req).unwrap_err();
    assert_eq!(rejection.code, "PBV-015");
    assert_eq!(gate.admitted_count(), 0);
}
