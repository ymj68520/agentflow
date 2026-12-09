//! P25 commitment producer/parser closure (INV-P25-03).
//!
//! The P24 parser already enforces a legal key domain; P25 closes the
//! producer side so illegal append identities cannot even enter a
//! committable record. [`ValidatedAppendIdentity`] and
//! [`CanonicalBoundCommitmentKey`] are the only construction paths into
//! canonical commitment material, and both use the *same* rule the parser
//! uses ([`crate::commitment_canonical::is_legal_append_identity`]).

use crate::commitment_canonical::{
    ParsedCommitmentKey, is_legal_append_identity, parse_bound_v2_key,
};
use crate::ftv::FreshnessTransactionError;
use crate::precommit::BOUND_V2_KEY_PREFIX;
use crate::precommit::PreCommitActionBinding;

/// An append identity guaranteed to satisfy the single legal-domain rule.
/// Private inner value: the only constructor is fallible and rejects
/// empty, over-long, non-ASCII, whitespace or control-containing input.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ValidatedAppendIdentity(String);

impl ValidatedAppendIdentity {
    /// Validates and seals an append identity.
    ///
    /// # Errors
    /// FTV-016 when the input is outside the legal domain.
    pub fn new(value: &str) -> Result<Self, FreshnessTransactionError> {
        if !is_legal_append_identity(value) {
            return Err(FreshnessTransactionError::InvalidAppendIdentityAtProducer {
                detail: format!(
                    "append identity rejected at producer: {value:?} (legal: 1..=256 printable ASCII, no spaces)"
                ),
            });
        }
        Ok(Self(value.to_string()))
    }

    /// The validated identity text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ValidatedAppendIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A canonical V2 commitment key guaranteed to parse back to the same
/// identity and digest. Constructed only from a validated identity and a
/// full-width lowercase-hex digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalBoundCommitmentKey {
    key: String,
    append_identity: String,
    commitment_hex: String,
}

impl CanonicalBoundCommitmentKey {
    /// Encodes the canonical key after validating both inputs.
    ///
    /// # Errors
    /// FTV-016 for an illegal identity and FTV-018 for a non-canonical digest.
    pub fn encode(
        identity: &ValidatedAppendIdentity,
        commitment_hex: &str,
    ) -> Result<Self, FreshnessTransactionError> {
        if commitment_hex.len() != 64
            || !commitment_hex
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(FreshnessTransactionError::NoncanonicalCommittedKey {
                detail: "commitment must be exactly 64 lowercase hex characters".to_string(),
            });
        }
        let key = format!(
            "{}:{}:{}",
            BOUND_V2_KEY_PREFIX,
            identity.as_str(),
            commitment_hex
        );
        // Prove producer/parser equivalence immediately.
        let parsed = parse_bound_v2_key(&key).map_err(|error| {
            FreshnessTransactionError::GeneratorParserDomainMismatch {
                detail: format!("produced key failed its own parser: {error}"),
            }
        })?;
        if parsed.append_identity != identity.as_str()
            || parsed.full_commitment_hex != commitment_hex
        {
            return Err(FreshnessTransactionError::GeneratorParserDomainMismatch {
                detail: "canonical key round-trip mismatch".to_string(),
            });
        }
        Ok(Self {
            key,
            append_identity: identity.as_str().to_string(),
            commitment_hex: commitment_hex.to_string(),
        })
    }

    /// The canonical key text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.key
    }

    /// Embedded validated append identity.
    #[must_use]
    pub fn append_identity(&self) -> &str {
        &self.append_identity
    }

    /// Embedded full-width commitment digest.
    #[must_use]
    pub fn commitment_hex(&self) -> &str {
        &self.commitment_hex
    }

    /// Re-parses the key; always succeeds for a canonical instance.
    #[must_use]
    pub fn parse(&self) -> ParsedCommitmentKey {
        parse_bound_v2_key(&self.key).expect("canonical key is guaranteed parseable")
    }
}

impl std::fmt::Display for CanonicalBoundCommitmentKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.key)
    }
}

impl PreCommitActionBinding {
    /// Canonical V2 idempotency key from a validated producer identity.
    /// Unlike [`Self::bound_idempotency_key`], this path cannot emit a key
    /// the strict parser would reject.
    ///
    /// # Errors
    /// FTV-018 if the binding's own commitment is unexpectedly non-canonical.
    pub fn canonical_idempotency_key(
        &self,
        identity: &ValidatedAppendIdentity,
    ) -> Result<CanonicalBoundCommitmentKey, FreshnessTransactionError> {
        let commitment_hex = self.commitment();
        CanonicalBoundCommitmentKey::encode(identity, &commitment_hex)
    }
}
