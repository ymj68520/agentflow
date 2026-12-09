//! P23 commitment canonicalization tests (INV-P23-04).
//!
//! Strict K-B structured encoding: fail-closed parsing for mixed case,
//! whitespace, extra separators, unknown versions and legacy keys.

use af_audit_runtime::commitment_canonical::{
    CommitmentKeyClassification, classify_strict, parse_bound_v2_key,
};
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::sav::StoreAuthorityError;

mod common;

fn binding() -> PreCommitActionBinding {
    common::precommit_binding("action-canon", "append-canon")
}

#[test]
fn canonical_v2_key_round_trips() {
    let b = binding();
    let key = b.bound_idempotency_key();
    let parsed = parse_bound_v2_key(&key).unwrap();
    assert_eq!(parsed.version, "bound-v2");
    assert_eq!(parsed.append_identity, "append-canon");
    assert_eq!(parsed.full_commitment_hex.len(), 64);
    // Canonical reconstruction is byte-identical.
    assert_eq!(parsed.canonical_string(), key);
}

#[test]
fn legacy_truncated_key_is_rejected_for_v2_authority() {
    let b = binding();
    let legacy = b.legacy_bound_idempotency_key();
    let error = parse_bound_v2_key(&legacy).unwrap_err();
    assert_eq!(error.code(), "SAV-018");
    assert_eq!(
        classify_strict(&legacy),
        CommitmentKeyClassification::LegacyTruncated
    );
}

#[test]
fn unknown_version_fails_closed() {
    let error = parse_bound_v2_key(
        "bound-v9:append:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    )
    .unwrap_err();
    assert_eq!(error.code(), "SAV-017");
    assert_eq!(
        classify_strict("some-unknown:append:abc"),
        CommitmentKeyClassification::Unknown
    );
}

#[test]
fn uppercase_hex_is_non_canonical() {
    let b = binding();
    let mut key = b.bound_idempotency_key();
    // Force an uppercase hex character into the digest section.
    key.replace_range(key.len() - 1..key.len(), "A");
    let error = parse_bound_v2_key(&key).unwrap_err();
    assert_eq!(error.code(), "SAV-016");
}

#[test]
fn whitespace_and_extra_separators_are_rejected() {
    let b = binding();
    let key = b.bound_idempotency_key();
    let padded = format!(" {key} ");
    assert_eq!(parse_bound_v2_key(&padded).unwrap_err().code(), "SAV-016");
    let extra_separator = format!("{key}:extra");
    assert_eq!(
        parse_bound_v2_key(&extra_separator).unwrap_err().code(),
        "SAV-016"
    );
}

#[test]
fn wrong_digest_length_is_rejected() {
    let short = "bound-v2:append:0123abcd";
    assert_eq!(parse_bound_v2_key(short).unwrap_err().code(), "SAV-016");
    let long = format!("bound-v2:append:{}ff", "a".repeat(64));
    assert_eq!(parse_bound_v2_key(&long).unwrap_err().code(), "SAV-016");
}

#[test]
fn empty_append_identity_is_rejected() {
    let key = format!("bound-v2::{}", "a".repeat(64));
    let error = parse_bound_v2_key(&key).unwrap_err();
    assert_eq!(error.code(), "SAV-016");
}

#[test]
fn repeated_prefix_is_rejected() {
    let b = binding();
    let duplicated = format!("bound-v2:{}", b.bound_idempotency_key());
    let error = parse_bound_v2_key(&duplicated).unwrap_err();
    assert_eq!(error.code(), "SAV-016");
}

#[test]
fn invalid_hex_characters_are_rejected() {
    let key = format!("bound-v2:append:{}", "g".repeat(64));
    let error = parse_bound_v2_key(&key).unwrap_err();
    assert_eq!(error.code(), "SAV-016");
}

#[test]
fn canonical_v2_classification_succeeds() {
    let b = binding();
    match classify_strict(&b.bound_idempotency_key()) {
        CommitmentKeyClassification::CanonicalV2(parsed) => {
            assert_eq!(parsed.full_commitment_hex, b.commitment());
        }
        other => panic!("expected canonical V2, got {other:?}"),
    }
}

#[test]
fn sav_error_codes_are_stable() {
    let error = StoreAuthorityError::CommitmentNonCanonicalEncoding {
        detail: String::new(),
    };
    assert_eq!(error.code(), "SAV-016");
}
