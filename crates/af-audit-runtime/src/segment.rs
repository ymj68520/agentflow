//! Sealed segment candidates with an internal draft Merkle tree.
//!
//! All algorithm details (leaf/internal framing, ordering, odd-leaf
//! promotion, empty segment root) are explicitly fixed INTERNAL DRAFT
//! rules. Signatures and external anchors are not implemented; ordinary
//! SHA-256 hashes are never presented as signatures (P18 task §7.4).

use crate::AuditError;
use crate::integrity::{DraftAuditDigest, IntegrityVerificationLevel, frame_hash, hash_frames};
use crate::stream::{AuditSeq, AuditStreamKey};

/// Signature status marker.
pub const SIGNATURE_NOT_IMPLEMENTED: &str = "SIGNATURE_NOT_IMPLEMENTED";
/// External anchor status marker.
pub const EXTERNAL_ANCHOR_NOT_AVAILABLE: &str = "EXTERNAL_ANCHOR_NOT_AVAILABLE";
/// Test-only trusted anchor marker.
pub const TEST_ONLY_TRUST_ANCHOR: &str = "TEST_ONLY_TRUST_ANCHOR";

fn leaf_digest(record_digest_hex: &str) -> DraftAuditDigest {
    frame_hash(
        "af-audit-runtime/merkle-leaf/1-draft",
        record_digest_hex.as_bytes(),
    )
}

fn internal_digest(left: &DraftAuditDigest, right: &DraftAuditDigest) -> DraftAuditDigest {
    hash_frames(
        "af-audit-runtime/merkle-node/1-draft",
        &[left.as_hex().as_bytes(), right.as_hex().as_bytes()],
    )
}

/// Computes the draft Merkle root over record digest hexes.
///
/// Fixed rules:
/// - leaves are individually framed;
/// - each internal level pairs left/right in ascending index order;
/// - an odd last node is promoted unchanged (no invented duplication);
/// - an empty segment has a dedicated empty root.
#[must_use]
pub fn merkle_root(record_digest_hexes: &[String]) -> DraftAuditDigest {
    if record_digest_hexes.is_empty() {
        return frame_hash("af-audit-runtime/merkle-empty/1-draft", b"empty-segment");
    }
    let mut level: Vec<DraftAuditDigest> = record_digest_hexes
        .iter()
        .map(|hex| leaf_digest(hex))
        .collect();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut index = 0;
        while index < level.len() {
            if index + 1 < level.len() {
                next.push(internal_digest(&level[index], &level[index + 1]));
                index += 2;
            } else {
                // Odd last node: promote unchanged.
                next.push(level[index].clone());
                index += 1;
            }
        }
        level = next;
    }
    level
        .into_iter()
        .next()
        .expect("non-empty level has a root")
}

/// One sealed-segment candidate over a contiguous seq range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditSegmentCandidate {
    /// Owning stream.
    pub stream: AuditStreamKey,
    /// First sequence (inclusive).
    pub start_seq: AuditSeq,
    /// Last sequence (inclusive).
    pub end_seq: AuditSeq,
    /// Record digests in seq order.
    pub record_digests: Vec<String>,
    /// Merkle root over the records.
    pub merkle_root: DraftAuditDigest,
    /// Previous segment root, or the stream genesis for the first segment.
    pub previous_segment_digest: DraftAuditDigest,
}

impl AuditSegmentCandidate {
    /// Builds a segment, fixing the range and recomputing the root.
    ///
    /// # Errors
    /// AUV-009 on a discontinuous/empty range or a digest-count mismatch.
    pub fn new(
        stream: AuditStreamKey,
        start_seq: AuditSeq,
        end_seq: AuditSeq,
        record_digests: Vec<String>,
        previous_segment_digest: DraftAuditDigest,
    ) -> Result<Self, AuditError> {
        if end_seq.raw() < start_seq.raw() {
            return Err(AuditError::SegmentRangeDiscontinuous {
                detail: "segment end precedes its start".to_string(),
            });
        }
        let expected_count =
            usize::try_from(end_seq.raw() - start_seq.raw() + 1).expect("seq range fits usize");
        if record_digests.len() != expected_count {
            return Err(AuditError::SegmentRangeDiscontinuous {
                detail: format!(
                    "range covers {expected_count} records but {} digests supplied",
                    record_digests.len()
                ),
            });
        }
        let merkle_root = merkle_root(&record_digests);
        Ok(Self {
            stream,
            start_seq,
            end_seq,
            record_digests,
            merkle_root,
            previous_segment_digest,
        })
    }

    /// Verifies the segment against fresh material.
    ///
    /// # Errors
    /// AUV-009 range problems; AUV-010 root/prev-segment mismatch.
    pub fn verify(
        &self,
        record_digest_hexes: &[String],
        expected_previous_segment: &DraftAuditDigest,
    ) -> Result<(), AuditError> {
        if record_digest_hexes != self.record_digests.as_slice() {
            return Err(AuditError::MerkleRootMismatch {
                detail: "segment record material changed".to_string(),
            });
        }
        let recomputed = merkle_root(record_digest_hexes);
        if recomputed != self.merkle_root {
            return Err(AuditError::MerkleRootMismatch {
                detail: "Merkle root does not verify over the segment leaves".to_string(),
            });
        }
        if expected_previous_segment != &self.previous_segment_digest {
            return Err(AuditError::AuditChainBroken {
                detail: "previous segment linkage mismatch".to_string(),
            });
        }
        Ok(())
    }
}

/// A Merkle inclusion proof candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MerkleProofCandidate {
    /// Index of the proven leaf.
    pub leaf_index: usize,
    /// Leaf digest.
    pub leaf_digest: DraftAuditDigest,
    /// Sibling digests from leaf to root, tagged with side (`true` = the
    /// sibling sits on the right).
    pub siblings: Vec<(DraftAuditDigest, bool)>,
    /// Expected root.
    pub expected_root: DraftAuditDigest,
}

impl MerkleProofCandidate {
    /// Builds a proof for one leaf using the same fixed tree rules.
    ///
    /// # Errors
    /// AUV-010 when the index is out of range or the proof does not verify.
    pub fn for_leaf(record_digest_hexes: &[String], leaf_index: usize) -> Result<Self, AuditError> {
        if leaf_index >= record_digest_hexes.len() {
            return Err(AuditError::MerkleRootMismatch {
                detail: format!("leaf index {leaf_index} out of range"),
            });
        }
        let expected_root = merkle_root(record_digest_hexes);
        let target_leaf_digest = leaf_digest(&record_digest_hexes[leaf_index]);
        let mut siblings = Vec::new();
        let mut level: Vec<DraftAuditDigest> = record_digest_hexes
            .iter()
            .map(|hex| leaf_digest(hex))
            .collect();
        let mut index = leaf_index;
        while level.len() > 1 {
            let mut next = Vec::with_capacity(level.len().div_ceil(2));
            let mut cursor = 0;
            while cursor < level.len() {
                if cursor + 1 < level.len() {
                    if cursor == index || cursor + 1 == index {
                        // When the target is the pair's left member, its
                        // sibling sits on the right; otherwise on the left.
                        let sibling_is_right = cursor == index;
                        let sibling_index = if sibling_is_right { cursor + 1 } else { cursor };
                        siblings.push((level[sibling_index].clone(), sibling_is_right));
                    }
                    next.push(internal_digest(&level[cursor], &level[cursor + 1]));
                    cursor += 2;
                } else {
                    // Odd promoted node: no sibling emitted.
                    next.push(level[cursor].clone());
                    cursor += 1;
                }
            }
            level = next;
            index /= 2;
        }
        let proof = Self {
            leaf_index,
            leaf_digest: target_leaf_digest,
            siblings,
            expected_root,
        };
        proof.verify()?;
        Ok(proof)
    }

    /// Recomputes the root from the proof path and compares it.
    ///
    /// # Errors
    /// AUV-010 on path mismatch.
    pub fn verify(&self) -> Result<(), AuditError> {
        let mut current = self.leaf_digest.clone();
        for (sibling, sibling_is_right) in &self.siblings {
            current = if *sibling_is_right {
                internal_digest(&current, sibling)
            } else {
                internal_digest(sibling, &current)
            };
        }
        if current == self.expected_root {
            Ok(())
        } else {
            Err(AuditError::MerkleRootMismatch {
                detail: format!("Merkle proof for leaf {} fails", self.leaf_index),
            })
        }
    }
}

/// The seal around a segment. Signatures and external anchors stay
/// unimplemented; only a test-only trusted anchor may upgrade verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentSealCandidate {
    /// Sealed segment.
    pub segment: AuditSegmentCandidate,
    /// Signature status (always the not-implemented marker in P18/P19).
    pub signature_status: &'static str,
    /// External anchor status.
    pub external_anchor_status: &'static str,
    /// Optional test-only trusted reference (P19: full reference object,
    /// not a self-declared string label).
    pub test_only_reference: Option<crate::trust::TrustedHeadReference>,
}

impl SegmentSealCandidate {
    /// Creates the only legal draft seal: no signature, no external anchor.
    #[must_use]
    pub fn draft(segment: AuditSegmentCandidate) -> Self {
        Self {
            segment,
            signature_status: SIGNATURE_NOT_IMPLEMENTED,
            external_anchor_status: EXTERNAL_ANCHOR_NOT_AVAILABLE,
            test_only_reference: None,
        }
    }

    /// Attaches an independently constructed trusted head reference.
    /// A bare string label can no longer upgrade the assurance level.
    #[must_use]
    pub fn with_test_reference(mut self, reference: crate::trust::TrustedHeadReference) -> Self {
        self.test_only_reference = Some(reference);
        self
    }

    /// The highest verification level this seal can support.
    #[must_use]
    pub fn verification_level(&self) -> IntegrityVerificationLevel {
        if self.test_only_reference.is_some() {
            IntegrityVerificationLevel::TrustedHeadVerification
        } else {
            IntegrityVerificationLevel::SegmentSealVerification
        }
    }
}
