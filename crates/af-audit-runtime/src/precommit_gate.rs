//! P27 canonical pre-commit enforcement (INV-P27-03).
//!
//! P26 proved a non-canonical commitment cannot obtain a witness, but the
//! non-canonical record could still reach an in-model `ModelCommitFact`
//! first: witness rejection is a second line of defense, not a pre-commit
//! gate. This module moves the canonical binding verification *before* the
//! model commit. A protected authorization record can only enter the commit
//! machinery as a sealed [`VerifiedPreCommitRecord`], whose construction
//! runs the strict parser, the full-width commitment check and the
//! record/key consistency check up front. A rejected record therefore never
//! produces `MODEL_COMMIT_FACT_CREATED`, regardless of later witness
//! behavior.

use crate::commitment_canonical::{CommitmentKeyClassification, classify_strict};
use crate::commitment_producer::ValidatedAppendIdentity;
use crate::evidence::PrimaryEvidenceRef;
use crate::precommit::PreCommitActionBinding;
use crate::stream::{AuditRecordCore, is_protected_category};
use crate::tbv::TrustedBoundaryError;

/// The verdict of one pre-commit canonical verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanonicalPreCommitVerdict {
    /// The record material is canonical and may enter the protected path.
    Accepted,
    /// Verification failed; the carried code names the violation.
    Rejected,
}

impl CanonicalPreCommitVerdict {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "CANONICAL_PRE_COMMIT_ACCEPTED",
            Self::Rejected => "CANONICAL_PRE_COMMIT_REJECTED",
        }
    }
}

/// Sealed record material verified before the model commit. Private fields:
/// the only construction path is [`Self::verify`], so a non-canonical key,
/// a legacy truncated commitment or a record/key mismatch can never reach
/// the protected commit entry in this type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPreCommitRecord {
    record_type: String,
    narrative_category: String,
    idempotency_key: String,
    append_identity: String,
    commitment_hex: String,
    evidence: Vec<PrimaryEvidenceRef>,
}

impl VerifiedPreCommitRecord {
    /// Verifies the binding/identity/material before any commit fact exists.
    ///
    /// # Errors
    /// TBV-019 non-canonical, TBV-020 legacy, TBV-021 unknown version,
    /// TBV-022 record/key mismatch, TBV-018 non-protected category misuse.
    pub fn verify(
        binding: &PreCommitActionBinding,
        identity: &ValidatedAppendIdentity,
        record_type: &str,
        narrative_category: &str,
        evidence: Vec<PrimaryEvidenceRef>,
    ) -> Result<Self, TrustedBoundaryError> {
        if !is_protected_category(record_type) {
            return Err(TrustedBoundaryError::DirectProtectedAppend {
                detail: format!(
                    "pre-commit gate only serves protected categories; {record_type} is general (TBV-018)"
                ),
            });
        }
        binding.require_complete().map_err(|error| {
            TrustedBoundaryError::PreCommitRecordKeyMismatch {
                detail: format!("incomplete binding at pre-commit gate: {error} (TBV-022)"),
            }
        })?;
        // The producer and the strict parser share one legal-domain rule.
        let canonical = binding
            .canonical_idempotency_key(identity)
            .map_err(|error| TrustedBoundaryError::NoncanonicalPreCommit {
                detail: format!("producer rejected the material: {error} (TBV-019)"),
            })?;
        let key = canonical.as_str().to_string();
        match classify_strict(&key) {
            CommitmentKeyClassification::CanonicalV2(parsed) => {
                // The embedded commitment must equal the binding's own
                // recomputed commitment: no post-commit rebinding possible.
                let expected = binding.commitment();
                if parsed.full_commitment_hex != expected {
                    return Err(TrustedBoundaryError::PreCommitRecordKeyMismatch {
                        detail: format!(
                            "embedded commitment {} differs from binding commitment {} (TBV-022)",
                            parsed.full_commitment_hex, expected
                        ),
                    });
                }
                Ok(Self {
                    record_type: record_type.to_string(),
                    narrative_category: narrative_category.to_string(),
                    idempotency_key: key,
                    append_identity: canonical.append_identity().to_string(),
                    commitment_hex: parsed.full_commitment_hex,
                    evidence,
                })
            }
            CommitmentKeyClassification::LegacyTruncated => {
                Err(TrustedBoundaryError::LegacyPreCommitAuthorization {
                    detail: "legacy truncated commitment cannot authorize a new record (TBV-020)"
                        .to_string(),
                })
            }
            CommitmentKeyClassification::Unknown => {
                Err(TrustedBoundaryError::UnknownPreCommitVersion {
                    detail: format!("unknown commitment version in key {key} (TBV-021)"),
                })
            }
            CommitmentKeyClassification::Invalid(code) => {
                Err(TrustedBoundaryError::NoncanonicalPreCommit {
                    detail: format!("strict parser rejected key {key}: {code} (TBV-019)"),
                })
            }
        }
    }

    /// The canonical idempotency key.
    #[must_use]
    pub fn idempotency_key(&self) -> &str {
        &self.idempotency_key
    }

    /// The validated append identity embedded in the key.
    #[must_use]
    pub fn append_identity(&self) -> &str {
        &self.append_identity
    }

    /// The full-width embedded commitment.
    #[must_use]
    pub fn commitment_hex(&self) -> &str {
        &self.commitment_hex
    }

    /// Verified record category.
    #[must_use]
    pub fn record_type(&self) -> &str {
        &self.record_type
    }

    /// Verified narrative category.
    #[must_use]
    pub fn narrative_category(&self) -> &str {
        &self.narrative_category
    }

    /// Primary evidence identities sealed into the verified record.
    #[must_use]
    pub fn evidence_identities(&self) -> Vec<&str> {
        self.evidence
            .iter()
            .map(|reference| reference.identity_reference.as_str())
            .collect()
    }

    /// Materializes the verified record core for the protected append.
    #[must_use]
    pub fn as_core(&self) -> AuditRecordCore {
        AuditRecordCore {
            record_type: self.record_type.clone(),
            primary_evidence_refs: self.evidence.clone(),
            narrative_category: self.narrative_category.clone(),
            idempotency_key: self.idempotency_key.clone(),
        }
    }
}
