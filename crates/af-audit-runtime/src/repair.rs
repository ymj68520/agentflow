//! Append-only repair/backfill, correction records and the independent
//! Legal Hold authority.
//!
//! Repair can only re-project *existing* primary evidence: it never inserts
//! into a historical sequence position, never rewrites a committed chain and
//! never mints authorization facts. Corrections are themselves new audit
//! records; legal holds live in a separate authority object and survive
//! search-index rebuilds.

use crate::AuditError;
use crate::consumption::{
    ProtectedAppendRequest, ProtectedOperationContext, record_material_fingerprint,
};
use crate::evidence::PrimaryEvidenceRef;
use crate::stream::{
    AuditChainHead, AuditRecordCore, AuditSeq, AuditStream, ProtectedAppendPermit,
    ProtectedOperation,
};
use std::collections::{BTreeMap, BTreeSet};

/// A repair request sourced from verifiable primary evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRepairRequest {
    /// Target stream's narrative category.
    pub narrative_category: String,
    /// Idempotency key of the original failed projection.
    pub original_idempotency_key: String,
    /// Primary evidence the missing projection is rebuilt from.
    pub evidence_refs: Vec<PrimaryEvidenceRef>,
    /// Repair reason.
    pub reason: String,
}

/// The computed repair plan (always append-only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRepairPlan {
    /// Idempotency key used for the backfill record.
    pub backfill_key: String,
    /// Number of evidence references.
    pub evidence_count: usize,
}

/// A backfill candidate record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditBackfillCandidate {
    /// The record core to append.
    pub core: AuditRecordCore,
}

/// Repair result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRepairResult {
    /// Sequence of the appended backfill, or the existing record on retry.
    pub seq: AuditSeq,
    /// Whether this call actually appended a new record.
    pub newly_appended: bool,
}

/// Plans a repair without touching the stream.
///
/// # Errors
/// AUV-013 when evidence is missing; AUV-002 on screened material.
pub fn plan_repair(request: &AuditRepairRequest) -> Result<AuditRepairPlan, AuditError> {
    if request.evidence_refs.is_empty() {
        return Err(AuditError::RepairFabricatesPrimaryEvidence {
            detail: "repair requires verifiable primary evidence; none supplied".to_string(),
        });
    }
    crate::evidence::screen_sensitive(&request.reason)?;
    Ok(AuditRepairPlan {
        backfill_key: format!("backfill:{}", request.original_idempotency_key),
        evidence_count: request.evidence_refs.len(),
    })
}

/// P19 hardening: a repair may only proceed when the supporting evidence
/// was resolved to an authority-sufficient level. Self-consistent
/// references are explicitly insufficient.
///
/// # Errors
/// AHV-016 when the verdict is below the resolved level.
pub fn require_repair_authority(
    verdict: &crate::resolver::EvidenceAuthorityVerdict,
) -> Result<(), crate::hardening::HardeningError> {
    crate::resolver::require_resolved_evidence(verdict)
}

/// P23 legacy closure: a generic evidence verdict can no longer drive a
/// repair. The verdict proves an object exists but does not bind the
/// operation, target stream, run or evidence identity (INV-P23-03,
/// SAV-010). Use `repair_authority::execute_repair_authorized` with a
/// sealed `RepairAuthorityProof`.
///
/// # Errors
/// Always returns [`AuditError::RepairOperationAuthorizationRequired`]
/// without appending any record.
pub fn execute_repair(
    _stream: &mut AuditStream,
    _expected_head: Option<&AuditChainHead>,
    request: &AuditRepairRequest,
    _authority: &crate::resolver::EvidenceAuthorityVerdict,
) -> Result<AuditRepairResult, AuditError> {
    Err(AuditError::RepairOperationAuthorizationRequired {
        detail: format!(
            "generic authority verdict is not repair authority (SAV-010) for key {}",
            request.original_idempotency_key
        ),
    })
}

/// Relationship between a correction and its target record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionRelationship {
    /// The correction amends narrative metadata only.
    Amends,
    /// The correction marks the target as superseded, without deleting it.
    Supersedes,
}

impl CorrectionRelationship {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            CorrectionRelationship::Amends => "AMENDS",
            CorrectionRelationship::Supersedes => "SUPERSEDES",
        }
    }
}

/// An append-only correction candidate. The referenced record stays
/// untouched and the correction itself enters the hash chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditCorrectionRecordCandidate {
    /// Sequence of the referenced record in the same stream.
    pub referenced_seq: AuditSeq,
    /// Correction reason.
    pub correction_reason: String,
    /// Authorized correction context label.
    pub authorized_context: String,
    /// New evidence reference (must already exist as primary evidence).
    pub new_evidence_ref: PrimaryEvidenceRef,
    /// Correction relationship.
    pub relationship: CorrectionRelationship,
}

/// P22 legacy closure: the free-form correction entry can no longer
/// mutate audit state. The `authorized:` string is format auxiliary, not
/// authority (INV-P22-03, CPC-012). Use
/// [`issue_correction_authority`] + [`append_correction_authorized`].
///
/// # Errors
/// Always returns [`AuditError::CorrectionModifiesRecord`] without
/// appending any record.
pub fn append_correction(
    _stream: &mut AuditStream,
    _expected_head: Option<&AuditChainHead>,
    candidate: &AuditCorrectionRecordCandidate,
) -> Result<AuditSeq, AuditError> {
    Err(AuditError::CorrectionModifiesRecord {
        detail: format!(
            "legacy correction string is not authority (CPC-012); use append_correction_authorized for target seq {}",
            candidate.referenced_seq.raw()
        ),
    })
}

/// One retention class candidate. Durations are deliberately not defined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionClassCandidate {
    /// Class name.
    pub class_name: String,
    /// Whether cleanup is structurally possible while no hold applies.
    pub cleanup_allowed_structurally: bool,
}

/// A retention decision candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionDecisionCandidate {
    /// Target stream category.
    pub audit_category: String,
    /// Retention class.
    pub retention_class: String,
    /// Whether the decision is a cleanup decision.
    pub cleanup_requested: bool,
}

/// A resolved Legal Hold authority credential (P19 task §10.2). A
/// well-formed string is not authority: callers must present a credential
/// whose identity, scope and revision were resolved independently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldAuthorityCredential {
    /// Authority identity.
    pub authority_id: String,
    /// Security boundary the credential applies to.
    pub security_boundary: String,
    /// Retention scope label.
    pub retention_scope: String,
    /// Target stream category.
    pub target_stream_category: String,
    /// Requested operation (`place` / `release`).
    pub operation: String,
    /// Authority revision.
    pub revision: u64,
    /// Applicable hold state.
    pub hold_state: String,
}

impl HoldAuthorityCredential {
    /// Validates structural well-formedness (level
    /// HOLD_REQUEST_WELL_FORMED). Authority resolution remains separate.
    ///
    /// # Errors
    /// AUV-015 when a required field is missing.
    pub fn validate_well_formed(&self) -> Result<(), AuditError> {
        let complete = [
            &self.authority_id,
            &self.security_boundary,
            &self.retention_scope,
            &self.target_stream_category,
            &self.operation,
            &self.hold_state,
        ]
        .iter()
        .all(|value| !value.is_empty());
        if complete && self.revision > 0 {
            Ok(())
        } else {
            Err(AuditError::LegalHoldBypassed {
                detail: "incomplete hold authority credential".to_string(),
            })
        }
    }
}

/// Resolver that maps authority identities to registered credentials
/// (test-only deterministic authority snapshot).
#[derive(Debug, Clone, Default)]
pub struct LegalHoldAuthorityResolver {
    credentials: BTreeMap<String, HoldAuthorityCredential>,
}

impl LegalHoldAuthorityResolver {
    /// Creates an empty resolver.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one authority credential.
    pub fn register(&mut self, credential: HoldAuthorityCredential) {
        self.credentials
            .insert(credential.authority_id.clone(), credential);
    }

    /// Resolves an authority identity to its credential.
    #[must_use]
    pub fn resolve(&self, authority_id: &str) -> Option<&HoldAuthorityCredential> {
        self.credentials.get(authority_id)
    }
}

/// An independent Legal Hold authority object. It never mutates audit
/// records; it only blocks cleanup while active. P19 requires a resolved
/// [`HoldAuthorityCredential`] rather than a self-declared string.
#[derive(Debug, Clone)]
pub struct LegalHoldAuthorityCandidate {
    holds: BTreeSet<String>,
    /// Resolved hold credentials retained for audit/revision checks.
    resolved: BTreeMap<String, HoldAuthorityCredential>,
}

impl Default for LegalHoldAuthorityCandidate {
    fn default() -> Self {
        Self::new()
    }
}

impl LegalHoldAuthorityCandidate {
    /// Creates an empty authority.
    #[must_use]
    pub fn new() -> Self {
        Self {
            holds: BTreeSet::new(),
            resolved: BTreeMap::new(),
        }
    }

    /// Places a hold. P21: the legacy credential path now internally
    /// issues the operation-bound [`HoldOperationProof`], so it can no
    /// longer bypass the hold/operation/revision binding (MGV-017 guard).
    ///
    /// # Errors
    /// AUV-015 on unknown authority, scope mismatch or malformed credential.
    pub fn place_hold(
        &mut self,
        hold_id: &str,
        credential: &HoldAuthorityCredential,
        resolver: &LegalHoldAuthorityResolver,
        target_stream_category: &str,
    ) -> Result<(), AuditError> {
        let proof = issue_hold_operation(
            hold_id,
            credential,
            resolver,
            target_stream_category,
            "place",
            credential.revision,
        )
        .map_err(|_| AuditError::LegalHoldBypassed {
            detail: "hold credential does not resolve to an operation-bound proof".to_string(),
        })?;
        self.place_hold_authorized(hold_id, &proof)
            .map_err(|_| AuditError::LegalHoldBypassed {
                detail: "operation-bound place proof rejected".to_string(),
            })
    }

    /// Releases a hold through the same resolved authority. P21: routed
    /// through the operation-bound release proof.
    ///
    /// # Errors
    /// AUV-015 on unknown hold, unknown authority or scope mismatch.
    pub fn release_hold(
        &mut self,
        hold_id: &str,
        credential: &HoldAuthorityCredential,
        resolver: &LegalHoldAuthorityResolver,
        target_stream_category: &str,
    ) -> Result<(), AuditError> {
        let proof = issue_hold_operation(
            hold_id,
            credential,
            resolver,
            target_stream_category,
            "release",
            credential.revision,
        )
        .map_err(|_| AuditError::LegalHoldBypassed {
            detail: "hold credential does not resolve to an operation-bound proof".to_string(),
        })?;
        self.release_hold_authorized(hold_id, &proof)
            .map_err(|_| AuditError::LegalHoldBypassed {
                detail: format!("hold {hold_id} does not exist or release proof rejected"),
            })
    }

    /// Whether any hold is active.
    #[must_use]
    pub fn has_active_hold(&self) -> bool {
        !self.holds.is_empty()
    }

    /// Active hold ids.
    #[must_use]
    pub fn active_holds(&self) -> Vec<String> {
        self.holds.iter().cloned().collect()
    }

    /// Evaluates a cleanup decision against the holds. A hold surviving
    /// index/projection rebuild blocks cleanup (P18 task §12.2).
    ///
    /// # Errors
    /// AUV-015 when cleanup is requested under an active hold.
    pub fn evaluate_cleanup(
        &self,
        decision: &RetentionDecisionCandidate,
    ) -> Result<(), AuditError> {
        if decision.cleanup_requested && self.has_active_hold() {
            return Err(AuditError::LegalHoldBypassed {
                detail: format!(
                    "cleanup for {} blocked by active legal hold",
                    decision.audit_category
                ),
            });
        }
        Ok(())
    }

    /// Places a hold through a P20 operation-bound proof. Place and
    /// release are distinct authorizations and a proof issued for one
    /// hold/operation cannot serve another.
    ///
    /// # Errors
    /// PBV-016 when the proof is not a place proof bound to this hold.
    pub fn place_hold_authorized(
        &mut self,
        hold_id: &str,
        proof: &HoldOperationProof,
    ) -> Result<(), crate::binding::ProofBindingError> {
        proof.require_operation("place")?;
        proof.require_hold(hold_id)?;
        let credential = proof.to_credential();
        self.holds.insert(hold_id.to_string());
        self.resolved.insert(hold_id.to_string(), credential);
        Ok(())
    }

    /// Releases a hold through a P20 release-bound proof.
    ///
    /// # Errors
    /// PBV-016 on wrong operation, unknown hold or target mismatch.
    pub fn release_hold_authorized(
        &mut self,
        hold_id: &str,
        proof: &HoldOperationProof,
    ) -> Result<(), crate::binding::ProofBindingError> {
        proof.require_operation("release")?;
        proof.require_hold(hold_id)?;
        if self.holds.remove(hold_id) {
            self.resolved.remove(hold_id);
            Ok(())
        } else {
            Err(crate::binding::ProofBindingError::HoldProofCrossOperation {
                detail: format!("hold {hold_id} does not exist"),
            })
        }
    }
}

// ---------------------------------------------------------------------------
// P20 operation-bound hold proofs (task §11.1)
// ---------------------------------------------------------------------------

/// Fixed provenance for operation-bound hold proofs.
pub const HOLD_OPERATION_PROOF_PROVENANCE: &str = "TEST_ONLY_HOLD_OPERATION_PROOF";

/// A sealed proof binding one hold operation (place or release) to its
/// exact authority, target scope and revision. Private fields, no public
/// constructor: only [`issue_hold_operation`] can produce one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldOperationProof {
    hold_id: String,
    authority_id: String,
    security_boundary: String,
    retention_scope: String,
    target_stream_category: String,
    operation: String,
    revision: u64,
    hold_state: String,
    provenance: &'static str,
}

impl HoldOperationProof {
    /// Bound hold id.
    #[must_use]
    pub fn hold_id(&self) -> &str {
        &self.hold_id
    }
    /// Bound operation.
    #[must_use]
    pub fn operation(&self) -> &str {
        &self.operation
    }
    /// Bound target stream category.
    #[must_use]
    pub fn target_stream_category(&self) -> &str {
        &self.target_stream_category
    }
    /// Bound authority revision.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }
    /// Fixed provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }

    fn require_operation(&self, expected: &str) -> Result<(), crate::binding::ProofBindingError> {
        if self.operation != expected {
            return Err(crate::binding::ProofBindingError::HoldProofCrossOperation {
                detail: format!(
                    "hold proof for {} cannot authorize {expected}",
                    self.operation
                ),
            });
        }
        Ok(())
    }

    fn require_hold(&self, hold_id: &str) -> Result<(), crate::binding::ProofBindingError> {
        if self.hold_id != hold_id {
            return Err(crate::binding::ProofBindingError::HoldProofCrossOperation {
                detail: format!(
                    "hold proof for {} cannot authorize hold {hold_id}",
                    self.hold_id
                ),
            });
        }
        Ok(())
    }

    fn to_credential(&self) -> HoldAuthorityCredential {
        HoldAuthorityCredential {
            authority_id: self.authority_id.clone(),
            security_boundary: self.security_boundary.clone(),
            retention_scope: self.retention_scope.clone(),
            target_stream_category: self.target_stream_category.clone(),
            operation: self.operation.clone(),
            revision: self.revision,
            hold_state: self.hold_state.clone(),
        }
    }
}

/// Resolves a registered hold credential into a sealed operation-bound
/// proof. A place proof can never authorize a release (or vice versa), a
/// proof for hold A cannot serve hold B, and a stale revision fails closed.
///
/// # Errors
/// PBV-016 on unknown/mismatched credential or operation/scope mismatch;
/// PBV-006 on a stale authority revision.
pub fn issue_hold_operation(
    hold_id: &str,
    credential: &HoldAuthorityCredential,
    resolver: &LegalHoldAuthorityResolver,
    target_stream_category: &str,
    operation: &str,
    current_revision: u64,
) -> Result<HoldOperationProof, crate::binding::ProofBindingError> {
    use crate::binding::ProofBindingError;
    if hold_id.is_empty() {
        return Err(ProofBindingError::HoldProofCrossOperation {
            detail: "hold operation proof requires a hold id".to_string(),
        });
    }
    credential
        .validate_well_formed()
        .map_err(|_| ProofBindingError::HoldProofCrossOperation {
            detail: "incomplete hold authority credential".to_string(),
        })?;
    let Some(registered) = resolver.resolve(&credential.authority_id) else {
        return Err(ProofBindingError::HoldProofCrossOperation {
            detail: "hold authority is not registered".to_string(),
        });
    };
    if registered != credential
        || credential.operation != operation
        || credential.target_stream_category != target_stream_category
    {
        return Err(ProofBindingError::HoldProofCrossOperation {
            detail: "credential, operation or target scope does not resolve".to_string(),
        });
    }
    if credential.revision != current_revision {
        return Err(ProofBindingError::StaleAuthorityRevision {
            detail: format!(
                "hold authority revision {} != current {current_revision}",
                credential.revision
            ),
        });
    }
    Ok(HoldOperationProof {
        hold_id: hold_id.to_string(),
        authority_id: credential.authority_id.clone(),
        security_boundary: credential.security_boundary.clone(),
        retention_scope: credential.retention_scope.clone(),
        target_stream_category: credential.target_stream_category.clone(),
        operation: credential.operation.clone(),
        revision: credential.revision,
        hold_state: credential.hold_state.clone(),
        provenance: HOLD_OPERATION_PROOF_PROVENANCE,
    })
}

// ---------------------------------------------------------------------------
// P20 operation-bound correction authority (task §11.2)
// ---------------------------------------------------------------------------

/// Sealed correction authority binding one target stream, sequence and
/// evidence identity. The P19 `authorized:` string is reduced to a
/// format-auxiliary check; it is never sufficient authority on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrectionAuthority {
    target_stream_identity: String,
    target_seq: u64,
    operation: &'static str,
    evidence_identity: String,
    authority_revision: u64,
}

impl CorrectionAuthority {
    /// Bound target stream identity material.
    #[must_use]
    pub fn target_stream_identity(&self) -> &str {
        &self.target_stream_identity
    }
    /// Bound target sequence.
    #[must_use]
    pub const fn target_seq(&self) -> u64 {
        self.target_seq
    }
    /// Bound operation.
    #[must_use]
    pub const fn operation(&self) -> &'static str {
        self.operation
    }
    /// Bound evidence identity.
    #[must_use]
    pub fn evidence_identity(&self) -> &str {
        &self.evidence_identity
    }
    /// Bound authority revision.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }
}

/// Issues correction authority after checking the target record exists in
/// the bound stream.
///
/// # Errors
/// PBV-017 when the target sequence does not exist or inputs are incomplete.
pub fn issue_correction_authority(
    stream: &AuditStream,
    target_seq: AuditSeq,
    evidence: &PrimaryEvidenceRef,
    authority_revision: u64,
) -> Result<CorrectionAuthority, crate::binding::ProofBindingError> {
    use crate::binding::ProofBindingError;
    if authority_revision == 0 || evidence.identity_reference.is_empty() {
        return Err(ProofBindingError::CorrectionProofCrossStream {
            detail: "correction authority requires a revision and evidence identity".to_string(),
        });
    }
    let exists = stream
        .records()
        .iter()
        .any(|record| record.envelope.seq == target_seq);
    if !exists {
        return Err(ProofBindingError::CorrectionProofCrossStream {
            detail: format!(
                "target seq {} does not exist in this stream",
                target_seq.raw()
            ),
        });
    }
    Ok(CorrectionAuthority {
        target_stream_identity: stream.key().identity_material(),
        target_seq: target_seq.raw(),
        operation: "AUDIT_CORRECTION",
        evidence_identity: evidence.identity_reference.clone(),
        authority_revision,
    })
}

/// Appends a correction under structured P20 authority. Cross-stream or
/// cross-sequence reuse of the proof is rejected; history is never rewritten.
/// P29 routes the append through the caller-owned
/// [`PermitConsumptionLedger`], so the full operation binding is revalidated
/// at the consumption point (PCV-013..020) and one permit cannot back two
/// correction identities.
///
/// # Errors
/// PBV-017 on authority/stream/seq/evidence mismatch; PCV (carried in the
/// detail) on a consumption binding failure; AUV-005/AUV-002 on append
/// failures.
pub fn append_correction_authorized(
    state: &mut crate::protected_transaction::ProtectedAppendState,
    expected_head: Option<&AuditChainHead>,
    candidate: &AuditCorrectionRecordCandidate,
    authority: &CorrectionAuthority,
) -> Result<AuditSeq, crate::binding::ProofBindingError> {
    use crate::binding::ProofBindingError;
    let stream = state.stream();
    if authority.target_stream_identity != stream.key().identity_material()
        || authority.target_seq != candidate.referenced_seq.raw()
        || authority.evidence_identity != candidate.new_evidence_ref.identity_reference
    {
        return Err(ProofBindingError::CorrectionProofCrossStream {
            detail: "correction authority does not bind this stream/seq/evidence".to_string(),
        });
    }
    let target_exists = stream
        .records()
        .iter()
        .any(|record| record.envelope.seq == candidate.referenced_seq);
    if !target_exists {
        return Err(ProofBindingError::CorrectionProofCrossStream {
            detail: "correction target record does not exist".to_string(),
        });
    }
    let core = AuditRecordCore {
        record_type: "AUDIT_CORRECTION".to_string(),
        primary_evidence_refs: vec![candidate.new_evidence_ref.clone()],
        narrative_category: format!(
            "correction:{}:{}",
            candidate.referenced_seq.raw(),
            candidate.relationship.as_str()
        ),
        idempotency_key: format!("correction:{}", candidate.referenced_seq.raw()),
    };
    let authority_id = format!(
        "{}:{}:{}",
        authority.target_stream_identity, authority.target_seq, authority.evidence_identity
    );
    let material = record_material_fingerprint(&core);
    let permit = ProtectedAppendPermit::for_correction(
        &authority_id,
        authority.operation,
        authority.target_stream_identity(),
        authority.authority_revision(),
        &material,
    );
    let context = ProtectedOperationContext::for_authority_issued(
        authority.target_stream_identity(),
        authority.authority_revision(),
        None,
        None,
        "correction-authority",
    );
    let request = ProtectedAppendRequest {
        operation: ProtectedOperation::Correction,
        operation_id: authority.operation.to_string(),
        authority_reference: format!("correction-authority:{authority_id}"),
        proof_identity: None,
        record: core,
        expected_head,
        run_id: None,
        execution_epoch: None,
        append_identity: format!("correction:{}", candidate.referenced_seq.raw()),
    };
    // P32: the correction publishes through the single aggregate owner.
    let result = state
        .commit("audit-correction", &request, &context, &permit, None)
        .map_err(|error| ProofBindingError::CorrectionProofCrossStream {
            detail: format!("aggregate commit rejected {}: {error:?}", error.code()),
        })?;
    Ok(result.consumption().seq())
}
