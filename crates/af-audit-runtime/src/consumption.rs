//! P29 operation-bound permit consumption (INV-P29-02/03/05).
//!
//! P28 sealed the permit's binding at issuance; P29 gives that binding
//! mandatory semantics at the consumption point. A protected append now
//! flows through one typed [`ProtectedAppendRequest`], one live
//! [`ProtectedOperationContext`] and the [`PermitConsumptionLedger`], which
//! re-compares operation, authority, proof, revision, stream, head,
//! run/epoch and record material against the current state owner before
//! appending. Comparing two caller-supplied structs is not accepted as
//! proof: TEST_ONLY permits additionally require a live registry
//! resolution, and authority-issued permits require a crate-internal
//! context no external crate can construct.
//!
//! The ledger is an in-memory, single-process model owner. It provides no
//! durable single-use semantics: a destroyed ledger reports
//! [`PermitRecoveryVerdict::VolatileStateLost`], never a silent replay.

use crate::authority_source::{TestAuthoritySourceRegistry, VerifiedAuthoritySnapshotHandle};
use crate::capability::{
    ProtectedCapabilityDomain, TestModelAuthorityBoundary, VerifiedPermitDomain,
    verify_authority_domain, verify_test_permit_domain,
};
use crate::integrity::hash_frames;
use crate::pcv::PermitConsumptionError;
use crate::stream::{
    AuditChainHead, AuditRecordCore, AuditSeq, AuditStream, ProtectedAppendPermit,
    ProtectedOperation, ProtectedPermitProvenance,
};
use std::collections::BTreeMap;

/// Deterministic fingerprint of the exact record material a permit may back.
/// Distinct type/evidence/narrative/idempotency material yields distinct
/// fingerprints (PCV-016).
#[must_use]
pub fn record_material_fingerprint(core: &AuditRecordCore) -> String {
    let evidence = core
        .primary_evidence_refs
        .iter()
        .map(|reference| {
            format!(
                "{}:{}:{}:{}",
                reference.evidence_kind,
                reference.source_crate,
                reference.identity_reference,
                reference.evidence_digest.as_hex()
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    hash_frames(
        "af-audit-runtime/permit-consumption/1-draft",
        &[
            core.record_type.as_bytes(),
            evidence.as_bytes(),
            core.narrative_category.as_bytes(),
            core.idempotency_key.as_bytes(),
        ],
    )
    .as_hex()
    .to_string()
}

/// Stable fingerprint of one sealed permit, used as the single-use index key.
#[must_use]
fn permit_fingerprint(permit: &ProtectedAppendPermit) -> String {
    let binding = permit.binding();
    hash_frames(
        "af-audit-runtime/permit-identity/1-draft",
        &[
            permit.operation().category().as_bytes(),
            binding.operation_id().as_bytes(),
            binding.authority_reference().as_bytes(),
            binding.stream_identity().as_bytes(),
            binding.authority_revision().to_string().as_bytes(),
            binding.record_binding().as_bytes(),
            permit.provenance().as_str().as_bytes(),
        ],
    )
    .as_hex()
    .to_string()
}

/// Crate-internal access to the permit fingerprint for the P30 transaction
/// driver (single-use index key, frame `permit-identity/1-draft`).
#[must_use]
pub(crate) fn permit_fingerprint_pub(permit: &ProtectedAppendPermit) -> String {
    permit_fingerprint(permit)
}

/// Typed protected-append request. The operation identity lives here rather
/// than in a narrative string: an [`AuditRecordCore`] has no formal
/// operation field, so authorization never parses free text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedAppendRequest<'a> {
    /// Operation the caller asks to consume.
    pub operation: ProtectedOperation,
    /// Typed operation identity (repair/correction/action id).
    pub operation_id: String,
    /// Authority reference the caller claims (must match the permit).
    pub authority_reference: String,
    /// Proof identity for repair operations, when applicable.
    pub proof_identity: Option<String>,
    /// Exact record material to append.
    pub record: AuditRecordCore,
    /// Head precondition.
    pub expected_head: Option<&'a AuditChainHead>,
    /// Current run, when the operation is run-scoped.
    pub run_id: Option<String>,
    /// Current epoch, when the operation is epoch-scoped.
    pub execution_epoch: Option<u64>,
    /// Append identity; must equal the record idempotency key.
    pub append_identity: String,
}

/// Live state-owner context a permit is consumed against. The test-model
/// constructor resolves the registry handle up front; the authority-issued
/// constructor is crate-internal because only the three issuers hold the
/// current revision of a sealed authority.
#[derive(Debug)]
pub struct ProtectedOperationContext<'a> {
    stream_identity: String,
    current_authority_revision: u64,
    run_id: Option<String>,
    execution_epoch: Option<u64>,
    test_registry: Option<&'a TestAuthoritySourceRegistry>,
    test_handle: Option<&'a VerifiedAuthoritySnapshotHandle>,
    source_label: String,
}

impl<'a> ProtectedOperationContext<'a> {
    /// TEST_ONLY context. The handle is resolved against the live registry
    /// immediately, so a foreign (PCV-007) or stale (PCV-008) handle fails
    /// before any append is attempted.
    ///
    /// # Errors
    /// PCV-007/008/012 on registry resolution failure.
    pub fn for_test_model(
        registry: &'a TestAuthoritySourceRegistry,
        handle: &'a VerifiedAuthoritySnapshotHandle,
        stream_identity: &str,
        run_id: Option<String>,
        execution_epoch: Option<u64>,
    ) -> Result<Self, PermitConsumptionError> {
        registry
            .resolve_current(handle)
            .map_err(|error| crate::capability::map_resolution_public(&error))?;
        Ok(Self {
            stream_identity: stream_identity.to_string(),
            current_authority_revision: registry.current_revision().raw(),
            run_id,
            execution_epoch,
            test_registry: Some(registry),
            test_handle: Some(handle),
            source_label: registry.identity().as_str().to_string(),
        })
    }

    /// Crate-internal context for authority-issued permits.
    pub(crate) fn for_authority_issued(
        stream_identity: &str,
        current_authority_revision: u64,
        run_id: Option<String>,
        execution_epoch: Option<u64>,
        source_label: &str,
    ) -> Self {
        Self {
            stream_identity: stream_identity.to_string(),
            current_authority_revision,
            run_id,
            execution_epoch,
            test_registry: None,
            test_handle: None,
            source_label: source_label.to_string(),
        }
    }

    /// Current authority revision observed by the state owner.
    #[must_use]
    pub const fn current_authority_revision(&self) -> u64 {
        self.current_authority_revision
    }

    /// Bound stream identity.
    #[must_use]
    pub fn stream_identity(&self) -> &str {
        &self.stream_identity
    }

    /// Source label (registry identity or issuer label).
    #[must_use]
    pub fn source_label(&self) -> &str {
        &self.source_label
    }
}

/// The sealed result of one full operation-binding verification. Private
/// fields: only the consumption ledger mints one, so a caller cannot assert
/// "consumed" without going through the state owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedOperationConsumption {
    domain: ProtectedCapabilityDomain,
    operation_id: String,
    append_identity: String,
    stream_identity: String,
    seq: AuditSeq,
    material_fingerprint: String,
    consumption_generation: u64,
    boundary: TestModelAuthorityBoundary,
}

impl VerifiedOperationConsumption {
    /// Capability domain the consumption ran in.
    #[must_use]
    pub const fn domain(&self) -> ProtectedCapabilityDomain {
        self.domain
    }
    /// Consumed operation id.
    #[must_use]
    pub fn operation_id(&self) -> &str {
        &self.operation_id
    }
    /// Append identity of the consumption.
    #[must_use]
    pub fn append_identity(&self) -> &str {
        &self.append_identity
    }
    /// Stream the record landed in.
    #[must_use]
    pub fn stream_identity(&self) -> &str {
        &self.stream_identity
    }
    /// Sequence of the appended record.
    #[must_use]
    pub const fn seq(&self) -> AuditSeq {
        self.seq
    }
    /// Material fingerprint that was authorized.
    #[must_use]
    pub fn material_fingerprint(&self) -> &str {
        &self.material_fingerprint
    }
    /// Monotonic consumption generation.
    #[must_use]
    pub const fn consumption_generation(&self) -> u64 {
        self.consumption_generation
    }

    /// P30: rebuilds the sealed consumption from a stored ledger record.
    /// Only crate-internal transaction drivers hold a minted boundary.
    pub(crate) fn from_stored(
        record: &PermitConsumptionRecord,
        boundary: TestModelAuthorityBoundary,
    ) -> Self {
        Self {
            domain: record.domain,
            operation_id: record.operation_id.clone(),
            append_identity: record.append_identity.clone(),
            stream_identity: record.stream_identity.clone(),
            seq: record.seq,
            material_fingerprint: record.material_fingerprint.clone(),
            consumption_generation: record.generation,
            boundary,
        }
    }
}

/// One stored consumption fact (the queryable ledger entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermitConsumptionRecord {
    append_identity: String,
    permit_fingerprint: String,
    domain: ProtectedCapabilityDomain,
    operation_id: String,
    material_fingerprint: String,
    stream_identity: String,
    seq: AuditSeq,
    generation: u64,
}

impl PermitConsumptionRecord {
    /// Append identity.
    #[must_use]
    pub fn append_identity(&self) -> &str {
        &self.append_identity
    }
    /// Capability domain.
    #[must_use]
    pub const fn domain(&self) -> ProtectedCapabilityDomain {
        self.domain
    }
    /// Operation id.
    #[must_use]
    pub fn operation_id(&self) -> &str {
        &self.operation_id
    }
    /// Record sequence.
    #[must_use]
    pub const fn seq(&self) -> AuditSeq {
        self.seq
    }
    /// Consumption generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    /// Material fingerprint.
    #[must_use]
    pub fn material_fingerprint(&self) -> &str {
        &self.material_fingerprint
    }

    /// P30: sealed permit fingerprint backing this consumption.
    #[must_use]
    pub(crate) fn permit_fingerprint_pub(&self) -> &str {
        &self.permit_fingerprint
    }

    /// Stream identity this consumption was bound to.
    #[must_use]
    pub fn stream_identity(&self) -> &str {
        &self.stream_identity
    }

    /// P33 crate-internal constructor for recovery. The caller is responsible
    /// for re-validating the surrounding snapshot; this only rebuilds the
    /// record shape from persisted, integrity-checked fields.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_persisted(
        append_identity: String,
        permit_fingerprint: String,
        domain: ProtectedCapabilityDomain,
        operation_id: String,
        material_fingerprint: String,
        stream_identity: String,
        seq: AuditSeq,
        generation: u64,
    ) -> Self {
        Self {
            append_identity,
            permit_fingerprint,
            domain,
            operation_id,
            material_fingerprint,
            stream_identity,
            seq,
            generation,
        }
    }
}

/// The six recovery interpretations (spec §8.3). A boolean pass/fail can
/// not express these states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermitRecoveryVerdict {
    /// The model holds a committed consumption for the identity.
    CommittedInModel(PermitConsumptionRecord),
    /// Commit landed but the ACK was lost; query only, no re-execution.
    CommitAckUnknown(PermitConsumptionRecord),
    /// The identity exists with conflicting material.
    Conflict(String),
    /// Evidence is insufficient; reconciliation is required.
    RecoveryRequired(String),
    /// The in-memory ledger was destroyed; the old state cannot be rebuilt.
    VolatileStateLost(String),
    /// Whether anything ran cannot be determined.
    OutcomeUnknown(String),
}

impl PermitRecoveryVerdict {
    /// Machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::CommittedInModel(_) => "COMMITTED_IN_MODEL",
            Self::CommitAckUnknown(_) => "COMMIT_ACK_UNKNOWN",
            Self::Conflict(_) => "CONFLICT",
            Self::RecoveryRequired(_) => "RECOVERY_REQUIRED",
            Self::VolatileStateLost(_) => "RECOVERY_VOLATILE_STATE_LOST",
            Self::OutcomeUnknown(_) => "OUTCOME_UNKNOWN",
        }
    }
}

/// The single-owner consumption ledger for protected appends. It owns the
/// single-use permit index and the append-identity idempotency index, and it
/// is the only public entry that appends a protected record.
#[derive(Debug, Clone, Default)]
pub struct PermitConsumptionLedger {
    consumed: BTreeMap<String, PermitConsumptionRecord>,
    permit_index: BTreeMap<String, String>,
    generation: u64,
}

impl PermitConsumptionLedger {
    /// Creates an empty ledger.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// P33 crate-internal reconstruction from persisted consumption records.
    /// The single-use permit index and monotonic generation are rebuilt
    /// deterministically rather than trusted from the snapshot.
    #[must_use]
    pub(crate) fn from_persisted(
        consumed: BTreeMap<String, PermitConsumptionRecord>,
        generation: u64,
    ) -> Self {
        let permit_index = consumed
            .values()
            .map(|record| {
                (
                    record.permit_fingerprint.clone(),
                    record.append_identity.clone(),
                )
            })
            .collect();
        Self {
            consumed,
            permit_index,
            generation,
        }
    }

    /// Number of recorded consumptions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.consumed.len()
    }

    /// Whether any consumption was recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.consumed.is_empty()
    }

    /// P33 crate-internal snapshot of the consumed-fact map for persistence.
    #[must_use]
    pub(crate) fn consumed_entries(&self) -> &BTreeMap<String, PermitConsumptionRecord> {
        &self.consumed
    }

    /// P33 crate-internal monotonic generation for persistence.
    #[must_use]
    pub(crate) fn stored_generation(&self) -> u64 {
        self.generation
    }

    /// The stored consumption for one append identity.
    #[must_use]
    pub fn consumption(&self, append_identity: &str) -> Option<&PermitConsumptionRecord> {
        self.consumed.get(append_identity)
    }

    /// Resolves the capability domain of a permit against the live context.
    fn resolve_domain(
        permit: &ProtectedAppendPermit,
        context: &ProtectedOperationContext<'_>,
    ) -> Result<VerifiedPermitDomain, PermitConsumptionError> {
        match permit.provenance() {
            ProtectedPermitProvenance::TestOnlyHandle => {
                let (Some(registry), Some(handle)) = (context.test_registry, context.test_handle)
                else {
                    return Err(PermitConsumptionError::TestRegistryResolutionRequired);
                };
                verify_test_permit_domain(permit, registry, handle)
            }
            ProtectedPermitProvenance::AuthorityIssued => {
                if context.test_registry.is_some() {
                    return Err(PermitConsumptionError::TestFactMasqueradesAuthority);
                }
                verify_authority_domain(
                    permit,
                    context.current_authority_revision,
                    &context.source_label,
                )
            }
        }
    }

    /// Pure consumption-time verification against the live state owner. No
    /// mutation: this is shared by the ledger and by callers that own their
    /// own append transaction (the repair aggregate).
    ///
    /// # Errors
    /// PCV-001..020 on any binding/domain/freshness violation.
    pub fn verify(
        permit: &ProtectedAppendPermit,
        request: &ProtectedAppendRequest<'_>,
        context: &ProtectedOperationContext<'_>,
        stream: &AuditStream,
    ) -> Result<VerifiedPermitDomain, PermitConsumptionError> {
        let domain = Self::resolve_domain(permit, context)?;
        Self::verify_with_domain(permit, request, context, stream, domain)
    }

    /// Binding checks once the capability domain is resolved.
    fn verify_with_domain(
        permit: &ProtectedAppendPermit,
        request: &ProtectedAppendRequest<'_>,
        context: &ProtectedOperationContext<'_>,
        stream: &AuditStream,
        domain: VerifiedPermitDomain,
    ) -> Result<VerifiedPermitDomain, PermitConsumptionError> {
        // Operation enum and category must agree with the record material.
        if permit.operation() != request.operation {
            return Err(PermitConsumptionError::OperationIdentityMismatch);
        }
        if request.operation.category() != request.record.record_type
            || permit.category() != request.record.record_type
        {
            return Err(PermitConsumptionError::OperationCategoryMismatch);
        }
        // Typed operation id, never parsed from a narrative string.
        if permit.binding().operation_id() != request.operation_id {
            return Err(PermitConsumptionError::OperationIdentityMismatch);
        }
        if request.append_identity != request.record.idempotency_key {
            return Err(PermitConsumptionError::AppendIdentityMismatch);
        }
        // Authority reference and optional proof identity.
        if permit.binding().authority_reference() != request.authority_reference {
            return Err(PermitConsumptionError::AuthorityReferenceMismatch);
        }
        if let Some(proof_identity) = &request.proof_identity
            && !permit
                .binding()
                .authority_reference()
                .contains(proof_identity.as_str())
        {
            return Err(PermitConsumptionError::ForeignProofIdentity);
        }
        // Three-way stream identity: permit, live context, live stream.
        if permit.binding().stream_identity() != context.stream_identity
            || context.stream_identity != stream.key().identity_material()
        {
            return Err(PermitConsumptionError::ForeignStreamOrHead);
        }
        // Revision freshness at consumption, not merely at issuance.
        if permit.binding().authority_revision() != context.current_authority_revision {
            return Err(PermitConsumptionError::StaleAuthorityRevision);
        }
        // Head precondition checked explicitly for a stable PCV vocabulary.
        match (request.expected_head, stream.head()) {
            (None, None) => {}
            (Some(expected), Some(actual)) if expected == &actual => {}
            _ => return Err(PermitConsumptionError::ForeignStreamOrHead),
        }
        // Run/epoch when the operation is scoped to one.
        if let (Some(expected_run), Some(current_run)) =
            (request.run_id.as_ref(), context.run_id.as_ref())
            && expected_run != current_run
        {
            return Err(PermitConsumptionError::RunEpochMismatch);
        }
        if let (Some(expected_epoch), Some(current_epoch)) =
            (request.execution_epoch, context.execution_epoch)
            && expected_epoch != current_epoch
        {
            return Err(PermitConsumptionError::RunEpochMismatch);
        }
        // Record material must be exactly what the permit was minted for.
        let material = record_material_fingerprint(&request.record);
        if permit.binding().record_binding() != material {
            return Err(PermitConsumptionError::RecordMaterialMismatch);
        }
        Ok(domain)
    }

    /// P32 migration boundary (INV-P32-01/02). The historical two-`&mut`
    /// protected-write entry is retained for symbol compatibility but can
    /// no longer create a protected record: a protected success must commit
    /// through the single [`crate::protected_transaction::ProtectedAppendState`]
    /// owner (`ProtectedAppendState::commit`), which publishes the stream,
    /// ledger and indexes in one aggregate swap. This entry fails closed
    /// without mutating either argument, returning the cross-family LSV-001
    /// diagnostic so a caller cannot bypass single ownership. General
    /// (non-protected) appends continue to use [`AuditStream::append`].
    ///
    /// # Errors
    /// LSV-001 (`PermitConsumptionError::LegacyDualOwnerProtectedWriteRejected`)
    /// on every protected write attempt.
    #[allow(clippy::needless_pass_by_value)]
    pub fn consume_and_append(
        &mut self,
        _stream: &mut AuditStream,
        _writer_identity: &str,
        _request: ProtectedAppendRequest<'_>,
        _context: &ProtectedOperationContext<'_>,
        _permit: &ProtectedAppendPermit,
    ) -> Result<VerifiedOperationConsumption, PermitConsumptionError> {
        // No state is read for mutation or published: the dual-owner path is
        // closed. Recovery/read helpers on the ledger remain available.
        Err(PermitConsumptionError::LegacyDualOwnerProtectedWriteRejected)
    }

    /// P30 crate-internal domain resolution entry for the transaction driver.
    pub(crate) fn resolve_domain_pub(
        permit: &ProtectedAppendPermit,
        context: &ProtectedOperationContext<'_>,
    ) -> Result<crate::capability::VerifiedPermitDomain, PermitConsumptionError> {
        Self::resolve_domain(permit, context)
    }

    /// P30 crate-internal binding verification entry for the transaction driver.
    pub(crate) fn verify_with_domain_pub(
        permit: &ProtectedAppendPermit,
        request: &ProtectedAppendRequest<'_>,
        context: &ProtectedOperationContext<'_>,
        stream: &AuditStream,
        domain: crate::capability::VerifiedPermitDomain,
    ) -> Result<crate::capability::VerifiedPermitDomain, PermitConsumptionError> {
        Self::verify_with_domain(permit, request, context, stream, domain)
    }

    /// P30: the append identity currently bound to one permit fingerprint.
    #[must_use]
    pub(crate) fn permit_identity_for(&self, fingerprint: &str) -> Option<&str> {
        self.permit_index
            .get(fingerprint)
            .map(std::string::String::as_str)
    }

    /// P30: stages one consumption on a candidate ledger (clone). The
    /// candidate only becomes observable through the driver's single
    /// publication swap; this method never touches the formal owner.
    pub(crate) fn stage_consumption(
        &mut self,
        request: &ProtectedAppendRequest<'_>,
        domain: crate::capability::ProtectedCapabilityDomain,
        material_fingerprint: String,
        permit_fingerprint: String,
        stream_identity: &str,
        seq: crate::stream::AuditSeq,
    ) {
        self.generation += 1;
        let stored = PermitConsumptionRecord {
            append_identity: request.append_identity.clone(),
            permit_fingerprint: permit_fingerprint.clone(),
            domain,
            operation_id: request.operation_id.clone(),
            material_fingerprint,
            stream_identity: stream_identity.to_string(),
            seq,
            generation: self.generation,
        };
        self.permit_index
            .insert(permit_fingerprint, stored.append_identity.clone());
        self.consumed.insert(stored.append_identity.clone(), stored);
    }

    /// P30 deterministic corruption hook: drops the single-use index entry
    /// for one committed consumption while retaining the fact, so recovery
    /// classification can prove an inconsistent snapshot is rejected.
    #[cfg(test)]
    pub(crate) fn simulate_index_removal(&mut self, append_identity: &str) {
        if let Some(record) = self.consumed.get(append_identity) {
            self.permit_index.remove(record.permit_fingerprint_pub());
        }
    }

    /// ACK-loss recovery: query the committed fact only; the caller must not
    /// re-execute. Unknown identities require reconciliation evidence.
    #[must_use]
    pub fn ack_lost_view(&self, append_identity: &str) -> PermitRecoveryVerdict {
        match self.consumed.get(append_identity) {
            Some(record) => PermitRecoveryVerdict::CommitAckUnknown(record.clone()),
            None => PermitRecoveryVerdict::RecoveryRequired(format!(
                "no consumption ledger entry for {append_identity}; reconciliation evidence required"
            )),
        }
    }

    /// Ordinary recovery query for a previously issued identity.
    #[must_use]
    pub fn recovery_view(&self, append_identity: &str) -> PermitRecoveryVerdict {
        match self.consumed.get(append_identity) {
            Some(record) => PermitRecoveryVerdict::CommittedInModel(record.clone()),
            None => PermitRecoveryVerdict::OutcomeUnknown(format!(
                "identity {append_identity} unknown to the volatile ledger; NOT_APPLIED cannot be inferred"
            )),
        }
    }

    /// Verdict returned when the whole in-memory ledger has been destroyed.
    #[must_use]
    pub fn volatile_state_lost(identity: &str) -> PermitRecoveryVerdict {
        PermitRecoveryVerdict::VolatileStateLost(format!(
            "consumption ledger destroyed; state for {identity} cannot be rebuilt in process"
        ))
    }
}
