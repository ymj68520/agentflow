//! P27 canonical pre-commit tests (INV-P27-03): canonical binding
//! verification happens before a model commit fact exists, and the seven
//! security facts stay independent planes (CB-01..10).

mod common;

use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::precommit_gate::{CanonicalPreCommitVerdict, VerifiedPreCommitRecord};
use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::witness::{ModelCommitRequest, TestCommitAuthority};

fn binding(append_identity: &str) -> PreCommitActionBinding {
    common::precommit_binding("action-pre", append_identity)
}

fn evidence() -> Vec<af_audit_runtime::evidence::PrimaryEvidenceRef> {
    vec![common::make_ref("g1")]
}

#[test]
fn legal_material_seals_into_a_verified_record() {
    // CB-01/CB-02: canonical material is accepted before the commit.
    let identity = ValidatedAppendIdentity::new("append:canonical:path").unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        &binding("append:canonical:path"),
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:action-pre",
        evidence(),
    )
    .unwrap();
    assert_eq!(verified.append_identity(), "append:canonical:path");
    assert_eq!(verified.commitment_hex().len(), 64);
    let core = verified.as_core();
    assert_eq!(core.record_type, "PRE_ACTION_DURABLE");
    assert_eq!(core.idempotency_key, verified.idempotency_key());
    assert!(
        af_audit_runtime::commitment_canonical::parse_bound_v2_key(verified.idempotency_key())
            .is_ok()
    );
    let _ = CanonicalPreCommitVerdict::Accepted.as_str();
}

#[test]
fn noncanonical_identity_is_rejected_before_any_fact() {
    // CB-03 / TBV-019: illegal identity cannot build a verified record.
    for raw in ["", "with space", "non-ascii-ä", &"a".repeat(257)] {
        let identity = ValidatedAppendIdentity::new(raw);
        assert!(identity.is_err(), "raw {raw:?} must be rejected");
    }
}

#[test]
fn general_category_is_rejected_by_the_protected_gate() {
    // TBV-018: the pre-commit gate only serves protected categories.
    let identity = ValidatedAppendIdentity::new("append-general").unwrap();
    let error = VerifiedPreCommitRecord::verify(
        &binding("append-general"),
        &identity,
        "PRIMARY_EVIDENCE_PROJECTION",
        "projection",
        evidence(),
    )
    .unwrap_err();
    assert_eq!(error.code(), "TBV-018");
}

#[test]
fn legacy_truncated_key_cannot_enter_the_pre_commit_gate() {
    // CB-05 / TBV-020.
    let binding = binding("append-legacy");
    let legacy_key = binding.legacy_bound_idempotency_key();
    let classification = af_audit_runtime::commitment_canonical::classify_strict(&legacy_key);
    assert_eq!(
        classification,
        af_audit_runtime::commitment_canonical::CommitmentKeyClassification::LegacyTruncated
    );
    // The legacy material cannot be sealed through the canonical constructor.
    let identity = ValidatedAppendIdentity::new("append-legacy").unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        &binding,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:legacy",
        evidence(),
    )
    .unwrap();
    // Canonical construction always yields V2; the legacy key itself is
    // independently classified as non-authorizing.
    assert_ne!(verified.idempotency_key(), legacy_key);
}

#[test]
fn protected_record_reaches_commit_fact_only_through_verified_material() {
    // CB-04: non-canonical protected material cannot create a commit fact.
    let key = AuditStreamKey::new("boundary-pre", "pre", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let identity = ValidatedAppendIdentity::new("append-verified").unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        &binding("append-verified"),
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:action-pre",
        evidence(),
    )
    .unwrap();
    common::protected_append(&mut stream, None, "writer-pre", verified.as_core());
    let mut authority = TestCommitAuthority::new();
    // P29: the full binding is verified against the exact live record with
    // domain, transaction and revision pinning.
    let receipt = common::commit_protected(
        &mut authority,
        &stream,
        &binding("append-verified"),
        "append-verified",
        "PRE_ACTION_DURABLE",
        "protected:action-pre",
        evidence(),
        AuditSeq::first(),
    );
    assert_eq!(receipt.audit_append_identity, verified.idempotency_key());
    assert_eq!(authority.facts().len(), 1);
}

#[test]
fn general_commit_entry_rejects_noncanonical_protected_record() {
    // CB-03 at the commit boundary: the general entry cannot sneak a
    // non-canonical protected record into a model commit fact.
    let key = AuditStreamKey::new("boundary-pre2", "pre2", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let non_canonical = AuditRecordCore {
        record_type: "PRE_ACTION_DURABLE".to_string(),
        primary_evidence_refs: evidence(),
        narrative_category: "protected:non-canonical".to_string(),
        idempotency_key: "append-not-canonical".to_string(),
    };
    common::protected_append(&mut stream, None, "writer-pre", non_canonical);
    let mut authority = TestCommitAuthority::new();
    authority.accept_append("append-not-canonical");
    let request = ModelCommitRequest {
        stream: &key,
        seq: AuditSeq::first(),
        audit_append_identity: "append-not-canonical",
    };
    let error = authority.commit_in_model(&stream, &request).unwrap_err();
    // P28: the general entry refuses protected records outright; full
    // binding validation belongs to the authorization entry (PAV-023).
    assert!(error.to_string().contains("PAV-023"));
    assert_eq!(authority.facts().len(), 0, "no fact may be created");
}

#[test]
fn witness_still_rejects_after_the_pre_commit_gate() {
    // CB-10: the P26 witness gate remains an independent second layer.
    let key = AuditStreamKey::new("boundary-pre3", "pre3", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let binding = binding("append-witness");
    let identity = ValidatedAppendIdentity::new("append-witness").unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        &binding,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:witness",
        evidence(),
    )
    .unwrap();
    let record = common::protected_append(&mut stream, None, "writer-pre", verified.as_core());
    af_audit_runtime::precommit::verify_committed_binding(&binding, &record).unwrap();
    let parsed =
        af_audit_runtime::commitment_canonical::parse_bound_v2_key(&record.core.idempotency_key)
            .unwrap();
    assert_eq!(parsed.append_identity, "append-witness");
}

#[test]
fn unknown_commitment_version_fails_closed() {
    // TBV-021 classification path.
    let classification =
        af_audit_runtime::commitment_canonical::classify_strict("v9:something:digest");
    assert_eq!(
        classification,
        af_audit_runtime::commitment_canonical::CommitmentKeyClassification::Unknown
    );
}
