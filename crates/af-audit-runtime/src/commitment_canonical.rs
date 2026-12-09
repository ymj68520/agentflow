//! P23 commitment key canonicalization (INV-P23-04), with the P24
//! compatibility repair (INV-P24-03).
//!
//! The full-width V2 commitment key has a strict versioned structured
//! encoding (K-B): `bound-v2:<append-identity>:<64-lowercase-hex>`.
//! Parsing is total and fail-closed: mixed case, whitespace, unknown
//! versions and truncated commitments are rejected. Since P24 the digest
//! boundary is the last colon, so a legal append identity may itself
//! contain interior colons; the fixed-width 64-hex tail keeps the parse
//! unambiguous and the encode/decode round-trip exact.

use crate::precommit::{BOUND_KEY_PREFIX, BOUND_V2_KEY_PREFIX};
use crate::sav::StoreAuthorityError;

/// A successfully parsed, canonical V2 commitment key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommitmentKey {
    /// Version marker (always the V2 draft marker).
    pub version: String,
    /// The bound audit append identity.
    pub append_identity: String,
    /// Full-width 64-hex-char commitment.
    pub full_commitment_hex: String,
}

impl ParsedCommitmentKey {
    /// Reconstructs the canonical string form.
    #[must_use]
    pub fn canonical_string(&self) -> String {
        format!(
            "{}:{}:{}",
            self.version, self.append_identity, self.full_commitment_hex
        )
    }
}

/// Maximum legal append-identity length in bytes. The bound keeps the
/// canonical key domain finite and the round-trip property testable.
pub const MAX_APPEND_IDENTITY_BYTES: usize = 256;

fn is_lowercase_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Legal V2 append-identity domain (P24 compatibility fix): non-empty
/// printable ASCII (0x21..=0x7E), no spaces, control characters or
/// non-ASCII bytes, at most [`MAX_APPEND_IDENTITY_BYTES`]. Interior colons
/// are legal, which is why parsing must split at the *last* separator.
#[must_use]
pub fn is_legal_append_identity(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_APPEND_IDENTITY_BYTES
        && value.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

/// Strictly parses a full-width V2 commitment key.
///
/// P24: the digest boundary is the *last* colon (`rsplit_once`), so an
/// append identity containing interior colons round-trips instead of
/// being misread as a structural separator. The fixed-width 64-hex digest
/// at the tail makes this parse unambiguous within the legal key domain;
/// no V3 length-prefixed encoding is needed.
///
/// # Errors
/// SAV-016 on any non-canonical encoding; SAV-017 for unknown versions;
/// SAV-018 when a legacy truncated key is presented for V2 authority.
pub fn parse_bound_v2_key(key: &str) -> Result<ParsedCommitmentKey, StoreAuthorityError> {
    // Fail closed on whitespace first.
    if key.trim() != key {
        return Err(StoreAuthorityError::CommitmentNonCanonicalEncoding {
            detail: "commitment key contains leading/trailing whitespace".to_string(),
        });
    }
    // Version classification precedes structural checks so legacy and
    // unknown versions get their dedicated codes rather than SAV-016.
    // The legacy V1 marker is the exact `bound:` key prefix; a different
    // `bound-*` token (e.g. bound-v9) is an unknown version instead.
    if key.starts_with(&format!("{BOUND_KEY_PREFIX}:")) {
        return Err(StoreAuthorityError::LegacyCommitmentAuthorization {
            detail: "legacy truncated commitment cannot authorize a new action".to_string(),
        });
    }
    if !key.starts_with(BOUND_V2_KEY_PREFIX) {
        return Err(StoreAuthorityError::CommitmentUnknownVersion {
            detail: format!("unknown commitment version in key: {key}"),
        });
    }
    if key.matches(BOUND_V2_KEY_PREFIX).count() != 1 {
        return Err(StoreAuthorityError::CommitmentNonCanonicalEncoding {
            detail: "commitment key must contain exactly one V2 prefix".to_string(),
        });
    }
    let Some(rest) = key.strip_prefix(&format!("{BOUND_V2_KEY_PREFIX}:")) else {
        return Err(StoreAuthorityError::CommitmentUnknownVersion {
            detail: format!("unknown commitment version in key: {key}"),
        });
    };
    // The digest is the fixed-width final section. Splitting at the last
    // separator preserves every interior colon inside the append identity.
    let Some((append_identity, commitment)) = rest.rsplit_once(':') else {
        return Err(StoreAuthorityError::CommitmentNonCanonicalEncoding {
            detail: "V2 key must carry an append identity and a commitment".to_string(),
        });
    };
    if !is_legal_append_identity(append_identity) {
        return Err(StoreAuthorityError::CommitmentNonCanonicalEncoding {
            detail: "append identity must be 1..=256 printable ASCII bytes without spaces"
                .to_string(),
        });
    }
    if !is_lowercase_hex(commitment) {
        return Err(StoreAuthorityError::CommitmentNonCanonicalEncoding {
            detail: "commitment must be exactly 64 lowercase hex characters (256-bit)".to_string(),
        });
    }
    Ok(ParsedCommitmentKey {
        version: BOUND_V2_KEY_PREFIX.to_string(),
        append_identity: append_identity.to_string(),
        full_commitment_hex: commitment.to_string(),
    })
}

/// Classifies a key and fails closed when it is neither a known version
/// nor structurally parseable.
#[must_use]
pub fn classify_strict(key: &str) -> CommitmentKeyClassification {
    if key.starts_with(BOUND_V2_KEY_PREFIX) {
        match parse_bound_v2_key(key) {
            Ok(parsed) => CommitmentKeyClassification::CanonicalV2(parsed),
            Err(error) => CommitmentKeyClassification::Invalid(error.code().to_string()),
        }
    } else if key.starts_with(BOUND_KEY_PREFIX) {
        CommitmentKeyClassification::LegacyTruncated
    } else {
        CommitmentKeyClassification::Unknown
    }
}

/// Strict classification outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitmentKeyClassification {
    /// Canonical V2 key parsed successfully.
    CanonicalV2(ParsedCommitmentKey),
    /// P21 truncated key, readable but not authorizing.
    LegacyTruncated,
    /// Unknown version, fail closed.
    Unknown,
    /// Malformed known-version key with a stable SAV code.
    Invalid(String),
}
