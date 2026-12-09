//! Allowed public API probe: an external release dependent must be able to
//! use the documented append/verify surface plus the P20 proof/witness/gate
//! APIs. Built by `tools/release-probe/verify.sh` outside the workspace.
//!
//! The probe only ever reaches model/test assurance levels; no production
//! durable or authenticated-head path exists in the public surface.

use af_audit_runtime::action::ProtectedActionIdentity;
use af_audit_runtime::binding::{AuthorityProofContext, AuthorityProofIssuer, ProofUseRegistry};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::gate::{ActionStartGate, ActionStartRequest};
use af_audit_runtime::recorder::{PolicyGateDecision, RecorderWritePath};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::witness::{
    ExecutionEnvironment, ModelCommitRequest, TestCommitAuthority, WitnessBindingRequest,
    WitnessVerificationContext,
};

fn main() {
    // P18/P19 surface: append and verify an audit record.
    let key = AuditStreamKey::new("boundary", "probe", "retain-standard").unwrap();
    let hex = af_audit_runtime::integrity::frame_hash("probe", b"g1")
        .as_hex()
        .to_string();
    let reference =
        PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", "g1", &hex).unwrap();
    let mut stream = AuditStream::new(key.clone());
    let core = AuditRecordCore {
        record_type: "PRE_ACTION_DURABLE".to_string(),
        primary_evidence_refs: vec![reference.clone()],
        narrative_category: "probe".to_string(),
        idempotency_key: "probe-1".to_string(),
    };
    let record = stream.append(None, "probe-writer", core).unwrap();
    stream.verify_chain().unwrap();
    AuditStream::verify_record_material(&key, stream.records()).unwrap();

    // P20 surface: a trusted snapshot issues an action-bound proof.
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: hex,
        run_id: "run-probe".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    let intent = af_audit_runtime::integrity::frame_hash("probe-intent", b"action-1");
    let context = AuthorityProofContext::new(
        "EffectGrant",
        "g1",
        "g1",
        7,
        "run-probe",
        1,
        "scope-1",
        "action-1",
        intent.clone(),
        "EXECUTE",
        "resource-1",
        2,
        "policy/p1",
        1,
    );
    let proof = AuthorityProofIssuer::new(&snapshot)
        .issue(&reference, &context)
        .unwrap();

    // P20 surface: the test commit authority issues a bound witness.
    let mut authority = TestCommitAuthority::new();
    authority.accept_append("probe-1");
    let receipt = authority
        .commit_in_model(
            &stream,
            &ModelCommitRequest {
                stream: &key,
                seq: AuditSeq::first(),
                audit_append_identity: "probe-1",
            },
        )
        .unwrap();
    let witness = authority
        .issue_test_witness(
            &receipt,
            &WitnessBindingRequest {
                action_id: "action-1".to_string(),
                exact_intent_digest: intent.clone(),
                authority_proof_reference: proof.proof_id().to_string(),
                authority_revision: 7,
                run_id: "run-probe".to_string(),
                execution_epoch: 1,
            },
        )
        .unwrap();
    let witness_context = WitnessVerificationContext {
        action_id: "action-1".to_string(),
        run_id: "run-probe".to_string(),
        execution_epoch: 1,
        exact_intent_digest: intent,
        expected_authority_revision: 7,
        environment: ExecutionEnvironment::Test,
    };
    authority
        .verify_witness(&witness, &stream, &witness_context)
        .unwrap();

    // P20 surface: the dual-proof gate admits one action.
    let identity = ProtectedActionIdentity::new("action-1", "delivery-1");
    let mut registry = ProofUseRegistry::new();
    let mut gate = ActionStartGate::new();
    let mut request = ActionStartRequest {
        identity: &identity,
        write_path: RecorderWritePath::PreActionDurable,
        policy: PolicyGateDecision::Permit,
        recorder_available: true,
        proof: Some(&proof),
        witness: Some(&witness),
        proof_context: &context,
        snapshot: &snapshot,
        witness_context: &witness_context,
        commit_authority: &authority,
        stream: &stream,
        current_action_state: None,
        prior_intent_digest: None,
        registry: &mut registry,
    };
    let admission = gate.admit(&mut request).unwrap();
    assert_eq!(gate.admitted_count(), 1);
    assert_eq!(admission.test_commit_seq, Some(1));

    // Production elevation stays unreachable through the public API.
    assert!(authority.production_durable_witness(&receipt).is_err());

    println!(
        "allowed probe built: seq={} digest={} admissions={}",
        record.envelope.seq.raw(),
        record.digest.as_hex(),
        gate.admitted_count()
    );
}
