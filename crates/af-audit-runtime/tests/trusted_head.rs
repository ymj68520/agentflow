//! Trusted head reference and assurance-level tests (P19 task §8).

use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::hardening::HeadAssuranceLevel;
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::trust::{
    TEST_REFERENCE_PROVENANCE, TRUST_BOUNDARY, TrustedHeadReference, evaluate_unpinned,
};

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", "trust", "retain-standard").unwrap()
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = frame_hash("test", seed.as_bytes()).as_hex().to_string();
    PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
}

fn seeded_stream(n: usize) -> AuditStream {
    let mut stream = AuditStream::new(key());
    for index in 1..=n {
        let core = AuditRecordCore {
            record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
            primary_evidence_refs: vec![reference(&format!("r{index}"))],
            narrative_category: "n".to_string(),
            idempotency_key: format!("k{index}"),
        };
        stream.append(stream.head().as_ref(), "w", core).unwrap();
    }
    stream
}

#[test]
fn reference_requires_independent_expected_head() {
    let error =
        TrustedHeadReference::new_test_reference(key(), frame_hash("head", b"x"), AuditSeq(0), 1)
            .unwrap_err();
    assert_eq!(error.code(), "AHV-012");
}

#[test]
fn matching_reference_reaches_test_reference_matched() {
    let stream = seeded_stream(3);
    let head = stream.head().unwrap();
    let reference =
        TrustedHeadReference::new_test_reference(key(), head.digest.clone(), head.seq, 1).unwrap();
    assert_eq!(reference.provenance, TEST_REFERENCE_PROVENANCE);
    let level = reference.verify_stream(&stream).unwrap();
    assert_eq!(level, HeadAssuranceLevel::TestReferenceMatched);
}

#[test]
fn wrong_stream_seq_and_digest_are_rejected() {
    let stream = seeded_stream(3);
    let head = stream.head().unwrap();

    let wrong_stream = TrustedHeadReference::new_test_reference(
        AuditStreamKey::new("boundary-x", "x", "r").unwrap(),
        head.digest.clone(),
        head.seq,
        1,
    )
    .unwrap();
    assert_eq!(
        wrong_stream.verify_stream(&stream).unwrap_err().code(),
        "AHV-012"
    );

    let wrong_seq =
        TrustedHeadReference::new_test_reference(key(), head.digest.clone(), AuditSeq(9), 1)
            .unwrap();
    assert_eq!(
        wrong_seq.verify_stream(&stream).unwrap_err().code(),
        "AHV-012"
    );

    let wrong_digest =
        TrustedHeadReference::new_test_reference(key(), frame_hash("head", b"forged"), head.seq, 1)
            .unwrap();
    assert_eq!(
        wrong_digest.verify_stream(&stream).unwrap_err().code(),
        "AHV-012"
    );
}

#[test]
fn truncation_is_caught_against_independent_reference() {
    let stream = seeded_stream(4);
    let head = stream.head().unwrap();
    let reference =
        TrustedHeadReference::new_test_reference(key(), head.digest, head.seq, 1).unwrap();

    // Build a truncated copy through the public material validator.
    let mut material = stream.records().to_vec();
    material.pop();
    AuditStream::verify_record_material(&key(), &material).unwrap();

    // A minimal truncated stream cannot match the independent reference.
    let mut truncated = AuditStream::new(key());
    for record in material {
        truncated
            .append(
                truncated.head().as_ref(),
                "w",
                AuditRecordCore {
                    record_type: record.core.record_type,
                    primary_evidence_refs: record.core.primary_evidence_refs,
                    narrative_category: record.core.narrative_category,
                    idempotency_key: record.core.idempotency_key,
                },
            )
            .unwrap();
    }
    assert_eq!(
        reference.verify_stream(&truncated).unwrap_err().code(),
        "AHV-012"
    );
}

#[test]
fn unpinned_chain_cannot_claim_above_self_consistency() {
    assert!(evaluate_unpinned(HeadAssuranceLevel::ChainSelfConsistent).is_ok());
    for level in [
        HeadAssuranceLevel::TestReferencePinned,
        HeadAssuranceLevel::TestReferenceMatched,
        HeadAssuranceLevel::AuthenticatedHeadVerified,
        HeadAssuranceLevel::ExternallyAnchoredHeadVerified,
    ] {
        assert_eq!(evaluate_unpinned(level).unwrap_err().code(), "AHV-013");
    }
    assert_eq!(
        TRUST_BOUNDARY,
        "UNVERIFIED_WITHOUT_INDEPENDENT_TRUSTED_REFERENCE"
    );
}

#[test]
fn authenticated_and_external_levels_remain_unreachable() {
    assert_eq!(
        TrustedHeadReference::authenticated(key())
            .unwrap_err()
            .code(),
        "AHV-013"
    );
    assert_eq!(
        TrustedHeadReference::external_anchor(key())
            .unwrap_err()
            .code(),
        "AHV-013"
    );
}
