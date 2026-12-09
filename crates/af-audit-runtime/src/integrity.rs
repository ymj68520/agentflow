//! Internal draft audit hash material (`INTERNAL_AUDIT_SHA256_DRAFT`).
//!
//! Every hash here is plain SHA-256 over explicit length-prefixed framing:
//! no string concatenation, no registered HashV1 domain, no signature claim.
//! [`DraftAuditDigest`] and the registered-digest class are distinct types so
//! the two cannot be substituted accidentally (v6 §24.20; P18 task §6.2).

use crate::AuditError;
use sha2::{Digest as _, Sha256};

/// Marker label carried in every projection and type doc.
pub const INTERNAL_AUDIT_SHA256_DRAFT: &str = "INTERNAL_AUDIT_SHA256_DRAFT";

/// A plain SHA-256 digest of internal audit material. This is deliberately
/// not `af_core::DigestRef`: it has no domain and no registry presence.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DraftAuditDigest {
    hex: String,
}

impl DraftAuditDigest {
    /// Wraps an already-computed 64-hex-char digest, validating the shape.
    ///
    /// # Errors
    /// AUV-006 on malformed digest material.
    pub fn from_hex(hex: &str) -> Result<Self, AuditError> {
        let valid = hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
        if valid {
            Ok(Self {
                hex: hex.to_string(),
            })
        } else {
            Err(AuditError::HashMaterialMismatch {
                detail: format!("draft audit digest must be 64 hex chars, got {hex:?}"),
            })
        }
    }

    /// Hex representation.
    #[must_use]
    pub fn as_hex(&self) -> &str {
        &self.hex
    }

    /// The class marker, for projections and guard assertions.
    #[must_use]
    pub const fn class_marker() -> &'static str {
        INTERNAL_AUDIT_SHA256_DRAFT
    }
}

/// Which kind of digest a piece of material claims to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestClass {
    /// Internal draft audit SHA-256 (the only class this crate produces).
    DraftAudit,
    /// A registered HashV1 digest (never produced here).
    RegisteredHashV1,
}

impl DigestClass {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            DigestClass::DraftAudit => INTERNAL_AUDIT_SHA256_DRAFT,
            DigestClass::RegisteredHashV1 => "REGISTERED_HASH_V1",
        }
    }
}

/// AUV-007 guard: audit material must never claim a registered HashV1 domain.
///
/// # Errors
/// AUV-007 when a registered-domain label is used for audit hashing.
pub fn reject_registered_domain_claim(claimed_class: DigestClass) -> Result<(), AuditError> {
    match claimed_class {
        DigestClass::DraftAudit => Ok(()),
        DigestClass::RegisteredHashV1 => Err(AuditError::UnauthorizedDigestDomain {
            detail:
                "audit chains use INTERNAL_AUDIT_SHA256_DRAFT, never a registered HashV1 domain"
                    .to_string(),
        }),
    }
}

/// Hashes one length-prefixed frame: `tag || u32-be(len) || bytes`.
#[must_use]
pub fn frame_hash(tag: &str, bytes: &[u8]) -> DraftAuditDigest {
    let mut hasher = Sha256::new();
    hasher.update(tag.as_bytes());
    let length = u32::try_from(bytes.len()).expect("audit frames fit u32");
    hasher.update(length.to_be_bytes());
    hasher.update(bytes);
    DraftAuditDigest {
        hex: hex::encode(hasher.finalize()),
    }
}

/// Concatenates frames into one deterministic material buffer; each frame is
/// independently length-prefixed so adjacent fields can never be re-parsed
/// ambiguously.
#[must_use]
pub fn framed_material(tag: &str, frames: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(tag.as_bytes());
    for frame in frames {
        let length = u32::try_from(frame.len()).expect("audit frames fit u32");
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(frame);
    }
    out
}

/// Hashes several frames under one tag.
#[must_use]
pub fn hash_frames(tag: &str, frames: &[&[u8]]) -> DraftAuditDigest {
    let material = framed_material(tag, frames);
    frame_hash(tag, &material)
}

/// The genesis digest for one stream: a function of the stream identity, so
/// digests cannot be moved across streams (P18 task §6.3 cross-chain reuse).
#[must_use]
pub fn genesis_digest(stream_identity_material: &str) -> DraftAuditDigest {
    hash_frames(
        "af-audit-runtime/genesis/1-draft",
        &[stream_identity_material.as_bytes()],
    )
}

/// The four integrity verification levels (P18 task §6.4). Claims above the
/// available evidence are refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrityVerificationLevel {
    /// Only the internal hash chain itself is checked.
    ChainInternalConsistency,
    /// A previously trusted head is compared against the current chain.
    TrustedHeadVerification,
    /// A sealed segment Merkle root is checked.
    SegmentSealVerification,
    /// An external anchor is checked (never available in P18).
    ExternalAnchorVerification,
}

impl IntegrityVerificationLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            IntegrityVerificationLevel::ChainInternalConsistency => "CHAIN_INTERNAL_CONSISTENCY",
            IntegrityVerificationLevel::TrustedHeadVerification => "TRUSTED_HEAD_VERIFICATION",
            IntegrityVerificationLevel::SegmentSealVerification => "SEGMENT_SEAL_VERIFICATION",
            IntegrityVerificationLevel::ExternalAnchorVerification => {
                "EXTERNAL_ANCHOR_VERIFICATION"
            }
        }
    }
}

/// Recorded wherever a full-rewrite/tamper-proof claim cannot be backed.
pub const UNVERIFIED_WITHOUT_TRUSTED_ANCHOR: &str = "UNVERIFIED_WITHOUT_TRUSTED_ANCHOR";

/// AUV-008 guard: without a trusted head/seal/anchor the implementation must
/// not claim that every deletion or a full-chain rewrite is detectable.
///
/// # Errors
/// AUV-008 on an overstated integrity claim.
pub fn reject_tamper_proof_claim(
    claim: &str,
    available_level: IntegrityVerificationLevel,
) -> Result<(), AuditError> {
    let overstated = matches!(claim, "TAMPER_PROOF" | "ALL_DELETIONS_DETECTABLE")
        || (claim == "EXTERNAL_ANCHOR_VERIFIED"
            && available_level != IntegrityVerificationLevel::ExternalAnchorVerification);
    if overstated {
        Err(AuditError::IntegrityClaimWithoutAnchor {
            detail: format!(
                "{claim} is not supported at level {}; boundary: {UNVERIFIED_WITHOUT_TRUSTED_ANCHOR}",
                available_level.as_str()
            ),
        })
    } else {
        Ok(())
    }
}
