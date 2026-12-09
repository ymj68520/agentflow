//! Repair/backfill, corrections, legal hold and index rebuild
//! (P18 task §10-12, checklist E, items 37-45).

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::hardening::EvidenceResolutionLevel;
use af_audit_runtime::projection::AuditProjection;
use af_audit_runtime::repair::{
    AuditCorrectionRecordCandidate, AuditRepairRequest, CorrectionRelationship,
    HoldAuthorityCredential, LegalHoldAuthorityCandidate, LegalHoldAuthorityResolver,
    RetentionClassCandidate, RetentionDecisionCandidate, append_correction, execute_repair,
    plan_repair,
};
use af_audit_runtime::repair_authority::{
    RepairAuthorityIssuer, build_repair_context, execute_repair_authorized,
};
use af_audit_runtime::repair_transaction::{RepairTransactionIdentity, RepairTransactionLedger};
use af_audit_runtime::resolver::{
    AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceAuthorityVerdict,
    EvidenceResolutionContext,
};
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", "repair", "retain-standard").unwrap()
}

fn reference(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
}

/// P24: trusted snapshot and resolution context backing the resolver-based
/// repair issuer. The registered object matches the fixture reference and
/// the run/epoch/scope of `build_repair_context`.
fn repair_authority(
    evidence: &PrimaryEvidenceRef,
) -> (AuthoritySnapshot, EvidenceResolutionContext) {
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

/// P27: publishes a fixture snapshot to an identified authority source.
fn source_for(seed: &str, snapshot: AuthoritySnapshot) -> TestAuthoritySourceRegistry {
    let mut source = TestAuthoritySourceRegistry::new(seed);
    source.publish(snapshot);
    source
}

fn resolved_verdict() -> EvidenceAuthorityVerdict {
    EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::AuthorityAndContextVerified,
        error_code: None,
        reason: "test authority".to_string(),
        resolved_identity: Some("resolved".to_string()),
    }
}

fn hold_credential(operation: &str) -> HoldAuthorityCredential {
    HoldAuthorityCredential {
        authority_id: "authority-1".to_string(),
        security_boundary: "boundary-a".to_string(),
        retention_scope: "retain-standard".to_string(),
        target_stream_category: "repair".to_string(),
        operation: operation.to_string(),
        revision: 1,
        hold_state: "ACTIVE".to_string(),
    }
}

#[test]
fn repair_without_primary_evidence_is_blocked() {
    let request = AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: "lost-1".to_string(),
        evidence_refs: vec![],
        reason: "projection gap".to_string(),
    };
    let error = plan_repair(&request).unwrap_err();
    assert_eq!(error.code(), "AUV-013");
}

#[test]
fn backfill_is_append_only_and_idempotent() {
    let stream = AuditStream::new(key());
    let evidence = reference("r1");
    let request = AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: "lost-1".to_string(),
        evidence_refs: vec![evidence.clone()],
        reason: "projection gap after recorder outage".to_string(),
    };
    let plan = plan_repair(&request).unwrap();
    // P23/P24: an operation-scoped, resolver-backed repair proof is mandatory.
    let context = build_repair_context(
        &stream,
        "run-repair",
        1,
        &evidence,
        7,
        "scope-backfill",
        "op-1",
    );
    let (snapshot, resolution) = repair_authority(&evidence);
    let authority = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, &evidence, &resolution)
        .unwrap();
    // P27: one ledger, one transaction identity across both deliveries.
    let source = source_for("retention-backfill", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-retention-1").unwrap();
    let mut ledger = RepairTransactionLedger::new(stream);
    let first = execute_repair_authorized(
        &mut ledger,
        &identity,
        None,
        &request,
        &authority.proof,
        &source,
        &handle,
        &evidence,
        &resolution,
    )
    .unwrap();
    assert!(first.newly_appended);
    assert_eq!(first.seq, AuditSeq(1));

    let head = ledger.stream().head();
    let second = execute_repair_authorized(
        &mut ledger,
        &identity,
        head.as_ref(),
        &request,
        &authority.proof,
        &source,
        &handle,
        &evidence,
        &resolution,
    )
    .unwrap();
    assert!(!second.newly_appended, "repeated backfill is idempotent");
    assert_eq!(second.seq, AuditSeq(1));
    assert_eq!(ledger.stream().len(), 1);
    let _ = plan;
    let stream = ledger.into_stream();
    stream.verify_chain().unwrap();
}

#[test]
fn legacy_repair_entry_is_closed_without_operation_proof() {
    let mut stream = AuditStream::new(key());
    let request = AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: "lost-legacy".to_string(),
        evidence_refs: vec![reference("r1")],
        reason: "x".to_string(),
    };
    let verdict = resolved_verdict();
    // Even a resolved generic verdict cannot authorize a repair (SAV-010).
    let error = execute_repair(&mut stream, None, &request, &verdict).unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert_eq!(stream.len(), 0, "no backfill was appended");
}

#[test]
fn repair_proof_for_another_stream_is_rejected() {
    let stream = AuditStream::new(key());
    let other = AuditStream::new(
        AuditStreamKey::new("boundary-other", "repair", "retain-standard").unwrap(),
    );
    let evidence = reference("r1");
    let request = AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: "lost-cross".to_string(),
        evidence_refs: vec![evidence.clone()],
        reason: "x".to_string(),
    };
    // Proof is issued against a different target stream.
    let context = build_repair_context(
        &other,
        "run-repair",
        1,
        &evidence,
        7,
        "scope-backfill",
        "op-cross",
    );
    let (snapshot, resolution) = repair_authority(&evidence);
    let authority = RepairAuthorityIssuer::new()
        .issue_proof_resolved(context, &snapshot, &evidence, &resolution)
        .unwrap();
    let source = source_for("retention-cross", snapshot);
    let handle = source.issue_handle(None).unwrap();
    let identity = RepairTransactionIdentity::create("rtx-retention-cross").unwrap();
    let mut ledger = RepairTransactionLedger::new(stream);
    let error = execute_repair_authorized(
        &mut ledger,
        &identity,
        None,
        &request,
        &authority.proof,
        &source,
        &handle,
        &evidence,
        &resolution,
    )
    .unwrap_err();
    assert_eq!(error.code(), "SAV-010");
    assert!(error.to_string().contains("SAV-012"));
    assert_eq!(
        ledger.stream().len(),
        0,
        "cross-stream rejection appends nothing"
    );
}

#[test]
fn corrections_append_and_never_overwrite_history() {
    use af_audit_runtime::consumption::PermitConsumptionLedger;
    use af_audit_runtime::repair::{append_correction_authorized, issue_correction_authority};
    let mut stream = AuditStream::new(key());
    // Seed a normal projection record.
    let core = af_audit_runtime::stream::AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        primary_evidence_refs: vec![reference("r1")],
        narrative_category: "grant".to_string(),
        idempotency_key: "k1".to_string(),
    };
    stream.append(None, "w", core).unwrap();
    let original_digest = stream.records()[0].digest.clone();

    let new_evidence = reference("r2");
    let correction = AuditCorrectionRecordCandidate {
        referenced_seq: AuditSeq(1),
        correction_reason: "narrative metadata correction".to_string(),
        authorized_context: "authorized:compliance-officer".to_string(),
        new_evidence_ref: new_evidence.clone(),
        relationship: CorrectionRelationship::Amends,
    };
    // P22: structured authority is mandatory. P32: commit via the aggregate.
    let authority = issue_correction_authority(&stream, AuditSeq(1), &new_evidence, 7).unwrap();
    let head = stream.head();
    let mut correction_state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream.clone(),
        PermitConsumptionLedger::new(),
    );
    let correction_seq = append_correction_authorized(
        &mut correction_state,
        head.as_ref(),
        &correction,
        &authority,
    )
    .unwrap();
    assert_eq!(correction_seq, AuditSeq(2));
    let (committed, _correction_ledger) = correction_state.into_parts();
    stream = committed;
    // The original record is untouched.
    assert_eq!(stream.records()[0].digest, original_digest);
    assert_eq!(stream.records()[1].core.record_type, "AUDIT_CORRECTION");

    // P22 legacy closure: the free-form string entry always fails (CPC-012).
    let bad = AuditCorrectionRecordCandidate {
        referenced_seq: AuditSeq(1),
        correction_reason: "x".to_string(),
        authorized_context: "self-service".to_string(),
        new_evidence_ref: reference("r3"),
        relationship: CorrectionRelationship::Supersedes,
    };
    let head = stream.head();
    let error = append_correction(&mut stream, head.as_ref(), &bad).unwrap_err();
    assert_eq!(error.code(), "AUV-014");

    // Correcting a nonexistent record: authority issuance itself fails.
    let ghost_evidence = reference("r4");
    let error = issue_correction_authority(&stream, AuditSeq(99), &ghost_evidence, 7).unwrap_err();
    assert_eq!(error.code(), "PBV-017");
}

#[test]
fn legal_hold_is_an_independent_authority_and_blocks_cleanup() {
    let mut hold = LegalHoldAuthorityCandidate::new();
    let mut resolver = LegalHoldAuthorityResolver::new();
    let credential = hold_credential("place");
    resolver.register(credential.clone());

    // A self-declared string without a registered credential is rejected.
    let forged = HoldAuthorityCredential {
        authority_id: "unknown".to_string(),
        ..credential.clone()
    };
    let error = hold
        .place_hold("hold-1", &forged, &resolver, "repair")
        .unwrap_err();
    assert_eq!(error.code(), "AUV-015");

    hold.place_hold("hold-1", &credential, &resolver, "repair")
        .unwrap();
    assert!(hold.has_active_hold());

    let decision = RetentionDecisionCandidate {
        audit_category: "repair".to_string(),
        retention_class: RetentionClassCandidate {
            class_name: "retain-standard".to_string(),
            cleanup_allowed_structurally: true,
        }
        .class_name,
        cleanup_requested: true,
    };
    let error = hold.evaluate_cleanup(&decision).unwrap_err();
    assert_eq!(error.code(), "AUV-015");

    // Search index/projection rebuild does not release the hold.
    let stream = AuditStream::new(key());
    let projection = AuditProjection::rebuild(&stream);
    assert!(projection.narratives().is_empty());
    assert!(hold.has_active_hold());

    let release = hold_credential("release");
    resolver.register(release.clone());
    hold.release_hold("hold-1", &release, &resolver, "repair")
        .unwrap();
    hold.evaluate_cleanup(&decision).unwrap();
}

#[test]
fn hold_scope_mismatch_is_rejected() {
    let mut hold = LegalHoldAuthorityCandidate::new();
    let mut resolver = LegalHoldAuthorityResolver::new();
    resolver.register(hold_credential("place"));
    let credential = hold_credential("place");
    // Credential targets "repair"; presenting it for another stream fails.
    let error = hold
        .place_hold("hold-9", &credential, &resolver, "other-stream")
        .unwrap_err();
    assert_eq!(error.code(), "AUV-015");
}

#[test]
fn index_is_rebuildable_from_the_append_only_stream() {
    let mut stream = AuditStream::new(key());
    for index in 1..=3 {
        let core = af_audit_runtime::stream::AuditRecordCore {
            record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
            primary_evidence_refs: vec![reference(&format!("r{index}"))],
            narrative_category: "grant".to_string(),
            idempotency_key: format!("k{index}"),
        };
        stream.append(stream.head().as_ref(), "w", core).unwrap();
    }
    let projection = AuditProjection::from_stream(&stream);
    assert_eq!(projection.narratives().len(), 3);
    let rebuilt = AuditProjection::rebuild(&stream);
    assert_eq!(projection, rebuilt);
    assert_eq!(
        rebuilt.sequences_for_evidence("EffectReceipt"),
        vec![1, 2, 3]
    );
}
