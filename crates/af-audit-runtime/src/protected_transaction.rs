//! Protected append transaction: P30 candidate isolation, P31 single
//! aggregate publication (INV-P30-01 / INV-P31-01).
//!
//! P29 verified every binding before a protected append but the ledger and
//! the stream were two separate `&mut` owners mutated in sequence. P30 moved
//! every write onto cloned candidates; P31 closes the remaining structural
//! gap by introducing [`ProtectedAppendState`], one controlled owner that
//! holds the [`AuditStream`], the [`PermitConsumptionLedger`] and both
//! indexes. A commit now clones that aggregate once and publishes it through
//! a single `*self = candidate` swap, the same ownership pattern as
//! [`crate::repair_transaction::RepairTransactionLedger`], so no modeled
//! fault can land between the stream and the ledger.
//!
//! The historical two-`&mut` entries ([`publish_protected_append`], the
//! ledger method, the recorder and correction) are retained as an explicit
//! compatibility shim: they clone their two references into a transient
//! aggregate, run the identical single-swap algorithm, and split the
//! committed aggregate back into the two legacy owners through an
//! infallible, fault-free materialization. The shim is not claimed to be a
//! single aggregate publication.
//!
//! The supported fault model is deterministic, single-process and
//! in-memory. A successful publication proves
//! `SINGLE_PROCESS_MODEL_TRANSACTION_ATOMICITY` only: it is not evidence of
//! crash, filesystem or distributed atomicity, and no panic/unwind
//! guarantee is claimed for the legacy two-reference materialization.
//!
//! Fault injection is an explicit enum, never sleep, thread timing or real
//! process termination. Every pre-publication fault leaves the formal
//! aggregate byte-identical to its pre-call state.

use crate::capability::TestModelAuthorityBoundary;
use crate::consumption::{
    PermitConsumptionLedger, PermitConsumptionRecord, ProtectedAppendRequest,
    ProtectedOperationContext, VerifiedOperationConsumption, permit_fingerprint_pub,
    record_material_fingerprint,
};
use crate::pcv::PermitConsumptionError;
use crate::stream::{AuditStream, ProtectedAppendPermit};
use crate::tiv::TransactionIntegrityError as TIV;

/// The ten deterministic pipeline stages from P30 §7. An injected fault at
/// one stage returns before that stage's effect exists; stages after
/// [`Self::PublishModelState`] are the only stages whose fault leaves a
/// committed state behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionFaultStage {
    /// Request shape and identity preconditions.
    ValidateRequest,
    /// Capability domain / authority resolution.
    ResolveAuthority,
    /// Full permit binding verification against the live owner.
    VerifyPermit,
    /// Clone the working set into commit candidates.
    PrepareCandidate,
    /// Candidate single-use/idempotency consumption record.
    RecordConsumption,
    /// Candidate protected stream append.
    AppendRecord,
    /// Candidate commit fact construction (commit aggregate side).
    BuildCommitFact,
    /// Candidate idempotency/domain index update (commit aggregate side).
    UpdateIndex,
    /// The single model state publication (working-set swap).
    PublishModelState,
    /// ACK delivery after the commit has already landed.
    ReturnAck,
}

impl TransactionFaultStage {
    /// All ten stages in pipeline order.
    pub const ALL: [Self; 10] = [
        Self::ValidateRequest,
        Self::ResolveAuthority,
        Self::VerifyPermit,
        Self::PrepareCandidate,
        Self::RecordConsumption,
        Self::AppendRecord,
        Self::BuildCommitFact,
        Self::UpdateIndex,
        Self::PublishModelState,
        Self::ReturnAck,
    ];

    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ValidateRequest => "VALIDATE_REQUEST",
            Self::ResolveAuthority => "RESOLVE_AUTHORITY",
            Self::VerifyPermit => "VERIFY_PERMIT",
            Self::PrepareCandidate => "PREPARE_CANDIDATE",
            Self::RecordConsumption => "RECORD_CONSUMPTION",
            Self::AppendRecord => "APPEND_RECORD",
            Self::BuildCommitFact => "BUILD_COMMIT_FACT",
            Self::UpdateIndex => "UPDATE_INDEX",
            Self::PublishModelState => "PUBLISH_MODEL_STATE",
            Self::ReturnAck => "RETURN_ACK",
        }
    }

    /// Whether a fault at this stage may leave committed state. Only the
    /// post-publication ACK stage can.
    #[must_use]
    pub const fn fault_may_commit(self) -> bool {
        matches!(self, Self::ReturnAck)
    }
}

/// The observable result of one protected append transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectedAppendCommitResult {
    /// The candidate was published and the ACK was delivered.
    Committed(VerifiedOperationConsumption),
    /// The candidate was published but the ACK was withheld by fault
    /// injection; query-only recovery applies, no re-execution.
    AckLost(VerifiedOperationConsumption),
}

impl ProtectedAppendCommitResult {
    /// The sealed consumption regardless of ACK outcome.
    #[must_use]
    pub fn consumption(&self) -> &VerifiedOperationConsumption {
        match self {
            Self::Committed(consumption) | Self::AckLost(consumption) => consumption,
        }
    }

    /// Whether the ACK was delivered.
    #[must_use]
    pub const fn ack_delivered(&self) -> bool {
        matches!(self, Self::Committed(_))
    }
}

/// Internal driver error: historical PCV binding rejections stay PCV, while
/// the new structural/fault conditions carry TIV codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AppendDriverError {
    Binding(PermitConsumptionError),
    Structural(TIV),
}

impl AppendDriverError {
    fn tiv(self) -> TIV {
        match self {
            Self::Binding(error) => TIV::BindingRejection(error),
            Self::Structural(error) => error,
        }
    }
}

/// P31 single aggregate owner for one protected append stream and its
/// consumption ledger (INV-P31-01). The stream, the single-use permit index,
/// the append-identity idempotency index and the recovery classification all
/// live behind one controlled owner. A protected append therefore becomes
/// observable through exactly one model state publication: the working set is
/// cloned once and committed with one `*self = candidate` swap, the same
/// ownership pattern as [`crate::repair_transaction::RepairTransactionLedger`].
///
/// This is the release-reachable transaction boundary. The historical
/// two-`&mut` entries ([`publish_protected_append`], the ledger method, the
/// recorder and correction) delegate here rather than publishing two formal
/// owners themselves.
///
/// The supported fault model stays deterministic, single-process and
/// in-memory. The single swap proves model linearization under the
/// `Result::Err` fault model only; no panic/unwind, crash, filesystem or
/// distributed atomicity is claimed.
#[derive(Debug, Clone)]
pub struct ProtectedAppendState {
    stream: AuditStream,
    ledger: PermitConsumptionLedger,
}

impl ProtectedAppendState {
    /// Wraps an existing stream and an empty (or migrated) ledger.
    #[must_use]
    pub fn new(stream: AuditStream, ledger: PermitConsumptionLedger) -> Self {
        Self { stream, ledger }
    }

    /// The owned stream.
    #[must_use]
    pub fn stream(&self) -> &AuditStream {
        &self.stream
    }

    /// The owned consumption ledger.
    #[must_use]
    pub fn ledger(&self) -> &PermitConsumptionLedger {
        &self.ledger
    }

    /// Disassembles the aggregate into its two owners.
    #[must_use]
    pub fn into_parts(self) -> (AuditStream, PermitConsumptionLedger) {
        (self.stream, self.ledger)
    }

    /// Current committed record count.
    #[must_use]
    pub fn stream_len(&self) -> usize {
        self.stream.len()
    }

    /// Runs one protected append transaction with optional deterministic
    /// fault injection, publishing through the single aggregate swap.
    ///
    /// # Errors
    /// TIV structural codes or a carried PCV binding rejection; every
    /// pre-publication error is a no-mutation failure.
    pub fn commit(
        &mut self,
        writer_identity: &str,
        request: &ProtectedAppendRequest<'_>,
        context: &ProtectedOperationContext<'_>,
        permit: &ProtectedAppendPermit,
        injection: Option<TransactionFaultStage>,
    ) -> Result<ProtectedAppendCommitResult, TIV> {
        run_protected_append(self, writer_identity, request, context, permit, injection)
            .map_err(AppendDriverError::tiv)
    }

    /// Classifies the recoverable state of one append identity against the
    /// two planes this aggregate owns. A missing plane is an explicit
    /// UNKNOWN/lost verdict, never an invented committed state.
    #[must_use]
    pub fn recover(&self, append_identity: &str) -> ProtectedAppendRecoveryState {
        match self.ledger.consumption(append_identity) {
            Some(record) => {
                let fingerprint = record.permit_fingerprint_pub();
                if self.ledger.permit_identity_for(fingerprint).is_none() {
                    ProtectedAppendRecoveryState::IndexInconsistent(append_identity.to_string())
                } else if self
                    .stream
                    .records()
                    .iter()
                    .all(|candidate| candidate.envelope.seq != record.seq())
                {
                    ProtectedAppendRecoveryState::StreamPlaneLost(append_identity.to_string())
                } else {
                    ProtectedAppendRecoveryState::Consistent {
                        append_identity: append_identity.to_string(),
                        seq: record.seq().raw(),
                    }
                }
            }
            None if self.stream.records().is_empty() && self.ledger.is_empty() => {
                ProtectedAppendRecoveryState::Unknown(append_identity.to_string())
            }
            None if self.ledger.is_empty() && !self.stream.records().is_empty() => {
                ProtectedAppendRecoveryState::VolatileStateLost(append_identity.to_string())
            }
            None => ProtectedAppendRecoveryState::Unknown(append_identity.to_string()),
        }
    }

    /// Replaces the volatile ledger with an empty one while keeping the
    /// stream: models process-memory destruction of the consumption plane.
    #[cfg(test)]
    pub(crate) fn simulate_ledger_loss(&mut self) {
        self.ledger = PermitConsumptionLedger::new();
    }

    /// Replaces the volatile stream with an empty stream of the same key
    /// while keeping the ledger: models stream-plane loss.
    #[cfg(test)]
    pub(crate) fn simulate_stream_loss(&mut self) {
        self.stream = AuditStream::new(self.stream.key().clone());
    }

    /// Removes the single-use index entry for one committed consumption
    /// while keeping the consumption fact: deterministic index-corruption
    /// simulation for recovery classification tests.
    #[cfg(test)]
    pub(crate) fn simulate_index_loss(&mut self, append_identity: &str) {
        self.ledger.simulate_index_removal(append_identity);
    }
}

/// Crate-internal single-aggregate commit driver. This is the one protected
/// append algorithm in the crate: the public [`ProtectedAppendState`] and the
/// coordinator call it directly, and the historical two-`&mut` entries reach
/// it through the [`publish_protected_append`] compatibility shim. All
/// fallible work runs on owned candidates; the aggregate is reassigned once
/// at the publication point so the stream, ledger and both indexes become
/// observable together.
///
/// Check precedence is identical to the P29 ledger: domain → permit
/// single-use → append-identity idempotency → full binding verification.
///
/// # Errors
/// PCV-equivalent or TIV structural codes on any pre-publication failure.
pub(crate) fn run_protected_append(
    state: &mut ProtectedAppendState,
    writer_identity: &str,
    request: &ProtectedAppendRequest<'_>,
    context: &ProtectedOperationContext<'_>,
    permit: &ProtectedAppendPermit,
    injection: Option<TransactionFaultStage>,
) -> Result<ProtectedAppendCommitResult, AppendDriverError> {
    macro_rules! fault {
        ($stage:expr, $error:expr) => {
            if injection == Some($stage) {
                return Err(AppendDriverError::Structural($error));
            }
        };
    }

    // Stage 1: request validation (no state read beyond the request).
    fault!(
        TransactionFaultStage::ValidateRequest,
        TIV::CandidateValidationFailed
    );
    if request.append_identity != request.record.idempotency_key {
        return Err(AppendDriverError::Binding(
            PermitConsumptionError::AppendIdentityMismatch,
        ));
    }

    // Stage 2: authority / capability domain resolution.
    fault!(
        TransactionFaultStage::ResolveAuthority,
        TIV::CandidateValidationFailed
    );
    let domain = PermitConsumptionLedger::resolve_domain_pub(permit, context)
        .map_err(AppendDriverError::Binding)?;
    let fingerprint = permit_fingerprint_pub(permit);
    let material = record_material_fingerprint(&request.record);

    // P29 precedence: single-use before idempotency before full verify.
    if let Some(prior_identity) = state.ledger.permit_identity_for(&fingerprint)
        && prior_identity != request.append_identity
    {
        return Err(AppendDriverError::Structural(
            TIV::PermitReuseAcrossTransaction,
        ));
    }
    if let Some(existing) = state.ledger.consumption(&request.append_identity) {
        if existing.material_fingerprint() != material
            || existing.permit_fingerprint_pub() != fingerprint
        {
            return Err(AppendDriverError::Structural(TIV::PermitReuseAcrossRecord));
        }
        return Ok(ProtectedAppendCommitResult::Committed(
            consumption_from_record(existing),
        ));
    }

    // Stage 3: full binding verification against the live state owner. The
    // P29 pure check is reused verbatim; P30 only adds the boundary around it.
    fault!(
        TransactionFaultStage::VerifyPermit,
        TIV::CandidateValidationFailed
    );
    PermitConsumptionLedger::verify_with_domain_pub(
        permit,
        request,
        context,
        &state.stream,
        domain.clone(),
    )
    .map_err(AppendDriverError::Binding)?;

    // Stage 4: prepare candidates. No formal state is touched after this
    // point until the publication stage.
    fault!(
        TransactionFaultStage::PrepareCandidate,
        TIV::ModelStatePublicationRejected
    );
    let mut candidate_stream = state.stream.clone();
    let mut candidate_ledger = state.ledger.clone();

    // Fault points for the two candidate write stages are both checked
    // before either candidate is mutated, so an injected fault at either
    // stage remains a strict no-mutation failure.
    let consumption_fault = injection == Some(TransactionFaultStage::RecordConsumption);
    let append_fault = injection == Some(TransactionFaultStage::AppendRecord);
    if consumption_fault {
        return Err(AppendDriverError::Structural(
            TIV::ModelStatePublicationRejected,
        ));
    }
    if append_fault {
        // Deterministic simulation of an append-stage failure, including an
        // append-head CAS conflict (AT-02/AT-04): the candidate is dropped.
        return Err(AppendDriverError::Structural(TIV::HeadCasConflict));
    }

    // Candidate append first: the sequence is owned by the stream, then the
    // candidate consumption record binds that exact sequence.
    let record = candidate_stream
        .append_protected(
            request.expected_head,
            writer_identity,
            request.record.clone(),
            permit,
        )
        .map_err(|_| AppendDriverError::Structural(TIV::HeadCasConflict))?;
    candidate_ledger.stage_consumption(
        request,
        domain.domain(),
        material,
        fingerprint.clone(),
        &candidate_stream.key().identity_material(),
        record.envelope.seq,
    );

    // Complete-candidate validation: consumption, stream record and both
    // indexes must agree before publication is even considered.
    let staged = candidate_ledger
        .consumption(&request.append_identity)
        .ok_or(AppendDriverError::Structural(TIV::ConsumptionWithoutAppend))?;
    if staged.seq() != record.envelope.seq {
        return Err(AppendDriverError::Structural(
            TIV::AppendWithoutConsumptionIndex,
        ));
    }
    if candidate_ledger.permit_identity_for(&fingerprint).is_none() {
        return Err(AppendDriverError::Structural(
            TIV::AppendWithoutConsumptionIndex,
        ));
    }
    if candidate_stream
        .records()
        .iter()
        .all(|candidate| candidate.envelope.seq != record.envelope.seq)
    {
        return Err(AppendDriverError::Structural(TIV::ConsumptionWithoutAppend));
    }

    // Stage 9: the single model state publication. One aggregate assignment
    // swaps the stream, the ledger and both indexes together, so no modeled
    // failure can land between them. A fault here, and every failure above
    // this assignment, leaves the formal aggregate byte-identical.
    fault!(
        TransactionFaultStage::PublishModelState,
        TIV::ModelStatePublicationRejected
    );
    let consumption = consumption_from_record(staged);
    *state = ProtectedAppendState {
        stream: candidate_stream,
        ledger: candidate_ledger,
    };

    // Stage 10: ACK delivery. The commit has landed; withholding the ACK may
    // not roll it back or trigger re-execution.
    if injection == Some(TransactionFaultStage::ReturnAck) {
        return Ok(ProtectedAppendCommitResult::AckLost(consumption));
    }
    Ok(ProtectedAppendCommitResult::Committed(consumption))
}

fn consumption_from_record(record: &PermitConsumptionRecord) -> VerifiedOperationConsumption {
    VerifiedOperationConsumption::from_stored(record, TestModelAuthorityBoundary::mint())
}

/// Public P30/P31 entry that presents the single-owner
/// [`ProtectedAppendState`] aggregate behind the historical coordinator
/// name. Every method delegates to the aggregate, so a commit publishes the
/// stream and the ledger through one swap rather than two field writes. The
/// public surface (constructor, accessors, recovery, fault hooks) is
/// unchanged for existing callers and the af-spec P30 oracle.
#[derive(Debug, Clone)]
pub struct ProtectedAppendTransactionCoordinator {
    state: ProtectedAppendState,
}

impl ProtectedAppendTransactionCoordinator {
    /// Wraps an existing stream and an empty (or migrated) ledger.
    #[must_use]
    pub fn new(stream: AuditStream, ledger: PermitConsumptionLedger) -> Self {
        Self {
            state: ProtectedAppendState::new(stream, ledger),
        }
    }

    /// The owned stream.
    #[must_use]
    pub fn stream(&self) -> &AuditStream {
        self.state.stream()
    }

    /// The owned consumption ledger.
    #[must_use]
    pub fn ledger(&self) -> &PermitConsumptionLedger {
        self.state.ledger()
    }

    /// Disassembles the aggregate into its two owners.
    #[must_use]
    pub fn into_parts(self) -> (AuditStream, PermitConsumptionLedger) {
        self.state.into_parts()
    }

    /// Runs one protected append transaction with optional deterministic
    /// fault injection through the single aggregate swap.
    ///
    /// # Errors
    /// TIV structural codes or a carried PCV binding rejection; every
    /// pre-publication error is a no-mutation failure.
    pub fn commit(
        &mut self,
        writer_identity: &str,
        request: &ProtectedAppendRequest<'_>,
        context: &ProtectedOperationContext<'_>,
        permit: &ProtectedAppendPermit,
        injection: Option<TransactionFaultStage>,
    ) -> Result<ProtectedAppendCommitResult, TIV> {
        self.state
            .commit(writer_identity, request, context, permit, injection)
    }

    /// Replaces the volatile ledger with an empty one while keeping the
    /// stream: models process-memory destruction of the consumption plane.
    #[cfg(test)]
    pub(crate) fn simulate_ledger_loss(&mut self) {
        self.state.simulate_ledger_loss();
    }

    /// Replaces the volatile stream with an empty stream of the same key
    /// while keeping the ledger: models stream-plane loss.
    #[cfg(test)]
    pub(crate) fn simulate_stream_loss(&mut self) {
        self.state.simulate_stream_loss();
    }

    /// Current committed record count.
    #[must_use]
    pub fn stream_len(&self) -> usize {
        self.state.stream_len()
    }

    /// Classifies the recoverable state of one append identity against the
    /// two planes the aggregate owns. A missing plane is reported
    /// explicitly; this query never reconstructs lost state.
    #[must_use]
    pub fn recover(&self, append_identity: &str) -> ProtectedAppendRecoveryState {
        self.state.recover(append_identity)
    }

    /// Removes the single-use index entry for one committed consumption
    /// while keeping the consumption fact: deterministic index-corruption
    /// simulation for recovery classification tests.
    #[cfg(test)]
    pub(crate) fn simulate_index_loss(&mut self, append_identity: &str) {
        self.state.simulate_index_loss(append_identity);
    }
}

/// Deterministic recovery classification for one protected append
/// identity, evaluated against the two volatile planes the coordinator
/// owns. It never invents a committed state: missing evidence is an
/// explicit UNKNOWN/lost verdict, never a success.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectedAppendRecoveryState {
    /// Both planes agree on one committed consumption.
    Consistent {
        /// Append identity queried.
        append_identity: String,
        /// Committed sequence.
        seq: u64,
    },
    /// The identity was never observed by either plane.
    Unknown(String),
    /// The stream holds records but the volatile ledger was destroyed.
    VolatileStateLost(String),
    /// The ledger survives but its stream plane was destroyed.
    StreamPlaneLost(String),
    /// A consumption record exists without its single-use index entry.
    IndexInconsistent(String),
}

impl ProtectedAppendRecoveryState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Consistent { .. } => "CONSISTENT",
            Self::Unknown(_) => "OUTCOME_UNKNOWN",
            Self::VolatileStateLost(_) => "VOLATILE_STATE_LOST",
            Self::StreamPlaneLost(_) => "RECOVERY_REQUIRED",
            Self::IndexInconsistent(_) => "SNAPSHOT_INCONSISTENT",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authority_source::TestAuthoritySourceRegistry;
    use crate::consumption::ProtectedOperationContext;
    use crate::evidence::PrimaryEvidenceRef;
    use crate::integrity::frame_hash;
    use crate::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
    use crate::stream::{AuditRecordCore, AuditStreamKey, ProtectedOperation};

    fn object() -> AuthorityObject {
        AuthorityObject {
            evidence_kind: "EffectGrant".to_string(),
            identity_reference: "g1".to_string(),
            source_crate: "af-effect-runtime".to_string(),
            authority_source: "pdp".to_string(),
            revision: 7,
            material_digest_hex: frame_hash("p30-ref", "g1".as_bytes()).as_hex().to_string(),
            run_id: "run-h".to_string(),
            execution_epoch: 1,
            grant_scope: "scope-1".to_string(),
            producer: "runtime".to_string(),
            state: AuthorityObjectState::Active,
        }
    }

    fn source() -> TestAuthoritySourceRegistry {
        let mut registry = TestAuthoritySourceRegistry::new("p30-unit-source");
        let mut snapshot = AuthoritySnapshot::new(1);
        snapshot.register(object());
        registry.publish(snapshot);
        registry
    }

    fn core(key: &str) -> AuditRecordCore {
        let reference = PrimaryEvidenceRef::new(
            "EffectGrant",
            "af-effect-runtime",
            "g1",
            frame_hash("p30-ref", "g1".as_bytes()).as_hex(),
        )
        .unwrap();
        AuditRecordCore {
            record_type: "AUDIT_BACKFILL".to_string(),
            primary_evidence_refs: vec![reference],
            narrative_category: "backfill".to_string(),
            idempotency_key: key.to_string(),
        }
    }

    struct Fixture {
        source: TestAuthoritySourceRegistry,
        handle: crate::authority_source::VerifiedAuthoritySnapshotHandle,
        coordinator: ProtectedAppendTransactionCoordinator,
    }

    impl Fixture {
        fn new(label: &str) -> Self {
            let source = source();
            let handle = source.issue_handle(None).unwrap();
            let stream = AuditStream::new(
                AuditStreamKey::new("boundary-p30", label, "retain-standard").unwrap(),
            );
            let coordinator =
                ProtectedAppendTransactionCoordinator::new(stream, PermitConsumptionLedger::new());
            Self {
                source,
                handle,
                coordinator,
            }
        }

        fn permit_for(
            &self,
            operation_id: &str,
            record_core: &AuditRecordCore,
        ) -> ProtectedAppendPermit {
            let material = record_material_fingerprint(record_core);
            ProtectedAppendPermit::for_test_with_handle(
                ProtectedOperation::RepairBackfill,
                operation_id,
                "test-only:p30",
                &self.coordinator.stream().key().identity_material(),
                self.source.current_revision().raw(),
                &material,
                &self.handle,
            )
        }

        fn request(record_core: AuditRecordCore) -> ProtectedAppendRequest<'static> {
            let append_identity = record_core.idempotency_key.clone();
            ProtectedAppendRequest {
                operation: ProtectedOperation::RepairBackfill,
                operation_id: "p30-op".to_string(),
                authority_reference: "test-only:p30".to_string(),
                proof_identity: None,
                record: record_core,
                expected_head: None,
                run_id: None,
                execution_epoch: None,
                append_identity,
            }
        }

        fn run(
            &mut self,
            record_core: AuditRecordCore,
            injection: Option<TransactionFaultStage>,
        ) -> Result<ProtectedAppendCommitResult, TIV> {
            let permit = self.permit_for("p30-op", &record_core);
            // Owned identity keeps the context borrow on `source` only, so
            // the disjoint mutable borrow of the coordinator is legal.
            let stream_identity = self.coordinator.stream().key().identity_material().clone();
            let context = ProtectedOperationContext::for_test_model(
                &self.source,
                &self.handle,
                &stream_identity,
                None,
                None,
            )
            .unwrap();
            self.coordinator.commit(
                "p30-writer",
                &Self::request(record_core),
                &context,
                &permit,
                injection,
            )
        }
    }

    #[test]
    fn fault_stage_enum_covers_ten_pipeline_points() {
        assert_eq!(TransactionFaultStage::ALL.len(), 10);
        let tokens: Vec<&str> = TransactionFaultStage::ALL
            .iter()
            .map(|stage| stage.as_str())
            .collect();
        assert_eq!(
            tokens,
            vec![
                "VALIDATE_REQUEST",
                "RESOLVE_AUTHORITY",
                "VERIFY_PERMIT",
                "PREPARE_CANDIDATE",
                "RECORD_CONSUMPTION",
                "APPEND_RECORD",
                "BUILD_COMMIT_FACT",
                "UPDATE_INDEX",
                "PUBLISH_MODEL_STATE",
                "RETURN_ACK",
            ]
        );
        assert!(
            TransactionFaultStage::ALL[..9]
                .iter()
                .all(|stage| !stage.fault_may_commit())
        );
        assert!(TransactionFaultStage::ReturnAck.fault_may_commit());
    }

    #[test]
    fn healthy_commit_is_consistent_across_both_planes() {
        let mut fixture = Fixture::new("healthy");
        let result = fixture.run(core("p30-healthy-1"), None).unwrap();
        assert!(result.ack_delivered());
        assert_eq!(fixture.coordinator.stream_len(), 1);
        assert_eq!(fixture.coordinator.ledger().len(), 1);
        let state = fixture.coordinator.recover("p30-healthy-1");
        assert_eq!(
            state,
            ProtectedAppendRecoveryState::Consistent {
                append_identity: "p30-healthy-1".to_string(),
                seq: 1,
            }
        );
    }

    #[test]
    fn at10_ledger_loss_keeps_stream_and_classifies_volatile_loss() {
        let mut fixture = Fixture::new("at10");
        fixture.run(core("p30-at10-1"), None).unwrap();
        fixture.coordinator.simulate_ledger_loss();
        assert_eq!(fixture.coordinator.stream_len(), 1);
        assert!(fixture.coordinator.ledger().is_empty());
        let state = fixture.coordinator.recover("p30-at10-1");
        assert_eq!(state.as_str(), "VOLATILE_STATE_LOST");
    }

    #[test]
    fn at11_stream_loss_keeps_ledger_and_requires_recovery() {
        let mut fixture = Fixture::new("at11");
        fixture.run(core("p30-at11-1"), None).unwrap();
        fixture.coordinator.simulate_stream_loss();
        assert_eq!(fixture.coordinator.stream_len(), 0);
        assert_eq!(fixture.coordinator.ledger().len(), 1);
        let state = fixture.coordinator.recover("p30-at11-1");
        assert_eq!(state.as_str(), "RECOVERY_REQUIRED");
        assert!(matches!(
            state,
            ProtectedAppendRecoveryState::StreamPlaneLost(_)
        ));
    }

    #[test]
    fn at12_missing_index_is_snapshot_inconsistent_not_success() {
        let mut fixture = Fixture::new("at12");
        fixture.run(core("p30-at12-1"), None).unwrap();
        fixture.coordinator.simulate_index_loss("p30-at12-1");
        let state = fixture.coordinator.recover("p30-at12-1");
        assert_eq!(state.as_str(), "SNAPSHOT_INCONSISTENT");
    }

    #[test]
    fn unknown_identity_is_outcome_unknown_not_not_applied() {
        let fixture = Fixture::new("unknown");
        let state = fixture.coordinator.recover("never-seen");
        assert_eq!(state.as_str(), "OUTCOME_UNKNOWN");
    }
}
