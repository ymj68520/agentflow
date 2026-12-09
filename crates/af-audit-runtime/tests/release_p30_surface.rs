//! P30 release-surface runtime harness: external dependents get the
//! transaction coordinator, the storage contract and the overclaim guards
//! through public API only, while every failure remains an explicit
//! no-mutation or unsupported-durability verdict.

mod common;

use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::protected_transaction::{
    ProtectedAppendTransactionCoordinator, TransactionFaultStage,
};
use af_audit_runtime::storage_contract::{
    DurabilityClaim, InMemoryTransactionStateStore, TransactionRecoveryQuery, TransactionStateStore,
};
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

struct Board {
    source: af_audit_runtime::authority_source::TestAuthoritySourceRegistry,
    handle: af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    coordinator: ProtectedAppendTransactionCoordinator,
}

impl Board {
    fn new(label: &str) -> Self {
        let source = common::test_source(label);
        let handle = source.issue_handle(None).unwrap();
        let stream = AuditStream::new(
            AuditStreamKey::new("boundary-p30-release", label, "retain-standard").unwrap(),
        );
        let coordinator =
            ProtectedAppendTransactionCoordinator::new(stream, PermitConsumptionLedger::new());
        Self {
            source,
            handle,
            coordinator,
        }
    }

    fn commit(
        &mut self,
        record: AuditRecordCore,
        injection: Option<TransactionFaultStage>,
    ) -> af_audit_runtime::tiv::TransactionIntegrityError {
        let material = record_material_fingerprint(&record);
        let permit = ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "release-op",
            "test-only:release",
            &self.coordinator.stream().key().identity_material(),
            self.source.current_revision().raw(),
            &material,
            &self.handle,
        );
        let stream_identity = self.coordinator.stream().key().identity_material().clone();
        let context = ProtectedOperationContext::for_test_model(
            &self.source,
            &self.handle,
            &stream_identity,
            None,
            None,
        )
        .unwrap();
        let append_identity = record.idempotency_key.clone();
        let request = ProtectedAppendRequest {
            operation: ProtectedOperation::RepairBackfill,
            operation_id: "release-op".to_string(),
            authority_reference: "test-only:release".to_string(),
            proof_identity: None,
            record,
            expected_head: None,
            run_id: None,
            execution_epoch: None,
            append_identity,
        };
        self.coordinator
            .commit("release-writer", &request, &context, &permit, injection)
            .unwrap_err()
    }
}

#[test]
fn external_consumer_runs_coordinator_end_to_end() {
    let mut board = Board::new("release-healthy");
    let material = record_material_fingerprint(&core("p30-release-1"));
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "release-op",
        "test-only:release",
        &board.coordinator.stream().key().identity_material(),
        board.source.current_revision().raw(),
        &material,
        &board.handle,
    );
    let stream_identity = board.coordinator.stream().key().identity_material().clone();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &stream_identity,
        None,
        None,
    )
    .unwrap();
    let record = core("p30-release-1");
    let request = ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "release-op".to_string(),
        authority_reference: "test-only:release".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity: "p30-release-1".to_string(),
    };
    let result = board
        .coordinator
        .commit("release-writer", &request, &context, &permit, None)
        .unwrap();
    assert!(result.ack_delivered());
    assert_eq!(board.coordinator.stream_len(), 1);
    assert_eq!(board.coordinator.ledger().len(), 1);
}

#[test]
fn external_faults_are_no_mutation_failures_with_stable_codes() {
    let stages = [
        (TransactionFaultStage::ValidateRequest, "TIV-003"),
        (TransactionFaultStage::ResolveAuthority, "TIV-003"),
        (TransactionFaultStage::VerifyPermit, "TIV-003"),
        (TransactionFaultStage::PrepareCandidate, "TIV-004"),
        (TransactionFaultStage::RecordConsumption, "TIV-004"),
        (TransactionFaultStage::AppendRecord, "TIV-005"),
        (TransactionFaultStage::PublishModelState, "TIV-004"),
    ];
    for (stage, code) in stages {
        let mut board = Board::new("release-fault");
        let error = board.commit(core("p30-fault-1"), Some(stage));
        assert_eq!(error.code(), code, "stage {stage:?}");
        assert_eq!(board.coordinator.stream_len(), 0);
        assert_eq!(board.coordinator.ledger().len(), 0);
    }
    // The ACK fault is the only one that leaves committed state behind.
    let mut board = Board::new("release-ack");
    let material = record_material_fingerprint(&core("p30-ack-1"));
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "release-op",
        "test-only:release",
        &board.coordinator.stream().key().identity_material(),
        board.source.current_revision().raw(),
        &material,
        &board.handle,
    );
    let stream_identity = board.coordinator.stream().key().identity_material().clone();
    let context = ProtectedOperationContext::for_test_model(
        &board.source,
        &board.handle,
        &stream_identity,
        None,
        None,
    )
    .unwrap();
    let record = core("p30-ack-1");
    let request = ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "release-op".to_string(),
        authority_reference: "test-only:release".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity: "p30-ack-1".to_string(),
    };
    let ack_lost = board
        .coordinator
        .commit(
            "release-writer",
            &request,
            &context,
            &permit,
            Some(TransactionFaultStage::ReturnAck),
        )
        .unwrap();
    assert!(!ack_lost.ack_delivered());
    assert_eq!(board.coordinator.stream_len(), 1);
    assert_eq!(board.coordinator.ledger().len(), 1);
}

#[test]
fn external_store_rejects_every_durability_and_overclaim() {
    let store = InMemoryTransactionStateStore::new_in_memory("release-store");
    for claim in [
        DurabilityClaim::FsyncSucceeded,
        DurabilityClaim::DurableCommitAck,
        DurabilityClaim::ProcessRestartRecovered,
        DurabilityClaim::ProductionLinearizationVerified,
    ] {
        let error = store.durability_claim(claim).unwrap_err();
        assert!(
            matches!(
                error,
                af_audit_runtime::tiv::TransactionIntegrityError::DurableCapabilityUnsupported
                    | af_audit_runtime::tiv::TransactionIntegrityError::InMemoryCommitMasqueradesDurable
            ),
            "claim {claim:?} -> {error:?}"
        );
    }
    let query = TransactionRecoveryQuery {
        transaction_identity: "never".to_string(),
    };
    assert_eq!(store.query(&query).as_str(), "OUTCOME_UNKNOWN");
    let overclaim =
        af_audit_runtime::durable_prototype::reject_environment_candidate_overclaim(true)
            .unwrap_err();
    assert_eq!(overclaim.code(), "TIV-034");
}
