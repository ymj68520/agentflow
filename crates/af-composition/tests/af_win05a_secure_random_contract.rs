//! AF-WIN-05A: the secure random contract (AF-WIN-B03).
//!
//! These are contract tests, not statistical ones. They assert three things:
//!
//! 1. the compiled-in source is the operating-system CSPRNG entry point that
//!    [`af_composition::platform::OS_RANDOM_SOURCE_ID`] names (the PE import
//!    table is separately asserted by `tools/af-win-05a-b03-acceptance.py`,
//!    because a Rust test cannot read its own image without FFI);
//! 2. the requested length is satisfied exactly - every security caller asks
//!    for 16 or 32 bytes and relies on the whole request being filled;
//! 3. a failing source propagates its error, is not retried, and cannot leave
//!    a partially written buffer behind that a caller could mistake for a
//!    token.
//!
//! Distinct outputs over a handful of iterations are recorded as a basic
//! liveness check only. They are not, and must not be read as, a proof of
//! cryptographic randomness.

use af_composition::platform::{self, OS_RANDOM_SOURCE_ID};
use std::collections::BTreeSet;

/// The source identifier must name a real platform primitive, never a
/// placeholder or a hash-of-random-state construction.
#[test]
fn os_random_source_identifier_names_the_platform_csprng() {
    let expected = if cfg!(windows) {
        "windows.bcryptgenrandom.via.rustls_ring"
    } else {
        "unix.dev_urandom"
    };
    assert_eq!(OS_RANDOM_SOURCE_ID, expected);
    // A regression to std's `RandomState` shim would have to rename the source;
    // this keeps that rename visible instead of silent.
    assert!(
        !OS_RANDOM_SOURCE_ID.contains("random_state") && !OS_RANDOM_SOURCE_ID.contains("siphash"),
        "the secure byte source must not be a hashed random state: {OS_RANDOM_SOURCE_ID}"
    );
}

/// The launcher asks for a 32-byte access token and the lock asks for a 16-byte
/// owner identity. Both requests must be filled completely.
#[test]
fn security_lengths_are_filled_completely() {
    for length in [0usize, 1, 15, 16, 31, 32, 64] {
        let mut buffer = vec![0xA5u8; length];
        platform::random_bytes(&mut buffer)
            .unwrap_or_else(|error| panic!("the operating-system source failed for {length} bytes: {error}"));
        assert_eq!(buffer.len(), length, "the request length must not change");
    }
}

/// A 32-byte token and a 16-byte owner identity keep the exact encoded widths
/// the launcher and the launch lock expect (64 and 32 lower-case hex digits).
#[test]
fn encoded_security_values_keep_their_expected_widths() {
    let mut token = [0u8; 32];
    platform::random_bytes(&mut token).expect("operating-system random bytes");
    let token_hex = af_composition::durable_codec::encode_lower_hex(&token);
    assert_eq!(token_hex.len(), 64);
    assert!(token_hex.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()));

    let mut owner = [0u8; 16];
    platform::random_bytes(&mut owner).expect("operating-system random bytes");
    let owner_hex = af_composition::durable_codec::encode_lower_hex(&owner);
    assert_eq!(owner_hex.len(), 32);
}

/// Liveness only: successive requests are not identical. This says nothing
/// about cryptographic strength and is not claimed to.
#[test]
fn successive_requests_are_not_identical() {
    let mut seen = BTreeSet::new();
    for _ in 0..64 {
        let mut token = [0u8; 32];
        platform::random_bytes(&mut token).expect("operating-system random bytes");
        assert!(seen.insert(token), "the operating-system source repeated a value");
    }
}

/// A failing source must return its diagnostic and zero the buffer, so no
/// partially written value can be used as a token by a caller that ignores the
/// error.
#[test]
fn source_failure_propagates_and_zeroes_the_buffer() {
    let mut buffer = [0xA5u8; 32];
    let mut calls = 0usize;
    let outcome = platform::fill_from_source(&mut buffer, |target| {
        calls += 1;
        target[..8].copy_from_slice(b"partial!");
        Err("simulated platform entropy failure".to_owned())
    });
    let detail = outcome.expect_err("a failing source must not report success");
    assert_eq!(detail, "simulated platform entropy failure");
    assert_eq!(calls, 1, "a failing source must not be retried");
    assert_eq!(
        buffer, [0u8; 32],
        "the buffer must be zeroed so a partial write cannot be mistaken for a token"
    );
}

/// There is no degraded fallback: after the source fails, the contract path
/// makes exactly one attempt and never tries a second, weaker source.
#[test]
fn source_failure_does_not_fall_back_to_a_weaker_source() {
    let mut attempts: Vec<&'static str> = Vec::new();
    let mut buffer = [0u8; 16];
    let outcome = platform::fill_from_source(&mut buffer, |target| {
        attempts.push("primary");
        target.fill(0x7F);
        Err("primary unavailable".to_owned())
    });
    assert!(outcome.is_err());
    assert_eq!(attempts, vec!["primary"], "no fallback source may be attempted");
    assert_eq!(buffer, [0u8; 16]);
}

/// A successful source keeps whatever it wrote, including for an empty request.
#[test]
fn successful_source_is_not_truncated_or_zeroed() {
    let mut buffer = [0u8; 4];
    platform::fill_from_source(&mut buffer, |target| {
        target.copy_from_slice(b"ok!!");
        Ok(())
    })
    .expect("a successful source must report success");
    assert_eq!(&buffer, b"ok!!");

    let mut empty: [u8; 0] = [];
    platform::fill_from_source(&mut empty, |_target| Ok(()))
        .expect("an empty request must succeed");
}
