//! Pre-commit action evidence binding (P21, INV-P21-02).
//!
//! An action's identity, intent, authority and run/epoch context are bound
//! *before* the audit record commits. The binding produces a deterministic
//! commitment over explicit length-prefixed frames, and the commitment
//! enters the immutable audit material through the record's idempotency
//! key, so the existing record digest already promises the binding:
//!
//! ```text
//! PreCommitActionBinding
//!   -> commitment (length-prefixed frame hash, no string concatenation)
//!   -> bound AuditRecordCore (idempotency key carries the commitment)
//!   -> Audit Record Digest (existing P18 framing, unchanged)
//!   -> Model Commit Fact
//!   -> bound AuditCommitWitness
//!   -> Mandatory Admission
//! ```
//!
//! A witness can therefore never attach a post-commit action context to an
//! unrelated record: the committed material would not match the binding.
//! All material is INTERNAL DRAFT; no new digest domain is registered and
//! the P18 record digest algorithm is unchanged.

use crate::admission::MandatoryGateError;
use crate::integrity::{DraftAuditDigest, hash_frames};
use crate::stream::AuditRecordCore;

/// Draft schema version for the pre-commit binding material (P21 legacy).
pub const PRECOMMIT_BINDING_SCHEMA_VERSION: &str =
    "agentflow.internal.precommit-action-binding/1-draft";
/// P22 full-width schema version; the complete 256-bit commitment enters
/// the record material instead of a 64-bit truncation.
pub const PRECOMMIT_BINDING_V2_SCHEMA_VERSION: &str =
    "agentflow.internal.precommit-action-binding/2-draft";
/// P21 legacy prefix (truncated 16-hex-char commitment).
pub const BOUND_KEY_PREFIX: &str = "bound";
/// P22 full-width prefix carrying the complete 64-hex-char commitment.
pub const BOUND_V2_KEY_PREFIX: &str = "bound-v2";

/// A complete pre-commit action binding. Every field is sourced from the
/// deterministic model; fields with no machine source are explicit
/// `Option`s and surface through [`PreCommitActionBinding::unsourced_fields`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreCommitActionBinding {
    /// Protected action id.
    pub action_id: String,
    /// Exact intent digest.
    pub exact_intent_digest: DraftAuditDigest,
    /// Bound run.
    pub run_id: String,
    /// Bound execution epoch.
    pub execution_epoch: u64,
    /// Required grant/action scope.
    pub required_scope: String,
    /// Operation kind.
    pub operation_kind: String,
    /// Target resource / effect scope.
    pub target_resource: String,
    /// Authority object identity.
    pub authority_object_identity: String,
    /// Authority revision.
    pub authority_revision: u64,
    /// Verified policy/grant reference.
    pub policy_grant_reference: String,
    /// Applicable owner generation (fence).
    pub owner_generation: u64,
    /// Audit append identity the commitment will be attached to.
    pub audit_append_identity: String,
    /// Safety overlay reference; no machine source yet.
    pub safety_overlay_reference: Option<String>,
}

impl PreCommitActionBinding {
    /// Constructs a binding with the model-sourced fields; unsourced
    /// fields start as `None` (explicit BLOCKED, never invented).
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        action_id: &str,
        exact_intent_digest: DraftAuditDigest,
        run_id: &str,
        execution_epoch: u64,
        required_scope: &str,
        operation_kind: &str,
        target_resource: &str,
        authority_object_identity: &str,
        authority_revision: u64,
        policy_grant_reference: &str,
        owner_generation: u64,
        audit_append_identity: &str,
    ) -> Self {
        Self {
            action_id: action_id.to_string(),
            exact_intent_digest,
            run_id: run_id.to_string(),
            execution_epoch,
            required_scope: required_scope.to_string(),
            operation_kind: operation_kind.to_string(),
            target_resource: target_resource.to_string(),
            authority_object_identity: authority_object_identity.to_string(),
            authority_revision,
            policy_grant_reference: policy_grant_reference.to_string(),
            owner_generation,
            audit_append_identity: audit_append_identity.to_string(),
            safety_overlay_reference: None,
        }
    }

    /// Fields without a machine source; every entry is an explicit block.
    #[must_use]
    pub fn unsourced_fields(&self) -> Vec<&'static str> {
        let mut blocked = Vec::new();
        if self.safety_overlay_reference.is_none() {
            blocked.push("safety_overlay_reference");
        }
        blocked
    }

    /// Deterministic commitment over length-prefixed frames. The same
    /// binding always yields the same commitment; any field change
    /// changes it.
    #[must_use]
    pub fn commitment(&self) -> String {
        let epoch = self.execution_epoch.to_string();
        let revision = self.authority_revision.to_string();
        let owner = self.owner_generation.to_string();
        let frames: Vec<&[u8]> = vec![
            self.action_id.as_bytes(),
            self.exact_intent_digest.as_hex().as_bytes(),
            self.run_id.as_bytes(),
            epoch.as_bytes(),
            self.required_scope.as_bytes(),
            self.operation_kind.as_bytes(),
            self.target_resource.as_bytes(),
            self.authority_object_identity.as_bytes(),
            revision.as_bytes(),
            self.policy_grant_reference.as_bytes(),
            owner.as_bytes(),
            self.audit_append_identity.as_bytes(),
            PRECOMMIT_BINDING_SCHEMA_VERSION.as_bytes(),
        ];
        hash_frames("af-audit-runtime/precommit-action-binding/1-draft", &frames)
            .as_hex()
            .to_string()
    }

    /// The P22 full-width idempotency key: the complete 64-hex-char
    /// (256-bit) commitment enters the record material, so no identity
    /// information is lost to truncation (INV-P22-01).
    #[must_use]
    pub fn bound_idempotency_key(&self) -> String {
        format!(
            "{BOUND_V2_KEY_PREFIX}:{}:{}",
            self.audit_append_identity,
            self.commitment()
        )
    }

    /// P21 legacy truncated key (16 hex chars = 64 bits). Retained for
    /// historical read-only verification; new action authorization
    /// must never accept this as a full-width commitment.
    #[must_use]
    pub fn legacy_bound_idempotency_key(&self) -> String {
        format!(
            "{BOUND_KEY_PREFIX}:{}:{}",
            self.audit_append_identity,
            self.commitment_short()
        )
    }

    /// Stable short commitment token (P21 legacy; 64-bit information).
    #[must_use]
    pub fn commitment_short(&self) -> String {
        self.commitment().chars().take(16).collect()
    }

    /// Detects whether the presented commitment material is truncated
    /// relative to the full-width digest.
    ///
    /// # Errors
    /// CPC-001 when the material is shorter than a full SHA-256 hex.
    pub fn require_full_width(commitment_hex: &str) -> Result<(), crate::cpc::ClosureError> {
        if commitment_hex.len() < 64 {
            return Err(crate::cpc::ClosureError::TruncatedCommitment {
                detail: format!(
                    "commitment has {} hex chars; full-width requires 64",
                    commitment_hex.len()
                ),
            });
        }
        Ok(())
    }

    /// Validates structural completeness; unsourced safety-overlay
    /// fields are reported but do not invalidate model admission.
    ///
    /// # Errors
    /// MGV-006 when any required field is empty or zero-valued.
    pub fn require_complete(&self) -> Result<(), MandatoryGateError> {
        let required: [(&str, bool); 10] = [
            ("action_id", self.action_id.is_empty()),
            ("run_id", self.run_id.is_empty()),
            ("required_scope", self.required_scope.is_empty()),
            ("operation_kind", self.operation_kind.is_empty()),
            ("target_resource", self.target_resource.is_empty()),
            (
                "authority_object_identity",
                self.authority_object_identity.is_empty(),
            ),
            (
                "policy_grant_reference",
                self.policy_grant_reference.is_empty(),
            ),
            (
                "audit_append_identity",
                self.audit_append_identity.is_empty(),
            ),
            ("execution_epoch", self.execution_epoch == 0),
            ("authority_revision", self.authority_revision == 0),
        ];
        for (field, invalid) in required {
            if invalid {
                return Err(MandatoryGateError::IncompletePreCommitBinding {
                    detail: format!("pre-commit binding field {field} is incomplete"),
                });
            }
        }
        Ok(())
    }

    /// Post-commit rebinding guard: a witness request must present the
    /// exact binding the record committed.
    ///
    /// # Errors
    /// MGV-007 on any action/intent/run/epoch/scope/revision mismatch.
    pub fn require_same_commitment(
        &self,
        other: &PreCommitActionBinding,
    ) -> Result<(), MandatoryGateError> {
        if self.commitment() != other.commitment() {
            return Err(MandatoryGateError::PostCommitRebinding {
                detail: "the presented binding does not match the committed material".to_string(),
            });
        }
        Ok(())
    }
}

/// Builds the bound audit record core. The idempotency key carries the
/// commitment, so appending this record makes the binding part of the
/// tamper-evident digest chain.
///
/// P26 compatibility note: this String generator is retained for historical
/// reads and diagnostics. New committable, witness-authorizing records must
/// use [`bound_record_core_canonical`], which enforces the single legal
/// commitment domain and cannot emit a key the strict parser would reject
/// (INV-P26-03).
#[must_use]
pub fn bound_record_core(
    binding: &PreCommitActionBinding,
    record_type: &str,
    narrative_category: &str,
    evidence: Vec<crate::evidence::PrimaryEvidenceRef>,
) -> AuditRecordCore {
    AuditRecordCore {
        record_type: record_type.to_string(),
        primary_evidence_refs: evidence,
        narrative_category: narrative_category.to_string(),
        idempotency_key: binding.bound_idempotency_key(),
    }
}

/// P26 mandatory canonical record builder (INV-P26-03). The append identity
/// is validated through [`crate::commitment_producer::ValidatedAppendIdentity`]
/// and the idempotency key is a sealed
/// [`crate::commitment_producer::CanonicalBoundCommitmentKey`] guaranteed to
/// round-trip through the strict parser. This is the only builder suitable
/// for records that may authorize a new witness.
///
/// # Errors
/// FTV-016/FTV-018 when the identity or commitment digest is non-canonical.
pub fn bound_record_core_canonical(
    binding: &PreCommitActionBinding,
    identity: &crate::commitment_producer::ValidatedAppendIdentity,
    record_type: &str,
    narrative_category: &str,
    evidence: Vec<crate::evidence::PrimaryEvidenceRef>,
) -> Result<AuditRecordCore, crate::ftv::FreshnessTransactionError> {
    let canonical = binding.canonical_idempotency_key(identity)?;
    Ok(AuditRecordCore {
        record_type: record_type.to_string(),
        primary_evidence_refs: evidence,
        narrative_category: narrative_category.to_string(),
        idempotency_key: canonical.as_str().to_string(),
    })
}

/// Recomputes the binding commitment from a committed record's append
/// identity and the presented binding, then verifies the record actually
/// promised that *full-width* commitment through its idempotency key.
///
/// # Errors
/// CPC-003 when a legacy truncated key is presented to the V2 gate;
/// MGV-007 when the record key does not carry the binding commitment.
pub fn verify_committed_binding(
    binding: &PreCommitActionBinding,
    record: &crate::stream::AuditRecord,
) -> Result<(), MandatoryGateError> {
    use crate::cpc::CommitmentVersion;
    let version = CommitmentVersion::classify_key(&record.core.idempotency_key);
    if version == CommitmentVersion::LegacyTruncated {
        return Err(MandatoryGateError::PostCommitRebinding {
            detail: format!(
                "legacy truncated commitment cannot authorize new action (CPC-003): {}",
                record.core.idempotency_key
            ),
        });
    }
    let expected_key = binding.bound_idempotency_key();
    if record.core.idempotency_key != expected_key {
        return Err(MandatoryGateError::PostCommitRebinding {
            detail: format!(
                "committed record key {} does not promise the full-width binding {}",
                record.core.idempotency_key, expected_key
            ),
        });
    }
    // Defense in depth: the embedded commitment must be full width.
    let embedded = record
        .core
        .idempotency_key
        .rsplit(':')
        .next()
        .unwrap_or_default();
    if embedded.len() < 64 {
        return Err(MandatoryGateError::PostCommitRebinding {
            detail: "embedded commitment is not full width (CPC-001)".to_string(),
        });
    }
    Ok(())
}
