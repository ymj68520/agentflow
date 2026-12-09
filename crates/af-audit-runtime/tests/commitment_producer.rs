//! P25 commitment producer/parser closure tests (INV-P25-03): illegal
//! append identities are rejected before encoding, and canonical keys
//! round-trip through the same legal-domain rule the parser uses.

mod common;
use af_audit_runtime::commitment_canonical::{MAX_APPEND_IDENTITY_BYTES, parse_bound_v2_key};
use af_audit_runtime::commitment_producer::{CanonicalBoundCommitmentKey, ValidatedAppendIdentity};
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::precommit::PreCommitActionBinding;

fn binding(append: &str) -> PreCommitActionBinding {
    let intent = frame_hash("producer", b"intent");
    PreCommitActionBinding::new(
        "action-p",
        intent,
        "run-1",
        1,
        "scope",
        "EXECUTE",
        "resource",
        "g1",
        7,
        "policy/p1",
        2,
        append,
    )
}

#[test]
fn legal_identities_are_sealed() {
    for identity in ["a", "append:part", "append:part:sub", "~!@#$%^&*()_+"] {
        let sealed = ValidatedAppendIdentity::new(identity).unwrap();
        assert_eq!(sealed.as_str(), identity);
    }
    let at_limit = "a".repeat(MAX_APPEND_IDENTITY_BYTES);
    assert!(ValidatedAppendIdentity::new(&at_limit).is_ok());
}

#[test]
fn illegal_identities_are_rejected_at_the_producer() {
    let cases = [
        "",
        "with space",
        "tab\there",
        "non-ascii-ä",
        &"a".repeat(MAX_APPEND_IDENTITY_BYTES + 1),
    ];
    for case in cases {
        let error = ValidatedAppendIdentity::new(case).unwrap_err();
        assert_eq!(error.code(), "FTV-016");
    }
}

#[test]
fn canonical_key_encodes_and_parses_identically() {
    let identity = ValidatedAppendIdentity::new("append:with:colon").unwrap();
    let digest = "0123456789abcdef".repeat(4);
    let key = CanonicalBoundCommitmentKey::encode(&identity, &digest).unwrap();
    assert_eq!(key.append_identity(), "append:with:colon");
    assert_eq!(key.commitment_hex(), digest);
    let reparsed = key.parse();
    assert_eq!(reparsed.canonical_string(), key.as_str());
    // The strict parser accepts exactly the producer output.
    assert_eq!(parse_bound_v2_key(key.as_str()).unwrap(), reparsed);
}

#[test]
fn noncanonical_digest_is_rejected_at_encoding() {
    let identity = ValidatedAppendIdentity::new("append").unwrap();
    let error = CanonicalBoundCommitmentKey::encode(&identity, "short").unwrap_err();
    assert_eq!(error.code(), "FTV-018");
    let uppercase = "A".repeat(64);
    let error = CanonicalBoundCommitmentKey::encode(&identity, &uppercase).unwrap_err();
    assert_eq!(error.code(), "FTV-018");
}

#[test]
fn binding_canonical_key_matches_its_string_key_and_parser() {
    let append = binding("append:canonical");
    let identity = ValidatedAppendIdentity::new("append:canonical").unwrap();
    let canonical = append.canonical_idempotency_key(&identity).unwrap();
    // The canonical producer path equals the existing String generator.
    assert_eq!(canonical.as_str(), append.bound_idempotency_key());
    // And the parser recovers the same identity/digest.
    let parsed = parse_bound_v2_key(&append.bound_idempotency_key()).unwrap();
    assert_eq!(parsed.append_identity, "append:canonical");
    assert_eq!(parsed.full_commitment_hex, append.commitment());
}

#[test]
fn legacy_and_unknown_keys_keep_their_authorization_block() {
    let legacy = format!("bound:append:{}", "a".repeat(16));
    assert_eq!(parse_bound_v2_key(&legacy).unwrap_err().code(), "SAV-018");
    let unknown = format!("bound-v9:append:{}", "0".repeat(64));
    assert_eq!(parse_bound_v2_key(&unknown).unwrap_err().code(), "SAV-017");
}

#[test]
fn e2e_construct_encode_commit_parse_verify_path() {
    use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};
    let append = "append:e2e:path";
    let model = binding(append);
    let identity = ValidatedAppendIdentity::new(append).unwrap();
    let canonical = model.canonical_idempotency_key(&identity).unwrap();
    let key_stream = AuditStreamKey::new("boundary-e2e", "repair", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key_stream);
    let evidence = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        "g1",
        frame_hash("e2e", b"g1").as_hex(),
    )
    .unwrap();
    let core: AuditRecordCore = af_audit_runtime::precommit::bound_record_core(
        &model,
        "PRE_ACTION_DURABLE",
        "protected:action-p",
        vec![evidence],
    );
    // The committed record carries the canonical key.
    assert_eq!(core.idempotency_key, canonical.as_str());
    let record = common::protected_append(&mut stream, None, "writer", core);
    af_audit_runtime::precommit::verify_committed_binding(&model, &record).unwrap();
    let parsed = parse_bound_v2_key(&record.core.idempotency_key).unwrap();
    assert_eq!(parsed.append_identity, append);
}

#[test]
fn leading_and_trailing_colon_identities_are_legal_and_round_trip() {
    for raw in [":leading", "trailing:", ":both:"] {
        let identity = ValidatedAppendIdentity::new(raw).unwrap();
        let digest = "a".repeat(64);
        let key = CanonicalBoundCommitmentKey::encode(&identity, &digest).unwrap();
        assert_eq!(key.parse().append_identity, raw);
    }
}
