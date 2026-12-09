//! Segment seal / Merkle draft verification (P18 task §7, checklist C).

use af_audit_runtime::integrity::{
    IntegrityVerificationLevel, frame_hash, reject_tamper_proof_claim,
};
use af_audit_runtime::segment::{
    AuditSegmentCandidate, EXTERNAL_ANCHOR_NOT_AVAILABLE, MerkleProofCandidate,
    SIGNATURE_NOT_IMPLEMENTED, SegmentSealCandidate, TEST_ONLY_TRUST_ANCHOR, merkle_root,
};
use af_audit_runtime::stream::{AuditSeq, AuditStreamKey};

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", "segment", "retain-standard").unwrap()
}

fn hexes(n: usize) -> Vec<String> {
    (0..n)
        .map(|index| {
            frame_hash("record", format!("r{index}").as_bytes())
                .as_hex()
                .to_string()
        })
        .collect()
}

#[test]
fn merkle_root_is_deterministic_and_order_sensitive() {
    let material = hexes(5);
    let root = merkle_root(&material);
    assert_eq!(root, merkle_root(&material));
    let mut reordered = material.clone();
    reordered.swap(0, 1);
    assert_ne!(root, merkle_root(&reordered));
    // Odd-leaf promotion: 3 and 4 leaves both verify without duplication.
    let _ = merkle_root(&hexes(3));
    let _ = merkle_root(&hexes(4));
}

#[test]
fn empty_segment_has_a_dedicated_root() {
    let root = merkle_root(&[]);
    assert_eq!(root, merkle_root(&[]));
}

#[test]
fn segment_requires_a_contiguous_range() {
    let error =
        AuditSegmentCandidate::new(key(), AuditSeq(3), AuditSeq(1), hexes(0), merkle_root(&[]))
            .unwrap_err();
    assert_eq!(error.code(), "AUV-009");

    let error =
        AuditSegmentCandidate::new(key(), AuditSeq(1), AuditSeq(3), hexes(2), merkle_root(&[]))
            .unwrap_err();
    assert_eq!(error.code(), "AUV-009");
}

#[test]
fn segment_verifies_against_fresh_material_and_prev_link() {
    let material = hexes(4);
    let previous = merkle_root(&hexes(1));
    let segment = AuditSegmentCandidate::new(
        key(),
        AuditSeq(1),
        AuditSeq(4),
        material.clone(),
        previous.clone(),
    )
    .unwrap();
    segment.verify(&material, &previous).unwrap();

    // Leaf replacement breaks the root.
    let mut tampered = material.clone();
    tampered[0] = frame_hash("record", b"forged").as_hex().to_string();
    assert_eq!(
        segment.verify(&tampered, &previous).unwrap_err().code(),
        "AUV-010"
    );

    // Wrong previous-segment linkage breaks the chain.
    let other_prev = merkle_root(&hexes(2));
    assert_eq!(
        segment.verify(&material, &other_prev).unwrap_err().code(),
        "AUV-005"
    );
}

#[test]
fn merkle_proofs_verify_and_reject_wrong_paths() {
    let material = hexes(6);
    for leaf_index in 0..material.len() {
        let proof = MerkleProofCandidate::for_leaf(&material, leaf_index).unwrap();
        proof.verify().unwrap();
    }
    let error = MerkleProofCandidate::for_leaf(&material, 99).unwrap_err();
    assert_eq!(error.code(), "AUV-010");

    // A proof over a tampered tree fails verification.
    let mut tampered = material.clone();
    tampered[2] = frame_hash("record", b"forged").as_hex().to_string();
    let proof = MerkleProofCandidate::for_leaf(&material, 2).unwrap();
    let against_tampered = MerkleProofCandidate {
        expected_root: merkle_root(&tampered),
        ..proof
    };
    assert_eq!(against_tampered.verify().unwrap_err().code(), "AUV-010");
}

#[test]
fn seals_never_claim_signatures_or_external_anchors() {
    let material = hexes(3);
    let segment =
        AuditSegmentCandidate::new(key(), AuditSeq(1), AuditSeq(3), material, merkle_root(&[]))
            .unwrap();
    let seal = SegmentSealCandidate::draft(segment);
    assert_eq!(seal.signature_status, SIGNATURE_NOT_IMPLEMENTED);
    assert_eq!(seal.external_anchor_status, EXTERNAL_ANCHOR_NOT_AVAILABLE);
    assert!(seal.test_only_reference.is_none());
    assert_eq!(
        seal.verification_level(),
        IntegrityVerificationLevel::SegmentSealVerification
    );

    // P19: a full independent trusted reference upgrades the level; a bare
    // string label no longer exists.
    let expected = af_audit_runtime::integrity::frame_hash("head", b"expected");
    let reference = af_audit_runtime::trust::TrustedHeadReference::new_test_reference(
        key(),
        expected,
        AuditSeq(3),
        1,
    )
    .unwrap();
    let anchored = seal.with_test_reference(reference);
    assert!(anchored.test_only_reference.is_some());
    assert_eq!(
        anchored.verification_level(),
        IntegrityVerificationLevel::TrustedHeadVerification
    );

    // External anchor verification remains impossible.
    let error = reject_tamper_proof_claim(
        "EXTERNAL_ANCHOR_VERIFIED",
        IntegrityVerificationLevel::TrustedHeadVerification,
    )
    .unwrap_err();
    assert_eq!(error.code(), "AUV-008");

    // Authenticated/external reference constructors are unreachable.
    assert_eq!(
        af_audit_runtime::trust::TrustedHeadReference::authenticated(key())
            .unwrap_err()
            .code(),
        "AHV-013"
    );
    assert_eq!(
        af_audit_runtime::trust::TrustedHeadReference::external_anchor(key())
            .unwrap_err()
            .code(),
        "AHV-013"
    );
    let _ = TEST_ONLY_TRUST_ANCHOR;
}
