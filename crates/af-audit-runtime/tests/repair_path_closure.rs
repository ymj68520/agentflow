//! P26 single transactional repair path tests (INV-P26-02): the legacy
//! flat entry delegates to the shared transactional core, so there is no
//! independent record_use → append write path and no observable
//! consumed-without-commit state.

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::repair::AuditRepairRequest;
use af_audit_runtime::repair_authority::{RepairAuthorityIssuer, execute_repair_authorized};
use af_audit_runtime::repair_transaction::{
    RepairTransactionCoordinator, RepairTransactionIdentity, RepairTransactionLedger,
};
use af_audit_runtime::resolver::{
    AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext,
};
use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-p26", "repair-closure", "retain-standard").unwrap()
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
}

fn snapshot_with(
    evidence: &PrimaryEvidenceRef,
    state: AuthorityObjectState,
    revision: u64,
) -> AuthoritySnapshot {
    let mut snapshot = AuthoritySnapshot::new(revision);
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
        state,
    });
    snapshot
}

fn resolution(revision: u64) -> EvidenceResolutionContext {
    EvidenceResolutionContext {
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        owner_generation: 2,
        required_scope: "scope-backfill".to_string(),
        snapshot_revision: revision,
    }
}

fn request(evidence: &PrimaryEvidenceRef) -> AuditRepairRequest {
    AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: "lost-closure".to_string(),
        evidence_refs: vec![evidence.clone()],
        reason: "projection gap".to_string(),
    }
}

fn issued(
    stream: &AuditStream,
    evidence: &PrimaryEvidenceRef,
    nonce: &str,
) -> af_audit_runtime::repair_authority::ResolvedRepairAuthority {
    let context = af_audit_runtime::repair_authority::RepairOperationContext {
        repair_operation_id: format!("repair-op-{nonce}"),
        target_stream_identity: stream.key().identity_material(),
        security_boundary: "boundary-p26".to_string(),
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        primary_evidence_identity: evidence.identity_reference.clone(),
        evidence_digest_hex: evidence.evidence_digest.as_hex().to_string(),
        authority_source: "test-only-repair-authority-issuer".to_string(),
        authority_revision: 7,
        required_scope: "scope-backfill".to_string(),
        operation_intent_digest_hex: "c".repeat(64),
    };
    let snapshot = snapshot_with(evidence, AuthorityObjectState::Active, 1);
    RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, evidence, &resolution(1))
        .unwrap()
}

/// P27: the flat entry drives the same unified ledger with an explicit
/// transaction identity; a failed check never consumes a proof.
#[test]
fn flat_entry_delegates_to_transactional_core() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let authority = issued(&stream, &evidence, "delegate");
    let snapshot = snapshot_with(&evidence, AuthorityObjectState::Active, 1);
    let mut source = TestAuthoritySourceRegistry::new("repair-path-closure");
    source.publish(snapshot);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-closure-1").unwrap();
    let before = stream.len();
    let mut ledger = RepairTransactionLedger::new(stream);
    let result = execute_repair_authorized(
        &mut ledger,
        &identity,
        None,
        &request(&evidence),
        &authority.proof,
        &source,
        &handle,
        &evidence,
        &resolution(1),
    )
    .unwrap();
    assert!(result.newly_appended);
    let stream = ledger.into_stream();
    assert_eq!(stream.len(), before + 1);
}

/// A head mismatch fails before any proof consumption through the shared
/// core, leaving the observable stream and ledger unchanged.
#[test]
fn failed_flat_entry_leaves_no_consumption_or_append() {
    let mut stream = AuditStream::new(key());
    let evidence = reference("r2");
    // Seed a record so a stale head can be captured.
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
    let authority = issued(&stream, &evidence, "stale");
    let snapshot = snapshot_with(&evidence, AuthorityObjectState::Active, 1);
    let mut source = TestAuthoritySourceRegistry::new("repair-path-stale");
    source.publish(snapshot);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-closure-stale").unwrap();
    let before = stream.len();
    let mut ledger = RepairTransactionLedger::new(stream);
    let error = execute_repair_authorized(
        &mut ledger,
        &identity,
        stale_head.as_ref(),
        &request(&evidence),
        &authority.proof,
        &source,
        &handle,
        &evidence,
        &resolution(1),
    )
    .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("ECV-015"));
    assert_eq!(
        ledger.stream().len(),
        before,
        "no append after a failed prepare"
    );
}

/// The coordinator remains the owning transactional boundary and its
/// recovery view reports volatile loss honestly for an unknown id.
#[test]
fn coordinator_recovery_stays_untrusted_for_unknown_transaction() {
    let stream = AuditStream::new(key());
    let coordinator = RepairTransactionCoordinator::new(stream);
    let identity =
        af_audit_runtime::repair_transaction::RepairTransactionIdentity::create("rtx-unknown")
            .unwrap();
    let view = coordinator.recovery_view(&identity);
    assert!(!view.committed_in_model);
    assert_eq!(
        view.evidence_level,
        af_audit_runtime::transaction::VOLATILE_STATE_LOST
    );
}

/// R-B independent-owner partial commit markers stay explicit, so the
/// single-owner atomicity claim is never overstated.
#[test]
fn rb_partial_commit_markers_are_stable() {
    assert_eq!(
        af_audit_runtime::repair_transaction::repair_partial_commit_markers(),
        [
            "REPAIR_PARTIAL_COMMIT_DETECTED",
            "REPAIR_RECONCILIATION_REQUIRED"
        ]
    );
}
