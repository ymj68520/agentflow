//! P25 transactional repair tests (INV-P25-02): R-A clone-and-swap
//! consistency, idempotent redelivery, conflicting material, ACK-loss
//! recovery and volatile-state honesty.

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::repair::AuditRepairRequest;
use af_audit_runtime::repair_authority::{RepairAuthorityIssuer, RepairOperationContext};
use af_audit_runtime::repair_transaction::{
    RepairConsumptionState, RepairTransactionCoordinator, RepairTransactionExpectedHead,
    RepairTransactionIdentity, RepairTransactionRequest, RepairTransactionStage,
    repair_partial_commit_markers,
};
use af_audit_runtime::resolver::{
    AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext,
};
use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", "repair-tx", "retain-standard").unwrap()
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
}

fn authority(evidence: &PrimaryEvidenceRef) -> (AuthoritySnapshot, EvidenceResolutionContext) {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectReceipt".to_string(),
        identity_reference: evidence.identity_reference.clone(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "test-only-repair-authority-issuer".to_string(),
        revision: 7,
        material_digest_hex: evidence.evidence_digest.as_hex().to_string(),
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-backfill".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    let resolution = EvidenceResolutionContext {
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        owner_generation: 2,
        required_scope: "scope-backfill".to_string(),
        snapshot_revision: 1,
    };
    (snapshot, resolution)
}

fn issued_proof(
    stream: &AuditStream,
    evidence: &PrimaryEvidenceRef,
    nonce: &str,
) -> af_audit_runtime::repair_authority::ResolvedRepairAuthority {
    let context = RepairOperationContext {
        repair_operation_id: format!("repair-op-{nonce}"),
        target_stream_identity: stream.key().identity_material(),
        security_boundary: "boundary-a".to_string(),
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        primary_evidence_identity: evidence.identity_reference.clone(),
        evidence_digest_hex: evidence.evidence_digest.as_hex().to_string(),
        authority_source: "test-only-repair-authority-issuer".to_string(),
        authority_revision: 7,
        required_scope: "scope-backfill".to_string(),
        operation_intent_digest_hex: "b".repeat(64),
    };
    let (snapshot, resolution) = authority(evidence);
    RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, evidence, &resolution)
        .unwrap()
}

fn repair_request(evidence: &PrimaryEvidenceRef, key: &str) -> AuditRepairRequest {
    AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: key.to_string(),
        evidence_refs: vec![evidence.clone()],
        reason: "projection gap".to_string(),
    }
}

/// P27: publishes the fixture snapshot to an identified authority source.
fn source_of(seed: &str, snapshot: AuthoritySnapshot) -> TestAuthoritySourceRegistry {
    let mut source = TestAuthoritySourceRegistry::new(seed);
    source.publish(snapshot);
    source
}

fn tx_request<'a>(
    identity: &'a RepairTransactionIdentity,
    request: &'a AuditRepairRequest,
    proof: &'a af_audit_runtime::repair_authority::RepairAuthorityProof,
    source: &'a TestAuthoritySourceRegistry,
    handle: &'a af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    reference: &'a PrimaryEvidenceRef,
    resolution: &'a EvidenceResolutionContext,
) -> RepairTransactionRequest<'a> {
    RepairTransactionRequest {
        identity,
        request,
        proof,
        source,
        handle,
        reference,
        resolution,
        expected_head: RepairTransactionExpectedHead { head: None },
    }
}

#[test]
fn happy_path_commits_consumption_and_append_together() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let issued = issued_proof(&stream, &evidence, "happy");
    let (snapshot, resolution) = authority(&evidence);
    let source = source_of("repair-tx-happy", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let request = repair_request(&evidence, "lost-tx-1");
    let identity = RepairTransactionIdentity::create("rtx-1").unwrap();
    let mut coordinator = RepairTransactionCoordinator::new(stream);
    let result = coordinator
        .commit(&tx_request(
            &identity,
            &request,
            &issued.proof,
            &source,
            &handle,
            &evidence,
            &resolution,
        ))
        .unwrap();
    assert_eq!(
        result.stage,
        RepairTransactionStage::RepairTerminalConfirmed
    );
    assert!(result.newly_appended);
    assert_eq!(coordinator.committed_count(), 1);
    assert_eq!(coordinator.stream().len(), 1);
    let view = coordinator.recovery_view(&identity);
    assert!(view.committed_in_model);
    assert_eq!(
        view.consumption,
        RepairConsumptionState::ConsumedAndCommitted
    );
}

#[test]
fn failed_commit_leaves_no_observable_consumption() {
    let mut stream = AuditStream::new(key());
    let evidence = reference("r2");
    // Seed a record so a stale head can be constructed.
    stream
        .append(
            None,
            "w",
            AuditRecordCore {
                record_type: "SEED".to_string(),
                primary_evidence_refs: vec![reference("r0")],
                narrative_category: "n".to_string(),
                idempotency_key: "seed".to_string(),
            },
        )
        .unwrap();
    let issued = issued_proof(&stream, &evidence, "stale");
    let (snapshot, resolution) = authority(&evidence);
    let source = source_of("repair-tx-stale", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let stale_head = stream.head();
    // Move the head, making the captured expectation stale.
    stream
        .append(
            stream.head().as_ref(),
            "w",
            AuditRecordCore {
                record_type: "OTHER".to_string(),
                primary_evidence_refs: vec![reference("r9")],
                narrative_category: "n".to_string(),
                idempotency_key: "other".to_string(),
            },
        )
        .unwrap();
    let request = repair_request(&evidence, "lost-stale");
    let identity = RepairTransactionIdentity::create("rtx-stale").unwrap();
    let mut coordinator = RepairTransactionCoordinator::new(stream);
    let mut tx = tx_request(
        &identity,
        &request,
        &issued.proof,
        &source,
        &handle,
        &evidence,
        &resolution,
    );
    tx.expected_head = RepairTransactionExpectedHead { head: stale_head };
    let before = coordinator.stream().len();
    let error = coordinator.commit(&tx).unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    // No consumption, no append: the half-transaction is unobservable.
    assert_eq!(coordinator.committed_count(), 0);
    assert_eq!(coordinator.stream().len(), before);
    let view = coordinator.recovery_view(&identity);
    assert!(!view.committed_in_model);
    assert_eq!(view.consumption, RepairConsumptionState::None);
}

#[test]
fn redelivery_is_idempotent_and_conflict_is_rejected() {
    let stream = AuditStream::new(key());
    let evidence = reference("r3");
    let issued = issued_proof(&stream, &evidence, "idem");
    let (snapshot, resolution) = authority(&evidence);
    let source = source_of("repair-tx-idem", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let request = repair_request(&evidence, "lost-idem");
    let identity = RepairTransactionIdentity::create("rtx-idem").unwrap();
    let mut coordinator = RepairTransactionCoordinator::new(stream);
    let first = coordinator
        .commit(&tx_request(
            &identity,
            &request,
            &issued.proof,
            &source,
            &handle,
            &evidence,
            &resolution,
        ))
        .unwrap();
    assert!(first.newly_appended);
    let second = coordinator
        .commit(&tx_request(
            &identity,
            &request,
            &issued.proof,
            &source,
            &handle,
            &evidence,
            &resolution,
        ))
        .unwrap();
    assert!(!second.newly_appended, "redelivery appends nothing");
    assert_eq!(coordinator.stream().len(), 1);

    // Same identity, different backfill material: conflict (P27 TBV-014).
    let conflicting = repair_request(&evidence, "different-lost-key");
    let error = coordinator
        .commit(&tx_request(
            &identity,
            &conflicting,
            &issued.proof,
            &source,
            &handle,
            &evidence,
            &resolution,
        ))
        .unwrap_err();
    assert!(error.to_string().contains("TBV-014"));
    assert_eq!(coordinator.stream().len(), 1);
}

#[test]
fn cross_stream_prepare_is_rejected_with_zero_append() {
    let target = AuditStream::new(key());
    let other = AuditStream::new(
        AuditStreamKey::new("boundary-other", "repair-tx", "retain-standard").unwrap(),
    );
    let evidence = reference("r4");
    let issued = issued_proof(&other, &evidence, "cross");
    let (snapshot, resolution) = authority(&evidence);
    let source = source_of("repair-tx-cross", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let request = repair_request(&evidence, "lost-cross");
    let identity = RepairTransactionIdentity::create("rtx-cross").unwrap();
    let mut coordinator = RepairTransactionCoordinator::new(target);
    let before = coordinator.stream().len();
    let error = coordinator
        .commit(&tx_request(
            &identity,
            &request,
            &issued.proof,
            &source,
            &handle,
            &evidence,
            &resolution,
        ))
        .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("SAV-012"));
    assert_eq!(coordinator.stream().len(), before);
}

#[test]
fn volatile_loss_is_honest_in_recovery() {
    let stream = AuditStream::new(key());
    let coordinator = RepairTransactionCoordinator::new(stream);
    let identity = RepairTransactionIdentity::create("rtx-never").unwrap();
    let view = coordinator.recovery_view(&identity);
    assert!(!view.committed_in_model);
    assert_eq!(
        view.evidence_level,
        af_audit_runtime::transaction::VOLATILE_STATE_LOST
    );
    assert_eq!(view.stage, None);
}

#[test]
fn five_stage_tokens_and_rb_markers_are_stable() {
    assert_eq!(RepairTransactionStage::Checked.as_str(), "CHECKED");
    assert_eq!(
        RepairTransactionStage::ConsumptionReserved.as_str(),
        "CONSUMPTION_RESERVED"
    );
    assert_eq!(
        RepairTransactionStage::AppendAttempted.as_str(),
        "APPEND_ATTEMPTED"
    );
    assert_eq!(
        RepairTransactionStage::AppendCommittedInModel.as_str(),
        "APPEND_COMMITTED_IN_MODEL"
    );
    assert_eq!(
        RepairTransactionStage::RepairTerminalConfirmed.as_str(),
        "REPAIR_TERMINAL_CONFIRMED"
    );
    assert_eq!(
        repair_partial_commit_markers(),
        [
            "REPAIR_PARTIAL_COMMIT_DETECTED",
            "REPAIR_RECONCILIATION_REQUIRED"
        ]
    );
}
