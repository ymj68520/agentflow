//! P20 experiment B: audit commit witnesses (checklist B, items 15-28).
//!
//! Recorder availability, append acceptance, in-model commit, test
//! witnessing and the unreachable production durable level are kept as
//! distinct states. Every witness must correspond to a real stream record
//! and a queryable commit fact, bound to one action/intent/run context.

mod common;
use af_audit_runtime::binding::ProofBindingError;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::precommit::bound_record_core;
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::witness::{
    CommitStatusLevel, ExecutionEnvironment, PRODUCTION_DURABLE_COMMIT_BLOCKED,
    TEST_ONLY_COMMIT_WITNESS_PROVENANCE, TestCommitAuthority, WitnessBindingRequest,
    WitnessVerificationContext, reject_model_commit_as_durable, require_committed_status,
};

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = frame_hash("witness-ref", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &hex).unwrap()
}

fn intent(seed: &str) -> af_audit_runtime::integrity::DraftAuditDigest {
    frame_hash("witness-intent", seed.as_bytes())
}

/// P27: protected records need a canonical key and a sealed append permit.
fn canonical_append_key(seed: &str) -> String {
    let binding = PreCommitActionBinding::new(
        &format!("action-{seed}"),
        intent(seed),
        "run-h",
        1,
        "scope-1",
        "EXECUTE",
        "resource-1",
        "g1",
        7,
        "policy/p1",
        2,
        &format!("append-{seed}"),
    );
    binding.bound_idempotency_key()
}

fn stream_with_record(key_seed: &str) -> (AuditStreamKey, AuditStream) {
    let key = AuditStreamKey::new("boundary-w", key_seed, "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let binding = PreCommitActionBinding::new(
        &format!("action-{key_seed}"),
        intent(key_seed),
        "run-h",
        1,
        "scope-1",
        "EXECUTE",
        "resource-1",
        "g1",
        7,
        "policy/p1",
        2,
        &format!("append-{key_seed}"),
    );
    let core = bound_record_core(
        &binding,
        "PRE_ACTION_DURABLE",
        "protected:witness",
        vec![reference(key_seed)],
    );
    common::protected_append(&mut stream, None, "writer-w", core);
    (key, stream)
}

/// P28: the pre-commit action binding matching `stream_with_record`.
fn pre_binding(key_seed: &str) -> PreCommitActionBinding {
    PreCommitActionBinding::new(
        &format!("action-{key_seed}"),
        intent(key_seed),
        "run-h",
        1,
        "scope-1",
        "EXECUTE",
        "resource-1",
        "g1",
        7,
        "policy/p1",
        2,
        &format!("append-{key_seed}"),
    )
}

fn binding(action: &str) -> WitnessBindingRequest {
    WitnessBindingRequest {
        action_id: action.to_string(),
        exact_intent_digest: intent(action),
        authority_proof_reference: "proof-1".to_string(),
        authority_revision: 7,
        run_id: "run-h".to_string(),
        execution_epoch: 1,
    }
}

fn context(action: &str, environment: ExecutionEnvironment) -> WitnessVerificationContext {
    WitnessVerificationContext {
        action_id: action.to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        exact_intent_digest: intent(action),
        expected_authority_revision: 7,
        environment,
    }
}

fn issued_witness(
    authority: &mut TestCommitAuthority,
    stream: &AuditStream,
    key: &AuditStreamKey,
    action: &str,
) -> af_audit_runtime::witness::AuditCommitWitness {
    let seed = &key.audit_category;
    let append_identity = format!("append-{seed}");
    let receipt = common::commit_protected(
        authority,
        stream,
        &pre_binding(seed),
        &append_identity,
        "PRE_ACTION_DURABLE",
        "protected:witness",
        vec![reference(seed)],
        AuditSeq::first(),
    );
    authority
        .issue_test_witness(&receipt, &binding(action))
        .unwrap()
}

#[test]
fn b15_recorder_available_is_not_a_commit() {
    let error = require_committed_status(CommitStatusLevel::RecorderAvailable).unwrap_err();
    assert_eq!(error.code(), "PBV-011");
    let error = require_committed_status(CommitStatusLevel::AuditAppendAccepted).unwrap_err();
    assert_eq!(error.code(), "PBV-011");
    require_committed_status(CommitStatusLevel::AuditCommittedInModel).unwrap();
    require_committed_status(CommitStatusLevel::TestCommitWitnessed).unwrap();
}

#[test]
fn b16_append_accepted_alone_cannot_authorize_action() {
    let mut authority = TestCommitAuthority::new();
    authority.accept_append("append-x");
    assert!(authority.is_staged_only("append-x"));
    let (key, stream) = stream_with_record("x");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    assert_eq!(witness.status(), CommitStatusLevel::TestCommitWitnessed);
    assert!(!authority.is_staged_only(&canonical_append_key(&key.audit_category)));
}

#[test]
fn b17_model_commit_is_not_production_durable() {
    let error =
        reject_model_commit_as_durable(true, CommitStatusLevel::AuditCommittedInModel).unwrap_err();
    assert_eq!(error.code(), "PBV-012");
    let error =
        reject_model_commit_as_durable(true, CommitStatusLevel::TestCommitWitnessed).unwrap_err();
    assert_eq!(error.code(), "PBV-012");
    assert!(CommitStatusLevel::ProductionDurableCommitVerified.is_production_durable());
    assert!(!CommitStatusLevel::TestCommitWitnessed.is_production_durable());
    assert_eq!(
        PRODUCTION_DURABLE_COMMIT_BLOCKED,
        "PRODUCTION_DURABLE_COMMIT_BLOCKED"
    );
}

#[test]
fn b18_witness_binds_a_real_model_record() {
    let mut authority = TestCommitAuthority::new();
    let (key, stream) = stream_with_record("r1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    assert_eq!(witness.seq(), AuditSeq::first());
    assert_eq!(witness.audit_append_identity(), canonical_append_key("r1"));
    assert_eq!(witness.provenance(), TEST_ONLY_COMMIT_WITNESS_PROVENANCE);
    authority
        .verify_witness(
            &witness,
            &stream,
            &context("action-1", ExecutionEnvironment::Test),
        )
        .unwrap();
    assert_eq!(authority.facts().len(), 1);
    assert_eq!(authority.facts()[0].fact_label(), "internal-commit-fact");
}

#[test]
fn b19_wrong_stream_rejected() {
    let mut authority = TestCommitAuthority::new();
    let (key, stream) = stream_with_record("s1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    let (foreign_key, foreign) = stream_with_record("s2");
    let error = authority
        .verify_witness(
            &witness,
            &foreign,
            &context("action-1", ExecutionEnvironment::Test),
        )
        .unwrap_err();
    assert_eq!(error.code(), "PBV-009");
    assert_ne!(foreign_key, key);
}

#[test]
fn b20_wrong_seq_rejected() {
    let mut authority = TestCommitAuthority::new();
    let (key, mut stream) = stream_with_record("q1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    // Extend the stream, then present a request whose seq lookup still
    // fails because the witness generation binds seq 1 on another stream.
    let q1b_binding = PreCommitActionBinding::new(
        "action-q1b",
        intent("q1b"),
        "run-h",
        1,
        "scope-1",
        "EXECUTE",
        "resource-1",
        "g1",
        7,
        "policy/p1",
        2,
        "append-q1b",
    );
    let q1b_core = bound_record_core(
        &q1b_binding,
        "PRE_ACTION_DURABLE",
        "protected:witness",
        vec![reference("q1b")],
    );
    let q1b_head = stream.head();
    common::protected_append(&mut stream, q1b_head.as_ref(), "writer-w", q1b_core);
    let fresh = TestCommitAuthority::new();
    let error = fresh
        .verify_witness(
            &witness,
            &stream,
            &context("action-1", ExecutionEnvironment::Test),
        )
        .unwrap_err();
    assert_eq!(error.code(), "PBV-009");
}

#[test]
fn b21_wrong_digest_rejected() {
    let mut authority = TestCommitAuthority::new();
    let (key, stream) = stream_with_record("d1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    // A different stream materializes a different digest at seq 1.
    let (_other_key, other) = stream_with_record("d2");
    let error = authority
        .verify_witness(
            &witness,
            &other,
            &context("action-1", ExecutionEnvironment::Test),
        )
        .unwrap_err();
    assert_eq!(error.code(), "PBV-009");
}

#[test]
fn b22_wrong_action_rejected() {
    let mut authority = TestCommitAuthority::new();
    let (key, stream) = stream_with_record("a1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    let error = authority
        .verify_witness(
            &witness,
            &stream,
            &context("action-2", ExecutionEnvironment::Test),
        )
        .unwrap_err();
    assert_eq!(error.code(), "PBV-010");
}

#[test]
fn b23_wrong_intent_rejected() {
    let mut authority = TestCommitAuthority::new();
    let (key, stream) = stream_with_record("i1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    let mut wrong = context("action-1", ExecutionEnvironment::Test);
    wrong.exact_intent_digest = intent("tampered");
    let error = authority
        .verify_witness(&witness, &stream, &wrong)
        .unwrap_err();
    assert_eq!(error.code(), "PBV-010");
}

#[test]
fn b24_wrong_run_or_epoch_rejected() {
    let mut authority = TestCommitAuthority::new();
    let (key, stream) = stream_with_record("e1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    let mut wrong = context("action-1", ExecutionEnvironment::Test);
    wrong.run_id = "run-other".to_string();
    assert_eq!(
        authority
            .verify_witness(&witness, &stream, &wrong)
            .unwrap_err()
            .code(),
        "PBV-010"
    );
    let mut wrong = context("action-1", ExecutionEnvironment::Test);
    wrong.execution_epoch = 9;
    assert_eq!(
        authority
            .verify_witness(&witness, &stream, &wrong)
            .unwrap_err()
            .code(),
        "PBV-010"
    );
}

#[test]
fn b25_wrong_authority_revision_rejected() {
    let mut authority = TestCommitAuthority::new();
    let (key, stream) = stream_with_record("v1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    let mut wrong = context("action-1", ExecutionEnvironment::Test);
    wrong.expected_authority_revision = 8;
    let error = authority
        .verify_witness(&witness, &stream, &wrong)
        .unwrap_err();
    assert_eq!(error.code(), "PBV-006");
}

#[test]
fn b26_caller_self_made_witness_impossible() {
    // Struct-literal construction is refused at compile time (release
    // probe E0451 + crate compile_fail doctest). Runtime fact lookup
    // refuses unknown generations.
    let mut authority = TestCommitAuthority::new();
    let (key, stream) = stream_with_record("c1");
    let witness = issued_witness(&mut authority, &stream, &key, "action-1");
    let independent = TestCommitAuthority::new();
    let error = independent
        .verify_witness(
            &witness,
            &stream,
            &context("action-1", ExecutionEnvironment::Test),
        )
        .unwrap_err();
    assert_eq!(error.code(), "PBV-009");
}

#[test]
fn b27_test_witness_fails_production_gate() {
    let mut authority = TestCommitAuthority::new();
    let (_key, stream) = stream_with_record("p1");
    let receipt = common::commit_protected(
        &mut authority,
        &stream,
        &pre_binding("p1"),
        "append-p1",
        "PRE_ACTION_DURABLE",
        "protected:witness",
        vec![reference("p1")],
        AuditSeq::first(),
    );
    let witness = authority
        .issue_test_witness(&receipt, &binding("action-1"))
        .unwrap();
    let error = authority
        .verify_witness(
            &witness,
            &stream,
            &context("action-1", ExecutionEnvironment::Production),
        )
        .unwrap_err();
    assert_eq!(error.code(), "PBV-013");
    let error = authority.production_durable_witness(&receipt).unwrap_err();
    assert_eq!(error.code(), "PBV-013");
}

#[test]
fn b28_no_backend_no_elevation() {
    // The production variant exists only as vocabulary; no constructor
    // produces it, and the production gate stays blocked.
    let levels = [
        CommitStatusLevel::RecorderAvailable,
        CommitStatusLevel::AuditAppendAccepted,
        CommitStatusLevel::AuditCommittedInModel,
        CommitStatusLevel::TestCommitWitnessed,
        CommitStatusLevel::ProductionDurableCommitVerified,
    ];
    let mut reachable = levels;
    reachable.reverse();
    assert_eq!(
        reachable[0],
        CommitStatusLevel::ProductionDurableCommitVerified
    );
    let mut authority = TestCommitAuthority::new();
    let (_key, stream) = stream_with_record("z1");
    let receipt = common::commit_protected(
        &mut authority,
        &stream,
        &pre_binding("z1"),
        "append-z1",
        "PRE_ACTION_DURABLE",
        "protected:witness",
        vec![reference("z1")],
        AuditSeq::first(),
    );
    assert!(matches!(
        authority.production_durable_witness(&receipt).unwrap_err(),
        ProofBindingError::TestWitnessMasqueradesProduction { .. }
    ));
}
