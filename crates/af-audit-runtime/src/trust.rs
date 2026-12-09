//! Trusted head references and assurance-level hardening (P19 task §8).
//!
//! P18 allowed any string label to upgrade a seal's trust level. P19
//! replaces that with a full [`TrustedHeadReference`]: an independent
//! expected head (digest + sequence + provenance + fixed version).
//! Authenticated and externally anchored levels have no constructor and
//! remain unreachable.

use crate::hardening::{HardeningError, HeadAssuranceLevel};
use crate::integrity::DraftAuditDigest;
use crate::stream::{AuditSeq, AuditStream, AuditStreamKey};

/// Fixed test-only provenance marker; production provenance has no
/// constructor in this crate.
pub const TEST_REFERENCE_PROVENANCE: &str = "TEST_ONLY_TRUSTED_REFERENCE";

/// An independent trusted reference for one stream's head. It is built
/// from expected values held outside the chain under test, never from the
/// chain itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedHeadReference {
    /// Stream the reference applies to.
    pub stream: AuditStreamKey,
    /// Independently expected head digest.
    pub expected_head_digest: DraftAuditDigest,
    /// Independently expected head sequence.
    pub expected_seq: AuditSeq,
    /// Provenance label (fixed test-only marker in P19).
    pub provenance: String,
    /// Fixed reference version.
    pub reference_version: u64,
}

impl TrustedHeadReference {
    /// Constructs and validates a test-only reference.
    ///
    /// # Errors
    /// AHV-012 when any required independent field is missing or the
    /// provenance is not the fixed test marker; AHV-013 on an attempt to
    /// claim authenticated/externally anchored provenance.
    pub fn new_test_reference(
        stream: AuditStreamKey,
        expected_head_digest: DraftAuditDigest,
        expected_seq: AuditSeq,
        reference_version: u64,
    ) -> Result<Self, HardeningError> {
        if expected_seq.raw() == 0 || expected_head_digest.as_hex().is_empty() {
            return Err(HardeningError::AnchorWithoutExpectedHead {
                detail: "a trusted reference requires an independent expected head".to_string(),
            });
        }
        Ok(Self {
            stream,
            expected_head_digest,
            expected_seq,
            provenance: TEST_REFERENCE_PROVENANCE.to_string(),
            reference_version,
        })
    }

    /// Explicit rejection of authenticated-head claims. No real signature
    /// verification exists in P19.
    ///
    /// # Errors
    /// AHV-013 always.
    pub fn authenticated(_stream: AuditStreamKey) -> Result<Self, HardeningError> {
        Err(HardeningError::SelfCheckMasqueradesAuthenticatedHead {
            detail: "authenticated head verification has no trust root in P19".to_string(),
        })
    }

    /// Explicit rejection of external-anchor claims. No external service
    /// is connected in P19.
    ///
    /// # Errors
    /// AHV-013 always.
    pub fn external_anchor(_stream: AuditStreamKey) -> Result<Self, HardeningError> {
        Err(HardeningError::SelfCheckMasqueradesAuthenticatedHead {
            detail: "external anchor verification is unavailable in P19".to_string(),
        })
    }

    /// P20 lifecycle check: the reference version must still be the
    /// current independent commitment. An expired or version-conflicting
    /// reference cannot pin a new segment or recovery decision.
    ///
    /// # Errors
    /// AHV-012 when the reference version is stale.
    pub fn check_current(&self, current_reference_version: u64) -> Result<(), HardeningError> {
        if self.reference_version != current_reference_version {
            return Err(HardeningError::AnchorWithoutExpectedHead {
                detail: format!(
                    "trusted reference version {} is stale; current is {current_reference_version}",
                    self.reference_version
                ),
            });
        }
        Ok(())
    }

    /// P20 combined lifecycle check: the reference version must be current
    /// and the stream must match the independent reference.
    ///
    /// # Errors
    /// AHV-012 on stale version or any stream/seq/digest mismatch.
    pub fn verify_stream_at(
        &self,
        stream: &AuditStream,
        current_reference_version: u64,
    ) -> Result<HeadAssuranceLevel, HardeningError> {
        self.check_current(current_reference_version)?;
        self.verify_stream(stream)
    }

    /// Verifies a stream against this independent reference.
    ///
    /// # Errors
    /// AHV-012 on stream/seq/digest mismatch; AUV-005 when the chain itself
    /// is internally inconsistent.
    pub fn verify_stream(
        &self,
        stream: &AuditStream,
    ) -> Result<HeadAssuranceLevel, HardeningError> {
        // Chain self-consistency is the baseline and must hold first.
        stream
            .verify_chain()
            .map_err(|error| HardeningError::AnchorWithoutExpectedHead {
                detail: format!("chain self-check failed: {error:?}"),
            })?;

        if stream.key() != &self.stream {
            return Err(HardeningError::AnchorWithoutExpectedHead {
                detail: "reference targets a different stream".to_string(),
            });
        }
        let Some(head) = stream.head() else {
            return Err(HardeningError::AnchorWithoutExpectedHead {
                detail: "empty stream cannot match a trusted head".to_string(),
            });
        };
        if head.seq != self.expected_seq || head.digest != self.expected_head_digest {
            return Err(HardeningError::AnchorWithoutExpectedHead {
                detail: "stream head does not match the independent trusted reference".to_string(),
            });
        }
        Ok(HeadAssuranceLevel::TestReferenceMatched)
    }
}

/// Assurance evaluation when no trusted reference exists.
///
/// # Errors
/// AHV-013 on any claim above chain self-consistency.
pub fn evaluate_unpinned(
    claimed: HeadAssuranceLevel,
) -> Result<HeadAssuranceLevel, HardeningError> {
    match claimed {
        HeadAssuranceLevel::ChainSelfConsistent => Ok(claimed),
        HeadAssuranceLevel::TestReferencePinned
        | HeadAssuranceLevel::TestReferenceMatched
        | HeadAssuranceLevel::AuthenticatedHeadVerified
        | HeadAssuranceLevel::ExternallyAnchoredHeadVerified => {
            Err(HardeningError::SelfCheckMasqueradesAuthenticatedHead {
                detail: format!(
                    "level {} requires an independent trusted reference",
                    claimed.as_str()
                ),
            })
        }
    }
}

/// The attack-model boundary recorded in every trust projection (P19
/// task §8.4): an attacker able to rewrite both the chain and every local
/// reference cannot be detected by internal hashing alone.
pub const TRUST_BOUNDARY: &str = "UNVERIFIED_WITHOUT_INDEPENDENT_TRUSTED_REFERENCE";
