//! P18 audit / incident / security evidence tests.
//!
//! Covers the AUV diagnostic family through the `af-audit-runtime` model,
//! the draft validator, the eight projections and the independent oracle
//! with tamper negatives (P18 task §17/§18 checklist items 1-64 mapped in
//! section comments).

use af_audit_runtime::AuditError;
use af_spec::runtime_audit_evidence::{self, DURABLE_AUDIT_NOT_VERIFIED, validate_audit_evidence};
use std::path::{Path, PathBuf};

/// P29: protected fixture append through the consumption ledger with a live
/// TEST_ONLY registry resolution (the mechanical append is crate-internal).
/// Returns the sealed capability domain for the protected commit entry.
fn consume_fixture(
    stream: &mut af_audit_runtime::stream::AuditStream,
    source: &af_audit_runtime::authority_source::TestAuthoritySourceRegistry,
    handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    core: af_audit_runtime::stream::AuditRecordCore,
) -> af_audit_runtime::capability::VerifiedPermitDomain {
    use af_audit_runtime::consumption::{
        PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
        record_material_fingerprint,
    };
    use af_audit_runtime::stream::{ProtectedAppendPermit, ProtectedOperation};
    let operation = ProtectedOperation::from_category(&core.record_type).unwrap();
    let material = record_material_fingerprint(&core);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        operation,
        "spec-fixture-action",
        "test-only:spec-fixture-authority",
        &stream.key().identity_material(),
        1,
        &material,
        handle,
    );
    let domain =
        af_audit_runtime::capability::verify_test_permit_domain(&permit, source, handle).unwrap();
    let context = ProtectedOperationContext::for_test_model(
        source,
        handle,
        &stream.key().identity_material(),
        None,
        None,
    )
    .unwrap();
    let append_identity = core.idempotency_key.clone();
    let request = ProtectedAppendRequest {
        operation,
        operation_id: "spec-fixture-action".to_string(),
        authority_reference: "test-only:spec-fixture-authority".to_string(),
        proof_identity: None,
        record: core,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    };
    // P32: commit through the single aggregate owner, then materialize the
    // committed stream back into the caller's test stream.
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream.clone(),
        PermitConsumptionLedger::new(),
    );
    state
        .commit("writer-p21", &request, &context, &permit, None)
        .unwrap();
    let (committed, _ledger) = state.into_parts();
    *stream = committed;
    domain
}

/// P21: builds a sealed admission permit through the public mandatory
/// gate, since the legacy free-form recorder entry was removed.
fn permit_for(action: &str) -> af_audit_runtime::admission::ActionAdmissionPermit {
    use af_audit_runtime::action::ProtectedActionIdentity;
    use af_audit_runtime::admission::{
        ActionTransitionStore, AdmissionStoreIdentity, MandatoryActionGate,
        MandatoryAdmissionRequest,
    };
    use af_audit_runtime::binding::{
        AuthorityProofContext, AuthorityProofIssuer, ProofUseRegistry,
    };
    use af_audit_runtime::enforcement::bind_store_ownership;
    use af_audit_runtime::evidence::PrimaryEvidenceRef;
    use af_audit_runtime::integrity::frame_hash;
    use af_audit_runtime::precommit::PreCommitActionBinding;
    use af_audit_runtime::recorder::{PolicyGateDecision, RecorderWritePath};
    use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
    use af_audit_runtime::store_authority::{
        StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
    };
    use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
    use af_audit_runtime::witness::{
        ExecutionEnvironment, ModelCommitRequest, TestCommitAuthority, WitnessBindingRequest,
        WitnessVerificationContext,
    };
    let hex = frame_hash("p21-spec-test", b"g1").as_hex().to_string();
    let reference =
        PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", "g1", &hex).unwrap();
    let intent = frame_hash("p21-spec-test-intent", action.as_bytes());
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: hex,
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    let context = AuthorityProofContext::new(
        "EffectGrant",
        "g1",
        "g1",
        7,
        "run-h",
        1,
        "scope-1",
        action,
        intent.clone(),
        "EXECUTE",
        "resource-1",
        2,
        "policy/p1",
        1,
    );
    let proof = AuthorityProofIssuer::new(&snapshot)
        .issue(&reference, &context)
        .unwrap();
    let key = AuditStreamKey::new("boundary-p21-test", action, "retain-standard").unwrap();
    let append = format!("append-{action}");
    let binding = PreCommitActionBinding::new(
        action,
        intent,
        "run-h",
        1,
        "scope-1",
        "EXECUTE",
        "resource-1",
        "g1",
        7,
        "policy/p1",
        2,
        &append,
    );
    let mut stream = AuditStream::new(key.clone());
    let core: AuditRecordCore = af_audit_runtime::precommit::bound_record_core(
        &binding,
        "PRE_ACTION_DURABLE",
        &format!("protected:{action}"),
        vec![reference.clone()],
    );
    // P29: handle-bound TEST_ONLY permit consumed through the ledger with a
    // live registry resolution (no string self-authorization, no mechanical
    // append bypass).
    let mut source =
        af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new("spec-evidence");
    source.publish(snapshot.clone());
    let handle = source.issue_handle(None).unwrap();
    let domain = consume_fixture(&mut stream, &source, &handle, core);
    let mut authority = TestCommitAuthority::new();
    authority.accept_append(&binding.bound_idempotency_key());
    // P28: full binding verification before the model commit fact.
    let identity =
        af_audit_runtime::commitment_producer::ValidatedAppendIdentity::new(&append).unwrap();
    let verified = af_audit_runtime::precommit_gate::VerifiedPreCommitRecord::verify(
        &binding,
        &identity,
        "PRE_ACTION_DURABLE",
        &format!("protected:{action}"),
        vec![reference.clone()],
    )
    .unwrap();
    let target = af_audit_runtime::commit_binding::VerifiedCommitTarget::verify(
        &stream,
        AuditSeq::first(),
        &verified,
        &binding,
        source.current_revision().raw(),
        &append,
    )
    .unwrap();
    let receipt = authority
        .commit_authorization_record(
            &stream,
            &ModelCommitRequest {
                stream: &key,
                seq: AuditSeq::first(),
                audit_append_identity: &binding.bound_idempotency_key(),
            },
            &target,
            &domain,
            &append,
            &source,
            &handle,
            None,
        )
        .unwrap();
    let witness_binding = WitnessBindingRequest {
        action_id: action.to_string(),
        exact_intent_digest: binding.exact_intent_digest.clone(),
        authority_proof_reference: proof.proof_id().to_string(),
        authority_revision: 7,
        run_id: "run-h".to_string(),
        execution_epoch: 1,
    };
    let record = stream.records()[0].clone();
    let witness = authority
        .issue_bound_test_witness(&receipt, &witness_binding, &binding, &record)
        .unwrap();
    let witness_context = WitnessVerificationContext {
        action_id: action.to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        exact_intent_digest: binding.exact_intent_digest.clone(),
        expected_authority_revision: 7,
        environment: ExecutionEnvironment::Test,
    };
    let identity = ProtectedActionIdentity::new(action, "delivery-1");
    let mut registry = ProofUseRegistry::new();
    // P24: registry-verified store ownership is mandatory at the gate.
    let store_identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&store_identity.label, "audit-evidence-p24");
    let mut authority_registry = TestStoreAuthorityRegistry::new();
    authority_registry
        .register(&instance, StoreGeneration::initial())
        .unwrap();
    let ownership_token = authority_registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    let mut store = ActionTransitionStore::new();
    bind_store_ownership(&mut store, &ownership_token);
    let store_authority = authority_registry
        .admission_context(&ownership_token)
        .unwrap();
    let mut gate = MandatoryActionGate::new();
    let mut request = MandatoryAdmissionRequest {
        identity: &identity,
        write_path: RecorderWritePath::PreActionDurable,
        policy: PolicyGateDecision::Permit,
        recorder_available: true,
        proof: &proof,
        witness: Some(&witness),
        proof_context: &context,
        snapshot: &snapshot,
        witness_context: &witness_context,
        commit_authority: &authority,
        stream: &stream,
        binding: &binding,
        registry: &mut registry,
        store: &mut store,
        authority_registry: &authority_registry,
        store_authority: &store_authority,
    };
    gate.admit(&mut request).unwrap()
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn context() -> af_spec::runtime_validation::ValidationContext {
    af_spec::runtime_validation::ValidationContext::repo(&repo_root()).expect("repo context")
}

static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("af-spec-p18-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join("docs/implementation/drafts/runtime-audit-evidence/audit-integrity-oracle.json")
}

fn load_corpus() -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(corpus_path(&repo_root())).unwrap()).unwrap()
}

fn write_corpus(dir: &Path, corpus: &serde_json::Value) {
    let target = corpus_path(dir);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(target, serde_json::to_string_pretty(corpus).unwrap()).unwrap();
}

// ---------------------------------------------------------------------------
// A. Evidence inventory (checklist 1-8)
// ---------------------------------------------------------------------------

#[test]
fn checklist_01_02_inventory_is_grounded_and_marks_run_admission_missing() {
    assert!(validate_audit_evidence().is_empty());
    let (missing, durable_claims) = af_audit_runtime::evidence::inventory_integrity();
    assert_eq!(missing, 1);
    assert_eq!(durable_claims, 0);
    let admission = af_audit_runtime::evidence::EVIDENCE_SOURCE_INVENTORY
        .iter()
        .find(|row| row.evidence_kind == "RunAdmissionRecord")
        .unwrap();
    assert_eq!(admission.blocking_gap, "MISSING_PRIMARY_EVIDENCE_SOURCE");
}

#[test]
fn checklist_03_07_references_cannot_grant_or_fabricate() {
    use af_audit_runtime::evidence::PrimaryEvidenceRef;
    let hex = af_audit_runtime::integrity::frame_hash("test", b"g1")
        .as_hex()
        .to_string();
    let reference =
        PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", "g1", &hex).unwrap();
    reference.verify_digest(&hex).unwrap();
    assert_eq!(
        reference.verify_digest("other").unwrap_err().code(),
        "AUV-006"
    );
    assert_eq!(
        PrimaryEvidenceRef::new("RunAdmissionRecord", "(none)", "a", &hex)
            .unwrap_err()
            .code(),
        "AUV-002"
    );
}

#[test]
fn checklist_08_sensitive_material_is_screened() {
    assert_eq!(
        af_audit_runtime::evidence::screen_sensitive("contains bearer_token x")
            .unwrap_err()
            .code(),
        "AUV-002"
    );
}

// ---------------------------------------------------------------------------
// B/C. Stream + integrity (checklist 9-28)
// ---------------------------------------------------------------------------

#[test]
fn checklist_09_17_stream_sequence_and_idempotency() {
    use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
    let key = AuditStreamKey::new("b", "c", "r").unwrap();
    let mut stream = AuditStream::new(key.clone());
    assert_eq!(AuditSeq::first().raw(), 1);
    let hex = af_audit_runtime::integrity::frame_hash("test", b"g1")
        .as_hex()
        .to_string();
    let make_ref = || {
        af_audit_runtime::evidence::PrimaryEvidenceRef::new(
            "EffectGrant",
            "af-effect-runtime",
            "g1",
            &hex,
        )
        .unwrap()
    };
    let core = |key: &'static str| af_audit_runtime::stream::AuditRecordCore {
        record_type: "T".to_string(),
        primary_evidence_refs: vec![make_ref()],
        narrative_category: "n".to_string(),
        idempotency_key: key.to_string(),
    };
    let first = stream.append(None, "w", core("k1")).unwrap();
    let head = stream.head().unwrap();
    let again = stream.append(Some(&head), "w", core("k1")).unwrap();
    assert_eq!(first.digest, again.digest);
    assert_eq!(stream.len(), 1);
    let other = AuditStream::new(AuditStreamKey::new("b2", "c2", "r").unwrap());
    assert_ne!(stream.genesis(), other.genesis());
    assert_ne!(key, other.key().clone());
}

#[test]
fn checklist_18_28_chain_tamper_families_are_detected() {
    // P19 strategy B: tamper independent record copies through the public
    // pure validator; no mutable-history API is reachable from this crate.
    use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};
    let key = AuditStreamKey::new("b", "chain", "r").unwrap();
    let mut stream = AuditStream::new(key.clone());
    for index in 1..=4 {
        let hex = af_audit_runtime::integrity::frame_hash("test", format!("g{index}").as_bytes())
            .as_hex()
            .to_string();
        let reference = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
            "EffectReceipt",
            "af-effect-runtime",
            &format!("g{index}"),
            &hex,
        )
        .unwrap();
        let core = AuditRecordCore {
            record_type: "T".to_string(),
            primary_evidence_refs: vec![reference],
            narrative_category: "n".to_string(),
            idempotency_key: format!("k{index}"),
        };
        stream.append(stream.head().as_ref(), "w", core).unwrap();
    }
    stream.verify_chain().unwrap();

    let mut tampered = stream.records().to_vec();
    tampered[1].core.narrative_category = "x".to_string();
    let error = AuditStream::verify_record_material(&key, &tampered).unwrap_err();
    assert_eq!(error.code(), "AUV-006");
    // The original chain remains untouched.
    stream.verify_chain().unwrap();
}

#[test]
fn deletion_reorder_and_foreign_link_break_the_chain() {
    use af_audit_runtime::integrity::genesis_digest;
    use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};
    let key = AuditStreamKey::new("b", "chain2", "r").unwrap();
    let mut stream = AuditStream::new(key.clone());
    for index in 1..=3 {
        let hex = af_audit_runtime::integrity::frame_hash("test", format!("h{index}").as_bytes())
            .as_hex()
            .to_string();
        let reference = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
            "EffectReceipt",
            "af-effect-runtime",
            &format!("h{index}"),
            &hex,
        )
        .unwrap();
        let core = AuditRecordCore {
            record_type: "T".to_string(),
            primary_evidence_refs: vec![reference],
            narrative_category: "n".to_string(),
            idempotency_key: format!("j{index}"),
        };
        stream.append(stream.head().as_ref(), "w", core).unwrap();
    }
    let mut deleted = stream.records().to_vec();
    deleted.remove(1);
    assert_eq!(
        AuditStream::verify_record_material(&key, &deleted)
            .unwrap_err()
            .code(),
        "AUV-005"
    );

    let mut reordered = stream.records().to_vec();
    reordered.swap(0, 1);
    assert_eq!(
        AuditStream::verify_record_material(&key, &reordered)
            .unwrap_err()
            .code(),
        "AUV-005"
    );

    let foreign = AuditStreamKey::new("z", "z", "r").unwrap();
    let mut foreign_link = stream.records().to_vec();
    foreign_link[0].envelope.previous_digest = genesis_digest(&foreign.identity_material());
    assert_eq!(
        AuditStream::verify_record_material(&key, &foreign_link)
            .unwrap_err()
            .code(),
        "AUV-005"
    );
}

// ---------------------------------------------------------------------------
// D. Recorder (checklist 29-36)
// ---------------------------------------------------------------------------

#[test]
fn checklist_29_36_recorder_fail_closed_and_keeps_counter_zero() {
    use af_audit_runtime::recorder::{
        AuditRecorder, CrashPoint, PolicyGateDecision, PreActionRequest,
    };
    use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
    let hex = af_audit_runtime::integrity::frame_hash("test", b"g1")
        .as_hex()
        .to_string();
    let reference = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        "g1",
        &hex,
    )
    .unwrap();
    let mut recorder = AuditRecorder::new();
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        AuditStream::new(AuditStreamKey::new("b", "rec", "r").unwrap()),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );

    let permit = permit_for("break-glass");
    recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: None,
                writer_identity: "bg",
                protected_action: "break-glass",
                idempotency_key: "pa",
                policy: PolicyGateDecision::Permit,
                evidence_refs: vec![reference.clone()],
                crash: CrashPoint::AfterAck,
            },
            &permit,
        )
        .unwrap();
    assert_eq!(recorder.protected_action_count(), 1);

    let mut down = AuditRecorder::new();
    down.take_offline();
    let head = state.stream().head();
    let export_permit = permit_for("export");
    let error = down
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: head.as_ref(),
                writer_identity: "bg",
                protected_action: "export",
                idempotency_key: "pa2",
                policy: PolicyGateDecision::Permit,
                evidence_refs: vec![reference],
                crash: CrashPoint::AfterAck,
            },
            &export_permit,
        )
        .unwrap_err();
    assert_eq!(error.code(), "AUV-011");
    assert_eq!(down.protected_action_count(), 0);
}

#[test]
fn policy_denial_is_distinct_from_unavailability() {
    use af_audit_runtime::recorder::{
        AuditRecorder, CrashPoint, PolicyGateDecision, PreActionRequest,
    };
    use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
    let hex = af_audit_runtime::integrity::frame_hash("test", b"g1")
        .as_hex()
        .to_string();
    let reference = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        "g1",
        &hex,
    )
    .unwrap();
    let mut recorder = AuditRecorder::new();
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        AuditStream::new(AuditStreamKey::new("b", "deny", "r").unwrap()),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    let debug_permit = permit_for("debug");
    let error = recorder
        .pre_action_durable_permitted(
            &mut state,
            &PreActionRequest {
                expected_head: None,
                writer_identity: "bg",
                protected_action: "debug",
                idempotency_key: "pa",
                policy: PolicyGateDecision::Deny,
                evidence_refs: vec![reference],
                crash: CrashPoint::AfterAck,
            },
            &debug_permit,
        )
        .unwrap_err();
    assert_eq!(error.code(), "AUV-012");
}

// ---------------------------------------------------------------------------
// E. Repair / retention (checklist 37-45)
// ---------------------------------------------------------------------------

#[test]
fn checklist_37_45_backfill_correction_and_legal_hold() {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::repair::{
        AuditCorrectionRecordCandidate, AuditRepairRequest, CorrectionRelationship,
        HoldAuthorityCredential, LegalHoldAuthorityCandidate, LegalHoldAuthorityResolver,
        RetentionClassCandidate, RetentionDecisionCandidate,
    };
    use af_audit_runtime::resolver::{
        AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceAuthorityVerdict,
    };
    use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
    let _verdict = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::AuthorityAndContextVerified,
        error_code: None,
        reason: "test".to_string(),
        resolved_identity: Some("g1".to_string()),
    };
    let hex = af_audit_runtime::integrity::frame_hash("test", b"g1")
        .as_hex()
        .to_string();
    let reference = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectReceipt",
        "af-effect-runtime",
        "g1",
        &hex,
    )
    .unwrap();
    let mut stream = AuditStream::new(AuditStreamKey::new("b", "rep", "r").unwrap());
    stream
        .append(
            None,
            "w",
            AuditRecordCore {
                record_type: "T".to_string(),
                primary_evidence_refs: vec![reference.clone()],
                narrative_category: "n".to_string(),
                idempotency_key: "k1".to_string(),
            },
        )
        .unwrap();

    let request = AuditRepairRequest {
        narrative_category: "backfill".to_string(),
        original_idempotency_key: "lost".to_string(),
        evidence_refs: vec![reference.clone()],
        reason: "gap".to_string(),
    };
    // P23/P24: an operation-scoped, resolver-backed repair proof is
    // mandatory; self-supplied context can no longer mint one.
    let repair_context = af_audit_runtime::repair_authority::build_repair_context(
        &stream,
        "run-repair",
        1,
        &reference,
        7,
        "scope-backfill",
        "op-spec-1",
    );
    let mut repair_snapshot = AuthoritySnapshot::new(1);
    repair_snapshot.register(AuthorityObject {
        evidence_kind: "EffectReceipt".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "test-only-repair-authority-issuer".to_string(),
        revision: 7,
        material_digest_hex: hex.clone(),
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-backfill".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    let repair_resolution = af_audit_runtime::resolver::EvidenceResolutionContext {
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        owner_generation: 2,
        required_scope: "scope-backfill".to_string(),
        snapshot_revision: 1,
    };
    let repair_authority = af_audit_runtime::repair_authority::RepairAuthorityIssuer::new()
        .issue_proof_resolved(
            repair_context,
            &repair_snapshot,
            &reference,
            &repair_resolution,
        )
        .unwrap();
    // P27: one ledger, one transaction identity across both deliveries.
    let mut repair_source = af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new(
        "spec-audit-evidence-repair",
    );
    repair_source.publish(repair_snapshot);
    let repair_handle = repair_source.issue_handle(None).unwrap();
    let repair_identity = af_audit_runtime::repair_transaction::RepairTransactionIdentity::create(
        "tx-spec-audit-evidence",
    )
    .unwrap();
    let head = stream.head();
    let mut repair_ledger =
        af_audit_runtime::repair_transaction::RepairTransactionLedger::new(stream);
    let first = af_audit_runtime::repair_authority::execute_repair_authorized(
        &mut repair_ledger,
        &repair_identity,
        head.as_ref(),
        &request,
        &repair_authority.proof,
        &repair_source,
        &repair_handle,
        &reference,
        &repair_resolution,
    )
    .unwrap();
    assert!(first.newly_appended);
    let head = repair_ledger.stream().head();
    let second = af_audit_runtime::repair_authority::execute_repair_authorized(
        &mut repair_ledger,
        &repair_identity,
        head.as_ref(),
        &request,
        &repair_authority.proof,
        &repair_source,
        &repair_handle,
        &reference,
        &repair_resolution,
    )
    .unwrap();
    assert!(!second.newly_appended);
    stream = repair_ledger.into_stream();

    let missing = AuditRepairRequest {
        narrative_category: "x".to_string(),
        original_idempotency_key: "x".to_string(),
        evidence_refs: vec![],
        reason: "x".to_string(),
    };
    assert_eq!(
        af_audit_runtime::repair::plan_repair(&missing)
            .unwrap_err()
            .code(),
        "AUV-013"
    );

    let correction = AuditCorrectionRecordCandidate {
        referenced_seq: AuditSeq(1),
        correction_reason: "meta".to_string(),
        authorized_context: "authorized:officer".to_string(),
        new_evidence_ref: reference.clone(),
        relationship: CorrectionRelationship::Amends,
    };
    let head = stream.head();
    // P22: structured authority is required for correction append. P32: the
    // correction publishes through the single aggregate owner.
    let correction_authority =
        af_audit_runtime::repair::issue_correction_authority(&stream, AuditSeq(1), &reference, 7)
            .unwrap();
    let mut correction_state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream.clone(),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    af_audit_runtime::repair::append_correction_authorized(
        &mut correction_state,
        head.as_ref(),
        &correction,
        &correction_authority,
    )
    .unwrap();
    // The correction commits through the aggregate; the test's subsequent
    // hold/incident assertions do not read the outer stream again.
    let (_committed, _correction_ledger) = correction_state.into_parts();

    let mut hold = LegalHoldAuthorityCandidate::new();
    let mut resolver = LegalHoldAuthorityResolver::new();
    let credential = HoldAuthorityCredential {
        authority_id: "authority-1".to_string(),
        security_boundary: "b".to_string(),
        retention_scope: "r".to_string(),
        target_stream_category: "rep".to_string(),
        operation: "place".to_string(),
        revision: 1,
        hold_state: "ACTIVE".to_string(),
    };
    resolver.register(credential.clone());
    hold.place_hold("h1", &credential, &resolver, "rep")
        .unwrap();
    let decision = RetentionDecisionCandidate {
        audit_category: "rep".to_string(),
        retention_class: RetentionClassCandidate {
            class_name: "standard".to_string(),
            cleanup_allowed_structurally: true,
        }
        .class_name,
        cleanup_requested: true,
    };
    assert_eq!(
        hold.evaluate_cleanup(&decision).unwrap_err().code(),
        "AUV-015"
    );
}

// ---------------------------------------------------------------------------
// F. Incident plane (checklist 46-53)
// ---------------------------------------------------------------------------

#[test]
fn checklist_46_53_incidents_never_become_workflow_failures() {
    use af_audit_runtime::incident::{
        IncidentEvidence, IncidentRecord, OperationalConditionKind, ResultPlane,
        RuntimeIncidentKind, reject_reducer_input_claim, reject_workflow_failure_synthesis,
    };
    let evidence = IncidentEvidence {
        source: "probe".to_string(),
        evidence_digest: af_audit_runtime::integrity::frame_hash("i", b"e"),
        sufficient: true,
    };
    let record =
        IncidentRecord::detect(RuntimeIncidentKind::JournalSemanticMismatch, evidence).unwrap();
    assert_eq!(record.plane, ResultPlane::RuntimeProtocolIncident);
    assert_eq!(
        OperationalConditionKind::RecoveryBlocked.plane(),
        ResultPlane::RecoveryState
    );
    assert_eq!(
        reject_workflow_failure_synthesis(true).unwrap_err().code(),
        "AUV-016"
    );
    assert_eq!(
        reject_reducer_input_claim(true).unwrap_err().code(),
        "AUV-017"
    );
}

// ---------------------------------------------------------------------------
// G. Governance / regression (checklist 54-64)
// ---------------------------------------------------------------------------

#[test]
fn checklist_58_61_frozen_sets_and_release_gate_unchanged() {
    // No new digest domain: the audit crate only uses draft SHA-256.
    assert_eq!(
        af_audit_runtime::integrity::reject_registered_domain_claim(
            af_audit_runtime::integrity::DigestClass::RegisteredHashV1
        )
        .unwrap_err()
        .code(),
        "AUV-007"
    );
    // Journal event vocabulary stays at the frozen 22 names.
    assert_eq!(af_spec::JOURNAL_EVENT_FAMILY.len(), 22);
    // Runtime command/opcode/decision counts stay frozen.
    assert_eq!(af_spec::RUNTIME_COMMANDS.len(), 11);
    assert_eq!(af_spec::INTERNAL_DECISIONS.len(), 5);

    let summary = af_spec::runtime_readiness::ReadinessSummary::evaluate(
        af_spec::runtime_contracts::CONTRACT_INVENTORY,
        &context(),
    );
    assert_eq!(
        summary.aggregate,
        af_spec::runtime_readiness::MaturityLevel::ReleaseBlocked
    );
    assert_eq!(
        summary.count(af_spec::runtime_readiness::MaturityLevel::MachineRegistered),
        0
    );
}

#[test]
fn checklist_62_p17_gates_remain_in_their_blocked_state() {
    // The P17 alignment patch is still review-only and wire location undecided.
    const { assert!(!af_spec::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied) };
    assert_eq!(
        af_spec::runtime_contract_preflight::assess_patch_admission(),
        af_spec::runtime_contract_preflight::PatchAdmissionStatus::PatchPartial
    );
}

#[test]
fn maturity_claims_stay_below_release_vocabulary() {
    assert_eq!(DURABLE_AUDIT_NOT_VERIFIED, "DURABLE_AUDIT_NOT_VERIFIED");
    let approval = runtime_audit_evidence::approval_readiness_json();
    assert!(approval.contains("\"ratified_decisions\": 0"));
    assert!(approval.contains("\"machine_registered\": 0"));
    assert!(approval.contains("\"field_closed\": 0"));
    assert!(approval.contains("\"conformance_frozen\": 0"));
    assert!(approval.contains("RELEASE_BLOCKED"));
    for forbidden in [
        "AUDIT_WIRE_FROZEN",
        "DURABLE_AUDIT_VERIFIED",
        "DISTRIBUTED_AUDIT_VERIFIED",
        "EXTERNAL_ANCHOR_VERIFIED",
        "PRODUCTION_AUDIT_VERIFIED",
    ] {
        // Forbidden claims appear only inside the explicit forbidden list.
        assert!(approval.contains(forbidden));
    }
}

#[test]
fn all_eight_projections_match_embedded_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-audit-evidence");
    assert_eq!(
        std::fs::read_to_string(dir.join("evidence-inventory.draft.json")).unwrap(),
        runtime_audit_evidence::evidence_inventory_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("audit-stream.draft.json")).unwrap(),
        runtime_audit_evidence::audit_stream_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("integrity-chain.draft.json")).unwrap(),
        runtime_audit_evidence::integrity_chain_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("segment-seal.draft.json")).unwrap(),
        runtime_audit_evidence::segment_seal_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("recorder-gates.draft.json")).unwrap(),
        runtime_audit_evidence::recorder_gates_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("incident-taxonomy.draft.json")).unwrap(),
        runtime_audit_evidence::incident_taxonomy_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("repair-retention.draft.json")).unwrap(),
        runtime_audit_evidence::repair_retention_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("approval-readiness.draft.json")).unwrap(),
        runtime_audit_evidence::approval_readiness_json()
    );
}

// ---------------------------------------------------------------------------
// Independent oracle + tamper negatives
// ---------------------------------------------------------------------------

#[test]
fn independent_expected_passes() {
    let verdicts =
        runtime_audit_evidence::run_audit_integrity_oracle(&repo_root()).expect("corpus loads");
    assert_eq!(verdicts.len(), 44);
    assert!(
        verdicts.iter().all(|verdict| verdict.passed),
        "{:#?}",
        verdicts
            .iter()
            .filter(|verdict| !verdict.passed)
            .collect::<Vec<_>>()
    );
}

#[test]
fn tampered_expected_fails() {
    let dir = unique_temp_dir("tamper");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "CHN-02" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_audit_evidence::run_audit_integrity_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] = serde_json::json!("af-spec-rust-audit-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_audit_evidence::run_audit_integrity_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "AUV-018");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_audit_evidence::run_audit_integrity_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "AUV-018");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = runtime_audit_evidence::run_audit_integrity_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "AUV-018");
}

#[test]
fn auv_vocabulary_covers_twenty_codes() {
    let codes = [
        AuditError::AuditMasqueradesJournal {
            detail: String::new(),
        }
        .code(),
        AuditError::AuditMasqueradesPrimaryEvidence {
            detail: String::new(),
        }
        .code(),
        AuditError::AuditSeqJournalSeqMix {
            detail: String::new(),
        }
        .code(),
        AuditError::CrossStreamSequence {
            detail: String::new(),
        }
        .code(),
        AuditError::AuditChainBroken {
            detail: String::new(),
        }
        .code(),
        AuditError::HashMaterialMismatch {
            detail: String::new(),
        }
        .code(),
        AuditError::UnauthorizedDigestDomain {
            detail: String::new(),
        }
        .code(),
        AuditError::IntegrityClaimWithoutAnchor {
            detail: String::new(),
        }
        .code(),
        AuditError::SegmentRangeDiscontinuous {
            detail: String::new(),
        }
        .code(),
        AuditError::MerkleRootMismatch {
            detail: String::new(),
        }
        .code(),
        AuditError::ProtectedActionWithRecorderDown {
            detail: String::new(),
        }
        .code(),
        AuditError::PolicyDeniedMisclassified {
            detail: String::new(),
        }
        .code(),
        AuditError::RepairFabricatesPrimaryEvidence {
            detail: String::new(),
        }
        .code(),
        AuditError::CorrectionModifiesRecord {
            detail: String::new(),
        }
        .code(),
        AuditError::LegalHoldBypassed {
            detail: String::new(),
        }
        .code(),
        AuditError::IncidentConvertedToWorkflowFailure {
            detail: String::new(),
        }
        .code(),
        AuditError::AuditDrivesReducer {
            detail: String::new(),
        }
        .code(),
        AuditError::ProvenanceOrGoldenTamper {
            detail: String::new(),
        }
        .code(),
        AuditError::UnauthorizedAbiRegistryChange {
            detail: String::new(),
        }
        .code(),
        AuditError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 20);
}
