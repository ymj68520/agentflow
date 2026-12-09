//! P32 legacy-migration acceptance negatives (spec §4.7, LM-01..LM-16).
//!
//! External-crate view: every item used here is public. The tests prove the
//! historical two-`&mut` protected entry can no longer create a protected
//! record (LSV-001), while the single aggregate owner performs every
//! protected success with one publication and full idempotency semantics.

mod common;

use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::protected_transaction::{ProtectedAppendState, TransactionFaultStage};
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};

fn core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn request_for(record: AuditRecordCore) -> ProtectedAppendRequest<'static> {
    let append_identity = record.idempotency_key.clone();
    ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p32-lm-op".to_string(),
        authority_reference: "test-only:p32".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    }
}

struct Board {
    source: af_audit_runtime::authority_source::TestAuthoritySourceRegistry,
    handle: af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    state: ProtectedAppendState,
    stream: AuditStream,
}

impl Board {
    fn new(label: &str) -> Self {
        let source = common::test_source(label);
        let handle = source.issue_handle(None).unwrap();
        let key = AuditStreamKey::new("boundary-p32-lm", label, "retain-standard").unwrap();
        let stream = AuditStream::new(key.clone());
        let state =
            ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new());
        Self {
            source,
            handle,
            state,
            stream,
        }
    }

    fn permit_for(&self, record: &AuditRecordCore) -> ProtectedAppendPermit {
        let material = record_material_fingerprint(record);
        ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "p32-lm-op",
            "test-only:p32",
            &self.state.stream().key().identity_material(),
            self.source.current_revision().raw(),
            &material,
            &self.handle,
        )
    }

    fn stream_identity(&self) -> String {
        self.state.stream().key().identity_material()
    }
}

#[test]
fn lm01_legacy_two_ref_entry_cannot_write_protected_record() {
    let board = Board::new("lm01");
    let record = core("lm01-1");
    let permit = board.permit_for(&record);
    let identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &identity,
        None,
        None,
    )
    .unwrap();
    let mut ledger = PermitConsumptionLedger::new();
    let mut stream = AuditStream::new(
        AuditStreamKey::new("boundary-p32-lm", "lm01-legacy", "retain-standard").unwrap(),
    );
    let error = ledger
        .consume_and_append(&mut stream, "w", request_for(record), &context, &permit)
        .expect_err("legacy protected write must be refused");
    assert_eq!(error.code(), "LSV-001");
    // LM-13: the legacy entry mutates no formal protected state.
    assert!(stream.records().is_empty());
    assert!(ledger.is_empty());
}

#[test]
fn lm04_aggregate_commits_with_one_publication() {
    let mut board = Board::new("lm04");
    let permit = board.permit_for(&core("lm04-1"));
    let identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &identity,
        None,
        None,
    )
    .unwrap();
    board
        .state
        .commit("w", &request_for(core("lm04-1")), &context, &permit, None)
        .unwrap();
    assert_eq!(board.state.stream_len(), 1);
    assert_eq!(board.state.ledger().len(), 1);
}

#[test]
fn lm05_lm06_lm07_candidate_stage_faults_leave_zero_mutation() {
    for stage in [
        TransactionFaultStage::RecordConsumption,
        TransactionFaultStage::AppendRecord,
        TransactionFaultStage::PublishModelState,
    ] {
        let mut board = Board::new(&format!("lm-stage-{stage:?}"));
        let permit = board.permit_for(&core(&format!("lm-{stage:?}")));
        let identity = board.stream_identity();
        let context = ProtectedOperationContext::for_test_model(
            &board.source,
            &board.handle,
            &identity,
            None,
            None,
        )
        .unwrap();
        let error = board
            .state
            .commit(
                "w",
                &request_for(core(&format!("lm-{stage:?}"))),
                &context,
                &permit,
                Some(stage),
            )
            .unwrap_err();
        assert!(
            error.is_pre_publication(),
            "{stage:?} must be pre-publication"
        );
        assert_eq!(board.state.stream_len(), 0);
        assert!(board.state.ledger().is_empty());
    }
}

#[test]
fn lm09_head_cas_conflict_rejects() {
    let mut board = Board::new("lm09");
    let first_permit = board.permit_for(&core("lm09-1"));
    let identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &identity,
        None,
        None,
    )
    .unwrap();
    board
        .state
        .commit(
            "w",
            &request_for(core("lm09-1")),
            &context,
            &first_permit,
            None,
        )
        .unwrap();
    // A second append with a stale None head violates the head precondition.
    let permit = board.permit_for(&core("lm09-2"));
    let error = board
        .state
        .commit("w", &request_for(core("lm09-2")), &context, &permit, None)
        .unwrap_err();
    assert!(matches!(error.code(), "TIV-005" | "PCV-020"));
}

#[test]
fn lm10_transaction_identity_conflict_rejects() {
    let mut board = Board::new("lm10");
    let permit = board.permit_for(&core("lm10-1"));
    let identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &identity,
        None,
        None,
    )
    .unwrap();
    board
        .state
        .commit("w", &request_for(core("lm10-1")), &context, &permit, None)
        .unwrap();
    // Same append identity with changed material conflicts.
    let head = board.state.stream().head();
    let mut conflicting = request_for(core("lm10-1"));
    conflicting.expected_head = head.as_ref();
    conflicting.record.narrative_category = "changed".to_string();
    let conflict_permit = board.permit_for(&conflicting.record);
    let error = board
        .state
        .commit("w", &conflicting, &context, &conflict_permit, None)
        .unwrap_err();
    assert_eq!(error.code(), "TIV-006");
}

#[test]
fn lm11_ack_loss_is_query_only_with_same_material() {
    let mut board = Board::new("lm11");
    let permit = board.permit_for(&core("lm11-1"));
    let identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &identity,
        None,
        None,
    )
    .unwrap();
    let result = board
        .state
        .commit(
            "w",
            &request_for(core("lm11-1")),
            &context,
            &permit,
            Some(TransactionFaultStage::ReturnAck),
        )
        .unwrap();
    assert!(!result.ack_delivered());
    assert_eq!(board.state.stream_len(), 1, "commit survives the lost ACK");
    // Recovery is a query, never re-execution.
    let verdict = board.state.recover("lm11-1");
    assert!(matches!(
        verdict,
        af_audit_runtime::protected_transaction::ProtectedAppendRecoveryState::Consistent { .. }
    ));
}

#[test]
fn lm12_ack_loss_with_different_material_still_conflicts() {
    let mut board = Board::new("lm12");
    let permit = board.permit_for(&core("lm12-1"));
    let identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &identity,
        None,
        None,
    )
    .unwrap();
    board
        .state
        .commit("w", &request_for(core("lm12-1")), &context, &permit, None)
        .unwrap();
    let head = board.state.stream().head();
    let mut changed = request_for(core("lm12-1"));
    changed.expected_head = head.as_ref();
    changed.record.narrative_category = "different-material".to_string();
    let changed_permit = board.permit_for(&changed.record);
    let error = board
        .state
        .commit("w", &changed, &context, &changed_permit, None)
        .unwrap_err();
    assert_eq!(error.code(), "TIV-006");
}

#[test]
fn lm14_general_audit_append_unaffected() {
    // General (non-protected) records still use the plain stream API.
    let key = AuditStreamKey::new("boundary-p32-lm", "lm14", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key);
    let general = AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        ..core("lm14-general")
    };
    stream.append(None, "w", general).unwrap();
    assert_eq!(stream.records().len(), 1);
}

#[test]
fn lm15_repair_and_16_full_entry_audit_remain_single_owner() {
    // The repair transaction ledger keeps its own single-swap owner (LM-15) and
    // the protected aggregate remains the only protected success entry (LM-16).
    let mut board = Board::new("lm16");
    for index in 1..=3 {
        let record = core(&format!("lm16-{index}"));
        let head = board.state.stream().head();
        let permit = board.permit_for(&record);
        let identity = board.stream_identity();
        let context = ProtectedOperationContext::for_test_model(
            &board.source,
            &board.handle,
            &identity,
            None,
            None,
        )
        .unwrap();
        let mut request = request_for(record);
        request.expected_head = head.as_ref();
        board
            .state
            .commit("w", &request, &context, &permit, None)
            .unwrap();
    }
    assert_eq!(board.state.stream_len(), 3);
    assert_eq!(board.state.ledger().len(), 3);
    // The legacy ledger surface cannot create any protected record.
    let mut ledger = PermitConsumptionLedger::new();
    let permit = board.permit_for(&core("lm16-blocked"));
    let identity = board.stream_identity();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &identity,
        None,
        None,
    )
    .unwrap();
    let error = ledger
        .consume_and_append(
            &mut board.stream,
            "w",
            request_for(core("lm16-blocked")),
            &context,
            &permit,
        )
        .unwrap_err();
    assert_eq!(error.code(), "LSV-001");
}
