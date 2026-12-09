//! P31 release-reachable transaction closure — external consumer surface.
//!
//! These tests drive only the public `af-audit-runtime` API, the same view a
//! release-dependent crate gets. They pin the three P31 closures:
//!
//! 1. [`af_audit_runtime::protected_transaction::ProtectedAppendState`] is the
//!    single aggregate owner: one commit publishes the stream, ledger and
//!    both indexes through one swap, and every pre-publication fault is a
//!    strict no-mutation failure.
//! 2. The historical two-`&mut` ledger entry still succeeds for a legal
//!    protected append but runs the same validation, so it cannot bypass the
//!    aggregate boundary.
//! 3. The LIV diagnostic vocabulary is stable and durable overclaim stays
//!    blocked (no backend is admitted in this phase).
//!
//! The witness-domain corruption counterexample needs a `pub(crate)` fault
//! hook and therefore lives in the in-crate `witness` unit tests
//! (`cf11_legacy_witness_guard_rejects_domainless_protected_fact`).

mod common;

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::durable_prototype::{
    PrototypeAdmissionVerdict, evaluate_prototype_admission, reject_durable_overclaim,
};
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::liv::LinearizationIntegrityError as LIV;
use af_audit_runtime::protected_transaction::{
    ProtectedAppendRecoveryState, ProtectedAppendState, ProtectedAppendTransactionCoordinator,
    TransactionFaultStage,
};
use af_audit_runtime::stream::{
    AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey, ProtectedAppendPermit,
    ProtectedOperation,
};

fn source() -> TestAuthoritySourceRegistry {
    common::test_source("p31-surface")
}

fn core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn request_for(core: AuditRecordCore) -> ProtectedAppendRequest<'static> {
    let append_identity = core.idempotency_key.clone();
    ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p31-op".to_string(),
        authority_reference: "test-only:p31".to_string(),
        proof_identity: None,
        record: core,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    }
}

struct Board {
    source: TestAuthoritySourceRegistry,
    handle: af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    state: ProtectedAppendState,
}

impl Board {
    fn new(label: &str) -> Self {
        let source = source();
        let handle = source.issue_handle(None).unwrap();
        let key = AuditStreamKey::new("boundary-p31", label, "retain-standard").unwrap();
        let stream = AuditStream::new(key);
        let state = ProtectedAppendState::new(stream, PermitConsumptionLedger::new());
        Self {
            source,
            handle,
            state,
        }
    }

    fn permit_for(&self, record_core: &AuditRecordCore) -> ProtectedAppendPermit {
        let material = record_material_fingerprint(record_core);
        ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "p31-op",
            "test-only:p31",
            &self.state.stream().key().identity_material(),
            self.source.current_revision().raw(),
            &material,
            &self.handle,
        )
    }

    fn run(
        &mut self,
        record_core: AuditRecordCore,
        injection: Option<TransactionFaultStage>,
    ) -> Result<af_audit_runtime::protected_transaction::ProtectedAppendCommitResult, LIV> {
        let permit = self.permit_for(&record_core);
        // Own the stream identity and borrow the source/handle fields
        // disjointly from the mutable state, mirroring the in-crate fixture.
        let stream_identity = self.state.stream().key().identity_material().clone();
        let context = ProtectedOperationContext::for_test_model(
            &self.source,
            &self.handle,
            &stream_identity,
            None,
            None,
        )
        .unwrap();
        self.state
            .commit(
                "p31-writer",
                &request_for(record_core),
                &context,
                &permit,
                injection,
            )
            .map_err(|_| LIV::AggregatePublicationRejected)
    }
}

#[test]
fn sp01_healthy_aggregate_publishes_once_and_recovers_consistently() {
    let mut board = Board::new("sp01");
    let result = board.run(core("p31-sp01-1"), None).unwrap();
    assert!(result.ack_delivered());
    assert_eq!(board.state.stream_len(), 1);
    assert_eq!(board.state.ledger().len(), 1);
    let state = board.state.recover("p31-sp01-1");
    assert_eq!(
        state,
        ProtectedAppendRecoveryState::Consistent {
            append_identity: "p31-sp01-1".to_string(),
            seq: 1,
        }
    );
}

#[test]
fn sp02_to_sp05_every_pre_publication_fault_is_a_no_mutation_failure() {
    // The append driver honors these seven pre-publication stages.
    // BuildCommitFact/UpdateIndex are fault points of the separate commit-fact
    // aggregate (the witness commit path), not of this append transaction.
    let driver_stages = [
        TransactionFaultStage::ValidateRequest,
        TransactionFaultStage::ResolveAuthority,
        TransactionFaultStage::VerifyPermit,
        TransactionFaultStage::PrepareCandidate,
        TransactionFaultStage::RecordConsumption,
        TransactionFaultStage::AppendRecord,
        TransactionFaultStage::PublishModelState,
    ];
    for stage in driver_stages {
        assert!(!stage.fault_may_commit());
        let mut board = Board::new("precommit");
        let result = board.run(core("p31-pre-1"), Some(stage));
        assert!(result.is_err(), "fault {stage:?} must reject");
        assert_eq!(board.state.stream_len(), 0, "{stage:?} mutated the stream");
        assert_eq!(
            board.state.ledger().len(),
            0,
            "{stage:?} mutated the ledger"
        );
    }
}

#[test]
fn sp10_ack_loss_retains_the_commit_and_is_query_only() {
    let mut board = Board::new("sp10");
    let result = board
        .run(core("p31-sp10-1"), Some(TransactionFaultStage::ReturnAck))
        .unwrap();
    assert!(!result.ack_delivered());
    // The commit still landed exactly once; recovery finds it rather than
    // re-executing or reporting NOT_APPLIED.
    assert_eq!(board.state.stream_len(), 1);
    assert_eq!(board.state.ledger().len(), 1);
    assert_eq!(board.state.recover("p31-sp10-1").as_str(), "CONSISTENT");
}

#[test]
fn sp11_sp12_redelivery_is_idempotent_and_conflicting_material_rejected() {
    let mut board = Board::new("sp11");
    let first = core("p31-redeliver");
    board.run(first.clone(), None).unwrap();
    // Same transaction, identical material: idempotent, no second record.
    board.run(first, None).unwrap();
    assert_eq!(board.state.stream_len(), 1);
    assert_eq!(board.state.ledger().len(), 1);
    // Same append identity with different material: rejected, still one fact.
    let mut conflicting = core("p31-redeliver");
    conflicting.narrative_category = "different-material".to_string();
    let conflict = board.run(conflicting, None);
    assert!(conflict.is_err());
    assert_eq!(board.state.stream_len(), 1);
    assert_eq!(board.state.ledger().len(), 1);
}

#[test]
fn unknown_identity_is_outcome_unknown_never_not_applied() {
    let board = Board::new("unknown");
    assert_eq!(
        board.state.recover("never-seen").as_str(),
        "OUTCOME_UNKNOWN"
    );
}

#[test]
fn sp06_legacy_two_ref_entry_is_rejected_lsv001_and_aggregate_succeeds() {
    // P32 LM-01/LM-13: the historical two-`&mut` ledger entry can no longer
    // create a protected record. It fails closed without mutating either
    // argument; the aggregate entry performs the same protected write.
    let source = source();
    let handle = source.issue_handle(None).unwrap();
    let key = AuditStreamKey::new("boundary-p31", "legacy", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let mut ledger = PermitConsumptionLedger::new();

    let record_core = core("p31-legacy-1");
    let material = record_material_fingerprint(&record_core);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p31-op",
        "test-only:p31",
        &stream.key().identity_material(),
        source.current_revision().raw(),
        &material,
        &handle,
    );
    let context = ProtectedOperationContext::for_test_model(
        &source,
        &handle,
        &stream.key().identity_material(),
        None,
        None,
    )
    .unwrap();

    // Legacy dual-owner protected write is refused (LSV-001), state untouched.
    let legacy_error = ledger
        .consume_and_append(
            &mut stream,
            "p31-writer",
            request_for(record_core.clone()),
            &context,
            &permit,
        )
        .unwrap_err();
    assert_eq!(legacy_error.code(), "LSV-001");
    assert_eq!(stream.records().len(), 0);
    assert_eq!(ledger.len(), 0);

    // The aggregate owner performs the protected write with one publication.
    let mut state =
        ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new());
    state
        .commit(
            "p31-writer",
            &request_for(record_core),
            &context,
            &permit,
            None,
        )
        .unwrap();
    assert_eq!(state.stream_len(), 1);
    assert_eq!(state.ledger().len(), 1);
}

#[test]
fn coordinator_name_still_publishes_through_the_single_aggregate() {
    let source = source();
    let handle = source.issue_handle(None).unwrap();
    let key = AuditStreamKey::new("boundary-p31", "coordinator", "retain-standard").unwrap();
    let stream = AuditStream::new(key);
    let mut coordinator =
        ProtectedAppendTransactionCoordinator::new(stream, PermitConsumptionLedger::new());
    let record_core = core("p31-coord-1");
    let material = record_material_fingerprint(&record_core);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p31-op",
        "test-only:p31",
        &coordinator.stream().key().identity_material(),
        source.current_revision().raw(),
        &material,
        &handle,
    );
    let stream_identity = coordinator.stream().key().identity_material().clone();
    let context =
        ProtectedOperationContext::for_test_model(&source, &handle, &stream_identity, None, None)
            .unwrap();
    coordinator
        .commit(
            "p31-writer",
            &request_for(record_core),
            &context,
            &permit,
            None,
        )
        .unwrap();
    assert_eq!(coordinator.stream_len(), 1);
    assert_eq!(coordinator.ledger().len(), 1);
    assert_eq!(coordinator.recover("p31-coord-1").as_str(), "CONSISTENT");
    let (parts_stream, parts_ledger) = coordinator.into_parts();
    assert_eq!(parts_stream.len(), 1);
    assert_eq!(parts_ledger.len(), 1);
}

#[test]
fn liv_vocabulary_is_stable_and_classifies_publication_timing() {
    let errors = [
        (LIV::SplitOwnerPublication, "LIV-001"),
        (LIV::AggregateCandidateValidationFailed, "LIV-002"),
        (LIV::AggregatePublicationRejected, "LIV-003"),
        (LIV::LegacyEntryOutsideAggregate, "LIV-004"),
        (LIV::AggregateStateCorrupted, "LIV-005"),
        (LIV::StreamLedgerOwnerMismatch, "LIV-006"),
        (LIV::CandidateSwapNotLinear, "LIV-007"),
        (LIV::SinglePublicationBoundaryViolation, "LIV-008"),
        (LIV::LegacyWitnessEntryForProtectedFact, "LIV-009"),
        (LIV::ProtectedFactDomainMissingAtWitness, "LIV-010"),
        (LIV::ProtectedIndexForeignFact, "LIV-011"),
        (LIV::WitnessBindingIncomplete, "LIV-012"),
        (LIV::WitnessTransactionMismatch, "LIV-013"),
        (LIV::TestOnlyWitnessMasqueradesProduction, "LIV-014"),
        (LIV::AdmissionWithoutGuardedWitness, "LIV-015"),
        (LIV::StaleRevisionAtFinalCommit, "LIV-016"),
        (LIV::RegistryAdvancedAfterPrepare, "LIV-017"),
        (LIV::ForeignAuthoritySourceAtCommit, "LIV-018"),
        (LIV::AuthoritySourceReplaced, "LIV-019"),
        (LIV::StoreOwnerTakeoverAtCommit, "LIV-020"),
        (LIV::FinalFreshnessFenceFailed, "LIV-021"),
        (LIV::CredentialReusedAcrossTransaction, "LIV-022"),
        (LIV::ConflictingIdempotencyMaterial, "LIV-023"),
        (LIV::RecoveryLineageBroken, "LIV-024"),
        (LIV::RecoveryIndexMissing, "LIV-025"),
        (LIV::FactIndexInconsistent, "LIV-026"),
        (LIV::AckLostMisclassifiedNotApplied, "LIV-027"),
        (LIV::VolatileLossClaimedDurable, "LIV-028"),
        (LIV::DurableCapabilityUnsupported, "LIV-029"),
        (LIV::StoreCasConflict, "LIV-030"),
        (LIV::StoreOwnerFenceRejected, "LIV-031"),
        (LIV::InMemoryCommitMasqueradesDurable, "LIV-032"),
        (LIV::DuplicateStateMachineRejected, "LIV-033"),
        (LIV::DurableBackendApprovalOverclaim, "LIV-034"),
        (LIV::FrozenSurfaceModified, "LIV-035"),
        (LIV::ReleaseReadinessIncorrectlyOpened, "LIV-036"),
    ];
    assert_eq!(errors.len(), 36);
    for (error, expected_code) in errors {
        assert_eq!(error.code(), expected_code);
        assert!(!error.kind().is_empty());
        assert!(error.to_string().contains(expected_code));
    }
    // Only the three post-publication / overclaim conditions are not
    // pre-publication aborts.
    assert!(!LIV::AckLostMisclassifiedNotApplied.is_pre_publication());
    assert!(!LIV::VolatileLossClaimedDurable.is_pre_publication());
    assert!(!LIV::InMemoryCommitMasqueradesDurable.is_pre_publication());
    assert!(LIV::FinalFreshnessFenceFailed.is_pre_publication());
}

#[test]
fn durable_admission_stays_partial_and_overclaim_is_rejected() {
    assert_eq!(
        evaluate_prototype_admission(),
        PrototypeAdmissionVerdict::PrototypeContractPartial
    );
    assert!(reject_durable_overclaim(false).is_ok());
    assert!(reject_durable_overclaim(true).is_err());
    // The audit sequence type remains distinct from any journal ordering and
    // keeps its first-position constructor.
    assert_eq!(AuditSeq::first().raw(), 1);
    // Keep the frame-hash import exercised for the documented internal digest
    // boundary without touching the frozen 14-domain HashV1 registry.
    let _digest = frame_hash("af-audit-runtime/p31-surface", b"internal");
}
