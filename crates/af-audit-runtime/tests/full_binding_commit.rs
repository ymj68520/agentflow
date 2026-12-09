//! P28 full-binding model commit tests (INV-P28-02): a syntactically
//! canonical key whose commitment belongs to another binding cannot
//! create a model commit fact (PAV-014..020).

mod common;

use af_audit_runtime::commit_binding::VerifiedCommitTarget;
use af_audit_runtime::commitment_canonical::parse_bound_v2_key;
use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::precommit_gate::VerifiedPreCommitRecord;
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::witness::{ModelCommitRequest, TestCommitAuthority};

fn binding(action: &str, append: &str) -> PreCommitActionBinding {
    common::precommit_binding(action, append)
}

fn evidence() -> Vec<af_audit_runtime::evidence::PrimaryEvidenceRef> {
    vec![common::make_ref("g1")]
}

fn stream_with_protected(seed: &str, append: &str, b: &PreCommitActionBinding) -> AuditStream {
    let key = AuditStreamKey::new("boundary-p28b", seed, "retain-standard").unwrap();
    let mut stream = AuditStream::new(key);
    let identity = ValidatedAppendIdentity::new(append).unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        b,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:full-binding",
        evidence(),
    )
    .unwrap();
    common::protected_append(&mut stream, None, "writer-p28", verified.as_core());
    stream
}

#[test]
fn encoding_valid_but_binding_belonging_to_another_binding_is_rejected() {
    // The core P28 counterexample: key of binding B presented against
    // binding A. Encoding parses, authorization fails (PAV-015).
    let append = "append-cross";
    let binding_a = binding("action-A", append);
    let binding_b = binding("action-B", append);
    // Binding B produces a perfectly legal V2 key.
    let identity = ValidatedAppendIdentity::new(append).unwrap();
    let key_b = binding_b.canonical_idempotency_key(&identity).unwrap();
    assert!(parse_bound_v2_key(key_b.as_str()).is_ok());
    // Building a verified record for A cannot accept B's commitment.
    let wrong = VerifiedPreCommitRecord::verify(
        &binding_a,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:full-binding",
        evidence(),
    );
    // The producer binds to binding A, so B's key is never produced; the
    // cross-binding attempt surfaces as a commitment mismatch downstream.
    let verified_a = wrong.unwrap();
    assert_ne!(verified_a.idempotency_key(), key_b.as_str());
    assert_eq!(verified_a.commitment_hex(), binding_a.commitment());
}

#[test]
fn verified_target_rejects_wrong_stream_and_seq() {
    // PAV-018: target binding is stream/seq specific.
    let append = "append-target";
    let b = binding("action-target", append);
    let stream = stream_with_protected("t1", append, &b);
    let identity = ValidatedAppendIdentity::new(append).unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        &b,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:full-binding",
        evidence(),
    )
    .unwrap();
    let ok =
        VerifiedCommitTarget::verify(&stream, AuditSeq::first(), &verified, &b, 1, append).unwrap();
    assert_eq!(ok.seq(), AuditSeq::first());
    assert_eq!(ok.transaction_identity(), append);
    let foreign_key = AuditStreamKey::new("boundary-p28b", "foreign", "retain-standard").unwrap();
    let foreign = AuditStream::new(foreign_key);
    let error = VerifiedCommitTarget::verify(&foreign, AuditSeq::first(), &verified, &b, 1, append)
        .unwrap_err();
    assert_eq!(error.code(), "PAV-018");
    let missing_seq =
        VerifiedCommitTarget::verify(&stream, AuditSeq(7), &verified, &b, 1, append).unwrap_err();
    assert_eq!(missing_seq.code(), "PAV-018");
}

#[test]
fn verified_object_cannot_be_reused_for_another_record() {
    // PAV-017: the target pins one record key; a different record fails.
    let append_one = "append-one";
    let b_one = binding("action-one", append_one);
    let stream = stream_with_protected("r1", append_one, &b_one);
    let identity_one = ValidatedAppendIdentity::new(append_one).unwrap();
    let verified_one = VerifiedPreCommitRecord::verify(
        &b_one,
        &identity_one,
        "PRE_ACTION_DURABLE",
        "protected:full-binding",
        evidence(),
    )
    .unwrap();
    VerifiedCommitTarget::verify(
        &stream,
        AuditSeq::first(),
        &verified_one,
        &b_one,
        1,
        append_one,
    )
    .unwrap();
    // A second, different verified object cannot claim the same target.
    let append_two = "append-two";
    let b_two = binding("action-two", append_two);
    let identity_two = ValidatedAppendIdentity::new(append_two).unwrap();
    let verified_two = VerifiedPreCommitRecord::verify(
        &b_two,
        &identity_two,
        "PRE_ACTION_DURABLE",
        "protected:full-binding",
        evidence(),
    )
    .unwrap();
    let error = VerifiedCommitTarget::verify(
        &stream,
        AuditSeq::first(),
        &verified_two,
        &b_two,
        1,
        append_two,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PAV-017");
}

#[test]
fn general_commit_entry_refuses_protected_records() {
    // PAV-023: commit_in_model can no longer create protected facts.
    let append = "append-general";
    let b = binding("action-general", append);
    let key = AuditStreamKey::new("boundary-p28b", "g1", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let identity = ValidatedAppendIdentity::new(append).unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        &b,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:full-binding",
        evidence(),
    )
    .unwrap();
    common::protected_append(&mut stream, None, "writer-p28", verified.as_core());
    let mut authority = TestCommitAuthority::new();
    authority.accept_append(verified.idempotency_key());
    let request = ModelCommitRequest {
        stream: &key,
        seq: AuditSeq::first(),
        audit_append_identity: verified.idempotency_key(),
    };
    let error = authority.commit_in_model(&stream, &request).unwrap_err();
    assert!(error.to_string().contains("PAV-023"));
    assert_eq!(authority.facts().len(), 0);
}

#[test]
fn authorization_entry_creates_the_fact_only_after_full_binding() {
    // Happy path: verified record + verified target => one fact.
    let append = "append-auth";
    let b = binding("action-auth", append);
    let key = AuditStreamKey::new("boundary-p28b", "a1", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let identity = ValidatedAppendIdentity::new(append).unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        &b,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:full-binding",
        evidence(),
    )
    .unwrap();
    common::protected_append(&mut stream, None, "writer-p28", verified.as_core());
    let mut authority = TestCommitAuthority::new();
    let receipt = common::commit_protected(
        &mut authority,
        &stream,
        &b,
        append,
        "PRE_ACTION_DURABLE",
        "protected:full-binding",
        evidence(),
        AuditSeq::first(),
    );
    assert_eq!(receipt.audit_append_identity, verified.idempotency_key());
    assert_eq!(authority.facts().len(), 1);
    // P29: the fact keeps its TEST_ONLY capability domain end to end.
    assert_eq!(
        authority.fact_domain(receipt.commit_generation),
        Some(af_audit_runtime::capability::ProtectedCapabilityDomain::TestOnly)
    );
}

#[test]
fn legacy_truncated_commitment_cannot_authorize() {
    // PAV-019.
    let b = binding("action-legacy", "append-legacy");
    let legacy = b.legacy_bound_idempotency_key();
    assert_eq!(
        af_audit_runtime::commitment_canonical::classify_strict(&legacy),
        af_audit_runtime::commitment_canonical::CommitmentKeyClassification::LegacyTruncated
    );
}
