//! P20 experiment F: trusted-head references versus commit witnesses
//! (task §10; checklist F, item 62).
//!
//! The two proofs are not interchangeable: a head match only pins history
//! consistency, while an action commit needs an action-bound witness.
//! Reference lifecycle (version staleness, segment reuse) and the
//! unreachable authenticated levels are re-asserted.

use af_audit_runtime::binding::reject_head_as_commit_witness;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::hardening::HeadAssuranceLevel;
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::recovery::P20_FAULT_MATRIX;
use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::trust::TrustedHeadReference;

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = frame_hash("trust-ref", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
}

fn stream_with(seed: &str, records: u64) -> (AuditStreamKey, AuditStream) {
    let key = AuditStreamKey::new("boundary-t", seed, "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    for index in 1..=records {
        stream
            .append(
                stream.head().as_ref(),
                "writer-t",
                AuditRecordCore {
                    record_type: "T".to_string(),
                    primary_evidence_refs: vec![reference(&format!("{seed}-{index}"))],
                    narrative_category: "trust".to_string(),
                    idempotency_key: format!("{seed}-k{index}"),
                },
            )
            .unwrap();
    }
    (key, stream)
}

#[test]
fn f62_head_reference_cannot_replace_commit_witness() {
    let error = reject_head_as_commit_witness(true).unwrap_err();
    assert_eq!(error.code(), "PBV-019");
    reject_head_as_commit_witness(false).unwrap();
    // The matrix pins the same boundary for reviewers.
    let row = P20_FAULT_MATRIX
        .iter()
        .find(|row| row.fault_id == "P20-F13")
        .unwrap();
    assert_eq!(row.expected_verdict, "PBV-019");
}

#[test]
fn reference_lifecycle_detects_stale_version() {
    let (key, stream) = stream_with("v1", 2);
    let head = stream.head().unwrap();
    let reference =
        TrustedHeadReference::new_test_reference(key.clone(), head.digest.clone(), head.seq, 1)
            .unwrap();
    reference.check_current(1).unwrap();
    let error = reference.check_current(2).unwrap_err();
    assert_eq!(error.code(), "AHV-012");
    // A stale reference cannot verify a new segment either.
    let error = reference.verify_stream_at(&stream, 2).unwrap_err();
    assert_eq!(error.code(), "AHV-012");
    // The current version still verifies.
    reference.verify_stream_at(&stream, 1).unwrap();
}

#[test]
fn reference_stays_bound_to_its_stream_and_seq() {
    let (_key, stream) = stream_with("b1", 2);
    let head = stream.head().unwrap();
    let (foreign_key, _foreign) = stream_with("b2", 2);
    let foreign_reference =
        TrustedHeadReference::new_test_reference(foreign_key, head.digest, AuditSeq(9), 1).unwrap();
    let error = foreign_reference.verify_stream(&stream).unwrap_err();
    assert_eq!(error.code(), "AHV-012");
    // Reusing an old-seq reference against a grown stream fails.
    let old = TrustedHeadReference::new_test_reference(
        stream.key().clone(),
        stream.records()[0].digest.clone(),
        AuditSeq::first(),
        1,
    )
    .unwrap();
    let error = old.verify_stream(&stream).unwrap_err();
    assert_eq!(error.code(), "AHV-012");
}

#[test]
fn authenticated_and_external_levels_remain_unreachable() {
    let (key, _stream) = stream_with("u1", 1);
    assert_eq!(
        TrustedHeadReference::authenticated(key.clone())
            .unwrap_err()
            .code(),
        "AHV-013"
    );
    assert_eq!(
        TrustedHeadReference::external_anchor(key)
            .unwrap_err()
            .code(),
        "AHV-013"
    );
    assert_eq!(
        HeadAssuranceLevel::AuthenticatedHeadVerified.as_str(),
        "AUTHENTICATED_HEAD_VERIFIED"
    );
    assert_eq!(
        HeadAssuranceLevel::ExternallyAnchoredHeadVerified.as_str(),
        "EXTERNALLY_ANCHORED_HEAD_VERIFIED"
    );
}

#[test]
fn self_consistent_chain_alone_never_authenticates_head() {
    let (key, stream) = stream_with("s1", 3);
    // Chain self-check passes without any reference.
    stream.verify_chain().unwrap();
    // But claiming an authenticated head stays an error.
    let error =
        af_audit_runtime::trust::evaluate_unpinned(HeadAssuranceLevel::AuthenticatedHeadVerified)
            .unwrap_err();
    assert_eq!(error.code(), "AHV-013");
    let head = stream.head().unwrap();
    let reference =
        TrustedHeadReference::new_test_reference(key, head.digest, head.seq, 1).unwrap();
    let level = reference.verify_stream(&stream).unwrap();
    assert_eq!(level, HeadAssuranceLevel::TestReferenceMatched);
}
