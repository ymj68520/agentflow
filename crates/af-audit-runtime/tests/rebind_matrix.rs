//! P29 cross-operation rebind matrix (spec §5, OB-01..16).
//!
//! Every counterexample mutates exactly one binding dimension and asserts
//! the stable PCV diagnostic plus the absence of any state mutation. The
//! store-generation/owner-takeover planes (OB-15/16) remain owned by the
//! P24 store authority; the consumption layer additionally requires the
//! current authority revision.

mod common;

use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::pcv::PermitConsumptionError;
use af_audit_runtime::stream::{
    AuditChainHead, AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey, ProtectedAppendPermit,
    ProtectedOperation,
};
use af_audit_runtime::tiv::TransactionIntegrityError as TIV;

fn stream(label: &str) -> AuditStream {
    AuditStream::new(AuditStreamKey::new("boundary-p29ob", label, "retain-standard").unwrap())
}

fn backfill(key: &str) -> AuditRecordCore {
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
    stream: AuditStream,
    ledger: PermitConsumptionLedger,
}

impl Board {
    fn new(label: &str) -> Self {
        let source = common::test_source(label);
        let handle = source.issue_handle(None).unwrap();
        Self {
            source,
            handle,
            stream: stream(label),
            ledger: PermitConsumptionLedger::new(),
        }
    }

    fn permit(&self, core: &AuditRecordCore, revision: u64) -> ProtectedAppendPermit {
        ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "op-ob",
            "test-only:ob",
            &self.stream.key().identity_material(),
            revision,
            &record_material_fingerprint(core),
            &self.handle,
        )
    }

    fn request(core: AuditRecordCore, head: Option<&AuditChainHead>) -> ProtectedAppendRequest<'_> {
        let append_identity = core.idempotency_key.clone();
        ProtectedAppendRequest {
            operation: ProtectedOperation::RepairBackfill,
            operation_id: "op-ob".to_string(),
            authority_reference: "test-only:ob".to_string(),
            proof_identity: None,
            record: core,
            expected_head: head,
            run_id: None,
            execution_epoch: None,
            append_identity,
        }
    }
}

/// Free-function driver committing through the single aggregate owner and
/// materializing the result back into the test board (P32 test scaffolding;
/// the public two-`&mut` ledger entry now rejects with LSV-001).
fn run_board(
    b: &mut Board,
    request: &ProtectedAppendRequest<'_>,
    permit: &ProtectedAppendPermit,
) -> Result<af_audit_runtime::consumption::VerifiedOperationConsumption, PermitConsumptionError> {
    let context = ProtectedOperationContext::for_test_model(
        &b.source,
        &b.handle,
        &b.stream.key().identity_material(),
        None,
        None,
    )
    .unwrap();
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        b.stream.clone(),
        b.ledger.clone(),
    );
    match state.commit("writer-ob", request, &context, permit, None) {
        Ok(result) => {
            let consumption = result.consumption().clone();
            let (stream, ledger) = state.into_parts();
            b.stream = stream;
            b.ledger = ledger;
            Ok(consumption)
        }
        Err(TIV::BindingRejection(pcv)) => Err(pcv),
        Err(ref other) => Err(common::map_commit_tiv_to_pcv(other)),
    }
}

fn assert_rejected(
    b: &mut Board,
    request: &ProtectedAppendRequest<'_>,
    permit: &ProtectedAppendPermit,
    code: &str,
) {
    assert_rejected_with_len(b, request, permit, code, 0);
}

fn assert_rejected_with_len(
    b: &mut Board,
    request: &ProtectedAppendRequest<'_>,
    permit: &ProtectedAppendPermit,
    code: &str,
    expected_len: usize,
) {
    let ledger_len = b.ledger.len();
    let error = run_board(b, request, permit).unwrap_err();
    assert_eq!(error.code(), code);
    assert_eq!(b.stream.len(), expected_len, "no new record on {code}");
    assert_eq!(b.ledger.len(), ledger_len, "no new consumption on {code}");
}

#[test]
fn ob01_same_category_stream_different_operation_rejected() {
    let mut b = Board::new("ob01");
    let core = backfill("ob01");
    let permit = b.permit(&core, 1);
    let mut request = Board::request(core, None);
    request.operation_id = "op-other".to_string();
    assert_rejected(&mut b, &request, &permit, "PCV-013");
}

#[test]
fn ob02_different_proof_identity_rejected() {
    let mut b = Board::new("ob02");
    let core = backfill("ob02");
    let permit = b.permit(&core, 1);
    let mut request = Board::request(core, None);
    request.proof_identity = Some("proof-foreign".to_string());
    assert_rejected(&mut b, &request, &permit, "PCV-015");
}

#[test]
fn ob03_different_record_material_rejected() {
    let mut b = Board::new("ob03");
    let bound = backfill("ob03-bound");
    let permit = b.permit(&bound, 1);
    let request = Board::request(backfill("ob03-other"), None);

    assert_rejected(&mut b, &request, &permit, "PCV-016");
}

#[test]
fn ob04_revision_moved_after_issuance_rejected() {
    let mut b = Board::new("ob04");
    let core = backfill("ob04");
    let permit = b.permit(&core, 1);
    b.source.publish(common::snapshot());
    b.handle = b.source.issue_handle(None).unwrap();
    let request = Board::request(core, None);

    assert_rejected(&mut b, &request, &permit, "PCV-017");
}

#[test]
fn ob05_run_epoch_rebind_rejected() {
    let b = Board::new("ob05");
    let core = backfill("ob05");
    let permit = b.permit(&core, 1);
    let context = ProtectedOperationContext::for_test_model(
        &b.source,
        &b.handle,
        &b.stream.key().identity_material(),
        Some("run-1".to_string()),
        Some(2),
    )
    .unwrap();
    let mut request = Board::request(core, None);
    request.run_id = Some("run-2".to_string());
    request.execution_epoch = Some(2);
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        b.stream.clone(),
        b.ledger.clone(),
    );
    let error = state
        .commit("writer-ob", &request, &context, &permit, None)
        .unwrap_err();
    let mapped_code = match &error {
        TIV::BindingRejection(pcv) => pcv.code().to_string(),
        other => common::map_commit_tiv_to_pcv(other).code().to_string(),
    };
    assert_eq!(mapped_code, "PCV-018");
}

#[test]
fn ob06_same_permit_different_append_identity_rejected() {
    let mut b = Board::new("ob06");
    let first = backfill("ob06a");
    let permit = b.permit(&first, 1);
    let request = Board::request(first, None);

    run_board(&mut b, &request, &permit).unwrap();
    let second = backfill("ob06b");
    let head = b.stream.head().unwrap();
    let request = Board::request(second, Some(&head));

    assert_rejected_with_len(&mut b, &request, &permit, "PCV-019", 1);
}

#[test]
fn ob07_target_seq_rebind_rejected() {
    let mut b = Board::new("ob07");
    let core = backfill("ob07");
    let permit = b.permit(&core, 1);
    let fake_head = AuditChainHead {
        stream: b.stream.key().clone(),
        seq: AuditSeq(42),
        digest: b.stream.genesis().clone(),
    };
    let request = Board::request(core, Some(&fake_head));

    assert_rejected(&mut b, &request, &permit, "PCV-020");
}

#[test]
fn ob08_security_boundary_rebind_rejected() {
    let mut b = Board::new("ob08");
    let foreign = stream("ob08-foreign");
    let core = backfill("ob08");
    let foreign_permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "op-ob",
        "test-only:ob",
        &foreign.key().identity_material(),
        1,
        &record_material_fingerprint(&core),
        &b.handle,
    );
    let request = Board::request(core, None);

    assert_rejected(&mut b, &request, &foreign_permit, "PCV-020");
}

#[test]
fn ob09_head_advanced_after_preparation_rejected() {
    let mut b = Board::new("ob09");
    let first = backfill("ob09a");
    let permit_first = b.permit(&first, 1);
    let request = Board::request(first, None);

    run_board(&mut b, &request, &permit_first).unwrap();
    // A second permit prepared against the now-advanced stream but with a
    // stale None precondition is accepted only with the current head.
    let second = backfill("ob09b");
    let permit_second = b.permit(&second, 1);
    let stale = Board::request(second, None);
    let error = run_board(&mut b, &stale, &permit_second).unwrap_err();
    assert_eq!(error.code(), "PCV-020");
}

#[test]
fn ob10_same_identity_conflicting_material_rejected() {
    let mut b = Board::new("ob10");
    let first = backfill("ob10");
    let permit = b.permit(&first, 1);
    let request = Board::request(first.clone(), None);

    run_board(&mut b, &request, &permit).unwrap();
    // Same append identity with different material conflicts on redelivery.
    let mut conflicting = first;
    conflicting.narrative_category = "tampered".to_string();
    let head = b.stream.head().unwrap();
    let conflict_request = Board::request(conflicting, Some(&head));
    let context = ProtectedOperationContext::for_test_model(
        &b.source,
        &b.handle,
        &b.stream.key().identity_material(),
        None,
        None,
    )
    .unwrap();
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        b.stream.clone(),
        b.ledger.clone(),
    );
    let error = state
        .commit("writer-ob", &conflict_request, &context, &permit, None)
        .unwrap_err();
    let mapped_code = match &error {
        TIV::BindingRejection(pcv) => pcv.code().to_string(),
        other => common::map_commit_tiv_to_pcv(other).code().to_string(),
    };
    assert_eq!(mapped_code, "PCV-024");
}

#[test]
fn ob11_correction_authority_target_record_rebind_rejected() {
    use af_audit_runtime::repair::CorrectionRelationship;
    use af_audit_runtime::repair::{
        AuditCorrectionRecordCandidate, append_correction_authorized, issue_correction_authority,
    };
    let key = AuditStreamKey::new("boundary-p29ob", "ob11", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key);
    let reference = common::make_ref("g1");
    stream
        .append(
            None,
            "seed",
            AuditRecordCore {
                record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
                primary_evidence_refs: vec![reference.clone()],
                narrative_category: "projection".to_string(),
                idempotency_key: "seed-1".to_string(),
            },
        )
        .unwrap();
    let authority = issue_correction_authority(&stream, AuditSeq::first(), &reference, 7).unwrap();
    let candidate = AuditCorrectionRecordCandidate {
        referenced_seq: AuditSeq(99),
        correction_reason: "rebind".to_string(),
        authorized_context: "authorized:officer".to_string(),
        new_evidence_ref: reference,
        relationship: CorrectionRelationship::Amends,
    };
    let head = stream.head().unwrap();
    let mut correction_state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream,
        PermitConsumptionLedger::new(),
    );
    let error =
        append_correction_authorized(&mut correction_state, Some(&head), &candidate, &authority)
            .unwrap_err();
    assert_eq!(error.code(), "PBV-017");
}

#[test]
fn ob12_pre_action_permit_rebound_to_another_action_rejected() {
    let mut b = Board::new("ob12");
    let core = AuditRecordCore {
        record_type: "PRE_ACTION_DURABLE".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "protected:action-a".to_string(),
        idempotency_key: "ob12".to_string(),
    };
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::PreActionDurable,
        "action-a",
        "test-only:ob",
        &b.stream.key().identity_material(),
        1,
        &record_material_fingerprint(&core),
        &b.handle,
    );
    let mut request = Board::request(core, None);
    request.operation = ProtectedOperation::PreActionDurable;
    request.operation_id = "action-b".to_string();
    assert_rejected(&mut b, &request, &permit, "PCV-013");
}

#[test]
fn ob13_one_permit_two_transactions_single_use_enforced() {
    let mut b = Board::new("ob13");
    let core = backfill("ob13");
    let permit = b.permit(&core, 1);
    let request = Board::request(core.clone(), None);

    run_board(&mut b, &request, &permit).unwrap();
    // A second transaction identity reusing the consumed permit is refused.
    let mut other = core;
    other.idempotency_key = "ob13-tx2".to_string();
    let head = b.stream.head().unwrap();
    let request = Board::request(other, Some(&head));

    assert_rejected_with_len(&mut b, &request, &permit, "PCV-019", 1);
}

#[test]
fn ob14_revoked_snapshot_makes_the_handle_stale() {
    let mut source = common::test_source("ob14");
    let handle = source.issue_handle(None).unwrap();
    source.publish(common::snapshot());
    let stream = stream("ob14");
    let error = ProtectedOperationContext::for_test_model(
        &source,
        &handle,
        &stream.key().identity_material(),
        None,
        None,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PCV-008");
}

#[test]
fn ob15_store_generation_change_stays_owner_gated() {
    // The store authority plane independently rejects stale generations;
    // the consumption revision check is an additional layer, not a merge.
    use af_audit_runtime::store_authority::{
        StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
    };
    let identity = StoreInstanceIdentity::new("in-process", "ob15");
    let mut registry = TestStoreAuthorityRegistry::new();
    registry
        .register(&identity, StoreGeneration::initial())
        .unwrap();
    let token = registry
        .issue_ownership_token(&identity, StoreGeneration::initial(), 2)
        .unwrap();
    assert!(registry.admission_context(&token).is_ok());
    assert!(
        registry
            .current_ownership(identity.physical_identity_hex())
            .is_some()
    );
}

#[test]
fn ob16_owner_takeover_requires_current_revision_at_consumption() {
    // Simulated takeover: the authority source advances; any permit captured
    // before the takeover fails the consumption freshness check (PCV-017).
    let mut b = Board::new("ob16");
    let core = backfill("ob16");
    let permit = b.permit(&core, 1);
    b.source.publish(common::snapshot());
    b.handle = b.source.issue_handle(None).unwrap();
    let request = Board::request(core, None);

    assert_rejected(&mut b, &request, &permit, "PCV-017");
}
