//! P23/P24 operation-scoped repair authority.
//!
//! P23 introduced the sealed [`RepairAuthorityProof`] and closed the
//! generic-verdict repair entry (SAV-010). P24 closes the remaining
//! self-issuance gap (INV-P24-02): a structurally complete, caller-supplied
//! [`RepairOperationContext`] is no longer sufficient. The issuer now
//! resolves the primary evidence through the trusted snapshot resolver and
//! only reaches [`RepairIssuanceStage::RepairOperationAuthorized`] after the
//! authoritative object, its digest, source authority and run/epoch/scope
//! context all verify. Execution re-runs the same resolution against the
//! current snapshot, so revocation or a stale head after issuance blocks
//! the append before any record is written.

use crate::authority_source::{TestAuthoritySourceRegistry, VerifiedAuthoritySnapshotHandle};
use crate::evidence::PrimaryEvidenceRef;
use crate::hardening::EvidenceResolutionLevel;
use crate::integrity::frame_hash;
use crate::repair::{AuditRepairRequest, AuditRepairResult};
use crate::repair_transaction::{RepairTransactionIdentity, RepairTransactionLedger};
use crate::resolver::{
    AuthoritySnapshot, EvidenceResolutionContext, PrimaryEvidenceResolver, SnapshotEvidenceResolver,
};
use crate::sav::StoreAuthorityError;
use crate::stream::{AuditChainHead, AuditSeq, AuditStream};
use std::collections::BTreeMap;

/// The four repair-issuance stages (INV-P24-02). Only the final stage can
/// produce an executable repair proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairIssuanceStage {
    /// The caller supplied a structurally well-formed reference/context.
    ReferenceWellFormed,
    /// A real authoritative object was resolved from the trusted snapshot.
    ObjectResolved,
    /// Authority, digest, run/epoch and scope context verified.
    AuthorityContextVerified,
    /// The repair-specific operation is authorized and a proof sealed.
    RepairOperationAuthorized,
}

impl RepairIssuanceStage {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReferenceWellFormed => "REFERENCE_WELL_FORMED",
            Self::ObjectResolved => "OBJECT_RESOLVED",
            Self::AuthorityContextVerified => "AUTHORITY_CONTEXT_VERIFIED",
            Self::RepairOperationAuthorized => "REPAIR_OPERATION_AUTHORIZED",
        }
    }

    /// Maps a resolver evidence level onto the corresponding issuance stage.
    #[must_use]
    pub const fn from_resolution_level(level: EvidenceResolutionLevel) -> Self {
        match level {
            EvidenceResolutionLevel::ReferenceWellFormed
            | EvidenceResolutionLevel::DigestSelfConsistent => Self::ReferenceWellFormed,
            EvidenceResolutionLevel::AuthoritativeObjectResolved => Self::ObjectResolved,
            EvidenceResolutionLevel::AuthorityAndContextVerified => Self::AuthorityContextVerified,
        }
    }
}

/// The full operation context a repair proof binds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairOperationContext {
    /// Stable repair operation identity.
    pub repair_operation_id: String,
    /// Target stream identity material.
    pub target_stream_identity: String,
    /// Target security boundary.
    pub security_boundary: String,
    /// Bound run.
    pub run_id: String,
    /// Bound execution epoch.
    pub execution_epoch: u64,
    /// Primary evidence identity the backfill is rebuilt from.
    pub primary_evidence_identity: String,
    /// Evidence material digest (full-width draft hex).
    pub evidence_digest_hex: String,
    /// Authority source label.
    pub authority_source: String,
    /// Authority revision.
    pub authority_revision: u64,
    /// Required scope for the operation.
    pub required_scope: String,
    /// Deterministic operation-intent digest.
    pub operation_intent_digest_hex: String,
}

impl RepairOperationContext {
    /// Validates structural completeness; every machine-sourced field
    /// must be present and non-zero.
    ///
    /// # Errors
    /// SAV-010 when a required field is empty or zero-valued.
    pub fn require_complete(&self) -> Result<(), StoreAuthorityError> {
        let required: [(&str, bool); 8] = [
            ("repair_operation_id", self.repair_operation_id.is_empty()),
            (
                "target_stream_identity",
                self.target_stream_identity.is_empty(),
            ),
            ("security_boundary", self.security_boundary.is_empty()),
            ("run_id", self.run_id.is_empty()),
            (
                "primary_evidence_identity",
                self.primary_evidence_identity.is_empty(),
            ),
            ("evidence_digest_hex", self.evidence_digest_hex.len() != 64),
            ("authority_source", self.authority_source.is_empty()),
            ("required_scope", self.required_scope.is_empty()),
        ];
        for (field, invalid) in required {
            if invalid {
                return Err(StoreAuthorityError::RepairProofMissing {
                    detail: format!("repair context field {field} is incomplete"),
                });
            }
        }
        if self.execution_epoch == 0 || self.authority_revision == 0 {
            return Err(StoreAuthorityError::RepairProofMissing {
                detail: "repair context epoch/revision must be non-zero".to_string(),
            });
        }
        Ok(())
    }
}

/// Sealed operation-scoped repair proof. Only the resolver-backed issuer
/// can construct one; callers cannot self-attest repair authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairAuthorityProof {
    context: RepairOperationContext,
    proof_id_hex: String,
}

impl RepairAuthorityProof {
    /// Bound operation context.
    #[must_use]
    pub fn context(&self) -> &RepairOperationContext {
        &self.context
    }
    /// Deterministic proof identity.
    #[must_use]
    pub fn proof_id_hex(&self) -> &str {
        &self.proof_id_hex
    }
}

/// A repair authority resolved through the primary-evidence resolver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRepairAuthority {
    /// The sealed proof, valid only for its bound operation.
    pub proof: RepairAuthorityProof,
    /// Final issuance stage (always `RepairOperationAuthorized` on success).
    pub stage: RepairIssuanceStage,
    /// Identity of the resolved authoritative object.
    pub resolved_identity: String,
    /// Snapshot revision the resolution was based on.
    pub snapshot_revision: u64,
}

/// Single-use registry for repair proofs. A proof can authorize exactly
/// one repair operation; presenting it for a second operation fails SAV-011.
#[derive(Debug, Clone, Default)]
pub struct RepairProofUseRegistry {
    used: BTreeMap<String, String>,
}

impl RepairProofUseRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one proof/operation binding. Re-presenting the same proof
    /// for its same operation is idempotent; a different operation is rejected.
    ///
    /// # Errors
    /// SAV-011 when the proof is reused for a different operation.
    pub fn record_use(
        &mut self,
        proof: &RepairAuthorityProof,
        repair_operation_id: &str,
    ) -> Result<(), StoreAuthorityError> {
        match self.used.get(proof.proof_id_hex()) {
            Some(existing) if existing != repair_operation_id => {
                Err(StoreAuthorityError::RepairProofCrossOperation {
                    detail: format!(
                        "proof {} already authorizes operation {existing}",
                        proof.proof_id_hex()
                    ),
                })
            }
            _ => {
                self.used.insert(
                    proof.proof_id_hex().to_string(),
                    repair_operation_id.to_string(),
                );
                Ok(())
            }
        }
    }
}

/// Issues repair proofs. A bare issuer has no trusted material of its own;
/// every proof must be backed by a resolver verdict against a snapshot the
/// caller presents.
#[derive(Debug, Clone, Default)]
pub struct RepairAuthorityIssuer;

impl RepairAuthorityIssuer {
    /// Creates the deterministic issuer.
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// P24 closure: self-supplied context can no longer mint a proof
    /// (INV-P24-02, AEV-008). Use [`Self::issue_proof_resolved`].
    ///
    /// # Errors
    /// Always returns SAV-010 carrying the AEV-008 self-issuance marker.
    pub fn issue_proof(
        &self,
        _context: RepairOperationContext,
    ) -> Result<RepairAuthorityProof, StoreAuthorityError> {
        Err(StoreAuthorityError::RepairProofMissing {
            detail: "self-supplied repair context is not authority (AEV-008); \
                     resolve primary evidence before issuing a proof"
                .to_string(),
        })
    }

    /// Resolves the evidence against the trusted snapshot and seals a
    /// repair proof only at the operation-authorized stage.
    ///
    /// # Errors
    /// SAV-010/SAV-012/SAV-013 with AEV markers on every fail-closed path;
    /// no proof is returned unless the resolver reaches authority level.
    pub fn issue_proof_resolved(
        &self,
        context: RepairOperationContext,
        snapshot: &AuthoritySnapshot,
        reference: &PrimaryEvidenceRef,
        resolution: &EvidenceResolutionContext,
    ) -> Result<ResolvedRepairAuthority, StoreAuthorityError> {
        // Stage 1: structural completeness.
        context.require_complete()?;
        let resolver = SnapshotEvidenceResolver::new(snapshot);
        let verdict = resolver.resolve(reference, resolution);
        // Stages 2-4: an authoritative object plus context binding.
        crate::resolver::require_resolved_evidence(&verdict).map_err(|_| {
            StoreAuthorityError::RepairProofMissing {
                detail: format!(
                    "repair evidence is not authoritative (AEV-009): {} ({})",
                    verdict.level.as_str(),
                    verdict.reason
                ),
            }
        })?;
        let Some(object) = snapshot.object(&reference.evidence_kind, &reference.identity_reference)
        else {
            return Err(StoreAuthorityError::RepairProofMissing {
                detail: "resolved object vanished from the trusted snapshot (AEV-009)".to_string(),
            });
        };
        // Operation-specific cross-checks beyond the generic resolver.
        if reference.identity_reference != context.primary_evidence_identity {
            return Err(StoreAuthorityError::RepairEvidenceStreamMismatch {
                detail: "reference identity does not match the repair context (AEV-010)"
                    .to_string(),
            });
        }
        if reference.evidence_digest.as_hex() != context.evidence_digest_hex {
            return Err(StoreAuthorityError::RepairEvidenceStreamMismatch {
                detail: "reference digest does not match the repair context (AEV-010)".to_string(),
            });
        }
        if object.authority_source != context.authority_source {
            return Err(StoreAuthorityError::RepairEvidenceStreamMismatch {
                detail: "authority source does not match the resolved object (AEV-003)".to_string(),
            });
        }
        if resolution.run_id != context.run_id
            || resolution.execution_epoch != context.execution_epoch
            || resolution.required_scope != context.required_scope
        {
            return Err(StoreAuthorityError::RepairEvidenceStreamMismatch {
                detail: "run/epoch/scope context does not match the repair operation".to_string(),
            });
        }
        if context.authority_revision != object.revision {
            return Err(StoreAuthorityError::RepairRevisionStale {
                detail: format!(
                    "repair authority revision {} != resolved object revision {}",
                    context.authority_revision, object.revision
                ),
            });
        }
        let material = format!(
            "repair-proof:{}:{}:{}:{}:{}",
            context.repair_operation_id,
            context.target_stream_identity,
            context.primary_evidence_identity,
            context.run_id,
            context.operation_intent_digest_hex
        );
        let proof_id_hex = frame_hash(
            "af-audit-runtime/repair-authority/1-draft",
            material.as_bytes(),
        )
        .as_hex()
        .to_string();
        Ok(ResolvedRepairAuthority {
            proof: RepairAuthorityProof {
                context,
                proof_id_hex,
            },
            stage: RepairIssuanceStage::RepairOperationAuthorized,
            resolved_identity: verdict.resolved_identity.unwrap_or_default(),
            snapshot_revision: snapshot.revision,
        })
    }
}

/// Builds a repair context from the target stream and evidence ref.
#[must_use]
pub fn build_repair_context(
    stream: &AuditStream,
    run_id: &str,
    execution_epoch: u64,
    evidence: &PrimaryEvidenceRef,
    authority_revision: u64,
    required_scope: &str,
    operation_nonce: &str,
) -> RepairOperationContext {
    let intent_material = format!("repair-intent:{run_id}:{execution_epoch}:{operation_nonce}");
    let operation_intent_digest_hex = frame_hash(
        "af-audit-runtime/repair-intent/1-draft",
        intent_material.as_bytes(),
    )
    .as_hex()
    .to_string();
    RepairOperationContext {
        repair_operation_id: format!("repair-op-{operation_nonce}"),
        target_stream_identity: stream.key().identity_material(),
        security_boundary: stream.key().security_boundary.clone(),
        run_id: run_id.to_string(),
        execution_epoch,
        primary_evidence_identity: evidence.identity_reference.clone(),
        evidence_digest_hex: evidence.evidence_digest.as_hex().to_string(),
        authority_source: "test-only-repair-authority-issuer".to_string(),
        authority_revision,
        required_scope: required_scope.to_string(),
        operation_intent_digest_hex,
    }
}

/// P27 trusted-source issuance: resolves evidence through a current
/// authority-source handle rather than a caller-supplied snapshot. The
/// sealed proof records the handle's source revision, so downstream repair
/// commits can re-verify provenance (INV-P27-01).
///
/// # Errors
/// SAV-010/SAV-012/SAV-013 with TBV markers on provenance or authority gaps.
pub fn issue_repair_proof_trusted(
    context: RepairOperationContext,
    source: &TestAuthoritySourceRegistry,
    handle: &VerifiedAuthoritySnapshotHandle,
    reference: &PrimaryEvidenceRef,
    resolution: &EvidenceResolutionContext,
) -> Result<ResolvedRepairAuthority, StoreAuthorityError> {
    let snapshot = source.resolve_current(handle).map_err(|error| {
        StoreAuthorityError::RepairProofMissing {
            detail: format!("{}: trusted authority source rejected", error.code()),
        }
    })?;
    let mut resolved = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, snapshot, reference, resolution)?;
    resolved.snapshot_revision = handle.source_revision().raw();
    Ok(resolved)
}

/// Appends a repair under an operation-scoped proof. Every precondition is
/// revalidated against the *current* trusted snapshot before any audit
/// record is appended; a rejected path never mutates history.
///
/// P27 closure (INV-P27-02): the flat entry no longer owns separate stream
/// and proof-registry parameters. It delegates to the unified
/// [`RepairTransactionLedger`] with an explicit [`RepairTransactionIdentity`],
/// so it shares the coordinator's committed-fact index, conflict fingerprint
/// and recovery facts. Two success entries can no longer diverge.
///
/// # Errors
/// TBV-014/015 on identity/proof conflicts; SAV-011/SAV-012/SAV-013 (with
/// AEV/FTV/TBV markers) on proof/stream/evidence/revision/head mismatch.
#[allow(clippy::too_many_arguments)]
pub fn execute_repair_authorized(
    ledger: &mut RepairTransactionLedger,
    identity: &RepairTransactionIdentity,
    expected_head: Option<&AuditChainHead>,
    request: &AuditRepairRequest,
    proof: &RepairAuthorityProof,
    source: &TestAuthoritySourceRegistry,
    handle: &VerifiedAuthoritySnapshotHandle,
    reference: &PrimaryEvidenceRef,
    resolution: &EvidenceResolutionContext,
) -> Result<AuditRepairResult, crate::AuditError> {
    let result = ledger.commit(
        identity,
        expected_head,
        request,
        proof,
        source,
        handle,
        reference,
        resolution,
    )?;
    Ok(AuditRepairResult {
        seq: AuditSeq(result.seq),
        newly_appended: result.newly_appended,
    })
}

/// Verifies a repair proof against an intended target without
/// appending anything (negative-test helper).
///
/// # Errors
/// SAV-011 when the proof operation id does not match the requested op.
pub fn verify_repair_proof_for_operation(
    proof: &RepairAuthorityProof,
    expected_operation_id: &str,
    stream: &AuditStream,
    expected_seq: AuditSeq,
) -> Result<(), StoreAuthorityError> {
    let _ = expected_seq;
    if proof.context().repair_operation_id != expected_operation_id {
        return Err(StoreAuthorityError::RepairProofCrossOperation {
            detail: format!(
                "proof {} cannot authorize operation {expected_operation_id}",
                proof.context().repair_operation_id
            ),
        });
    }
    if proof.context().target_stream_identity != stream.key().identity_material() {
        return Err(StoreAuthorityError::RepairEvidenceStreamMismatch {
            detail: "proof stream identity does not match the target".to_string(),
        });
    }
    Ok(())
}
