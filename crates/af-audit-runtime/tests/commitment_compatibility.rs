//! P24 commitment encoding compatibility tests (INV-P24-03).
//!
//! The generator and the strict parser must agree on the full legal key
//! domain. Interior colons inside an append identity are preserved because
//! the parser splits at the last separator; the fixed-width 64-hex tail
//! keeps the parse unambiguous, so no V3 length-prefixed encoding is needed.

mod common;
use af_audit_runtime::commitment_canonical::{
    CommitmentKeyClassification, MAX_APPEND_IDENTITY_BYTES, classify_strict,
    is_legal_append_identity, parse_bound_v2_key,
};
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::sav::StoreAuthorityError;

fn digest() -> String {
    "0123456789abcdef".repeat(4)
}

fn key(append: &str) -> String {
    format!("bound-v2:{append}:{}", digest())
}

fn assert_sav16<T: std::fmt::Debug>(result: Result<T, StoreAuthorityError>) {
    assert_eq!(result.unwrap_err().code(), "SAV-016");
}

#[test]
fn legal_v2_key_round_trips_exactly() {
    let original = key("append-plain");
    let parsed = parse_bound_v2_key(&original).unwrap();
    assert_eq!(parsed.append_identity, "append-plain");
    assert_eq!(parsed.full_commitment_hex, digest());
    assert_eq!(parsed.canonical_string(), original);
}

#[test]
fn append_identity_with_one_colon_round_trips() {
    let original = key("append:part");
    let parsed = parse_bound_v2_key(&original).unwrap();
    assert_eq!(parsed.append_identity, "append:part");
    assert_eq!(parsed.canonical_string(), original);
}

#[test]
fn append_identity_with_multiple_colons_round_trips() {
    let original = key("append:part:subpart:leaf");
    let parsed = parse_bound_v2_key(&original).unwrap();
    assert_eq!(parsed.append_identity, "append:part:subpart:leaf");
    assert_eq!(parsed.full_commitment_hex, digest());
    assert_eq!(parsed.canonical_string(), original);
}

#[test]
fn generator_and_parser_agree_on_colon_identity() {
    // The generator may legally emit a colon-bearing append identity; the
    // P23 parser rejected a key its own generator could produce. P24 fixes
    // the disagreement end to end.
    let intent = af_audit_runtime::integrity::frame_hash("compat", b"intent");
    let binding = PreCommitActionBinding::new(
        "action-colon",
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
        "append:with:colon",
    );
    let generated = binding.bound_idempotency_key();
    let parsed = parse_bound_v2_key(&generated).unwrap();
    assert_eq!(parsed.append_identity, "append:with:colon");
    assert_eq!(parsed.canonical_string(), generated);
}

#[test]
fn non_ascii_and_whitespace_append_identities_are_rejected() {
    assert!(!is_legal_append_identity("append-ä"));
    assert_sav16(parse_bound_v2_key(&key("append-ä")));
    assert_sav16(parse_bound_v2_key(&format!(" {} ", key("append-space"))));
    assert_sav16(parse_bound_v2_key(&key("append space")));
    assert_sav16(parse_bound_v2_key(&key("append\tcontrol")));
}

#[test]
fn empty_append_identity_is_rejected() {
    assert!(!is_legal_append_identity(""));
    assert_sav16(parse_bound_v2_key(&format!("bound-v2:{}", digest())));
}

#[test]
fn digest_length_and_alphabet_are_enforced() {
    assert_sav16(parse_bound_v2_key("bound-v2:append:0123abcd"));
    assert_sav16(parse_bound_v2_key(&format!(
        "bound-v2:append:{}ff",
        "a".repeat(64)
    )));
    assert_sav16(parse_bound_v2_key(&format!(
        "bound-v2:append:{}",
        "g".repeat(64)
    )));
    let mut uppercase = key("append-upper");
    uppercase.replace_range(uppercase.len() - 1..uppercase.len(), "A");
    assert_sav16(parse_bound_v2_key(&uppercase));
}

#[test]
fn unknown_and_legacy_versions_keep_their_codes() {
    let unknown = format!("bound-v9:append:{}", digest());
    assert_eq!(parse_bound_v2_key(&unknown).unwrap_err().code(), "SAV-017");
    let legacy = format!("bound:append:{}", "a".repeat(16));
    assert_eq!(parse_bound_v2_key(&legacy).unwrap_err().code(), "SAV-018");
    assert!(matches!(
        classify_strict(&legacy),
        CommitmentKeyClassification::LegacyTruncated
    ));
}

#[test]
fn repeated_prefix_and_version_nesting_are_rejected() {
    let nested = format!("bound-v2:{}", key("nested"));
    assert_sav16(parse_bound_v2_key(&nested));
    // A V2 marker embedded in the append identity repeats the prefix.
    assert_sav16(parse_bound_v2_key(&key("bound-v2:embedded")));
}

#[test]
fn length_boundary_is_enforced() {
    let at_limit = "a".repeat(MAX_APPEND_IDENTITY_BYTES);
    assert!(is_legal_append_identity(&at_limit));
    assert!(parse_bound_v2_key(&key(&at_limit)).is_ok());
    let over_limit = "a".repeat(MAX_APPEND_IDENTITY_BYTES + 1);
    assert!(!is_legal_append_identity(&over_limit));
    assert_sav16(parse_bound_v2_key(&key(&over_limit)));
}

#[test]
fn distinct_materials_are_not_conflated() {
    let one = parse_bound_v2_key(&key("append:part")).unwrap();
    let other = parse_bound_v2_key(&key("append:part:extra")).unwrap();
    assert_ne!(one.canonical_string(), other.canonical_string());
    assert_ne!(one.append_identity, other.append_identity);
    // Same textual key parsed twice is fully deterministic.
    assert_eq!(parse_bound_v2_key(&key("append:part")).unwrap(), one);
}

#[test]
fn committed_record_with_colon_identity_matches_canonical_key() {
    use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};
    let intent = af_audit_runtime::integrity::frame_hash("compat-record", b"intent");
    let binding = PreCommitActionBinding::new(
        "action-record",
        intent.clone(),
        "run-1",
        1,
        "scope",
        "EXECUTE",
        "resource",
        "g1",
        7,
        "policy/p1",
        2,
        "append:colon:identity",
    );
    let key_stream = AuditStreamKey::new("boundary-c", "repair", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key_stream);
    let ref_hex = af_audit_runtime::integrity::frame_hash("compat-ref", b"g1")
        .as_hex()
        .to_string();
    let evidence = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        "g1",
        &ref_hex,
    )
    .unwrap();
    let core: AuditRecordCore = af_audit_runtime::precommit::bound_record_core(
        &binding,
        "PRE_ACTION_DURABLE",
        "protected:action-record",
        vec![evidence],
    );
    let record = common::protected_append(&mut stream, None, "writer", core);
    af_audit_runtime::precommit::verify_committed_binding(&binding, &record).unwrap();
    let parsed = parse_bound_v2_key(&record.core.idempotency_key).unwrap();
    assert_eq!(parsed.append_identity, "append:colon:identity");
}
