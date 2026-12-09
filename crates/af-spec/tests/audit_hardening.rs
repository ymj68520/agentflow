//! P19 audit authority hardening tests.
//!
//! Covers the AHV diagnostic family through the hardened model, the
//! release-surface isolation evidence, the resolver/action/trust/hold
//! boundaries and independent-oracle tamper negatives.

use af_audit_runtime::hardening::HardeningError;
use af_spec::runtime_audit_hardening::{self, validate_audit_hardening};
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
    // P32: commit through the single aggregate owner and write the committed
    // stream back into the caller's test stream.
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
    let dir = std::env::temp_dir().join(format!("af-spec-p19-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join("docs/implementation/drafts/runtime-audit-hardening/audit-hardening-oracle.json")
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
// A. Production API isolation (checklist 1-10)
// ---------------------------------------------------------------------------

#[test]
fn hardening_model_validates_clean() {
    assert!(validate_audit_hardening().is_empty());
}

#[test]
fn release_inventory_excludes_dangerous_apis() {
    let inventory = runtime_audit_hardening::release_api_inventory();
    let joined = inventory.join("|");
    assert!(!joined.contains("fault_injection"));
    assert!(!joined.contains("records_mut"));
    assert!(!joined.contains("with_test_anchor"));
    // The allowed surface stays present.
    assert!(joined.contains("AuditStream::append"));
    assert!(joined.contains("verify_record_material"));
}

#[test]
fn ahv_vocabulary_covers_twenty_one_codes() {
    let codes = [
        HardeningError::FaultHookReachableInRelease {
            detail: String::new(),
        }
        .code(),
        HardeningError::MutableAuditHistoryPublic {
            detail: String::new(),
        }
        .code(),
        HardeningError::EvidenceRefWithoutAuthority {
            detail: String::new(),
        }
        .code(),
        HardeningError::AuthoritySourceMismatch {
            detail: String::new(),
        }
        .code(),
        HardeningError::AuthorityDigestMismatch {
            detail: String::new(),
        }
        .code(),
        HardeningError::ContextBindingMismatch {
            detail: String::new(),
        }
        .code(),
        HardeningError::StaleAuthoritySnapshot {
            detail: String::new(),
        }
        .code(),
        HardeningError::IdempotencyConflation {
            detail: String::new(),
        }
        .code(),
        HardeningError::UnknownActionAutoRetried {
            detail: String::new(),
        }
        .code(),
        HardeningError::ActionStartedWithRecorderDown {
            detail: String::new(),
        }
        .code(),
        HardeningError::TestWitnessMasqueradedAsDurable {
            detail: String::new(),
        }
        .code(),
        HardeningError::AnchorWithoutExpectedHead {
            detail: String::new(),
        }
        .code(),
        HardeningError::SelfCheckMasqueradesAuthenticatedHead {
            detail: String::new(),
        }
        .code(),
        HardeningError::SegmentProofIncomplete {
            detail: String::new(),
        }
        .code(),
        HardeningError::LegalHoldStringAuthority {
            detail: String::new(),
        }
        .code(),
        HardeningError::RepairFabricatesEvidence {
            detail: String::new(),
        }
        .code(),
        HardeningError::CorrectionRewritesHistory {
            detail: String::new(),
        }
        .code(),
        HardeningError::IncidentMasqueradesFailure {
            detail: String::new(),
        }
        .code(),
        HardeningError::AuditEntersReducer {
            detail: String::new(),
        }
        .code(),
        HardeningError::UnauthorizedMaturityClaim {
            detail: String::new(),
        }
        .code(),
        HardeningError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 21);
    for index in 1..=21 {
        assert!(unique.contains(format!("AHV-{index:03}").as_str()));
    }
}

// ---------------------------------------------------------------------------
// B. Evidence authority (checklist 11-22)
// ---------------------------------------------------------------------------

#[test]
fn resolver_distinguishes_self_consistency_from_authority() {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::resolver::{
        AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext,
        PrimaryEvidenceResolver, SnapshotEvidenceResolver,
    };
    let hex = af_audit_runtime::integrity::frame_hash("t", b"g1")
        .as_hex()
        .to_string();
    let reference = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        "g1",
        &hex,
    )
    .unwrap();
    let context = EvidenceResolutionContext {
        run_id: "run".to_string(),
        execution_epoch: 1,
        owner_generation: 1,
        required_scope: "s".to_string(),
        snapshot_revision: 1,
    };

    let empty_snapshot = AuthoritySnapshot::new(1);
    let empty = SnapshotEvidenceResolver::new(&empty_snapshot);
    let unregistered = empty.resolve(&reference, &context);
    assert_eq!(unregistered.error_code, Some("AHV-003"));
    assert!(!unregistered.level.authority_sufficient());

    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 1,
        material_digest_hex: hex,
        run_id: "run".to_string(),
        execution_epoch: 1,
        grant_scope: "s".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    let resolved = SnapshotEvidenceResolver::new(&snapshot).resolve(&reference, &context);
    assert_eq!(
        resolved.level,
        EvidenceResolutionLevel::AuthorityAndContextVerified
    );
    assert!(resolved.error_code.is_none());
}

// ---------------------------------------------------------------------------
// C. Action crash safety (checklist 23-35)
// ---------------------------------------------------------------------------

#[test]
fn unknown_action_cannot_be_blindly_retried() {
    // P21: lifecycle transitions require a sealed admission permit; the
    // UNKNOWN retry guard moved from AHV-009 to the MGV-012 mandatory gate.
    use af_audit_runtime::action::{
        ActionState, DualGateVerdict, ProtectedActionIdentity, ProtectedActionMachine,
    };
    let gates = DualGateVerdict {
        authority_sufficient: true,
        pre_action_durability_satisfied: true,
    };
    let (permit, context) = hardening_permit("a1");
    let mut machine = ProtectedActionMachine::new();
    let identity = ProtectedActionIdentity::new("a1", "d1");
    machine
        .request_start_with_permit(
            identity.clone(),
            "audit-a1",
            gates,
            Some(1),
            &permit,
            &context,
        )
        .unwrap();
    machine.mark_started(&identity).unwrap();
    machine.mark_outcome(&identity, false);
    assert_eq!(
        machine.state_of(&identity),
        Some(ActionState::ActionOutcomeUnknown)
    );
    let retry = ProtectedActionIdentity::new("a1", "d2");
    assert_eq!(
        machine
            .request_start_with_permit(retry, "audit-a1", gates, Some(1), &permit, &context)
            .unwrap_err()
            .code(),
        "MGV-012"
    );
}

/// P21 test helper: a sealed permit for one action via the public gate.
fn hardening_permit(
    action: &str,
) -> (
    af_audit_runtime::admission::ActionAdmissionPermit,
    af_audit_runtime::binding::AuthorityProofContext,
) {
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
    let hex = frame_hash("p21-hard", b"g1").as_hex().to_string();
    let reference =
        PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", "g1", &hex).unwrap();
    let intent = frame_hash("p21-hard-intent", action.as_bytes());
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
    let key = AuditStreamKey::new("boundary-p21-hard", action, "retain-standard").unwrap();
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
    // P29: handle-bound TEST_ONLY permit consumed through the ledger.
    let mut source =
        af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new("spec-hardening");
    source.publish(snapshot.clone());
    let handle = source.issue_handle(None).unwrap();
    let domain = consume_fixture(&mut stream, &source, &handle, core);
    let mut authority = TestCommitAuthority::new();
    authority.accept_append(&binding.bound_idempotency_key());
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
    let instance = StoreInstanceIdentity::new(&store_identity.label, "audit-hardening-p24");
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
    let permit = gate.admit(&mut request).unwrap();
    (permit, context)
}

// ---------------------------------------------------------------------------
// D/E. Trust and authority (checklist 36-59)
// ---------------------------------------------------------------------------

#[test]
fn trusted_reference_rejects_wrong_stream_and_missing_head() {
    use af_audit_runtime::stream::AuditSeq;
    use af_audit_runtime::trust::TrustedHeadReference;
    let key = af_audit_runtime::stream::AuditStreamKey::new("b", "t", "r").unwrap();
    assert_eq!(
        TrustedHeadReference::new_test_reference(
            key.clone(),
            af_audit_runtime::integrity::frame_hash("h", b"x"),
            AuditSeq(0),
            1,
        )
        .unwrap_err()
        .code(),
        "AHV-012"
    );
    assert_eq!(
        TrustedHeadReference::authenticated(key.clone())
            .unwrap_err()
            .code(),
        "AHV-013"
    );
    assert_eq!(
        TrustedHeadReference::external_anchor(key)
            .unwrap_err()
            .code(),
        "AHV-013"
    );
}

#[test]
fn repair_requires_resolved_evidence_and_hold_needs_credential() {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::repair::{
        HoldAuthorityCredential, LegalHoldAuthorityCandidate, LegalHoldAuthorityResolver,
    };
    use af_audit_runtime::resolver::EvidenceAuthorityVerdict;
    let unresolved = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::DigestSelfConsistent,
        error_code: Some("AHV-003"),
        reason: "none".to_string(),
        resolved_identity: None,
    };
    assert_eq!(
        af_audit_runtime::repair::require_repair_authority(&unresolved)
            .unwrap_err()
            .code(),
        "AHV-016"
    );

    let mut hold = LegalHoldAuthorityCandidate::new();
    let resolver = LegalHoldAuthorityResolver::new();
    let credential = HoldAuthorityCredential {
        authority_id: "x".to_string(),
        security_boundary: "b".to_string(),
        retention_scope: "r".to_string(),
        target_stream_category: "c".to_string(),
        operation: "place".to_string(),
        revision: 1,
        hold_state: "ACTIVE".to_string(),
    };
    assert_eq!(
        hold.place_hold("h", &credential, &resolver, "c")
            .unwrap_err()
            .code(),
        "AUV-015"
    );
}

// ---------------------------------------------------------------------------
// F/G. Incident, cross-plane and governance (checklist 60-80)
// ---------------------------------------------------------------------------

#[test]
fn incident_cause_needs_authority_and_unknown_is_guarded() {
    use af_audit_runtime::hardening::{EvidenceResolutionLevel, IncidentCauseLevel};
    use af_audit_runtime::incident::{IncidentEvidence, IncidentRecord, RuntimeIncidentKind};
    use af_audit_runtime::resolver::EvidenceAuthorityVerdict;
    let evidence = IncidentEvidence {
        source: "probe".to_string(),
        evidence_digest: af_audit_runtime::integrity::frame_hash("i", b"e"),
        sufficient: true,
    };
    let record = IncidentRecord::detect(
        RuntimeIncidentKind::AuditIntegrityIncident,
        evidence.clone(),
    )
    .unwrap();
    assert_eq!(
        record.cause_level,
        IncidentCauseLevel::IncidentCauseUnverified
    );
    let unresolved = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::DigestSelfConsistent,
        error_code: Some("AHV-003"),
        reason: "none".to_string(),
        resolved_identity: None,
    };
    // P21: the generic verdict path is closed (MGV-016); identity-bound
    // verification goes through bind_incident_cause + verify_cause_bound.
    assert_eq!(
        record.clone().verify_cause(&unresolved).unwrap_err().code(),
        "MGV-016"
    );
    let bind_error = af_audit_runtime::incident::bind_incident_cause(
        "inc-x",
        &evidence,
        "pdp",
        "run-h",
        1,
        &unresolved,
    )
    .unwrap_err();
    assert_eq!(bind_error.code(), "PBV-018");
}

#[test]
fn governance_counts_and_p17_blockers_are_preserved() {
    assert_eq!(af_spec::JOURNAL_EVENT_FAMILY.len(), 22);
    assert_eq!(af_spec::RUNTIME_COMMANDS.len(), 11);
    assert_eq!(af_spec::INTERNAL_DECISIONS.len(), 5);
    const { assert!(!af_spec::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied) };
    let summary = af_spec::runtime_readiness::ReadinessSummary::evaluate(
        af_spec::runtime_contracts::CONTRACT_INVENTORY,
        &context(),
    );
    assert_eq!(
        summary.aggregate,
        af_spec::runtime_readiness::MaturityLevel::ReleaseBlocked
    );
}

// ---------------------------------------------------------------------------
// Independent oracle + tamper negatives
// ---------------------------------------------------------------------------

#[test]
fn independent_hardening_oracle_passes() {
    let verdicts =
        runtime_audit_hardening::run_audit_hardening_oracle(&repo_root()).expect("corpus loads");
    assert_eq!(verdicts.len(), 36);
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
        if case["case_id"] == "ACT-05" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_audit_hardening::run_audit_hardening_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("af-spec-rust-hardening-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_audit_hardening::run_audit_hardening_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "AHV-020");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_audit_hardening::run_audit_hardening_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "AHV-020");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = runtime_audit_hardening::run_audit_hardening_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "AHV-020");
}

#[test]
fn all_eight_hardening_projections_match_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-audit-hardening");
    assert_eq!(
        std::fs::read_to_string(dir.join("api-surface.draft.json")).unwrap(),
        runtime_audit_hardening::api_surface_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("evidence-resolution.draft.json")).unwrap(),
        runtime_audit_hardening::evidence_resolution_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("action-state-machine.draft.json")).unwrap(),
        runtime_audit_hardening::action_state_machine_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("crash-safety.draft.json")).unwrap(),
        runtime_audit_hardening::crash_safety_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("trusted-head.draft.json")).unwrap(),
        runtime_audit_hardening::trusted_head_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("authority-hardening.draft.json")).unwrap(),
        runtime_audit_hardening::authority_hardening_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("incident-boundary.draft.json")).unwrap(),
        runtime_audit_hardening::incident_boundary_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("approval-readiness.draft.json")).unwrap(),
        runtime_audit_hardening::approval_readiness_json()
    );
}
