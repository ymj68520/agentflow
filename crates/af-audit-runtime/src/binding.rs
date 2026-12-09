//! Action-bound authority proofs (P20).
//!
//! P19 proved *evidence* resolution; P20 proves that a resolved authority
//! object authorizes one concrete action. The four generic
//! [`crate::hardening::EvidenceResolutionLevel`] steps are therefore
//! supplemented by four operation-specific
//! [`OperationAuthorizationLevel`] steps: finding an object never means the
//! object permits the current action (INV-P20-01).
//!
//! Sealed types:
//! - [`ActionBoundAuthorityProof`] has private fields and no public
//!   constructor. The only issuance path is [`AuthorityProofIssuer`], which
//!   resolves evidence through a P19 [`crate::resolver::AuthoritySnapshot`]
//!   and then binds every action/run/epoch/scope/intent/fence dimension.
//! - Rust's privacy boundary stops accidental in-crate misuse; it does not
//!   defend against arbitrary in-process code execution or tampered
//!   storage, and nothing here claims cross-process authority
//!   linearization.
//!
//! All material is INTERNAL / NON-WIRE / NOT-FROZEN. No production
//! authority store, KMS or signing service exists in this crate.

use crate::evidence::PrimaryEvidenceRef;
use crate::hardening::EvidenceResolutionLevel;
use crate::integrity::{DraftAuditDigest, frame_hash};
use crate::resolver::{
    AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext, PrimaryEvidenceResolver,
    SnapshotEvidenceResolver,
};
use std::collections::BTreeMap;
use std::fmt;

/// Fixed provenance marker for P20 test-only proofs.
pub const TEST_ONLY_PROOF_PROVENANCE: &str = "TEST_ONLY_ACTION_BOUND_AUTHORITY_PROOF";
/// Claim supported by deterministic revision binding inside the model.
pub const MODEL_REVISION_BINDING_VERIFIED: &str = "MODEL_REVISION_BINDING_VERIFIED";
/// Claim that stays blocked: no cross-process authority store exists.
pub const PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED: &str =
    "PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED";

// ---------------------------------------------------------------------------
// PBV stable diagnostic vocabulary (P20 task §14)
// ---------------------------------------------------------------------------

/// All P20 proof-binding errors. Codes are stable machine tokens shared by
/// the `af-spec` draft validator, the independent oracle and the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProofBindingError {
    /// PBV-001: a proof is presented without a trusted resolver/issuer.
    ProofWithoutSourceAuthority {
        /// Detail.
        detail: String,
    },
    /// PBV-002: an unrestricted/forged successful proof construction.
    ProofConstructionUnrestricted {
        /// Detail.
        detail: String,
    },
    /// PBV-003: a proof is replayed for a different action.
    ProofActionMismatch {
        /// Detail.
        detail: String,
    },
    /// PBV-004: a proof crosses run or execution-epoch boundaries.
    ProofRunEpochMismatch {
        /// Detail.
        detail: String,
    },
    /// PBV-005: a proof crosses scope, target or exact-intent boundaries.
    ProofScopeIntentMismatch {
        /// Detail.
        detail: String,
    },
    /// PBV-006: the authority revision is stale or the authority is revoked.
    StaleAuthorityRevision {
        /// Detail.
        detail: String,
    },
    /// PBV-007: the owner/fence generation moved past the proof.
    StaleFence {
        /// Detail.
        detail: String,
    },
    /// PBV-008: a required commit witness is missing.
    CommitWitnessMissing {
        /// Detail.
        detail: String,
    },
    /// PBV-009: witness stream/seq/digest/generation does not match the
    /// real committed record.
    WitnessStreamSeqDigestMismatch {
        /// Detail.
        detail: String,
    },
    /// PBV-010: a witness is bound to another action/intent/run context.
    WitnessActionMismatch {
        /// Detail.
        detail: String,
    },
    /// PBV-011: recorder availability or append acceptance is presented
    /// as a completed commit.
    RecorderAvailableMasqueradesCommit {
        /// Detail.
        detail: String,
    },
    /// PBV-012: an in-model commit is presented as production durability.
    ModelCommitMasqueradesDurable {
        /// Detail.
        detail: String,
    },
    /// PBV-013: a test-only witness is presented at the production gate.
    TestWitnessMasqueradesProduction {
        /// Detail.
        detail: String,
    },
    /// PBV-014: an UNKNOWN-outcome action is automatically retried.
    UnknownAutoRetried {
        /// Detail.
        detail: String,
    },
    /// PBV-015: the same action id is redelivered with different intent.
    ConflictingRedelivery {
        /// Detail.
        detail: String,
    },
    /// PBV-016: a legal-hold proof is replayed for another hold operation.
    HoldProofCrossOperation {
        /// Detail.
        detail: String,
    },
    /// PBV-017: a correction proof crosses stream/seq boundaries.
    CorrectionProofCrossStream {
        /// Detail.
        detail: String,
    },
    /// PBV-018: an incident-cause proof does not match the incident.
    IncidentCauseProofMismatch {
        /// Detail.
        detail: String,
    },
    /// PBV-019: a trusted-head reference is used as a commit witness.
    TrustedHeadMasqueradesCommit {
        /// Detail.
        detail: String,
    },
    /// PBV-020: provenance/golden markers are missing or tampered.
    ProvenanceOrGoldenMasquerade {
        /// Detail.
        detail: String,
    },
    /// PBV-021: a release gate is reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
    /// PBV-022 (P31): the legacy/general witness issuer was asked to witness
    /// a protected fact whose capability-domain guard is not satisfied. The
    /// unified witness entry applies the same domain requirement as the
    /// protected issuer, so the old entry can no longer bypass it.
    ProtectedWitnessGuardRejected {
        /// Detail.
        detail: String,
    },
}

impl ProofBindingError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            ProofBindingError::ProofWithoutSourceAuthority { .. } => "PBV-001",
            ProofBindingError::ProofConstructionUnrestricted { .. } => "PBV-002",
            ProofBindingError::ProofActionMismatch { .. } => "PBV-003",
            ProofBindingError::ProofRunEpochMismatch { .. } => "PBV-004",
            ProofBindingError::ProofScopeIntentMismatch { .. } => "PBV-005",
            ProofBindingError::StaleAuthorityRevision { .. } => "PBV-006",
            ProofBindingError::StaleFence { .. } => "PBV-007",
            ProofBindingError::CommitWitnessMissing { .. } => "PBV-008",
            ProofBindingError::WitnessStreamSeqDigestMismatch { .. } => "PBV-009",
            ProofBindingError::WitnessActionMismatch { .. } => "PBV-010",
            ProofBindingError::RecorderAvailableMasqueradesCommit { .. } => "PBV-011",
            ProofBindingError::ModelCommitMasqueradesDurable { .. } => "PBV-012",
            ProofBindingError::TestWitnessMasqueradesProduction { .. } => "PBV-013",
            ProofBindingError::UnknownAutoRetried { .. } => "PBV-014",
            ProofBindingError::ConflictingRedelivery { .. } => "PBV-015",
            ProofBindingError::HoldProofCrossOperation { .. } => "PBV-016",
            ProofBindingError::CorrectionProofCrossStream { .. } => "PBV-017",
            ProofBindingError::IncidentCauseProofMismatch { .. } => "PBV-018",
            ProofBindingError::TrustedHeadMasqueradesCommit { .. } => "PBV-019",
            ProofBindingError::ProvenanceOrGoldenMasquerade { .. } => "PBV-020",
            ProofBindingError::ReleaseGateOpened { .. } => "PBV-021",
            ProofBindingError::ProtectedWitnessGuardRejected { .. } => "PBV-022",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            ProofBindingError::ProofWithoutSourceAuthority { .. } => {
                "proof_without_source_authority"
            }
            ProofBindingError::ProofConstructionUnrestricted { .. } => {
                "proof_construction_unrestricted"
            }
            ProofBindingError::ProofActionMismatch { .. } => "proof_action_mismatch",
            ProofBindingError::ProofRunEpochMismatch { .. } => "proof_run_epoch_mismatch",
            ProofBindingError::ProofScopeIntentMismatch { .. } => "proof_scope_intent_mismatch",
            ProofBindingError::StaleAuthorityRevision { .. } => "stale_authority_revision",
            ProofBindingError::StaleFence { .. } => "stale_fence",
            ProofBindingError::CommitWitnessMissing { .. } => "commit_witness_missing",
            ProofBindingError::WitnessStreamSeqDigestMismatch { .. } => {
                "witness_stream_seq_digest_mismatch"
            }
            ProofBindingError::WitnessActionMismatch { .. } => "witness_action_mismatch",
            ProofBindingError::RecorderAvailableMasqueradesCommit { .. } => {
                "recorder_available_masquerades_commit"
            }
            ProofBindingError::ModelCommitMasqueradesDurable { .. } => {
                "model_commit_masquerades_durable"
            }
            ProofBindingError::TestWitnessMasqueradesProduction { .. } => {
                "test_witness_masquerades_production"
            }
            ProofBindingError::UnknownAutoRetried { .. } => "unknown_auto_retried",
            ProofBindingError::ConflictingRedelivery { .. } => "conflicting_redelivery",
            ProofBindingError::HoldProofCrossOperation { .. } => "hold_proof_cross_operation",
            ProofBindingError::CorrectionProofCrossStream { .. } => "correction_proof_cross_stream",
            ProofBindingError::IncidentCauseProofMismatch { .. } => "incident_cause_proof_mismatch",
            ProofBindingError::TrustedHeadMasqueradesCommit { .. } => {
                "trusted_head_masquerades_commit"
            }
            ProofBindingError::ProvenanceOrGoldenMasquerade { .. } => {
                "provenance_or_golden_masquerade"
            }
            ProofBindingError::ReleaseGateOpened { .. } => "release_gate_opened",
            ProofBindingError::ProtectedWitnessGuardRejected { .. } => {
                "protected_witness_guard_rejected"
            }
        }
    }
}

impl fmt::Display for ProofBindingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for ProofBindingError {}

// ---------------------------------------------------------------------------
// Operation-specific authorization levels (task §3.1)
// ---------------------------------------------------------------------------

/// Operation authorization levels, distinct from the generic evidence
/// resolution levels. Only the last level permits a protected action start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OperationAuthorizationLevel {
    /// The authority object's existence was confirmed.
    ObjectExistenceVerified,
    /// The object material digest matches the registered object.
    ObjectIntegrityVerified,
    /// Run/epoch/scope context matches the registered object.
    AuthorityContextVerified,
    /// The authority additionally binds this exact action and intent.
    ActionAuthorizationVerified,
}

impl OperationAuthorizationLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            OperationAuthorizationLevel::ObjectExistenceVerified => "OBJECT_EXISTENCE_VERIFIED",
            OperationAuthorizationLevel::ObjectIntegrityVerified => "OBJECT_INTEGRITY_VERIFIED",
            OperationAuthorizationLevel::AuthorityContextVerified => "AUTHORITY_CONTEXT_VERIFIED",
            OperationAuthorizationLevel::ActionAuthorizationVerified => {
                "ACTION_AUTHORIZATION_VERIFIED"
            }
        }
    }

    /// Whether this level authorizes the concrete action. Only the top
    /// level does; `AUTHORITATIVE_OBJECT_RESOLVED` alone never does.
    #[must_use]
    pub const fn action_authorized(self) -> bool {
        matches!(
            self,
            OperationAuthorizationLevel::ActionAuthorizationVerified
        )
    }
}

// ---------------------------------------------------------------------------
// Proof context and sealed proof
// ---------------------------------------------------------------------------

/// The full operation context a proof must bind (task §3.2). Fields with no
/// machine source in this workspace are `Option` and surface through
/// [`AuthorityProofContext::unsourced_fields`] instead of carrying invented
/// strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorityProofContext {
    /// Evidence kind (inventory row name).
    pub evidence_kind: String,
    /// PrimaryEvidenceRef identity.
    pub evidence_identity: String,
    /// Registered authority object identity.
    pub authority_object_identity: String,
    /// Authority object revision.
    pub authority_revision: u64,
    /// Bound run.
    pub run_id: String,
    /// Bound execution epoch.
    pub execution_epoch: u64,
    /// Required grant/action scope.
    pub required_scope: String,
    /// Protected action id.
    pub action_id: String,
    /// Exact intent digest.
    pub exact_intent_digest: DraftAuditDigest,
    /// Operation kind.
    pub operation_kind: String,
    /// Target resource / effect scope.
    pub target_resource: String,
    /// Current owner generation (fence).
    pub owner_generation: u64,
    /// Verified policy/grant reference.
    pub policy_grant_reference: String,
    /// Snapshot revision held by the caller.
    pub snapshot_revision: u64,
    /// Safety overlay reference; no machine source yet.
    pub safety_overlay_reference: Option<String>,
    /// Relevant baseline reference; no machine source yet.
    pub baseline_reference: Option<String>,
}

impl AuthorityProofContext {
    /// Constructs a context with the fields the deterministic model can
    /// source. The two normative-gap fields start as `None` (BLOCKED).
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        evidence_kind: &str,
        evidence_identity: &str,
        authority_object_identity: &str,
        authority_revision: u64,
        run_id: &str,
        execution_epoch: u64,
        required_scope: &str,
        action_id: &str,
        exact_intent_digest: DraftAuditDigest,
        operation_kind: &str,
        target_resource: &str,
        owner_generation: u64,
        policy_grant_reference: &str,
        snapshot_revision: u64,
    ) -> Self {
        Self {
            evidence_kind: evidence_kind.to_string(),
            evidence_identity: evidence_identity.to_string(),
            authority_object_identity: authority_object_identity.to_string(),
            authority_revision,
            run_id: run_id.to_string(),
            execution_epoch,
            required_scope: required_scope.to_string(),
            action_id: action_id.to_string(),
            exact_intent_digest,
            operation_kind: operation_kind.to_string(),
            target_resource: target_resource.to_string(),
            owner_generation,
            policy_grant_reference: policy_grant_reference.to_string(),
            snapshot_revision,
            safety_overlay_reference: None,
            baseline_reference: None,
        }
    }

    /// Fields that have no machine source. Every entry is an explicit
    /// BLOCKED gap rather than an invented value.
    #[must_use]
    pub fn unsourced_fields(&self) -> Vec<&'static str> {
        let mut blocked = Vec::new();
        if self.safety_overlay_reference.is_none() {
            blocked.push("safety_overlay_reference");
        }
        if self.baseline_reference.is_none() {
            blocked.push("baseline_reference");
        }
        blocked
    }
}

/// The sealed action-bound proof. All fields are private and there is no
/// public constructor, so an instance can only come from
/// [`AuthorityProofIssuer::issue`]. Read-only accessors expose the bound
/// context; nothing permits mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionBoundAuthorityProof {
    proof_id: String,
    evidence_kind: String,
    evidence_identity: String,
    authority_object_identity: String,
    authority_revision: u64,
    run_id: String,
    execution_epoch: u64,
    required_scope: String,
    action_id: String,
    exact_intent_digest: DraftAuditDigest,
    operation_kind: String,
    target_resource: String,
    owner_generation: u64,
    policy_grant_reference: String,
    issuance_snapshot_revision: u64,
    level: OperationAuthorizationLevel,
    provenance: &'static str,
}

impl ActionBoundAuthorityProof {
    /// Deterministic proof id derived from the full binding material.
    #[must_use]
    pub fn proof_id(&self) -> &str {
        &self.proof_id
    }
    /// Bound action id.
    #[must_use]
    pub fn action_id(&self) -> &str {
        &self.action_id
    }
    /// Bound run.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
    /// Bound epoch.
    #[must_use]
    pub const fn execution_epoch(&self) -> u64 {
        self.execution_epoch
    }
    /// Bound scope.
    #[must_use]
    pub fn required_scope(&self) -> &str {
        &self.required_scope
    }
    /// Bound target resource.
    #[must_use]
    pub fn target_resource(&self) -> &str {
        &self.target_resource
    }
    /// Bound intent digest.
    #[must_use]
    pub fn exact_intent_digest(&self) -> &DraftAuditDigest {
        &self.exact_intent_digest
    }
    /// Bound operation kind.
    #[must_use]
    pub fn operation_kind(&self) -> &str {
        &self.operation_kind
    }
    /// Owner generation captured at issuance.
    #[must_use]
    pub const fn owner_generation(&self) -> u64 {
        self.owner_generation
    }
    /// Authority object revision captured at issuance.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }
    /// Snapshot revision captured at issuance.
    #[must_use]
    pub const fn issuance_snapshot_revision(&self) -> u64 {
        self.issuance_snapshot_revision
    }
    /// The resolved authority object identity.
    #[must_use]
    pub fn authority_object_identity(&self) -> &str {
        &self.authority_object_identity
    }
    /// The bound evidence identity.
    #[must_use]
    pub fn evidence_identity(&self) -> &str {
        &self.evidence_identity
    }
    /// The bound evidence kind.
    #[must_use]
    pub fn evidence_kind(&self) -> &str {
        &self.evidence_kind
    }
    /// Verified policy/grant reference.
    #[must_use]
    pub fn policy_grant_reference(&self) -> &str {
        &self.policy_grant_reference
    }
    /// Reached operation authorization level.
    #[must_use]
    pub const fn level(&self) -> OperationAuthorizationLevel {
        self.level
    }
    /// Fixed test-only provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }

    /// Replay guard (task §4.1): every binding dimension is checked
    /// independently with its own diagnostic. This does not re-read the
    /// snapshot; use [`ActionBoundAuthorityProof::revalidate`] at action
    /// start for revision/fence freshness.
    ///
    /// # Errors
    /// PBV-003/004/005 on any binding mismatch.
    pub fn check_replay(&self, candidate: &AuthorityProofContext) -> Result<(), ProofBindingError> {
        if candidate.action_id != self.action_id {
            return Err(ProofBindingError::ProofActionMismatch {
                detail: format!(
                    "proof bound to action {} cannot authorize {}",
                    self.action_id, candidate.action_id
                ),
            });
        }
        if candidate.run_id != self.run_id || candidate.execution_epoch != self.execution_epoch {
            return Err(ProofBindingError::ProofRunEpochMismatch {
                detail: format!(
                    "proof bound to {}/epoch {} cannot serve {}/epoch {}",
                    self.run_id, self.execution_epoch, candidate.run_id, candidate.execution_epoch
                ),
            });
        }
        if candidate.required_scope != self.required_scope
            || candidate.target_resource != self.target_resource
            || candidate.exact_intent_digest != self.exact_intent_digest
        {
            return Err(ProofBindingError::ProofScopeIntentMismatch {
                detail: "scope, target resource or exact intent digest differs from the proof"
                    .to_string(),
            });
        }
        Ok(())
    }

    /// Action-start revalidation (task §4.2). A proof valid at resolution
    /// is not automatically valid at action start: the authority revision,
    /// object state and owner fence must still match. Fail-closed.
    ///
    /// # Errors
    /// PBV-003..007 on stale or mismatched bindings.
    pub fn revalidate(
        &self,
        current: &AuthorityProofContext,
        snapshot: &AuthoritySnapshot,
    ) -> Result<(), ProofBindingError> {
        self.check_replay(current)?;
        if current.snapshot_revision != self.issuance_snapshot_revision
            || snapshot.revision != self.issuance_snapshot_revision
        {
            return Err(ProofBindingError::StaleAuthorityRevision {
                detail: "authority snapshot moved between resolution and action start".to_string(),
            });
        }
        let Some(object) = snapshot.object(&self.evidence_kind, &self.authority_object_identity)
        else {
            return Err(ProofBindingError::ProofWithoutSourceAuthority {
                detail: "authority object vanished from the trusted snapshot".to_string(),
            });
        };
        if object.state != AuthorityObjectState::Active {
            return Err(ProofBindingError::StaleAuthorityRevision {
                detail: format!("authority object is {}", object.state.as_str()),
            });
        }
        if object.revision != self.authority_revision
            || current.authority_revision != self.authority_revision
        {
            return Err(ProofBindingError::StaleAuthorityRevision {
                detail: "authority revision changed after proof issuance".to_string(),
            });
        }
        if current.owner_generation != self.owner_generation {
            return Err(ProofBindingError::StaleFence {
                detail: format!(
                    "owner generation fence moved: proof {} current {}",
                    self.owner_generation, current.owner_generation
                ),
            });
        }
        Ok(())
    }
}

/// The only proof issuer. It owns no authority of its own: every issuance
/// resolves evidence through a P19 snapshot-backed resolver and then binds
/// the concrete operation context.
#[derive(Debug)]
pub struct AuthorityProofIssuer<'a> {
    snapshot: &'a AuthoritySnapshot,
    provenance: &'static str,
}

impl<'a> AuthorityProofIssuer<'a> {
    /// Binds the issuer to one test-only authority snapshot.
    #[must_use]
    pub fn new(snapshot: &'a AuthoritySnapshot) -> Self {
        Self {
            snapshot,
            provenance: TEST_ONLY_PROOF_PROVENANCE,
        }
    }

    /// Issues a sealed action-bound proof.
    ///
    /// # Errors
    /// PBV-001/002/004/005/006 when resolution fails or the context does
    /// not match the registered authority object.
    pub fn issue(
        &self,
        reference: &PrimaryEvidenceRef,
        context: &AuthorityProofContext,
    ) -> Result<ActionBoundAuthorityProof, ProofBindingError> {
        if reference.identity_reference != context.evidence_identity
            || reference.evidence_kind != context.evidence_kind
        {
            return Err(ProofBindingError::ProofConstructionUnrestricted {
                detail: "evidence reference does not match the proof context".to_string(),
            });
        }
        let resolution_context = EvidenceResolutionContext {
            run_id: context.run_id.clone(),
            execution_epoch: context.execution_epoch,
            owner_generation: context.owner_generation,
            required_scope: context.required_scope.clone(),
            snapshot_revision: context.snapshot_revision,
        };
        let verdict =
            SnapshotEvidenceResolver::new(self.snapshot).resolve(reference, &resolution_context);
        if let Some(code) = verdict.error_code {
            return Err(self.map_resolution_failure(code, context));
        }
        // INV-P20-01: object resolution is not action authorization.
        if verdict.level != EvidenceResolutionLevel::AuthorityAndContextVerified {
            return Err(ProofBindingError::ProofConstructionUnrestricted {
                detail: format!(
                    "level {} cannot issue an action-bound proof",
                    verdict.level.as_str()
                ),
            });
        }
        let Some(object) = self
            .snapshot
            .object(&context.evidence_kind, &context.authority_object_identity)
        else {
            return Err(ProofBindingError::ProofWithoutSourceAuthority {
                detail: "no registered object backs the proof".to_string(),
            });
        };
        if object.identity_reference != context.evidence_identity
            || object.revision != context.authority_revision
        {
            return Err(ProofBindingError::StaleAuthorityRevision {
                detail: "proof context revision does not match the registered object".to_string(),
            });
        }
        if context.run_id != object.run_id
            || context.execution_epoch != object.execution_epoch
            || context.required_scope != object.grant_scope
        {
            return Err(ProofBindingError::ProofRunEpochMismatch {
                detail: "context run/epoch/scope differs from the registered object".to_string(),
            });
        }
        let proof_id = Self::derive_proof_id(context);
        Ok(ActionBoundAuthorityProof {
            proof_id,
            evidence_kind: context.evidence_kind.clone(),
            evidence_identity: context.evidence_identity.clone(),
            authority_object_identity: context.authority_object_identity.clone(),
            authority_revision: context.authority_revision,
            run_id: context.run_id.clone(),
            execution_epoch: context.execution_epoch,
            required_scope: context.required_scope.clone(),
            action_id: context.action_id.clone(),
            exact_intent_digest: context.exact_intent_digest.clone(),
            operation_kind: context.operation_kind.clone(),
            target_resource: context.target_resource.clone(),
            owner_generation: context.owner_generation,
            policy_grant_reference: context.policy_grant_reference.clone(),
            issuance_snapshot_revision: context.snapshot_revision,
            level: OperationAuthorizationLevel::ActionAuthorizationVerified,
            provenance: self.provenance,
        })
    }

    fn map_resolution_failure(
        &self,
        code: &str,
        context: &AuthorityProofContext,
    ) -> ProofBindingError {
        match code {
            "AHV-003" => ProofBindingError::ProofWithoutSourceAuthority {
                detail: "no authoritative object registered for the evidence".to_string(),
            },
            "AHV-007" => ProofBindingError::StaleAuthorityRevision {
                detail: "resolver rejected the snapshot/object revision".to_string(),
            },
            "AHV-006" => {
                // Distinguish the dimension using the registered object.
                let run_epoch_mismatch = self
                    .snapshot
                    .object(&context.evidence_kind, &context.evidence_identity)
                    .is_some_and(|object| {
                        object.run_id != context.run_id
                            || object.execution_epoch != context.execution_epoch
                    });
                if run_epoch_mismatch {
                    ProofBindingError::ProofRunEpochMismatch {
                        detail: "run/epoch binding rejected by the resolver".to_string(),
                    }
                } else {
                    ProofBindingError::ProofScopeIntentMismatch {
                        detail: "scope/intent binding rejected by the resolver".to_string(),
                    }
                }
            }
            _ => ProofBindingError::ProofConstructionUnrestricted {
                detail: format!("resolver failure {code} cannot back a proof"),
            },
        }
    }

    fn derive_proof_id(context: &AuthorityProofContext) -> String {
        let material = [
            context.evidence_kind.as_str(),
            &context.evidence_identity,
            &context.authority_object_identity,
            &context.run_id,
            &context.action_id,
            &context.operation_kind,
            &context.target_resource,
            &context.required_scope,
            context.exact_intent_digest.as_hex(),
        ]
        .join("|");
        frame_hash(
            "af-audit-runtime/action-bound-proof/1-draft",
            material.as_bytes(),
        )
        .as_hex()
        .to_string()
    }
}

// ---------------------------------------------------------------------------
// Single-use registry (task §9.1): proofs are not cross-operation passes
// ---------------------------------------------------------------------------

/// Tracks which logical action consumed each proof. A proof may be
/// re-presented by redelivery of the *same* action, never re-used for a
/// different one.
#[derive(Debug, Clone, Default)]
pub struct ProofUseRegistry {
    uses: BTreeMap<String, String>,
}

impl ProofUseRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one proof use for an action id.
    ///
    /// # Errors
    /// PBV-003 when the proof was already consumed by another action.
    pub fn record_use(
        &mut self,
        proof: &ActionBoundAuthorityProof,
        action_id: &str,
    ) -> Result<(), ProofBindingError> {
        if let Some(existing) = self.uses.get(&proof.proof_id)
            && existing != action_id
        {
            return Err(ProofBindingError::ProofActionMismatch {
                detail: format!(
                    "proof already consumed by action {existing}; cannot serve {action_id}"
                ),
            });
        }
        self.uses
            .insert(proof.proof_id.clone(), action_id.to_string());
        Ok(())
    }

    /// Looks up which action consumed a proof.
    #[must_use]
    pub fn used_by(&self, proof_id: &str) -> Option<&str> {
        self.uses.get(proof_id).map(String::as_str)
    }

    /// Number of distinct consumed proofs.
    #[must_use]
    pub fn len(&self) -> usize {
        self.uses.len()
    }

    /// Whether no proof has been consumed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.uses.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Proof lifecycle candidate (task §9)
// ---------------------------------------------------------------------------

/// State of the grant backing a proof at action-start time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantRevisionState {
    /// Grant still active.
    Active,
    /// Grant explicitly revoked.
    Revoked,
    /// Grant expired.
    Expired,
}

impl GrantRevisionState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            GrantRevisionState::Active => "GRANT_ACTIVE",
            GrantRevisionState::Revoked => "GRANT_REVOKED",
            GrantRevisionState::Expired => "GRANT_EXPIRED",
        }
    }
}

/// Deterministic comparison of proof issuance context versus action-start
/// context. No wall-clock TTL is invented: revision and explicit state
/// carry time semantics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofLifecycleCandidate {
    /// Proof id under evaluation.
    pub proof_id: String,
    /// Authority revision when the proof was issued.
    pub issued_authority_revision: u64,
    /// Authority revision at action start.
    pub current_authority_revision: u64,
    /// Owner generation when issued.
    pub issued_owner_generation: u64,
    /// Owner generation at action start.
    pub current_owner_generation: u64,
    /// Current grant state.
    pub grant_state: GrantRevisionState,
    /// Policy revision at action start.
    pub current_policy_revision: u64,
    /// Policy revision bound at issuance.
    pub issued_policy_revision: u64,
    /// Whether the safety overlay was narrowed since issuance.
    pub safety_overlay_narrowed: bool,
    /// Whether the proof already served another operation.
    pub consumed_elsewhere: bool,
}

impl ProofLifecycleCandidate {
    /// Evaluates lifecycle validity.
    ///
    /// # Errors
    /// PBV-003/005/006/007 on any invalidating change.
    pub fn evaluate(&self) -> Result<(), ProofBindingError> {
        if self.consumed_elsewhere {
            return Err(ProofBindingError::ProofActionMismatch {
                detail: "proof already served another operation".to_string(),
            });
        }
        if self.current_authority_revision != self.issued_authority_revision {
            return Err(ProofBindingError::StaleAuthorityRevision {
                detail: format!(
                    "authority revision {} -> {}",
                    self.issued_authority_revision, self.current_authority_revision
                ),
            });
        }
        if self.grant_state != GrantRevisionState::Active {
            return Err(ProofBindingError::StaleAuthorityRevision {
                detail: format!("grant state is {}", self.grant_state.as_str()),
            });
        }
        if self.current_owner_generation != self.issued_owner_generation {
            return Err(ProofBindingError::StaleFence {
                detail: "owner generation fence moved after issuance".to_string(),
            });
        }
        if self.current_policy_revision != self.issued_policy_revision {
            return Err(ProofBindingError::ProofScopeIntentMismatch {
                detail: "policy revision moved; intent must be re-evaluated".to_string(),
            });
        }
        if self.safety_overlay_narrowed {
            return Err(ProofBindingError::ProofScopeIntentMismatch {
                detail: "safety overlay narrowed after proof issuance".to_string(),
            });
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Cross-plane guards (task §9.3): a proof never mints other authority
// ---------------------------------------------------------------------------

/// A proof cannot issue grants, expand delegation, create journal facts,
/// skip fences, clear recovery blocks or close incidents.
///
/// # Errors
/// PBV-002 whenever any forbidden escalation is claimed.
#[allow(clippy::fn_params_excessive_bools)]
pub fn reject_proof_escalation_claim(
    mints_grant: bool,
    expands_delegation: bool,
    creates_journal_fact: bool,
    skips_fence: bool,
) -> Result<(), ProofBindingError> {
    if mints_grant || expands_delegation || creates_journal_fact || skips_fence {
        Err(ProofBindingError::ProofConstructionUnrestricted {
            detail: "an authority proof only attests verified evidence; it cannot mint authority"
                .to_string(),
        })
    } else {
        Ok(())
    }
}

/// A trusted-head reference is not a commit witness (task §10.2).
///
/// # Errors
/// PBV-019 whenever the substitution is claimed.
pub fn reject_head_as_commit_witness(claimed: bool) -> Result<(), ProofBindingError> {
    if claimed {
        Err(ProofBindingError::TrustedHeadMasqueradesCommit {
            detail: "a chain-head reference proves history consistency, not an action commit"
                .to_string(),
        })
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Evidence context matrix (task §8.2): thirteen attributes, no default pass
// ---------------------------------------------------------------------------

/// One row of the P20 evidence context matrix. Every cell is explicit;
/// blocked cells carry a `BLOCKED:` token rather than a defaulting value.
#[derive(Debug, Clone, Copy)]
pub struct EvidenceContextRow {
    /// Evidence kind (matches the P18 inventory).
    pub evidence_kind: &'static str,
    /// Concrete source type.
    pub source_type: &'static str,
    /// Owning authority plane.
    pub authority_plane: &'static str,
    /// Object identity basis.
    pub object_identity: &'static str,
    /// Run binding.
    pub run_binding: &'static str,
    /// Epoch binding.
    pub epoch_binding: &'static str,
    /// Scope binding.
    pub scope_binding: &'static str,
    /// Intent binding.
    pub intent_binding: &'static str,
    /// Revision binding.
    pub revision_binding: &'static str,
    /// Fence binding.
    pub fence_binding: &'static str,
    /// Commit durability class.
    pub commit_durability: &'static str,
    /// Whether the evidence is required for action admission.
    pub required_for_action: &'static str,
    /// Proof eligibility.
    pub proof_eligibility: &'static str,
    /// Unresolved source, or `none`.
    pub unresolved_source: &'static str,
}

/// The P20 evidence context matrix over the real P8/P9 source types.
pub const EVIDENCE_CONTEXT_MATRIX: &[EvidenceContextRow] = &[
    EvidenceContextRow {
        evidence_kind: "EffectIntent",
        source_type: "af-effect-runtime::intent::ExactEffectIntent",
        authority_plane: "AUTHORIZATION",
        object_identity: "intent id + subject + operation",
        run_binding: "run_id on intent",
        epoch_binding: "execution epoch at construction",
        scope_binding: "requested operation scope",
        intent_binding: "self (exact intent digest)",
        revision_binding: "immutable intent revision",
        fence_binding: "BLOCKED: no fence on intent",
        commit_durability: "INTERNAL_EVIDENCE_OBSERVED",
        required_for_action: "yes for pre_action_durable",
        proof_eligibility: "eligible after policy evaluation",
        unresolved_source: "none",
    },
    EvidenceContextRow {
        evidence_kind: "PolicyDecision",
        source_type: "af-effect-runtime::policy::PolicyDecision",
        authority_plane: "AUTHORIZATION",
        object_identity: "policy request hash + decision ordinal",
        run_binding: "run_id on policy request",
        epoch_binding: "epoch at evaluation",
        scope_binding: "decision scope",
        intent_binding: "request hash binds intent",
        revision_binding: "policy revision",
        fence_binding: "BLOCKED: policy carries no owner fence",
        commit_durability: "PRIMARY_EVIDENCE_COMMITTED_IN_MODEL",
        required_for_action: "yes (permit required)",
        proof_eligibility: "eligible; production PDP missing",
        unresolved_source: "no production PDP",
    },
    EvidenceContextRow {
        evidence_kind: "DelegationGrant",
        source_type: "af-effect-runtime::authority::DelegationGrant",
        authority_plane: "AUTHORIZATION",
        object_identity: "delegation chain node id",
        run_binding: "delegation run context",
        epoch_binding: "epoch at chain evaluation",
        scope_binding: "attenuated authority ceiling",
        intent_binding: "BLOCKED: no exact-intent field",
        revision_binding: "chain node revision",
        fence_binding: "BLOCKED: no owner fence",
        commit_durability: "INTERNAL_EVIDENCE_OBSERVED",
        required_for_action: "when delegation is required",
        proof_eligibility: "eligible; ceiling never expanded by proof",
        unresolved_source: "none",
    },
    EvidenceContextRow {
        evidence_kind: "ObligationEvidence",
        source_type: "af-effect-runtime::policy::ObligationEvidence",
        authority_plane: "AUTHORIZATION",
        object_identity: "obligation id + state",
        run_binding: "run_id of imposing decision",
        epoch_binding: "epoch at state transition",
        scope_binding: "obligation scope",
        intent_binding: "BLOCKED: indirect via policy decision",
        revision_binding: "obligation state revision",
        fence_binding: "BLOCKED: no owner fence",
        commit_durability: "INTERNAL_EVIDENCE_OBSERVED",
        required_for_action: "conditional",
        proof_eligibility: "eligible as supporting evidence",
        unresolved_source: "none",
    },
    EvidenceContextRow {
        evidence_kind: "EffectGrant",
        source_type: "af-effect-runtime::grant::EffectGrant",
        authority_plane: "EXECUTION_SECURITY",
        object_identity: "grant id + intent reference",
        run_binding: "run_id on grant",
        epoch_binding: "epoch at issuance",
        scope_binding: "eight-facet grant scope",
        intent_binding: "intent reference",
        revision_binding: "grant issuance revision",
        fence_binding: "BLOCKED: grant references fence separately",
        commit_durability: "PRIMARY_EVIDENCE_COMMITTED_IN_MODEL",
        required_for_action: "yes for protected actions",
        proof_eligibility: "eligible; proof never re-issues the grant",
        unresolved_source: "none",
    },
    EvidenceContextRow {
        evidence_kind: "ProviderDispatchRecord",
        source_type: "af-effect-runtime::dispatch::ProviderDispatchRecord",
        authority_plane: "EXECUTION_SECURITY",
        object_identity: "dispatch id + grant reference",
        run_binding: "run_id on dispatch",
        epoch_binding: "epoch at dispatch",
        scope_binding: "adapter dispatch scope",
        intent_binding: "via grant intent reference",
        revision_binding: "dispatch log ordinal",
        fence_binding: "BLOCKED: dispatch carries no fence",
        commit_durability: "PRIMARY_EVIDENCE_COMMITTED_IN_MODEL",
        required_for_action: "post-start evidence",
        proof_eligibility: "eligible for reconciliation, not admission",
        unresolved_source: "none",
    },
    EvidenceContextRow {
        evidence_kind: "EffectReceipt",
        source_type: "af-effect-runtime::receipt::EffectReceipt",
        authority_plane: "EXECUTION_SECURITY",
        object_identity: "receipt id + dispatch reference",
        run_binding: "run_id on receipt",
        epoch_binding: "epoch at observation",
        scope_binding: "observed effect scope",
        intent_binding: "via dispatch/grant chain",
        revision_binding: "receipt ordinal",
        fence_binding: "BLOCKED: receipt carries no fence",
        commit_durability: "PRIMARY_EVIDENCE_COMMITTED_IN_MODEL",
        required_for_action: "reconciliation only",
        proof_eligibility: "STILL_UNKNOWN never rewritten by audit proof",
        unresolved_source: "none",
    },
    EvidenceContextRow {
        evidence_kind: "RunOwnershipAndFenceEvidence",
        source_type: "af-durability::fencing::RunOwnershipRecord, JournalWriterFence",
        authority_plane: "COORDINATION",
        object_identity: "RunOwnerGeneration + fence token",
        run_binding: "run_id on ownership record",
        epoch_binding: "epoch at ownership acquisition",
        scope_binding: "writer ownership scope",
        intent_binding: "BLOCKED: ownership is intent-agnostic",
        revision_binding: "monotonic owner generation",
        fence_binding: "self (JournalWriterFence token)",
        commit_durability: "PRIMARY_EVIDENCE_COMMITTED_IN_MODEL",
        required_for_action: "yes (fence validation)",
        proof_eligibility: "eligible; cross-process store missing",
        unresolved_source: "no cross-process durable storage",
    },
    EvidenceContextRow {
        evidence_kind: "ResourceHandleBinding",
        source_type: "af-effect-runtime::resource::ResourceHandle",
        authority_plane: "EXECUTION_SECURITY",
        object_identity: "handle id + resource identity",
        run_binding: "run_id at handle issuance",
        epoch_binding: "epoch at issuance",
        scope_binding: "capability ceiling scope",
        intent_binding: "via grant resource facet",
        revision_binding: "handle state revision",
        fence_binding: "BLOCKED: handle carries no fence",
        commit_durability: "INTERNAL_EVIDENCE_OBSERVED",
        required_for_action: "when the action needs a handle",
        proof_eligibility: "eligible as supporting evidence",
        unresolved_source: "none",
    },
    EvidenceContextRow {
        evidence_kind: "BudgetUsageEvidence",
        source_type: "af-effect-runtime::budget::UsageEvidence, Reservation",
        authority_plane: "ACCOUNTING",
        object_identity: "reservation id + budget id",
        run_binding: "run_id on reservation",
        epoch_binding: "epoch at reserve/settle",
        scope_binding: "budget scope",
        intent_binding: "BLOCKED: budget is intent-agnostic",
        revision_binding: "reservation state revision",
        fence_binding: "BLOCKED: no owner fence",
        commit_durability: "INTERNAL_EVIDENCE_OBSERVED",
        required_for_action: "conditional on budget facet",
        proof_eligibility: "eligible; never a replacement Usage Ledger",
        unresolved_source: "none",
    },
    EvidenceContextRow {
        evidence_kind: "RunAdmissionRecord",
        source_type: "(unmaterialized)",
        authority_plane: "ADMISSION",
        object_identity: "BLOCKED: no machine contract",
        run_binding: "BLOCKED",
        epoch_binding: "BLOCKED",
        scope_binding: "BLOCKED",
        intent_binding: "BLOCKED",
        revision_binding: "BLOCKED",
        fence_binding: "BLOCKED",
        commit_durability: "BLOCKED: no primary source",
        required_for_action: "BLOCKED",
        proof_eligibility: "INELIGIBLE: MISSING_PRIMARY_EVIDENCE_SOURCE",
        unresolved_source: "MISSING_PRIMARY_EVIDENCE_SOURCE",
    },
];
