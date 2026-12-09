//! P25/P27 transactional repair consistency (INV-P25-02, INV-P27-02).
//!
//! P24 recorded proof consumption *before* the audit append, so a failed
//! append could leave the observable state "proof consumed, repair not
//! committed". The coordinator closes that window: prepare runs every check
//! without mutation; commit clones the whole ledger working set, applies
//! proof consumption and the protected audit append on the clone, and swaps
//! once on full success. A failed commit is dropped, so no
//! consumed-without-commit state is observable.
//!
//! P27 unification (INV-P27-02): the [`RepairTransactionLedger`] is now the
//! single aggregate owner of the stream, the proof-use registry, the
//! committed-fact index and the proof→transaction index. Both success
//! entries — [`RepairTransactionCoordinator::commit`] and the legacy flat
//! [`crate::repair_authority::execute_repair_authorized`] — route through
//! one ledger method with one [`RepairTransactionIdentity`], one conflict
//! fingerprint and one recovery fact, so the same transaction can never
//! produce conflicting success facts across APIs (TBV-013..018).

use crate::authority_source::{TestAuthoritySourceRegistry, VerifiedAuthoritySnapshotHandle};
use crate::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use crate::evidence::PrimaryEvidenceRef;
use crate::repair::AuditRepairRequest;
use crate::repair_authority::{RepairAuthorityProof, RepairProofUseRegistry};
use crate::resolver::{
    AuthoritySnapshot, EvidenceResolutionContext, PrimaryEvidenceResolver, SnapshotEvidenceResolver,
};
use crate::stream::{
    AuditChainHead, AuditSeq, AuditStream, ProtectedAppendPermit, ProtectedOperation,
};
use std::collections::BTreeMap;

/// The five repair transaction facts (spec §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairTransactionStage {
    /// Inputs and head/authority checked; nothing mutated.
    Checked,
    /// Proof consumption reserved inside the candidate commit.
    ConsumptionReserved,
    /// The audit append was attempted on the candidate stream.
    AppendAttempted,
    /// The append landed in the model stream.
    AppendCommittedInModel,
    /// The repair transaction reached its terminal confirmation.
    RepairTerminalConfirmed,
}

impl RepairTransactionStage {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Checked => "CHECKED",
            Self::ConsumptionReserved => "CONSUMPTION_RESERVED",
            Self::AppendAttempted => "APPEND_ATTEMPTED",
            Self::AppendCommittedInModel => "APPEND_COMMITTED_IN_MODEL",
            Self::RepairTerminalConfirmed => "REPAIR_TERMINAL_CONFIRMED",
        }
    }
}

/// Stable identity of one repair transaction (idempotency key). The inner
/// value is private: callers obtain an identity through the controlled
/// constructor and the ledger refuses empty identities (TBV-013).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepairTransactionIdentity(String);

impl RepairTransactionIdentity {
    /// Creates a non-empty transaction identity.
    ///
    /// # Errors
    /// TBV-013 when the supplied identity is empty.
    pub fn create(value: &str) -> Result<Self, crate::tbv::TrustedBoundaryError> {
        if value.is_empty() {
            return Err(
                crate::tbv::TrustedBoundaryError::RepairWithoutTransactionIdentity {
                    detail: "repair transaction identity must be non-empty (TBV-013)".to_string(),
                },
            );
        }
        Ok(Self(value.to_string()))
    }

    /// Identity text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Expected head the repair was prepared against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairTransactionExpectedHead {
    /// Optional expected chain head.
    pub head: Option<AuditChainHead>,
}

/// All inputs for one transactional repair.
#[derive(Debug)]
pub struct RepairTransactionRequest<'a> {
    /// Idempotent transaction identity.
    pub identity: &'a RepairTransactionIdentity,
    /// The repair request carrying evidence.
    pub request: &'a AuditRepairRequest,
    /// Operation-bound repair proof.
    pub proof: &'a RepairAuthorityProof,
    /// P27: identified authority source backing the snapshot.
    pub source: &'a TestAuthoritySourceRegistry,
    /// P27: sealed current-revision handle (no self-attested snapshot).
    pub handle: &'a VerifiedAuthoritySnapshotHandle,
    /// Evidence reference matching the proof.
    pub reference: &'a PrimaryEvidenceRef,
    /// Resolution context (run/epoch/scope/revision).
    pub resolution: &'a EvidenceResolutionContext,
    /// Head precondition.
    pub expected_head: RepairTransactionExpectedHead,
}

/// Observable consumption state of one repair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairConsumptionState {
    /// No consumption recorded yet.
    None,
    /// Consumption and append committed together.
    ConsumedAndCommitted,
}

/// The committed repair transaction record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairCommitResult {
    /// Transaction identity.
    pub transaction_id: String,
    /// Final stage.
    pub stage: RepairTransactionStage,
    /// Sequence of the appended/backfilled record.
    pub seq: u64,
    /// Whether this call appended a new record (false on idempotent replay).
    pub newly_appended: bool,
}

/// P27: the single queryable repair commit fact shared by every success
/// entry. Private fields: only the ledger can mint one, so a caller cannot
/// fabricate a committed repair without the matching proof consumption and
/// audit append.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairCommittedFact {
    transaction_identity: String,
    operation_id: String,
    backfill_key: String,
    proof_id_hex: String,
    target_stream_identity: String,
    seq: AuditSeq,
    authority_revision: u64,
}

impl RepairCommittedFact {
    /// Transaction identity that owns the fact.
    #[must_use]
    pub fn transaction_identity(&self) -> &str {
        &self.transaction_identity
    }
    /// Bound repair operation id.
    #[must_use]
    pub fn operation_id(&self) -> &str {
        &self.operation_id
    }
    /// Backfill idempotency key.
    #[must_use]
    pub fn backfill_key(&self) -> &str {
        &self.backfill_key
    }
    /// Consumed proof id.
    #[must_use]
    pub fn proof_id_hex(&self) -> &str {
        &self.proof_id_hex
    }
    /// Target stream identity.
    #[must_use]
    pub fn target_stream_identity(&self) -> &str {
        &self.target_stream_identity
    }
    /// Sequence of the repair record.
    #[must_use]
    pub const fn seq(&self) -> AuditSeq {
        self.seq
    }
    /// Authority revision observed at commit.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }
}

/// Recovery view for ACK-loss / restart handling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairRecoveryView {
    /// Transaction identity.
    pub transaction_id: String,
    /// Whether the model holds a committed repair for this id.
    pub committed_in_model: bool,
    /// Consumption fact.
    pub consumption: RepairConsumptionState,
    /// Final stage when committed.
    pub stage: Option<RepairTransactionStage>,
    /// Evidence marker; volatile loss is reported honestly.
    pub evidence_level: &'static str,
}

/// R-B independent-owner partial-commit markers. The model never claims
/// these stores commit atomically.
#[must_use]
pub fn repair_partial_commit_markers() -> [&'static str; 2] {
    [
        "REPAIR_PARTIAL_COMMIT_DETECTED",
        "REPAIR_RECONCILIATION_REQUIRED",
    ]
}

/// P27 aggregate owner of every repair transaction fact. One clone-and-swap
/// over this struct is the only write boundary, replacing the two sequential
/// stream/registry assignments of the P25/P26 core (spec §7.4).
#[derive(Debug, Clone)]
pub struct RepairTransactionLedger {
    stream: AuditStream,
    proof_registry: RepairProofUseRegistry,
    committed: BTreeMap<String, RepairCommittedFact>,
    proof_index: BTreeMap<String, String>,
}

impl RepairTransactionLedger {
    /// Wraps an existing model stream with empty registries.
    #[must_use]
    pub fn new(stream: AuditStream) -> Self {
        Self {
            stream,
            proof_registry: RepairProofUseRegistry::new(),
            committed: BTreeMap::new(),
            proof_index: BTreeMap::new(),
        }
    }

    /// The owned model stream.
    #[must_use]
    pub fn stream(&self) -> &AuditStream {
        &self.stream
    }

    /// Consumes the ledger and returns the owned model stream.
    #[must_use]
    pub fn into_stream(self) -> AuditStream {
        self.stream
    }

    /// The owned proof-use registry.
    #[must_use]
    pub fn proof_registry(&self) -> &RepairProofUseRegistry {
        &self.proof_registry
    }

    /// Number of committed repair transactions.
    #[must_use]
    pub fn committed_count(&self) -> usize {
        self.committed.len()
    }

    /// The committed fact for one transaction identity, if any.
    #[must_use]
    pub fn committed_fact(
        &self,
        identity: &RepairTransactionIdentity,
    ) -> Option<&RepairCommittedFact> {
        self.committed.get(identity.as_str())
    }

    /// Recovery query for a repair transaction id. An unknown id is an
    /// untrusted/volatile state, never a "not applied" conclusion.
    #[must_use]
    pub fn recovery_view(&self, identity: &RepairTransactionIdentity) -> RepairRecoveryView {
        match self.committed.get(identity.as_str()) {
            Some(_committed) => RepairRecoveryView {
                transaction_id: identity.as_str().to_string(),
                committed_in_model: true,
                consumption: RepairConsumptionState::ConsumedAndCommitted,
                stage: Some(RepairTransactionStage::RepairTerminalConfirmed),
                evidence_level: "REPAIR_TRANSACTION_MODEL_VERIFIED",
            },
            None => RepairRecoveryView {
                transaction_id: identity.as_str().to_string(),
                committed_in_model: false,
                consumption: RepairConsumptionState::None,
                stage: None,
                evidence_level: crate::transaction::VOLATILE_STATE_LOST,
            },
        }
    }

    /// The single transactional repair write core shared by every success
    /// entry. Identity/index checks and all authority preparation run before
    /// any mutation; the mutation happens on a cloned ledger and is published
    /// through exactly one assignment, so a failure leaves every owned state
    /// untouched (no consumed-without-commit, INV-P26-02/INV-P27-02).
    ///
    /// # Errors
    /// TBV-013..018 for identity/index/provenance failures; stable
    /// SAV/AUV codes (carried in the detail) for authority and append failures.
    #[allow(clippy::too_many_arguments)]
    pub fn commit(
        &mut self,
        identity: &RepairTransactionIdentity,
        expected_head: Option<&AuditChainHead>,
        request: &AuditRepairRequest,
        proof: &RepairAuthorityProof,
        source: &TestAuthoritySourceRegistry,
        handle: &VerifiedAuthoritySnapshotHandle,
        reference: &PrimaryEvidenceRef,
        resolution: &EvidenceResolutionContext,
    ) -> Result<RepairCommitResult, crate::AuditError> {
        let ctx = proof.context();
        let plan = crate::repair::plan_repair(request)?;
        let fingerprint = (
            ctx.repair_operation_id.clone(),
            plan.backfill_key.clone(),
            proof.proof_id_hex().to_string(),
        );

        // Unified idempotency/conflict index (same semantics for every entry).
        if let Some(existing) = self.committed.get(identity.as_str()) {
            if existing.operation_id != fingerprint.0
                || existing.backfill_key != fingerprint.1
                || existing.proof_id_hex != fingerprint.2
            {
                return Err(crate::AuditError::RepairOperationAuthorizationRequired {
                    detail: format!(
                        "same repair transaction identity {} redelivered with different \
                         material (TBV-014)",
                        identity.as_str()
                    ),
                });
            }
            return Ok(RepairCommitResult {
                transaction_id: identity.as_str().to_string(),
                stage: RepairTransactionStage::RepairTerminalConfirmed,
                seq: existing.seq.raw(),
                newly_appended: false,
            });
        }
        // A proof already consumed under another transaction identity cannot
        // be re-consumed automatically (TBV-015).
        if let Some(prior_identity) = self.proof_index.get(proof.proof_id_hex())
            && prior_identity != identity.as_str()
        {
            return Err(crate::AuditError::RepairOperationAuthorizationRequired {
                detail: format!(
                    "proof {} already committed under transaction {} (TBV-015)",
                    proof.proof_id_hex(),
                    prior_identity
                ),
            });
        }

        // Resolve the trusted snapshot, then run every prepare check.
        let snapshot = source.resolve_current(handle).map_err(|error| {
            crate::AuditError::RepairOperationAuthorizationRequired {
                detail: format!("{}: repair authority source rejected", error.code()),
            }
        })?;
        Self::prepare_borrowed(
            &self.stream,
            expected_head,
            request,
            proof,
            snapshot,
            reference,
            resolution,
        )?;

        // Single aggregate clone-and-swap.
        let mut candidate = self.clone();
        candidate
            .proof_registry
            .record_use(proof, &ctx.repair_operation_id)
            .map_err(
                |error| crate::AuditError::RepairOperationAuthorizationRequired {
                    detail: error.to_string(),
                },
            )?;
        let before = candidate.stream.len();
        let core = crate::stream::AuditRecordCore {
            record_type: "AUDIT_BACKFILL".to_string(),
            primary_evidence_refs: request.evidence_refs.clone(),
            narrative_category: request.narrative_category.clone(),
            idempotency_key: plan.backfill_key.clone(),
        };
        // P29: the permit binds the exact record material and the full
        // operation binding is revalidated at the consumption point before
        // the single aggregate swap. The ledger's proof index remains the
        // single-use owner; this verify adds the consumption-layer checks.
        let material = record_material_fingerprint(&core);
        let permit = ProtectedAppendPermit::for_repair(
            proof.proof_id_hex(),
            &ctx.repair_operation_id,
            &ctx.target_stream_identity,
            ctx.authority_revision,
            &material,
        );
        let authority_reference = format!("repair-proof:{}", proof.proof_id_hex());
        let context = ProtectedOperationContext::for_authority_issued(
            &ctx.target_stream_identity,
            ctx.authority_revision,
            Some(resolution.run_id.clone()),
            Some(resolution.execution_epoch),
            "repair-transaction-ledger",
        );
        let consumption_request = ProtectedAppendRequest {
            operation: ProtectedOperation::RepairBackfill,
            operation_id: ctx.repair_operation_id.clone(),
            authority_reference,
            proof_identity: Some(proof.proof_id_hex().to_string()),
            record: core.clone(),
            expected_head,
            run_id: Some(resolution.run_id.clone()),
            execution_epoch: Some(resolution.execution_epoch),
            append_identity: plan.backfill_key.clone(),
        };
        PermitConsumptionLedger::verify(&permit, &consumption_request, &context, &candidate.stream)
            .map_err(
                |error| crate::AuditError::RepairOperationAuthorizationRequired {
                    detail: format!("{}: repair consumption binding rejected", error.code()),
                },
            )?;
        let record =
            candidate
                .stream
                .append_protected(expected_head, "audit-repair", core, &permit)?;
        let fact = RepairCommittedFact {
            transaction_identity: identity.as_str().to_string(),
            operation_id: fingerprint.0.clone(),
            backfill_key: fingerprint.1.clone(),
            proof_id_hex: fingerprint.2.clone(),
            target_stream_identity: ctx.target_stream_identity.clone(),
            seq: record.envelope.seq,
            authority_revision: ctx.authority_revision,
        };
        candidate
            .committed
            .insert(identity.as_str().to_string(), fact);
        candidate.proof_index.insert(
            proof.proof_id_hex().to_string(),
            identity.as_str().to_string(),
        );
        let newly_appended = candidate.stream.len() > before;
        // One publish assignment for the whole repair working set.
        *self = candidate;
        Ok(RepairCommitResult {
            transaction_id: identity.as_str().to_string(),
            seq: record.envelope.seq.raw(),
            stage: RepairTransactionStage::RepairTerminalConfirmed,
            newly_appended,
        })
    }

    /// Shared prepare logic over a borrowed stream. Every check runs before
    /// any mutation, so a failed prepare cannot consume a proof.
    fn prepare_borrowed(
        stream: &AuditStream,
        expected_head: Option<&AuditChainHead>,
        request: &AuditRepairRequest,
        proof: &RepairAuthorityProof,
        snapshot: &AuthoritySnapshot,
        reference: &PrimaryEvidenceRef,
        resolution: &EvidenceResolutionContext,
    ) -> Result<(), crate::AuditError> {
        let ctx = proof.context();
        if ctx.target_stream_identity != stream.key().identity_material() {
            return Err(crate::AuditError::RepairOperationAuthorizationRequired {
                detail: format!(
                    "repair proof targets another stream (SAV-012): {} != {}",
                    ctx.target_stream_identity,
                    stream.key().identity_material()
                ),
            });
        }
        if let Some(head) = expected_head
            && Some(head) != stream.head().as_ref()
        {
            return Err(crate::AuditError::RepairOperationAuthorizationRequired {
                detail: "stream head changed after proof issuance (ECV-015/FTV-012)".to_string(),
            });
        }
        let verdict = SnapshotEvidenceResolver::new(snapshot).resolve(reference, resolution);
        crate::resolver::require_resolved_evidence(&verdict).map_err(|_| {
            crate::AuditError::RepairOperationAuthorizationRequired {
                detail: format!(
                    "repair authority stale at prepare (ECV-015/FTV-011): {}",
                    verdict.reason
                ),
            }
        })?;
        if snapshot.revision != resolution.snapshot_revision {
            return Err(crate::AuditError::RepairOperationAuthorizationRequired {
                detail: format!(
                    "authority revision moved: snapshot {} != resolution {}",
                    snapshot.revision, resolution.snapshot_revision
                ),
            });
        }
        for evidence in &request.evidence_refs {
            if evidence.identity_reference != ctx.primary_evidence_identity
                || evidence.evidence_digest.as_hex() != ctx.evidence_digest_hex
            {
                return Err(crate::AuditError::RepairOperationAuthorizationRequired {
                    detail: "repair evidence does not match the proof (SAV-012)".to_string(),
                });
            }
        }
        if ctx.authority_revision == 0 {
            return Err(crate::AuditError::RepairOperationAuthorizationRequired {
                detail: "stale repair authority revision (SAV-013)".to_string(),
            });
        }
        Ok(())
    }
}

/// Single-owner (R-A) transactional repair coordinator. P27: a thin adapter
/// over the unified [`RepairTransactionLedger`]; it owns no separate state.
#[derive(Debug, Clone)]
pub struct RepairTransactionCoordinator {
    ledger: RepairTransactionLedger,
}

impl RepairTransactionCoordinator {
    /// Wraps an existing model stream with an empty repair ledger.
    #[must_use]
    pub fn new(stream: AuditStream) -> Self {
        Self {
            ledger: RepairTransactionLedger::new(stream),
        }
    }

    /// The owned model stream.
    #[must_use]
    pub fn stream(&self) -> &AuditStream {
        self.ledger.stream()
    }

    /// Number of committed repair transactions.
    #[must_use]
    pub fn committed_count(&self) -> usize {
        self.ledger.committed_count()
    }

    /// Access to the unified ledger (recovery queries, facts).
    #[must_use]
    pub fn ledger(&self) -> &RepairTransactionLedger {
        &self.ledger
    }

    /// Prepare: validates head, authority and proof binding without
    /// mutating any owned state.
    ///
    /// # Errors
    /// Mirrors the flat repair entry's stable codes (SAV-010/SAV-011/SAV-012).
    pub fn prepare(
        &self,
        request: &RepairTransactionRequest<'_>,
    ) -> Result<RepairTransactionStage, crate::AuditError> {
        let snapshot = request
            .source
            .resolve_current(request.handle)
            .map_err(
                |error| crate::AuditError::RepairOperationAuthorizationRequired {
                    detail: format!("{}: repair authority source rejected", error.code()),
                },
            )?;
        RepairTransactionLedger::prepare_borrowed(
            self.ledger.stream(),
            request.expected_head.head.as_ref(),
            request.request,
            request.proof,
            snapshot,
            request.reference,
            request.resolution,
        )?;
        Ok(RepairTransactionStage::Checked)
    }

    /// Commits one repair transaction through the unified ledger. The
    /// transaction identity, conflict fingerprint and committed fact are
    /// identical to the flat entry's.
    ///
    /// # Errors
    /// TBV-014/015 on identity conflicts; flat repair codes on failed checks.
    pub fn commit(
        &mut self,
        request: &RepairTransactionRequest<'_>,
    ) -> Result<RepairCommitResult, crate::AuditError> {
        self.ledger.commit(
            request.identity,
            request.expected_head.head.as_ref(),
            request.request,
            request.proof,
            request.source,
            request.handle,
            request.reference,
            request.resolution,
        )
    }

    /// Recovery view delegating to the unified ledger.
    #[must_use]
    pub fn recovery_view(&self, identity: &RepairTransactionIdentity) -> RepairRecoveryView {
        self.ledger.recovery_view(identity)
    }
}
