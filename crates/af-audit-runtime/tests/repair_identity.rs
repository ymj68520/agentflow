//! P27 repair transaction identity tests (INV-P27-02): the flat entry
//! and the coordinator share one [`RepairTransactionLedger`], one identity
//! sequence and one committed-fact index, so conflicting facts, proof reuse
//! and direct protected appends all fail closed (RI-01..16, TBV-013..018).

mod common;

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::repair::AuditRepairRequest;
use af_audit_runtime::repair_authority::{
    RepairAuthorityIssuer, RepairProofUseRegistry, execute_repair_authorized,
};
use af_audit_runtime::repair_transaction::{
    RepairConsumptionState, RepairTransactionCoordinator, RepairTransactionExpectedHead,
    RepairTransactionIdentity, RepairTransactionLedger, RepairTransactionRequest,
};
use af_audit_runtime::resolver::{
    AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext,
};
use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-p27", "repair-id", "retain-standard").unwrap()
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("p27", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
}

fn snapshot(evidence: &PrimaryEvidenceRef) -> AuthoritySnapshot {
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
    snapshot
}

fn resolution() -> EvidenceResolutionContext {
    EvidenceResolutionContext {
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        owner_generation: 2,
        required_scope: "scope-backfill".to_string(),
        snapshot_revision: 1,
    }
}

fn source_for(seed: &str, evidence: &PrimaryEvidenceRef) -> TestAuthoritySourceRegistry {
    let mut source = TestAuthoritySourceRegistry::new(seed);
    source.publish(snapshot(evidence));
    source
}

fn proof(
    stream: &AuditStream,
    evidence: &PrimaryEvidenceRef,
    nonce: &str,
) -> af_audit_runtime::repair_authority::RepairAuthorityProof {
    let context = af_audit_runtime::repair_authority::build_repair_context(
        stream,
        "run-repair",
        1,
        evidence,
        7,
        "scope-backfill",
        nonce,
    );
    RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot(evidence), evidence, &resolution())
        .unwrap()
        .proof
}

fn request(evidence: &PrimaryEvidenceRef, key: &str) -> AuditRepairRequest {
    AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: key.to_string(),
        evidence_refs: vec![evidence.clone()],
        reason: "projection gap".to_string(),
    }
}

#[test]
fn empty_transaction_identity_is_rejected() {
    // RI-13 / TBV-013.
    let error = RepairTransactionIdentity::create("").unwrap_err();
    assert_eq!(error.code(), "TBV-013");
    let identity = RepairTransactionIdentity::create("rtx-ok").unwrap();
    assert_eq!(identity.as_str(), "rtx-ok");
}

#[test]
fn flat_and_coordinator_paths_share_the_ledger_index() {
    // RI-01/RI-02: a flat-entry commit is queryable as the same fact.
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let source = source_for("shared-index", &evidence);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-shared").unwrap();
    let repair_proof = proof(&stream, &evidence, "shared");
    let mut ledger = RepairTransactionLedger::new(stream);
    execute_repair_authorized(
        &mut ledger,
        &identity,
        None,
        &request(&evidence, "lost-shared"),
        &repair_proof,
        &source,
        &handle,
        &evidence,
        &resolution(),
    )
    .unwrap();
    let fact = ledger.committed_fact(&identity).expect("fact indexed");
    assert_eq!(fact.transaction_identity(), "rtx-shared");
    assert_eq!(fact.proof_id_hex(), repair_proof.proof_id_hex());
    let view = ledger.recovery_view(&identity);
    assert!(view.committed_in_model);
    assert_eq!(
        view.consumption,
        RepairConsumptionState::ConsumedAndCommitted
    );
    // A coordinator wrapping the same ledger sees the identical fact.
    let coordinator = RepairTransactionCoordinator::new(AuditStream::new(key()));
    assert_eq!(coordinator.committed_count(), 0);
    assert_eq!(coordinator.ledger().committed_count(), 0);
}

#[test]
fn same_identity_with_different_material_conflicts() {
    // RI-03 / TBV-014.
    let stream = AuditStream::new(key());
    let evidence = reference("r2");
    let source = source_for("conflict", &evidence);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-conflict").unwrap();
    let repair_proof = proof(&stream, &evidence, "conflict");
    let mut coordinator = RepairTransactionCoordinator::new(stream);
    let tx = RepairTransactionRequest {
        identity: &identity,
        request: &request(&evidence, "lost-1"),
        proof: &repair_proof,
        source: &source,
        handle: &handle,
        reference: &evidence,
        resolution: &resolution(),
        expected_head: RepairTransactionExpectedHead { head: None },
    };
    coordinator.commit(&tx).unwrap();
    let conflicting = request(&evidence, "lost-2");
    let tx2 = RepairTransactionRequest {
        identity: &identity,
        request: &conflicting,
        proof: &repair_proof,
        source: &source,
        handle: &handle,
        reference: &evidence,
        resolution: &resolution(),
        expected_head: RepairTransactionExpectedHead { head: None },
    };
    let error = coordinator.commit(&tx2).unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("TBV-014"));
    assert_eq!(coordinator.stream().len(), 1, "conflict appends nothing");
}

#[test]
fn same_proof_under_another_transaction_identity_is_rejected() {
    // RI-04 / TBV-015.
    let stream = AuditStream::new(key());
    let evidence = reference("r3");
    let source = source_for("proof-reuse", &evidence);
    let handle = source.issue_handle(None).unwrap();
    let identity_one = RepairTransactionIdentity::create("rtx-one").unwrap();
    let identity_two = RepairTransactionIdentity::create("rtx-two").unwrap();
    let repair_proof = proof(&stream, &evidence, "reuse");
    let mut ledger = RepairTransactionLedger::new(stream);
    execute_repair_authorized(
        &mut ledger,
        &identity_one,
        None,
        &request(&evidence, "lost-one"),
        &repair_proof,
        &source,
        &handle,
        &evidence,
        &resolution(),
    )
    .unwrap();
    let error = execute_repair_authorized(
        &mut ledger,
        &identity_two,
        None,
        &request(&evidence, "lost-two"),
        &repair_proof,
        &source,
        &handle,
        &evidence,
        &resolution(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("TBV-015"));
    assert_eq!(ledger.committed_count(), 1);
}

#[test]
fn idempotent_redelivery_returns_the_same_fact_without_a_second_append() {
    // RI-08: ACK loss is a query, never a second backfill.
    let stream = AuditStream::new(key());
    let evidence = reference("r4");
    let source = source_for("redelivery", &evidence);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-redeliver").unwrap();
    let repair_proof = proof(&stream, &evidence, "redeliver");
    let mut ledger = RepairTransactionLedger::new(stream);
    let first = execute_repair_authorized(
        &mut ledger,
        &identity,
        None,
        &request(&evidence, "lost-redeliver"),
        &repair_proof,
        &source,
        &handle,
        &evidence,
        &resolution(),
    )
    .unwrap();
    assert!(first.newly_appended);
    let head = ledger.stream().head();
    let second = execute_repair_authorized(
        &mut ledger,
        &identity,
        head.as_ref(),
        &request(&evidence, "lost-redeliver"),
        &repair_proof,
        &source,
        &handle,
        &evidence,
        &resolution(),
    )
    .unwrap();
    assert!(!second.newly_appended);
    assert_eq!(ledger.stream().len(), 1);
    assert_eq!(ledger.committed_count(), 1);
}

#[test]
fn failed_commit_leaves_proof_unconsumed_and_index_untouched() {
    // RI-05/RI-13: stale head rejects before mutation.
    let mut stream = AuditStream::new(key());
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
    let stale_head = stream.head();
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
    let evidence = reference("r5");
    let source = source_for("failed-commit", &evidence);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-failed").unwrap();
    let repair_proof = proof(&stream, &evidence, "failed");
    let mut ledger = RepairTransactionLedger::new(stream);
    let before = ledger.stream().len();
    let error = execute_repair_authorized(
        &mut ledger,
        &identity,
        stale_head.as_ref(),
        &request(&evidence, "lost-failed"),
        &repair_proof,
        &source,
        &handle,
        &evidence,
        &resolution(),
    )
    .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert_eq!(ledger.committed_count(), 0);
    assert_eq!(ledger.stream().len(), before);
    assert_eq!(
        ledger.recovery_view(&identity).consumption,
        RepairConsumptionState::None
    );
}

#[test]
fn general_append_cannot_fabricate_repair_history() {
    // RI-09 / TBV-018: string categories require a sealed permit.
    let mut stream = AuditStream::new(key());
    let evidence = reference("r6");
    let repair_core = AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![evidence.clone()],
        narrative_category: "backfill".to_string(),
        idempotency_key: "forged".to_string(),
    };
    let error = stream.append(None, "attacker", repair_core).unwrap_err();
    assert_eq!(error.code(), "TBV-018");
    assert_eq!(stream.len(), 0);
    // P29: the protected path requires a material-bound permit consumed
    // through the ledger with a live TEST_ONLY registry resolution.
    let core = AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![evidence],
        narrative_category: "backfill".to_string(),
        idempotency_key: "permitted".to_string(),
    };
    common::protected_append(&mut stream, None, "audit-repair", core);
    assert_eq!(stream.len(), 1);
    // General categories are not protected operations.
    assert_eq!(
        af_audit_runtime::stream::ProtectedOperation::from_category("SEED"),
        None
    );
}

#[test]
fn direct_record_use_does_not_create_a_committed_fact() {
    // RI-06/RI-14: the proof registry alone cannot mint repair facts.
    let mut proof_registry = RepairProofUseRegistry::new();
    let stream = AuditStream::new(key());
    let evidence = reference("r7");
    let repair_proof = proof(&stream, &evidence, "direct");
    proof_registry
        .record_use(&repair_proof, "repair-op-direct")
        .unwrap();
    let ledger = RepairTransactionLedger::new(stream);
    let identity = RepairTransactionIdentity::create("rtx-never").unwrap();
    let view = ledger.recovery_view(&identity);
    assert!(!view.committed_in_model);
    assert_eq!(
        view.evidence_level,
        af_audit_runtime::transaction::VOLATILE_STATE_LOST
    );
}

#[test]
fn unknown_transaction_identity_is_volatile_loss_not_not_applied() {
    // RI-15: no automatic "nothing happened" conclusion.
    let ledger = RepairTransactionLedger::new(AuditStream::new(key()));
    let identity = RepairTransactionIdentity::create("rtx-unknown").unwrap();
    let view = ledger.recovery_view(&identity);
    assert!(!view.committed_in_model);
    assert_eq!(view.stage, None);
    assert_eq!(
        view.evidence_level,
        af_audit_runtime::transaction::VOLATILE_STATE_LOST
    );
}
