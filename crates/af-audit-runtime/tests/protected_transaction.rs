//! P30 protected append transaction tests (INV-P30-01, AT-01..AT-12).
//!
//! The coordinator owns the stream and the consumption ledger behind one
//! publication boundary. Every pre-publication fault is asserted to leave
//! both planes untouched; the post-publication ACK fault commits state but
//! withholds the ACK and supports query-only recovery.

mod common;

use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::protected_transaction::{
    ProtectedAppendCommitResult, ProtectedAppendTransactionCoordinator, TransactionFaultStage,
};
use af_audit_runtime::stream::{
    AuditChainHead, AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit,
    ProtectedOperation,
};
use af_audit_runtime::tiv::TransactionIntegrityError;

fn stream(label: &str) -> AuditStream {
    AuditStream::new(AuditStreamKey::new("boundary-p30", label, "retain-standard").unwrap())
}

fn core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn altered_core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "backfill-changed".to_string(),
        idempotency_key: key.to_string(),
    }
}

struct Board {
    source: af_audit_runtime::authority_source::TestAuthoritySourceRegistry,
    handle: af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    coordinator: ProtectedAppendTransactionCoordinator,
}

impl Board {
    fn new(label: &str) -> Self {
        let source = common::test_source(label);
        let handle = source.issue_handle(None).unwrap();
        let coordinator = ProtectedAppendTransactionCoordinator::new(
            stream(label),
            PermitConsumptionLedger::new(),
        );
        Self {
            source,
            handle,
            coordinator,
        }
    }

    fn stream_identity(&self) -> String {
        self.coordinator.stream().key().identity_material()
    }

    fn permit_for(
        &self,
        operation_id: &str,
        operation: ProtectedOperation,
        record_core: &AuditRecordCore,
    ) -> ProtectedAppendPermit {
        let material = record_material_fingerprint(record_core);
        ProtectedAppendPermit::for_test_with_handle(
            operation,
            operation_id,
            "test-only:p30",
            &self.stream_identity(),
            self.source.current_revision().raw(),
            &material,
            &self.handle,
        )
    }

    fn request(
        record_core: AuditRecordCore,
        operation: ProtectedOperation,
    ) -> ProtectedAppendRequest<'static> {
        let append_identity = record_core.idempotency_key.clone();
        ProtectedAppendRequest {
            operation,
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
    ) -> Result<ProtectedAppendCommitResult, TransactionIntegrityError> {
        let permit = self.permit_for("p30-op", ProtectedOperation::RepairBackfill, &record_core);
        let stream_identity = self.stream_identity();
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
            &Self::request(record_core, ProtectedOperation::RepairBackfill),
            &context,
            &permit,
            injection,
        )
    }

    fn assert_untouched(&self) {
        assert_eq!(self.coordinator.stream_len(), 0, "stream must not advance");
        assert_eq!(self.coordinator.ledger().len(), 0, "ledger must stay empty");
    }
}

#[test]
fn healthy_commit_publishes_one_consumption_and_one_record() {
    let mut board = Board::new("healthy");
    let result = board.run(core("p30-ok-1"), None).unwrap();
    assert!(result.ack_delivered());
    assert_eq!(result.consumption().seq().raw(), 1);
    assert_eq!(board.coordinator.stream_len(), 1);
    assert_eq!(board.coordinator.ledger().len(), 1);
}

#[test]
fn at01_at03_pre_publication_faults_leave_zero_mutation() {
    // Stages 1..6 and stage 9 are all pre-publication: each fresh board
    // must reject and keep both planes at their initial state.
    let stages = [
        TransactionFaultStage::ValidateRequest,
        TransactionFaultStage::ResolveAuthority,
        TransactionFaultStage::VerifyPermit,
        TransactionFaultStage::PrepareCandidate,
        TransactionFaultStage::RecordConsumption,
        TransactionFaultStage::AppendRecord,
        TransactionFaultStage::PublishModelState,
    ];
    for stage in stages {
        let mut board = Board::new("pre-pub");
        let error = board.run(core("p30-fault-1"), Some(stage)).unwrap_err();
        assert!(
            error.is_pre_publication(),
            "{} must be pre-publication",
            error.code()
        );
        board.assert_untouched();
    }
}

#[test]
fn at02_append_record_fault_reports_cas_conflict_tiv005() {
    let mut board = Board::new("at02");
    let error = board
        .run(
            core("p30-at02-1"),
            Some(TransactionFaultStage::AppendRecord),
        )
        .unwrap_err();
    assert_eq!(error.code(), "TIV-005");
    board.assert_untouched();
}

#[test]
fn at03_consumption_fault_rejects_before_index_advances() {
    let mut board = Board::new("at03");
    let error = board
        .run(
            core("p30-at03-1"),
            Some(TransactionFaultStage::RecordConsumption),
        )
        .unwrap_err();
    assert_eq!(error.code(), "TIV-004");
    board.assert_untouched();
}

#[test]
fn at04_natural_head_cas_mismatch_keeps_pcv_surface() {
    let mut board = Board::new("at04");
    let record_core = core("p30-at04-1");
    let permit = board.permit_for("p30-op", ProtectedOperation::RepairBackfill, &record_core);
    let stream_identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &stream_identity,
        None,
        None,
    )
    .unwrap();
    let wrong_head = AuditChainHead {
        stream: board.coordinator.stream().key().clone(),
        seq: af_audit_runtime::stream::AuditSeq::first(),
        digest: af_audit_runtime::integrity::DraftAuditDigest::from_hex(&"00".repeat(32)).unwrap(),
    };
    let mut request = Board::request(record_core, ProtectedOperation::RepairBackfill);
    request.expected_head = Some(&wrong_head);
    let error = board
        .coordinator
        .commit("p30-writer", &request, &context, &permit, None)
        .unwrap_err();
    // Binding-level head rejection keeps the historical PCV-020 code.
    assert_eq!(error.code(), "PCV-020");
    board.assert_untouched();
}

#[test]
fn at05_same_permit_different_material_conflicts_tiv006() {
    let mut board = Board::new("at05");
    board.run(core("p30-at05-1"), None).unwrap();
    let error = board.run(altered_core("p30-at05-1"), None).unwrap_err();
    assert_eq!(error.code(), "TIV-006");
    assert_eq!(board.coordinator.stream_len(), 1);
    assert_eq!(board.coordinator.ledger().len(), 1);
}

#[test]
fn at06_same_identity_different_permit_conflicts_tiv006() {
    let mut board = Board::new("at06");
    let record_core = core("p30-at06-1");
    board.run(record_core.clone(), None).unwrap();
    // A second permit for the same material but a different operation id has
    // a distinct fingerprint; reusing the append identity is a conflict.
    let second_permit = board.permit_for(
        "p30-other-op",
        ProtectedOperation::RepairBackfill,
        &record_core,
    );
    let stream_identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &stream_identity,
        None,
        None,
    )
    .unwrap();
    let error = board
        .coordinator
        .commit(
            "p30-writer",
            &Board::request(record_core, ProtectedOperation::RepairBackfill),
            &context,
            &second_permit,
            None,
        )
        .unwrap_err();
    assert_eq!(error.code(), "TIV-006");
    assert_eq!(board.coordinator.ledger().len(), 1);
}

#[test]
fn at07_same_transaction_different_operation_is_pcv013() {
    let mut board = Board::new("at07");
    board.run(core("p30-at07-1"), None).unwrap();
    // Fresh identity, permit/request operation enum mismatch.
    let record_core = core("p30-at07-2");
    let permit = board.permit_for("p30-op", ProtectedOperation::RepairBackfill, &record_core);
    let stream_identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &stream_identity,
        None,
        None,
    )
    .unwrap();
    let error = board
        .coordinator
        .commit(
            "p30-writer",
            &Board::request(record_core, ProtectedOperation::PreActionDurable),
            &context,
            &permit,
            None,
        )
        .unwrap_err();
    assert_eq!(error.code(), "PCV-013");
    assert_eq!(board.coordinator.stream_len(), 1);
}

#[test]
fn at08_publish_fault_rejects_without_swap() {
    let mut board = Board::new("at08");
    let error = board
        .run(
            core("p30-at08-1"),
            Some(TransactionFaultStage::PublishModelState),
        )
        .unwrap_err();
    assert_eq!(error.code(), "TIV-004");
    board.assert_untouched();
}

#[test]
fn at09_ack_loss_commits_state_and_redelivery_is_idempotent() {
    let mut board = Board::new("at09");
    let lost = board
        .run(core("p30-at09-1"), Some(TransactionFaultStage::ReturnAck))
        .unwrap();
    assert!(matches!(lost, ProtectedAppendCommitResult::AckLost(_)));
    assert!(!lost.ack_delivered());
    // The commit landed despite the withheld ACK.
    assert_eq!(board.coordinator.stream_len(), 1);
    assert_eq!(board.coordinator.ledger().len(), 1);
    // Query-only recovery: the ledger reports the committed fact.
    let verdict = board.coordinator.ledger().ack_lost_view("p30-at09-1");
    assert_eq!(verdict.as_str(), "COMMIT_ACK_UNKNOWN");
    // Redelivery with identical material returns the same sequence, no second record.
    let redelivered = board.run(core("p30-at09-1"), None).unwrap();
    assert!(redelivered.ack_delivered());
    assert_eq!(redelivered.consumption().seq().raw(), 1);
    assert_eq!(board.coordinator.stream_len(), 1);
    assert_eq!(board.coordinator.ledger().len(), 1);
}

#[test]
fn single_use_permit_cannot_back_two_identities_tiv007() {
    let mut board = Board::new("single-use");
    let first = core("p30-su-1");
    // The sealed permit is material-bound to the first record and consumed once.
    let permit = board.permit_for("p30-op", ProtectedOperation::RepairBackfill, &first);
    let stream_identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &stream_identity,
        None,
        None,
    )
    .unwrap();
    board
        .coordinator
        .commit(
            "p30-writer",
            &Board::request(first, ProtectedOperation::RepairBackfill),
            &context,
            &permit,
            None,
        )
        .unwrap();
    // Redelivering the same permit under a new append identity hits the
    // single-use index before any material verification (TIV-007).
    let second = core("p30-su-2");
    let error = board
        .coordinator
        .commit(
            "p30-writer",
            &Board::request(second, ProtectedOperation::RepairBackfill),
            &context,
            &permit,
            None,
        )
        .unwrap_err();
    assert_eq!(error.code(), "TIV-007");
    assert_eq!(board.coordinator.stream_len(), 1);
    assert_eq!(board.coordinator.ledger().len(), 1);
}

#[test]
fn legacy_ledger_surface_now_rejects_protected_writes_lsv001() {
    // P32 LM-01/LM-13: the historical two-`&mut` ledger entry is retained for
    // symbol compatibility but can no longer create a protected record.
    let source = common::test_source("legacy-pcv");
    let handle = source.issue_handle(None).unwrap();
    let mut stream = stream("legacy-pcv");
    let mut ledger = PermitConsumptionLedger::new();
    let record_core = core("p30-legacy-1");
    let material = record_material_fingerprint(&record_core);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p30-op",
        "test-only:p30",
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
    let request = ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p30-op".to_string(),
        authority_reference: "test-only:p30".to_string(),
        proof_identity: None,
        record: record_core,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity: "p30-legacy-1".to_string(),
    };
    let error = ledger
        .consume_and_append(&mut stream, "p30-writer", request, &context, &permit)
        .unwrap_err();
    assert_eq!(error.code(), "LSV-001");
    // Neither external owner is mutated.
    assert_eq!(stream.len(), 0);
    assert_eq!(ledger.len(), 0);
}
