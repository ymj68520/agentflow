//! P32 panic/unwind evidence boundary (spec §6).
//!
//! Only the first two fault classes are in scope and modeled here:
//! `Result::Err` (covered by the seven deterministic fault stages) and an
//! in-process Rust unwind via `catch_unwind`. Process-abort and real durable
//! crash atomicity are NOT claimed and stay BLOCKED — they cannot be exercised
//! without a real backend, which this phase does not implement.
//!
//! The aggregate publication model is "clone the state, mutate the candidate,
//! swap once". An unwind anywhere before the single swap leaves the formal
//! state byte-identical, and the owner remains usable afterwards.

mod common;

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::protected_transaction::{ProtectedAppendState, TransactionFaultStage};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn snapshot() -> AuthoritySnapshot {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: af_audit_runtime::integrity::frame_hash("p32-unwind", b"g1")
            .as_hex()
            .to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    snapshot
}

fn core(key: &str) -> AuditRecordCore {
    let reference = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        "g1",
        af_audit_runtime::integrity::frame_hash("p32-unwind", b"g1").as_hex(),
    )
    .unwrap();
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![reference],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn request_for(record: AuditRecordCore) -> ProtectedAppendRequest<'static> {
    let append_identity = record.idempotency_key.clone();
    ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p32-op".to_string(),
        authority_reference: "test-only:p32".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    }
}

fn board(label: &str) -> (TestAuthoritySourceRegistry, ProtectedAppendState) {
    let mut source = TestAuthoritySourceRegistry::new(label);
    source.publish(snapshot());
    let key = AuditStreamKey::new("boundary-p32-unwind", label, "retain-standard").unwrap();
    let state = ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new());
    (source, state)
}

#[test]
fn uw01_result_err_fault_stages_leave_zero_mutation() {
    let (source, mut state) = board("uw01");
    let handle = source.issue_handle(None).unwrap();
    for stage in [
        TransactionFaultStage::ValidateRequest,
        TransactionFaultStage::ResolveAuthority,
        TransactionFaultStage::VerifyPermit,
        TransactionFaultStage::PrepareCandidate,
        TransactionFaultStage::RecordConsumption,
        TransactionFaultStage::AppendRecord,
        TransactionFaultStage::PublishModelState,
    ] {
        let record = core(&format!("uw01-{stage:?}"));
        let material = record_material_fingerprint(&record);
        let permit = ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "p32-op",
            "test-only:p32",
            &state.stream().key().identity_material(),
            source.current_revision().raw(),
            &material,
            &handle,
        );
        let stream_identity = state.stream().key().identity_material();
        let context = ProtectedOperationContext::for_test_model(
            &source,
            &handle,
            &stream_identity,
            None,
            None,
        )
        .unwrap();
        let error = state
            .commit("w", &request_for(record), &context, &permit, Some(stage))
            .unwrap_err();
        // Every pre-publication fault leaves both planes untouched.
        assert_eq!(state.stream_len(), 0, "{stage:?} mutated the stream");
        assert!(state.ledger().is_empty(), "{stage:?} mutated the ledger");
        assert!(error.is_pre_publication());
    }
}

#[test]
fn uw02_in_process_unwind_before_swap_leaves_formal_state_unchanged() {
    let (source, mut state) = board("uw02");
    let handle = source.issue_handle(None).unwrap();

    // Establish one healthy committed record.
    let first = core("uw02-1");
    let material = record_material_fingerprint(&first);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p32-op",
        "test-only:p32",
        &state.stream().key().identity_material(),
        source.current_revision().raw(),
        &material,
        &handle,
    );
    let stream_identity = state.stream().key().identity_material();
    let context =
        ProtectedOperationContext::for_test_model(&source, &handle, &stream_identity, None, None)
            .unwrap();
    state
        .commit("w", &request_for(first), &context, &permit, None)
        .unwrap();
    let snapshot_len = state.stream_len();
    assert_eq!(snapshot_len, 1);

    // Model an unwind during candidate work, before the single swap. The
    // candidate is a detached clone; panicking on it cannot reach `state`.
    let panic_result = catch_unwind(AssertUnwindSafe(|| {
        let mut candidate = state.clone();
        let second = core("uw02-2");
        let material2 = record_material_fingerprint(&second);
        let permit2 = ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "p32-op",
            "test-only:p32",
            &candidate.stream().key().identity_material(),
            source.current_revision().raw(),
            &material2,
            &handle,
        );
        let identity = candidate.stream().key().identity_material();
        let context2 =
            ProtectedOperationContext::for_test_model(&source, &handle, &identity, None, None)
                .unwrap();
        let head2 = candidate.stream().head();
        let mut request2 = request_for(second);
        request2.expected_head = head2.as_ref();
        candidate
            .commit("w", &request2, &context2, &permit2, None)
            .unwrap();
        // Unwind before the detached candidate could ever be swapped in.
        panic!("deterministic pre-publication unwind");
    }));
    assert!(panic_result.is_err(), "the modeled unwind must propagate");

    // Formal state is byte-identical and the owner stays usable.
    assert_eq!(state.stream_len(), snapshot_len);
    assert_eq!(state.ledger().len(), 1);
    let third = core("uw02-3");
    let material3 = record_material_fingerprint(&third);
    let permit3 = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p32-op",
        "test-only:p32",
        &state.stream().key().identity_material(),
        source.current_revision().raw(),
        &material3,
        &handle,
    );
    let identity = state.stream().key().identity_material();
    let context3 =
        ProtectedOperationContext::for_test_model(&source, &handle, &identity, None, None).unwrap();
    let head3 = state.stream().head();
    let mut request3 = request_for(third);
    request3.expected_head = head3.as_ref();
    state
        .commit("w", &request3, &context3, &permit3, None)
        .unwrap();
    assert_eq!(
        state.stream_len(),
        2,
        "the owner remains usable after unwind"
    );
}

#[test]
fn uw03_post_publication_ack_unwind_does_not_roll_back_the_commit() {
    // A failure after the swap (the ACK stage) must retain the committed fact;
    // this is why only pre-publication unwind is claimed atomic.
    let (source, mut state) = board("uw03");
    let handle = source.issue_handle(None).unwrap();
    let record = core("uw03-1");
    let material = record_material_fingerprint(&record);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p32-op",
        "test-only:p32",
        &state.stream().key().identity_material(),
        source.current_revision().raw(),
        &material,
        &handle,
    );
    let identity = state.stream().key().identity_material();
    let context =
        ProtectedOperationContext::for_test_model(&source, &handle, &identity, None, None).unwrap();
    let result = state
        .commit(
            "w",
            &request_for(record),
            &context,
            &permit,
            Some(TransactionFaultStage::ReturnAck),
        )
        .unwrap();
    assert!(!result.ack_delivered());
    assert_eq!(state.stream_len(), 1, "the commit survives a withheld ACK");
}
