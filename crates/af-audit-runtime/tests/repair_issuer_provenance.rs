//! P24 repair-issuer provenance tests (INV-P24-02).
//!
//! A structurally complete, caller-supplied repair context can no longer
//! mint a proof: every proof is resolver-backed and revalidated against the
//! current snapshot before an append. Every rejection path leaves the
//! stream length unchanged (new audit record count = 0).

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::repair::AuditRepairRequest;
use af_audit_runtime::repair_authority::{
    RepairAuthorityIssuer, RepairProofUseRegistry, build_repair_context, execute_repair_authorized,
};
use af_audit_runtime::repair_transaction::{RepairTransactionIdentity, RepairTransactionLedger};
use af_audit_runtime::resolver::{
    AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext,
};
use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", "repair", "retain-standard").unwrap()
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
}

fn object_for(
    evidence: &PrimaryEvidenceRef,
    state: AuthorityObjectState,
    authority_source: &str,
) -> AuthorityObject {
    AuthorityObject {
        evidence_kind: "EffectReceipt".to_string(),
        identity_reference: evidence.identity_reference.clone(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: authority_source.to_string(),
        revision: 7,
        material_digest_hex: evidence.evidence_digest.as_hex().to_string(),
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-backfill".to_string(),
        producer: "runtime".to_string(),
        state,
    }
}

fn snapshot_with(
    evidence: &PrimaryEvidenceRef,
    state: AuthorityObjectState,
    authority_source: &str,
    revision: u64,
) -> AuthoritySnapshot {
    let mut snapshot = AuthoritySnapshot::new(revision);
    snapshot.register(object_for(evidence, state, authority_source));
    snapshot
}

fn resolution(snapshot_revision: u64) -> EvidenceResolutionContext {
    EvidenceResolutionContext {
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        owner_generation: 2,
        required_scope: "scope-backfill".to_string(),
        snapshot_revision,
    }
}

fn request(evidence: &PrimaryEvidenceRef) -> AuditRepairRequest {
    AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: "lost-p24".to_string(),
        evidence_refs: vec![evidence.clone()],
        reason: "projection gap".to_string(),
    }
}

/// P27: publishes the fixture snapshot to a TEST_ONLY authority source.
fn source_for(seed: &str, snapshot: AuthoritySnapshot) -> TestAuthoritySourceRegistry {
    let mut source = TestAuthoritySourceRegistry::new(seed);
    source.publish(snapshot);
    source
}

fn issued_authority(
    stream: &AuditStream,
    evidence: &PrimaryEvidenceRef,
    nonce: &str,
) -> af_audit_runtime::repair_authority::ResolvedRepairAuthority {
    let context = build_repair_context(
        stream,
        "run-repair",
        1,
        evidence,
        7,
        "scope-backfill",
        nonce,
    );
    let snapshot = snapshot_with(
        evidence,
        AuthorityObjectState::Active,
        "test-only-repair-authority-issuer",
        1,
    );
    RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, evidence, &resolution(1))
        .unwrap()
}

#[test]
fn self_supplied_context_can_no_longer_mint_a_proof() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let context = build_repair_context(
        &stream,
        "run-repair",
        1,
        &evidence,
        7,
        "scope-backfill",
        "self",
    );
    let error = RepairAuthorityIssuer::new()
        .issue_proof(context)
        .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("AEV-008"));
}

#[test]
fn missing_authoritative_object_is_rejected() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let context = build_repair_context(
        &stream,
        "run-repair",
        1,
        &evidence,
        7,
        "scope-backfill",
        "missing",
    );
    let empty = AuthoritySnapshot::new(1);
    let error = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &empty, &evidence, &resolution(1))
        .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("AEV-009"));
}

#[test]
fn revoked_evidence_cannot_authorize_repair() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let context = build_repair_context(
        &stream,
        "run-repair",
        1,
        &evidence,
        7,
        "scope-backfill",
        "revoked",
    );
    let snapshot = snapshot_with(
        &evidence,
        AuthorityObjectState::Revoked,
        "test-only-repair-authority-issuer",
        1,
    );
    let error = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, &evidence, &resolution(1))
        .unwrap_err();
    assert!(error.to_string().contains("AEV-009"));
}

#[test]
fn digest_and_identity_mismatch_is_rejected_at_issuance() {
    let stream = AuditStream::new(key());
    let registered = reference("r1");
    let presented = reference("r2");
    let context = build_repair_context(
        &stream,
        "run-repair",
        1,
        &presented,
        7,
        "scope-backfill",
        "digest",
    );
    let snapshot = snapshot_with(
        &registered,
        AuthorityObjectState::Active,
        "test-only-repair-authority-issuer",
        1,
    );
    // The snapshot cannot resolve the presented reference at all.
    let error = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, &presented, &resolution(1))
        .unwrap_err();
    assert!(error.to_string().contains("AEV-009"));
}

#[test]
fn authority_source_mismatch_is_rejected() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let context = build_repair_context(
        &stream,
        "run-repair",
        1,
        &evidence,
        7,
        "scope-backfill",
        "source",
    );
    let snapshot = snapshot_with(
        &evidence,
        AuthorityObjectState::Active,
        "other-authority-source",
        1,
    );
    let error = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, &evidence, &resolution(1))
        .unwrap_err();
    assert_eq!(error.code(), "SAV-012");
    assert!(error.to_string().contains("AEV-003"));
}

#[test]
fn run_epoch_and_scope_mismatches_are_rejected() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let snapshot = snapshot_with(
        &evidence,
        AuthorityObjectState::Active,
        "test-only-repair-authority-issuer",
        1,
    );
    // The resolution matches the registered object; the *context* diverges,
    // so the resolver passes and the explicit context binding rejects SAV-012.
    for (run, epoch, scope) in [
        ("run-other", 1, "scope-backfill"),
        ("run-repair", 2, "scope-backfill"),
        ("run-repair", 1, "scope-other"),
    ] {
        let context = build_repair_context(&stream, run, epoch, &evidence, 7, scope, "ctx");
        let error = RepairAuthorityIssuer::new()
            .issue_proof_resolved(context, &snapshot, &evidence, &resolution(1))
            .unwrap_err();
        assert_eq!(error.code(), "SAV-012");
    }
    // A mismatched *resolution* is caught earlier, inside the resolver
    // itself (not authority-sufficient -> AEV-009).
    let context = build_repair_context(
        &stream,
        "run-repair",
        1,
        &evidence,
        7,
        "scope-backfill",
        "ctx2",
    );
    let bad_resolution = EvidenceResolutionContext {
        run_id: "run-other".to_string(),
        execution_epoch: 1,
        owner_generation: 2,
        required_scope: "scope-backfill".to_string(),
        snapshot_revision: 1,
    };
    let error = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, &evidence, &bad_resolution)
        .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("AEV-009"));
}

#[test]
fn stale_authority_revision_is_rejected_at_issuance() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let context = build_repair_context(
        &stream,
        "run-repair",
        1,
        &evidence,
        6,
        "scope-backfill",
        "rev",
    );
    let snapshot = snapshot_with(
        &evidence,
        AuthorityObjectState::Active,
        "test-only-repair-authority-issuer",
        1,
    );
    let error = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, &evidence, &resolution(1))
        .unwrap_err();
    assert_eq!(error.code(), "SAV-013");
}

#[test]
fn cross_stream_execution_is_rejected_with_zero_append() {
    let stream = AuditStream::new(key());
    let other = AuditStream::new(
        AuditStreamKey::new("boundary-other", "repair", "retain-standard").unwrap(),
    );
    let evidence = reference("r1");
    let context = build_repair_context(
        &other,
        "run-repair",
        1,
        &evidence,
        7,
        "scope-backfill",
        "cross",
    );
    let snapshot = snapshot_with(
        &evidence,
        AuthorityObjectState::Active,
        "test-only-repair-authority-issuer",
        1,
    );
    let authority = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, &evidence, &resolution(1))
        .unwrap();
    let source = source_for("issuer-cross", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-issuer-cross").unwrap();
    let before = stream.len();
    let mut ledger = RepairTransactionLedger::new(stream);
    let error = execute_repair_authorized(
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
    .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("SAV-012"));
    assert_eq!(
        ledger.stream().len(),
        before,
        "no record appended on rejection"
    );
}

#[test]
fn proof_is_single_use_across_operations() {
    let mut stream = AuditStream::new(key());
    let evidence = reference("r1");
    let authority = issued_authority(&stream, &evidence, "single-use");
    let mut proof_registry = RepairProofUseRegistry::new();
    proof_registry
        .record_use(&authority.proof, "repair-op-single-use")
        .unwrap();
    let error = proof_registry
        .record_use(&authority.proof, "repair-op-other")
        .unwrap_err();
    assert_eq!(error.code(), "SAV-011");
    // Re-presenting for the same operation stays idempotent.
    proof_registry
        .record_use(&authority.proof, "repair-op-single-use")
        .unwrap();
    let _ = &mut stream;
}

#[test]
fn head_change_after_issuance_blocks_execution_with_zero_append() {
    let mut stream = AuditStream::new(key());
    let evidence = reference("r1");
    // Seed the stream so the captured head is a real chain head.
    stream
        .append(
            None,
            "w",
            AuditRecordCore {
                record_type: "SEED".to_string(),
                primary_evidence_refs: vec![reference("r0")],
                narrative_category: "n".to_string(),
                idempotency_key: "seed-key".to_string(),
            },
        )
        .unwrap();
    let authority = issued_authority(&stream, &evidence, "head");
    let old_head = stream.head();
    // Another append moves the head before the repair executes.
    stream
        .append(
            stream.head().as_ref(),
            "w",
            AuditRecordCore {
                record_type: "OTHER".to_string(),
                primary_evidence_refs: vec![reference("r9")],
                narrative_category: "n".to_string(),
                idempotency_key: "other-key".to_string(),
            },
        )
        .unwrap();
    let snapshot = snapshot_with(
        &evidence,
        AuthorityObjectState::Active,
        "test-only-repair-authority-issuer",
        1,
    );
    let source = source_for("issuer-head", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-issuer-head").unwrap();
    let before = stream.len();
    let mut ledger = RepairTransactionLedger::new(stream);
    let error = execute_repair_authorized(
        &mut ledger,
        &identity,
        old_head.as_ref(),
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
    assert_eq!(ledger.stream().len(), before);
}

#[test]
fn revocation_between_issuance_and_execution_blocks_the_append() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let authority = issued_authority(&stream, &evidence, "revoke-late");
    let revoked = snapshot_with(
        &evidence,
        AuthorityObjectState::Revoked,
        "test-only-repair-authority-issuer",
        2,
    );
    let source = source_for("issuer-revoked", revoked);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-issuer-revoked").unwrap();
    let before = stream.len();
    let mut ledger = RepairTransactionLedger::new(stream);
    let error = execute_repair_authorized(
        &mut ledger,
        &identity,
        None,
        &request(&evidence),
        &authority.proof,
        &source,
        &handle,
        &evidence,
        &resolution(2),
    )
    .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("ECV-015"));
    assert_eq!(ledger.stream().len(), before);
}

#[test]
fn successful_authorised_repair_appends_once_and_is_idempotent() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let authority = issued_authority(&stream, &evidence, "happy");
    let snapshot = snapshot_with(
        &evidence,
        AuthorityObjectState::Active,
        "test-only-repair-authority-issuer",
        1,
    );
    let source = source_for("issuer-happy", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-issuer-happy").unwrap();
    let mut ledger = RepairTransactionLedger::new(stream);
    let first = execute_repair_authorized(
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
    assert!(first.newly_appended);
    assert_eq!(ledger.stream().len(), 1);
    let head = ledger.stream().head();
    let second = execute_repair_authorized(
        &mut ledger,
        &identity,
        head.as_ref(),
        &request(&evidence),
        &authority.proof,
        &source,
        &handle,
        &evidence,
        &resolution(1),
    )
    .unwrap();
    assert!(!second.newly_appended, "backfill stays idempotent");
    assert_eq!(ledger.stream().len(), 1);
    let stream = ledger.into_stream();
    stream.verify_chain().unwrap();
}

#[test]
fn issuance_stage_is_operation_authorized_only_at_the_end() {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::repair_authority::RepairIssuanceStage;
    assert_eq!(
        RepairIssuanceStage::from_resolution_level(
            EvidenceResolutionLevel::AuthorityAndContextVerified
        ),
        RepairIssuanceStage::AuthorityContextVerified
    );
    assert_eq!(
        RepairIssuanceStage::RepairOperationAuthorized.as_str(),
        "REPAIR_OPERATION_AUTHORIZED"
    );
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let authority = issued_authority(&stream, &evidence, "stage");
    assert_eq!(
        authority.stage,
        RepairIssuanceStage::RepairOperationAuthorized
    );
}
