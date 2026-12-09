//! AuditStream / AuditSeq behavior (P18 checklist B, items 9-17).

use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey, AuditStreams};

fn key(name: &str) -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", name, "retain-standard").unwrap()
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &hex).unwrap()
}

fn core(
    idempotency_key: &str,
    refs: Vec<PrimaryEvidenceRef>,
) -> af_audit_runtime::stream::AuditRecordCore {
    af_audit_runtime::stream::AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        primary_evidence_refs: refs,
        narrative_category: "grant-issuance".to_string(),
        idempotency_key: idempotency_key.to_string(),
    }
}

#[test]
fn per_stream_sequence_is_contiguous_from_one() {
    let mut stream = AuditStream::new(key("cat-1"));
    let first = stream
        .append(None, "writer-1", core("k1", vec![reference("g1")]))
        .unwrap();
    let head = stream.head().unwrap();
    let second = stream
        .append(Some(&head), "writer-1", core("k2", vec![reference("g2")]))
        .unwrap();
    assert_eq!(first.envelope.seq, AuditSeq::first());
    assert_eq!(second.envelope.seq, AuditSeq(2));
    stream.verify_chain().unwrap();
}

#[test]
fn different_streams_have_independent_sequences() {
    let mut streams = AuditStreams::new();
    let key_a = key("cat-a");
    let key_b = AuditStreamKey::new("boundary-b", "cat-b", "retain-standard").unwrap();
    let head_a = streams
        .open(&key_a)
        .append(None, "w", core("a1", vec![reference("g1")]))
        .unwrap()
        .envelope
        .seq;
    let head_b = streams
        .open(&key_b)
        .append(None, "w", core("b1", vec![reference("g2")]))
        .unwrap()
        .envelope
        .seq;
    assert_eq!(head_a, AuditSeq::first());
    assert_eq!(head_b, AuditSeq::first());
    assert_eq!(streams.stream_count(), 2);
    // The container exposes no cross-stream total-order API.
    streams.verify_all().unwrap();
}

#[test]
fn audit_seq_is_a_distinct_type_without_global_order() {
    assert_eq!(AuditSeq::first().raw(), 1);
    assert_eq!(AuditSeq(3).next(), AuditSeq(4));
}

#[test]
fn duplicate_append_is_idempotent() {
    let mut stream = AuditStream::new(key("cat-idem"));
    let record = stream
        .append(None, "w", core("same-key", vec![reference("g1")]))
        .unwrap();
    let head = stream.head().unwrap();
    let redelivered = stream
        .append(Some(&head), "w", core("same-key", vec![reference("g1")]))
        .unwrap();
    assert_eq!(record.envelope.seq, redelivered.envelope.seq);
    assert_eq!(record.digest, redelivered.digest);
    assert_eq!(stream.len(), 1);
}

#[test]
fn same_key_different_material_conflicts() {
    let mut stream = AuditStream::new(key("cat-conflict"));
    stream
        .append(None, "w", core("k", vec![reference("g1")]))
        .unwrap();
    let head = stream.head().unwrap();
    let error = stream
        .append(Some(&head), "w", core("k", vec![reference("g2")]))
        .unwrap_err();
    assert_eq!(error.code(), "AUV-005");
}

#[test]
fn stale_head_is_rejected() {
    let mut stream = AuditStream::new(key("cat-stale"));
    let first = stream
        .append(None, "w", core("k1", vec![reference("g1")]))
        .unwrap();
    stream
        .append(
            Some(&af_audit_runtime::stream::AuditChainHead {
                stream: key("cat-stale"),
                seq: first.envelope.seq,
                digest: first.digest.clone(),
            }),
            "w",
            core("k2", vec![reference("g2")]),
        )
        .unwrap();
    // Reusing the now-stale first head must fail.
    let stale = af_audit_runtime::stream::AuditChainHead {
        stream: key("cat-stale"),
        seq: first.envelope.seq,
        digest: first.digest,
    };
    let error = stream
        .append(Some(&stale), "w", core("k3", vec![reference("g3")]))
        .unwrap_err();
    assert_eq!(error.code(), "AUV-005");
}

#[test]
fn cross_stream_digests_cannot_be_reused() {
    let mut stream = AuditStream::new(key("cat-cross"));
    stream
        .append(None, "w", core("k1", vec![reference("g1")]))
        .unwrap();
    stream.verify_chain().unwrap();
    // Different genesis across streams means cross-chain digest reuse fails.
    let other =
        AuditStream::new(AuditStreamKey::new("boundary-y", "cat-y", "retain-standard").unwrap());
    assert_ne!(stream.genesis(), other.genesis());
    // Stream keys keep security boundaries distinct.
    assert_ne!(key("cat-cross"), other.key().clone());
}

#[test]
fn record_without_evidence_references_is_refused() {
    let mut stream = AuditStream::new(key("cat-empty"));
    let error = stream
        .append(
            None,
            "w",
            af_audit_runtime::stream::AuditRecordCore {
                record_type: "X".to_string(),
                primary_evidence_refs: vec![],
                narrative_category: "n".to_string(),
                idempotency_key: "k".to_string(),
            },
        )
        .unwrap_err();
    assert_eq!(error.code(), "AUV-002");
}
