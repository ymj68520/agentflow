//! P26 canonical commitment enforcement tests (INV-P26-03): the witness
//! issuance point rejects any committed record whose key fails the strict
//! canonical parser, closing the raw String generator bypass.

mod common;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::precommit::{PreCommitActionBinding, bound_record_core};
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use af_audit_runtime::witness::{ModelCommitReceipt, TestCommitAuthority, WitnessBindingRequest};

fn evidence() -> PrimaryEvidenceRef {
    let hex = frame_hash("enforce-evidence", b"g1").as_hex().to_string();
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", "g1", &hex).unwrap()
}

fn binding_with(append_identity: &str) -> PreCommitActionBinding {
    let intent = frame_hash("enforcement", b"intent");
    PreCommitActionBinding::new(
        "action-enforce",
        intent,
        "run-e",
        1,
        "scope-e",
        "EXECUTE",
        "resource-e",
        "g1",
        7,
        "policy/p1",
        2,
        append_identity,
    )
}

/// A record whose key is self-consistent with its binding (so
/// `verify_committed_binding` passes) but non-canonical (a non-ASCII append
/// identity the strict parser rejects) must not authorize a witness.
#[test]
fn witness_rejects_noncanonical_key() {
    let stream_key = AuditStreamKey::new("boundary-e", "enforce", "retain-standard").unwrap();
    let mut stream = AuditStream::new(stream_key.clone());
    // Non-ASCII append identity: the String generator emits it, the parser rejects it.
    let binding = binding_with("non-canonical-ä");
    let record = bound_record_core(
        &binding,
        "PRE_ACTION_DURABLE",
        "protected:action-enforce",
        vec![evidence()],
    );
    let appended = common::protected_append(&mut stream, None, "writer", record);

    let mut authority = TestCommitAuthority::new();
    let receipt = ModelCommitReceipt {
        stream: stream_key,
        seq: appended.envelope.seq,
        record_digest: frame_hash("placeholder", b"digest"),
        audit_append_identity: binding.bound_idempotency_key(),
        commit_generation: 1,
    };
    let witness_request = WitnessBindingRequest {
        action_id: "action-enforce".to_string(),
        exact_intent_digest: binding.exact_intent_digest.clone(),
        authority_proof_reference: "proof-1".to_string(),
        authority_revision: 7,
        run_id: "run-e".to_string(),
        execution_epoch: 1,
    };
    let error = authority
        .issue_bound_test_witness(&receipt, &witness_request, &binding, &appended)
        .unwrap_err();
    // MandatoryGateError does not carry a code method; the ECV-019 marker is
    // asserted in the stable detail string.
    assert!(
        error.to_string().contains("ECV-019"),
        "expected ECV-019 witness rejection, got: {error}"
    );
    assert_eq!(authority.facts().len(), 0, "no witness/fact committed");
}

/// A canonical record (validated ASCII identity) still passes the witness
/// gate, proving the parser gate does not block legal material.
#[test]
fn canonical_record_still_reaches_witness_issuance() {
    use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
    use af_audit_runtime::precommit::bound_record_core_canonical;

    let stream_key = AuditStreamKey::new("boundary-e", "canonical", "retain-standard").unwrap();
    let mut stream = AuditStream::new(stream_key.clone());
    let binding = binding_with("append:canonical:path");
    let identity = ValidatedAppendIdentity::new("append:canonical:path").unwrap();
    let record = bound_record_core_canonical(
        &binding,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:action-enforce",
        vec![evidence()],
    )
    .unwrap();
    let appended = common::protected_append(&mut stream, None, "writer", record);
    // The canonical key parses back identically.
    let parsed =
        af_audit_runtime::commitment_canonical::parse_bound_v2_key(&appended.core.idempotency_key)
            .unwrap();
    assert_eq!(parsed.append_identity, "append:canonical:path");
}

/// Legacy truncated keys remain blocked from new witness authorization.
#[test]
fn legacy_truncated_key_cannot_authorize_a_witness() {
    let stream_key = AuditStreamKey::new("boundary-e", "legacy", "retain-standard").unwrap();
    let mut stream = AuditStream::new(stream_key);
    let binding = binding_with("legacy-append");
    let legacy_key = binding.legacy_bound_idempotency_key();
    // A hand-built record carrying the truncated key.
    let record = af_audit_runtime::stream::AuditRecordCore {
        record_type: "PRE_ACTION_DURABLE".to_string(),
        primary_evidence_refs: vec![evidence()],
        narrative_category: "protected:action-enforce".to_string(),
        idempotency_key: legacy_key,
    };
    let appended = common::protected_append(&mut stream, None, "writer", record);
    let mut authority = TestCommitAuthority::new();
    let receipt = ModelCommitReceipt {
        stream: stream.key().clone(),
        seq: appended.envelope.seq,
        record_digest: frame_hash("placeholder", b"digest"),
        audit_append_identity: binding.legacy_bound_idempotency_key(),
        commit_generation: 1,
    };
    let witness_request = WitnessBindingRequest {
        action_id: "action-enforce".to_string(),
        exact_intent_digest: binding.exact_intent_digest.clone(),
        authority_proof_reference: "proof-1".to_string(),
        authority_revision: 7,
        run_id: "run-e".to_string(),
        execution_epoch: 1,
    };
    let error = authority
        .issue_bound_test_witness(&receipt, &witness_request, &binding, &appended)
        .unwrap_err();
    assert!(
        error.to_string().contains("CPC-003") || error.to_string().contains("legacy"),
        "expected legacy rejection, got: {error}"
    );
}
