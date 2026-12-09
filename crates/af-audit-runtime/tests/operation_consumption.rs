//! P29 operation-bound permit consumption tests (INV-P29-02/03/05).
//!
//! Every sealed binding field is revalidated against the live state owner at
//! the consumption point, and the ledger enforces single-use plus idempotent
//! redelivery semantics with PCV-010..020 stable codes.

mod common;

use af_audit_runtime::capability::ProtectedCapabilityDomain;
use af_audit_runtime::consumption::{
    PermitConsumptionLedger, PermitRecoveryVerdict, ProtectedAppendRequest,
    ProtectedOperationContext, record_material_fingerprint,
};
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};
use af_audit_runtime::tiv::TransactionIntegrityError as TIV;

fn stream(label: &str) -> AuditStream {
    AuditStream::new(AuditStreamKey::new("boundary-p29c", label, "retain-standard").unwrap())
}

fn backfill(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

struct Harness {
    source: af_audit_runtime::authority_source::TestAuthoritySourceRegistry,
    handle: af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    stream: AuditStream,
    ledger: PermitConsumptionLedger,
}

impl Harness {
    fn new(label: &str) -> Self {
        let source = common::test_source(label);
        let handle = source.issue_handle(None).unwrap();
        let stream = stream(label);
        let ledger = PermitConsumptionLedger::new();
        Self {
            source,
            handle,
            stream,
            ledger,
        }
    }

    fn permit_for(&self, core: &AuditRecordCore, revision: u64) -> ProtectedAppendPermit {
        let material = record_material_fingerprint(core);
        ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "op-consume",
            "test-only:consume",
            &self.stream.key().identity_material(),
            revision,
            &material,
            &self.handle,
        )
    }

    fn request(
        core: AuditRecordCore,
        expected_head: Option<&af_audit_runtime::stream::AuditChainHead>,
    ) -> ProtectedAppendRequest<'_> {
        let append_identity = core.idempotency_key.clone();
        ProtectedAppendRequest {
            operation: ProtectedOperation::RepairBackfill,
            operation_id: "op-consume".to_string(),
            authority_reference: "test-only:consume".to_string(),
            proof_identity: None,
            record: core,
            expected_head,
            run_id: None,
            execution_epoch: None,
            append_identity,
        }
    }
}

/// Free-function driver: commits through the single aggregate owner and
/// materializes the committed parts back into the test harness fields. This
/// is test scaffolding; the public two-`&mut` ledger entry now rejects
/// protected writes (LSV-001).
fn run(
    h: &mut Harness,
    request: &ProtectedAppendRequest<'_>,
    permit: &ProtectedAppendPermit,
) -> Result<
    af_audit_runtime::consumption::VerifiedOperationConsumption,
    af_audit_runtime::pcv::PermitConsumptionError,
> {
    let context = ProtectedOperationContext::for_test_model(
        &h.source,
        &h.handle,
        &h.stream.key().identity_material(),
        None,
        None,
    )
    .unwrap();
    let mut state = ProtectedAppendState::new(h.stream.clone(), h.ledger.clone());
    match state.commit("writer-c", request, &context, permit, None) {
        Ok(result) => {
            let consumption = result.consumption().clone();
            let (stream, ledger) = state.into_parts();
            h.stream = stream;
            h.ledger = ledger;
            Ok(consumption)
        }
        Err(TIV::BindingRejection(pcv)) => Err(pcv),
        Err(other) => Err(common::map_commit_tiv_to_pcv(&other)),
    }
}

#[test]
fn happy_path_consumes_with_test_domain_and_appends_one_record() {
    let mut h = Harness::new("happy");
    let core = backfill("k1");
    let permit = h.permit_for(&core, 1);
    let request = Harness::request(core, None);

    let result = run(&mut h, &request, &permit).unwrap();
    assert_eq!(result.domain(), ProtectedCapabilityDomain::TestOnly);
    assert_eq!(result.operation_id(), "op-consume");
    assert_eq!(h.stream.len(), 1);
    assert_eq!(h.ledger.len(), 1);
}

#[test]
fn ob01_operation_id_mismatch_is_rejected() {
    let mut h = Harness::new("ob01");
    let core = backfill("k2");
    let permit = h.permit_for(&core, 1);
    let mut request = Harness::request(core, None);
    request.operation_id = "different-operation".to_string();
    let error = run(&mut h, &request, &permit).unwrap_err();
    assert_eq!(error.code(), "PCV-013");
    assert_eq!(h.stream.len(), 0);
}

#[test]
fn operation_category_disagreement_is_rejected() {
    let mut h = Harness::new("pcv014");
    let core = backfill("k3");
    let permit = h.permit_for(&core, 1);
    let mut request = Harness::request(core, None);
    // Caller claims a correction operation for backfill record material.
    request.operation = ProtectedOperation::Correction;
    let error = run(&mut h, &request, &permit).unwrap_err();
    assert_eq!(error.code(), "PCV-013");
    assert_eq!(h.stream.len(), 0);
}

#[test]
fn ob02_foreign_proof_identity_is_rejected() {
    let mut h = Harness::new("ob02");
    let core = backfill("k4");
    let permit = h.permit_for(&core, 1);
    let mut request = Harness::request(core, None);
    request.proof_identity = Some("proof-other".to_string());
    let error = run(&mut h, &request, &permit).unwrap_err();
    assert_eq!(error.code(), "PCV-015");
}

#[test]
fn ob03_record_material_mismatch_is_rejected() {
    let mut h = Harness::new("ob03");
    let bound_core = backfill("k-bound");
    let permit = h.permit_for(&bound_core, 1);
    let other_core = backfill("k-other");
    let request = Harness::request(other_core, None);

    let error = run(&mut h, &request, &permit).unwrap_err();
    assert_eq!(error.code(), "PCV-016");
    assert_eq!(h.stream.len(), 0);
}

#[test]
fn ob04_stale_revision_permit_is_rejected_at_consumption() {
    let mut h = Harness::new("ob04");
    let core = backfill("k5");
    let permit = h.permit_for(&core, 1);
    // Registry advances; a fresh handle/context now names revision 2.
    h.source.publish(common::snapshot());
    h.handle = h.source.issue_handle(None).unwrap();
    let request = Harness::request(core, None);

    let error = run(&mut h, &request, &permit).unwrap_err();
    assert_eq!(error.code(), "PCV-017");
    assert_eq!(h.stream.len(), 0);
}

#[test]
fn ob05_run_epoch_mismatch_is_rejected() {
    let h = Harness::new("ob05");
    let core = backfill("k6");
    let permit = h.permit_for(&core, 1);
    let context = ProtectedOperationContext::for_test_model(
        &h.source,
        &h.handle,
        &h.stream.key().identity_material(),
        Some("run-current".to_string()),
        Some(3),
    )
    .unwrap();
    let mut request = Harness::request(core, None);
    request.run_id = Some("run-other".to_string());
    request.execution_epoch = Some(3);
    let mut state = ProtectedAppendState::new(h.stream.clone(), h.ledger.clone());
    let error = state
        .commit("writer-c", &request, &context, &permit, None)
        .unwrap_err();
    let mapped_code = match &error {
        TIV::BindingRejection(pcv) => pcv.code().to_string(),
        other => other.code().to_string(),
    };
    assert_eq!(mapped_code, "PCV-018");
}

#[test]
fn authority_reference_mismatch_is_rejected() {
    let mut h = Harness::new("pcv010");
    let core = backfill("k7");
    let permit = h.permit_for(&core, 1);
    let mut request = Harness::request(core, None);
    request.authority_reference = "test-only:different".to_string();
    let error = run(&mut h, &request, &permit).unwrap_err();
    assert_eq!(error.code(), "PCV-010");
}

#[test]
fn ob06_one_permit_cannot_back_two_append_identities() {
    let mut h = Harness::new("ob06");
    let first = backfill("k8a");
    let permit = h.permit_for(&first, 1);
    let request = Harness::request(first, None);

    run(&mut h, &request, &permit).unwrap();
    // Reusing the same permit for a different record identity fails. The
    // current head is supplied so the single-use index, not the head CAS,
    // is the enforcing check.
    let second = backfill("k8b");
    let head = h.stream.head().unwrap();
    let request = Harness::request(second, Some(&head));

    let error = run(&mut h, &request, &permit).unwrap_err();
    assert_eq!(error.code(), "PCV-019");
    assert_eq!(h.stream.len(), 1);
}

#[test]
fn redelivery_with_same_identity_returns_the_same_record() {
    let mut h = Harness::new("redeliver");
    let core = backfill("k9");
    let permit = h.permit_for(&core, 1);
    let request = Harness::request(core.clone(), None);

    let first = run(&mut h, &request, &permit).unwrap();
    // Rebuild the head precondition for the identical redelivery. The head
    // is cloned so no immutable borrow blocks the mutable consumption call.
    let head = h.stream.head().unwrap();
    let request = Harness::request(core, Some(&head));
    let again = run(&mut h, &request, &permit).unwrap();
    assert_eq!(first.seq(), again.seq());
    assert_eq!(h.stream.len(), 1);
}

#[test]
fn ob07_foreign_stream_and_ob08_bad_head_are_rejected() {
    let mut h = Harness::new("ob07");
    let foreign = stream("ob07-foreign");
    let core = backfill("k10");
    let foreign_permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "op-consume",
        "test-only:consume",
        &foreign.key().identity_material(),
        1,
        &record_material_fingerprint(&core),
        &h.handle,
    );
    let request = Harness::request(core.clone(), None);
    let error = run(&mut h, &request, &foreign_permit).unwrap_err();
    assert_eq!(error.code(), "PCV-020");

    // A stale expected head on an otherwise valid request also fails.
    let permit = h.permit_for(&core, 1);
    let fake_head = af_audit_runtime::stream::AuditChainHead {
        stream: h.stream.key().clone(),
        seq: af_audit_runtime::stream::AuditSeq(99),
        digest: h.stream.genesis().clone(),
    };
    let request = Harness::request(core, Some(&fake_head));
    let error = run(&mut h, &request, &permit).unwrap_err();
    assert_eq!(error.code(), "PCV-020");
}

#[test]
fn recovery_verdicts_distinguish_committed_ack_unknown_and_lost_state() {
    let mut h = Harness::new("recovery");
    let core = backfill("k11");
    let permit = h.permit_for(&core, 1);
    let request = Harness::request(core, None);

    let consumption = run(&mut h, &request, &permit).unwrap();
    let identity = consumption.append_identity();

    let committed = h.ledger.recovery_view(identity);
    assert!(matches!(
        committed,
        PermitRecoveryVerdict::CommittedInModel(_)
    ));
    let ack_lost = h.ledger.ack_lost_view(identity);
    assert!(matches!(
        ack_lost,
        PermitRecoveryVerdict::CommitAckUnknown(_)
    ));
    let unknown = h.ledger.recovery_view("never-issued");
    assert!(matches!(unknown, PermitRecoveryVerdict::OutcomeUnknown(_)));
    let needs_reconcile = h.ledger.ack_lost_view("never-issued");
    assert!(matches!(
        needs_reconcile,
        PermitRecoveryVerdict::RecoveryRequired(_)
    ));
    let volatile = PermitConsumptionLedger::volatile_state_lost("k11");
    assert!(matches!(
        volatile,
        PermitRecoveryVerdict::VolatileStateLost(_)
    ));
    assert_eq!(ack_lost.as_str(), "COMMIT_ACK_UNKNOWN");
}
