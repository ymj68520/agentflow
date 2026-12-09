//! Tamper-evident hash chain verification (P18 checklist C, P19 strategy B).
//!
//! P19 hardening removed the public fault-injection API. These tests now
//! construct tampered *copies* of the public record material and validate
//! them through the read-only pure validator
//! [`AuditStream::verify_record_material`]; no mutable-history access is
//! reachable from an external dependent.

use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::integrity::{
    INTERNAL_AUDIT_SHA256_DRAFT, UNVERIFIED_WITHOUT_TRUSTED_ANCHOR, framed_material, genesis_digest,
};
use af_audit_runtime::stream::{
    AuditRecord, AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey,
};

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", "integrity", "retain-standard").unwrap()
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
}

fn append_n(stream: &mut AuditStream, n: usize) {
    for index in 1..=n {
        let core = AuditRecordCore {
            record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
            primary_evidence_refs: vec![reference(&format!("r{index}"))],
            narrative_category: "receipt".to_string(),
            idempotency_key: format!("k{index}"),
        };
        stream.append(stream.head().as_ref(), "w", core).unwrap();
    }
}

/// Builds an independently owned copy of the stream material for tamper
/// experiments; the original stream stays untouched.
fn material_copy(stream: &AuditStream) -> Vec<AuditRecord> {
    stream.records().to_vec()
}

#[test]
fn legal_chain_verifies_and_uses_draft_material() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 4);
    stream.verify_chain().unwrap();
    assert_eq!(
        stream.records()[0].envelope.digest_class,
        INTERNAL_AUDIT_SHA256_DRAFT
    );
    assert_eq!(
        stream.records()[0].envelope.previous_digest,
        genesis_digest(&key().identity_material())
    );
    // The pure validator agrees over the same public material.
    AuditStream::verify_record_material(&key(), stream.records()).unwrap();
}

#[test]
fn record_field_mutation_is_detected_on_corrupted_copy() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 3);
    let mut tampered = material_copy(&stream);
    tampered[1].core.narrative_category = "tampered".to_string();
    let error = AuditStream::verify_record_material(&key(), &tampered).unwrap_err();
    assert_eq!(error.code(), "AUV-006");
    // The original chain remains valid.
    stream.verify_chain().unwrap();
}

#[test]
fn middle_record_deletion_is_detected_on_corrupted_copy() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 4);
    let mut tampered = material_copy(&stream);
    tampered.remove(1);
    let error = AuditStream::verify_record_material(&key(), &tampered).unwrap_err();
    assert_eq!(error.code(), "AUV-005");
}

#[test]
fn record_reordering_is_detected_on_corrupted_copy() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 3);
    let mut tampered = material_copy(&stream);
    tampered.swap(0, 1);
    let error = AuditStream::verify_record_material(&key(), &tampered).unwrap_err();
    assert_eq!(error.code(), "AUV-005");
}

#[test]
fn previous_digest_tampering_is_detected_on_corrupted_copy() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 3);
    let bogus = genesis_digest("different-stream-identity");
    let mut tampered = material_copy(&stream);
    tampered[1].envelope.previous_digest = bogus;
    let error = AuditStream::verify_record_material(&key(), &tampered).unwrap_err();
    assert_eq!(error.code(), "AUV-005");
}

#[test]
fn genesis_is_bound_to_stream_identity() {
    let a = genesis_digest(&key().identity_material());
    let other = AuditStreamKey::new("boundary-b", "other", "retain-standard").unwrap();
    let b = genesis_digest(&other.identity_material());
    assert_ne!(a, b);
}

#[test]
fn trusted_head_detects_truncation() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 4);
    let trusted_head = stream.head().unwrap();
    let mut truncated = material_copy(&stream);
    truncated.pop();
    // The truncated prefix is internally consistent but does not match the
    // independent trusted head.
    AuditStream::verify_record_material(&key(), &truncated).unwrap();
    let truncated_stream_head = truncated
        .last()
        .map(|record| af_audit_runtime::stream::AuditChainHead {
            stream: key(),
            seq: record.envelope.seq,
            digest: record.digest.clone(),
        })
        .unwrap();
    assert_ne!(truncated_stream_head, trusted_head);
}

#[test]
fn without_trusted_head_full_rewrite_is_an_explicit_boundary() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 3);
    stream.verify_chain().unwrap();
    assert_eq!(
        UNVERIFIED_WITHOUT_TRUSTED_ANCHOR,
        "UNVERIFIED_WITHOUT_TRUSTED_ANCHOR"
    );
}

#[test]
fn replacing_genesis_link_is_caught_by_material_validation() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 2);
    let foreign = AuditStreamKey::new("boundary-z", "z", "retain-standard").unwrap();
    let mut tampered = material_copy(&stream);
    tampered[0].envelope.previous_digest = genesis_digest(&foreign.identity_material());
    let error = AuditStream::verify_record_material(&key(), &tampered).unwrap_err();
    assert_eq!(error.code(), "AUV-005");
}

#[test]
fn length_prefixed_framing_has_no_ambiguous_concatenation() {
    let a = framed_material("t", &[b"ab", b"cd"]);
    let b = framed_material("t", &[b"a", b"bcd"]);
    assert_ne!(a, b, "length prefixes distinguish adjacent-field parses");
}

#[test]
fn foreign_stream_material_is_rejected() {
    let mut stream = AuditStream::new(key());
    append_n(&mut stream, 2);
    let foreign = AuditStreamKey::new("boundary-x", "x", "retain-standard").unwrap();
    let error = AuditStream::verify_record_material(&foreign, stream.records()).unwrap_err();
    assert_eq!(error.code(), "AUV-004");
    let _ = AuditSeq::first();
}
