//! P17 lockgraph/version preflight tests.
//!
//! Covers the LEV diagnostic family, the entry-surface audit and D1-D10
//! findings, the edge-identity deep audit, the alignment-patch preflight,
//! the three-scope wire-binding candidates and envelope guard, the
//! Run/Epoch migration/takeover/recovery model, candidate forgery and the
//! EventKey review, plus the independent oracle with tamper negatives
//! (P17 task §16 checklist items 1-52, mapped in section comments).

use af_spec::runtime_contract_preflight::{
    ADMISSION_CONDITIONS, IDENTITY_SEMANTIC_CHANGE_ON_PUBLIC_INPUT, ISOLATED_DIGEST_CAUSALITY,
    PATCH_IMPACT_MATRIX, PatchAdmissionStatus, assess_patch_admission, patch_stays_review_only,
};
use af_spec::runtime_lockgraph_entry_audit::{
    ComponentStatus, DIRECT_INPUT_FINDINGS, DirectInputEvidence, EDGE_IDENTITY_COMPONENT_AUDITS,
    EntryReachability, LOCKGRAPH_ENTRY_SURFACES, edge_identity_complete,
    normalize_safety_precondition, p17_undecided_components, require_evidence_class,
};
use af_spec::runtime_version_wire_binding::{
    APPROVAL_EVIDENCE_P17, CANDIDATE_FORGERY_SCENARIOS, CrossContractStatus,
    EVENTKEY_IDEMPOTENCY_INVARIANTS, EpochVersionBinding, FROZEN_ENVELOPE_FIELD_COUNT,
    LOGICAL_EVENT_KEY_FIELDS, P17_CROSS_CONTRACT_CHECKS, P17_EVENT_KEY_EXCLUSIONS,
    RECOVERY_SCENARIOS, RecoveryVerdict, WIRE_BINDING_CANDIDATES, WireBindingCandidateId,
    reject_baseline_binding_mismatch, reject_candidate_version_claim,
    reject_mutable_latest_baseline, reject_sixteenth_envelope_field,
    run_lockgraph_preflight_oracle, run_p17_cross_contract_checks, simulate_migration,
    simulate_owner_takeover, validate_lockgraph_preflight, verify_eventkey_review,
};
use std::path::{Path, PathBuf};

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
    let dir = std::env::temp_dir().join(format!("af-spec-p17-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-lockgraph-preflight/lockgraph-preflight-oracle.json",
    )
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
// A. Entry / LockGraph (checklist 1-12)
// ---------------------------------------------------------------------------

#[test]
fn checklist_01_entry_surfaces_are_all_classified() {
    assert_eq!(LOCKGRAPH_ENTRY_SURFACES.len(), 10);
    let ids: Vec<&str> = LOCKGRAPH_ENTRY_SURFACES
        .iter()
        .map(|row| row.entry_id)
        .collect();
    assert_eq!(
        ids,
        ["E1", "E2", "E3", "E4", "E5", "E6", "E7", "E8", "E9", "E10"]
    );
    for surface in LOCKGRAPH_ENTRY_SURFACES {
        assert_ne!(
            surface.reachability,
            EntryReachability::Unverified,
            "{} must be classified",
            surface.entry_id
        );
        assert!(!surface.function_symbol.is_empty());
        assert!(!surface.normative_authority.is_empty());
    }
}

#[test]
fn checklist_02_direct_findings_cover_d1_to_d10() {
    assert_eq!(DIRECT_INPUT_FINDINGS.len(), 10);
    let ids: Vec<&str> = DIRECT_INPUT_FINDINGS
        .iter()
        .map(|row| row.test_id)
        .collect();
    assert_eq!(
        ids,
        ["D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10"]
    );
    for row in DIRECT_INPUT_FINDINGS {
        assert_eq!(row.evidence_class, DirectInputEvidence::ActualP3Observation);
        assert!(!row.test_reference.is_empty());
        assert!(!row.blocking_point.is_empty());
    }
}

#[test]
fn checklist_03_unreachable_rows_name_their_real_blocking_points() {
    let blocked: Vec<&str> = DIRECT_INPUT_FINDINGS
        .iter()
        .filter(|row| row.reachability == EntryReachability::StructurallyUnreachable)
        .map(|row| row.test_id)
        .collect();
    assert_eq!(blocked, ["D3", "D5", "D7", "D8"]);
    let d3 = DIRECT_INPUT_FINDINGS
        .iter()
        .find(|row| row.test_id == "D3")
        .unwrap();
    assert!(d3.blocking_point.contains("SubflowIrUniverse::insert"));
}

#[test]
fn checklist_04_05_evidence_classes_never_mix() {
    require_evidence_class(
        DirectInputEvidence::ActualP3Observation.as_str(),
        DirectInputEvidence::ActualP3Observation,
    )
    .unwrap();
    let error = require_evidence_class(
        DirectInputEvidence::DraftNormalizeSimulation.as_str(),
        DirectInputEvidence::ActualP3Observation,
    )
    .unwrap_err();
    assert_eq!(error.code(), "LEV-005");
}

#[test]
fn checklist_06_12_defense_arms_are_recorded_as_unreachable() {
    for row in DIRECT_INPUT_FINDINGS {
        if matches!(row.test_id, "D7" | "D8") {
            assert!(row.current_verdict.contains("NOT_CLOSED"));
            assert!(row.current_verdict.contains("CYCLE_ARM_UNREACHABLE"));
        }
    }
}

// ---------------------------------------------------------------------------
// B. Edge identity + preflight (checklist 13-18)
// ---------------------------------------------------------------------------

#[test]
fn checklist_13_15_edge_identity_stays_incomplete_with_three_blocked() {
    assert!(!edge_identity_complete());
    assert_eq!(
        p17_undecided_components(),
        vec![
            "dependency_kind",
            "resolution_constraints",
            "semantic_qualifiers"
        ]
    );
    let error = normalize_safety_precondition(&[]).unwrap_err();
    assert_eq!(error.code(), "LEV-003");
    // Once every blocked component is explicitly settled, the precondition
    // can pass — a formal closure path that does not exist yet.
    normalize_safety_precondition(&[
        "dependency_kind",
        "resolution_constraints",
        "semantic_qualifiers",
    ])
    .unwrap();
}

#[test]
fn checklist_14_component_audit_outcomes_are_evidence_based() {
    assert_eq!(EDGE_IDENTITY_COMPONENT_AUDITS.len(), 4);
    let status = |component: &str| -> ComponentStatus {
        EDGE_IDENTITY_COMPONENT_AUDITS
            .iter()
            .find(|row| row.component == component)
            .unwrap()
            .status
    };
    assert_eq!(
        status("dependency_kind"),
        ComponentStatus::BlockedMissingSource
    );
    assert_eq!(
        status("resolution_constraints"),
        ComponentStatus::BlockedMissingSource
    );
    assert_eq!(
        status("semantic_qualifiers"),
        ComponentStatus::BlockedMissingSource
    );
    assert_eq!(
        status("source_declaration"),
        ComponentStatus::ExcludedWithEvidence
    );
}

#[test]
fn checklist_16_17_patch_is_review_only_and_partial() {
    patch_stays_review_only(false).unwrap();
    let error = patch_stays_review_only(true).unwrap_err();
    assert_eq!(error.code(), "LEV-006");
    assert_eq!(assess_patch_admission(), PatchAdmissionStatus::PatchPartial);
    let satisfied = ADMISSION_CONDITIONS
        .iter()
        .filter(|row| row.satisfied)
        .count();
    assert_eq!(satisfied, 5);
    assert_eq!(ADMISSION_CONDITIONS.len(), 8);
}

#[test]
fn checklist_18_impact_matrix_and_isolated_causality() {
    assert_eq!(PATCH_IMPACT_MATRIX.len(), 12);
    assert_eq!(
        ISOLATED_DIGEST_CAUSALITY,
        "ISOLATED_DIGEST_CAUSALITY_UNVERIFIED"
    );
    const { assert!(!IDENTITY_SEMANTIC_CHANGE_ON_PUBLIC_INPUT) }
    // Every public-reachable row must avoid the identity-semantic class.
    for row in PATCH_IMPACT_MATRIX {
        if row.public_reachability == EntryReachability::PublicReachable {
            assert_ne!(
                row.breaking_change_class.as_str(),
                "IDENTITY_SEMANTIC",
                "public row {} cannot change identity semantics",
                row.fixture
            );
        }
    }
}

// ---------------------------------------------------------------------------
// C. Version wire (checklist 19-27)
// ---------------------------------------------------------------------------

#[test]
fn checklist_19_20_three_candidates_keep_the_envelope_at_fifteen() {
    assert_eq!(WIRE_BINDING_CANDIDATES.len(), 3);
    assert_eq!(
        WIRE_BINDING_CANDIDATES[0].candidate,
        WireBindingCandidateId::VaPinnedBaselineSchemaRef
    );
    assert_eq!(FROZEN_ENVELOPE_FIELD_COUNT, 15);
    assert_eq!(
        af_spec::runtime_schema_closure::ENVELOPE_FIELD_MATRIX.len(),
        FROZEN_ENVELOPE_FIELD_COUNT
    );
    for candidate in WIRE_BINDING_CANDIDATES {
        assert!(
            candidate.approval_required.contains("AFIDL")
                || candidate
                    .approval_required
                    .to_lowercase()
                    .contains("contract")
        );
    }
}

#[test]
fn checklist_21_26_sixteenth_field_and_unknown_versions_are_refused() {
    reject_sixteenth_envelope_field("event_id", 15).unwrap();
    assert_eq!(
        reject_sixteenth_envelope_field("family_version", 15)
            .unwrap_err()
            .code(),
        "LEV-007"
    );
    assert_eq!(
        reject_sixteenth_envelope_field("envelope_schema_version", 15)
            .unwrap_err()
            .code(),
        "LEV-007"
    );
    assert_eq!(
        reject_sixteenth_envelope_field("event_id", 16)
            .unwrap_err()
            .code(),
        "LEV-007"
    );
    // payload_schema_version remains the legal scope-limited field.
    reject_sixteenth_envelope_field("payload_schema_version", 15).unwrap();
}

#[test]
fn checklist_27_mutable_latest_cannot_fill_context() {
    reject_mutable_latest_baseline("baseline:pinned@7").unwrap();
    assert_eq!(
        reject_mutable_latest_baseline("mutable-latest")
            .unwrap_err()
            .code(),
        "LEV-010"
    );
    assert_eq!(
        reject_mutable_latest_baseline("schema/family/latest")
            .unwrap_err()
            .code(),
        "LEV-010"
    );
}

// ---------------------------------------------------------------------------
// D. Replay / recovery (checklist 28-37)
// ---------------------------------------------------------------------------

fn example_binding() -> EpochVersionBinding {
    EpochVersionBinding::epoch_zero("run-7", 1, 1, "TaskAttemptStarted", 1, "baseline:pinned@1")
}

#[test]
fn checklist_28_37_recovery_table_r1_to_r10() {
    assert_eq!(RECOVERY_SCENARIOS.len(), 10);
    let expected = [
        ("R1", RecoveryVerdict::ReplayProceed.as_str()),
        ("R2", RecoveryVerdict::CheckpointRejectedFallback.as_str()),
        ("R3", RecoveryVerdict::HardFail.as_str()),
        ("R4", RecoveryVerdict::CheckpointRejected.as_str()),
        ("R5", RecoveryVerdict::HardFail.as_str()),
        ("R6", RecoveryVerdict::UpcastPathEntered.as_str()),
        ("R7", RecoveryVerdict::ReplayProceed.as_str()),
        ("R8", RecoveryVerdict::EpochIsolatedReplay.as_str()),
        ("R9", RecoveryVerdict::MissingContextRejected.as_str()),
        ("R10", RecoveryVerdict::ConflictRejected.as_str()),
    ];
    for (scenario, verdict) in expected {
        let row = RECOVERY_SCENARIOS
            .iter()
            .find(|row| row.scenario == scenario)
            .unwrap();
        assert_eq!(row.expected_verdict, verdict);
    }
}

#[test]
fn migration_advances_epoch_and_never_rewrites_history() {
    let old = example_binding();
    let outcome = simulate_migration(&old, 2, 2, "baseline:pinned@2").unwrap();
    assert_eq!(outcome.new_epoch_binding.execution_epoch, 1);
    assert_eq!(outcome.old_epoch_binding.execution_epoch, 0);
    assert_eq!(outcome.new_epoch_binding.run_id, old.run_id);
    assert!(!outcome.old_history_rewritten);
    // LEV-010: a mutable-latest new baseline is refused.
    assert_eq!(
        simulate_migration(&old, 2, 2, "mutable-latest")
            .unwrap_err()
            .code(),
        "LEV-010"
    );
}

#[test]
fn takeover_preserves_the_binding_and_requires_monotonic_generation() {
    let binding = example_binding();
    let recovered = simulate_owner_takeover(&binding, 4, 5).unwrap();
    assert_eq!(recovered, binding);
    assert_eq!(
        simulate_owner_takeover(&binding, 5, 5).unwrap_err().code(),
        "LEV-011"
    );
}

#[test]
fn baseline_binding_mismatch_is_refused() {
    let baseline = example_binding();
    let mut divergent = baseline.clone();
    divergent.family_version = 9;
    assert_eq!(
        reject_baseline_binding_mismatch(&divergent, &baseline)
            .unwrap_err()
            .code(),
        "LEV-009"
    );
    reject_baseline_binding_mismatch(&baseline, &baseline).unwrap();
}

#[test]
fn cross_contract_checks_have_exactly_one_typed_block() {
    assert_eq!(P17_CROSS_CONTRACT_CHECKS.len(), 16);
    let blocked = run_p17_cross_contract_checks();
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].check_id, "CC17-05");
    assert_eq!(
        blocked[0].status,
        CrossContractStatus::BlockedMissingMachineContract
    );
}

// ---------------------------------------------------------------------------
// E. Candidate / EventKey (checklist 38-45)
// ---------------------------------------------------------------------------

#[test]
fn checklist_38_40_candidate_forgery_is_always_refused() {
    assert_eq!(CANDIDATE_FORGERY_SCENARIOS.len(), 8);
    for row in CANDIDATE_FORGERY_SCENARIOS {
        assert_eq!(row.expected_code, "LEV-013");
        let error = reject_candidate_version_claim(true, row.scenario).unwrap_err();
        assert_eq!(error.code(), "LEV-013");
    }
    reject_candidate_version_claim(false, "CF-01").unwrap();
}

#[test]
fn checklist_38_inherited_candidate_forbidden_fields_stay_enforced() {
    // P17 task §11.2: the six canonical-only fields remain refused by the
    // P15 guard; P17 adds version authority on top without duplicating it.
    use af_spec::runtime_schema_closure::validate_candidate_fields;
    for forbidden in [
        "event_id",
        "journal_seq",
        "logical_time",
        "committed_at",
        "journal_writer_fence",
        "payload_digest",
    ] {
        let error = validate_candidate_fields(
            &[forbidden],
            &af_spec::JOURNAL_EVENT_FAMILY,
            Some("RunStarted"),
        )
        .expect_err("candidate-declared canonical field must be refused");
        assert_eq!(error.code(), "SCV-007", "{forbidden}");
    }
}

#[test]
fn checklist_41_43_eventkey_excludes_delivery_and_owner_context() {
    verify_eventkey_review(LOGICAL_EVENT_KEY_FIELDS).unwrap();
    for forbidden in P17_EVENT_KEY_EXCLUSIONS {
        let error = verify_eventkey_review(&["run_id", forbidden]).unwrap_err();
        assert_eq!(error.code(), "LEV-014", "{forbidden} must be refused");
    }
    // owner_generation is the P17 addition to the P16 delivery set.
    assert!(P17_EVENT_KEY_EXCLUSIONS.contains(&"owner_generation"));
    assert_eq!(P17_EVENT_KEY_EXCLUSIONS.len(), 7);
}

#[test]
fn checklist_44_45_idempotency_invariants_are_complete() {
    assert_eq!(EVENTKEY_IDEMPOTENCY_INVARIANTS.len(), 9);
    let effects: Vec<&str> = EVENTKEY_IDEMPOTENCY_INVARIANTS
        .iter()
        .map(|row| row.expected_effect)
        .collect();
    assert!(effects.contains(&"DUPLICATE"));
    assert!(effects.contains(&"CONFLICT"));
    assert!(effects.contains(&"REJECTED_EVENT_ID_IS_NOT_EVENT_KEY"));
}

// ---------------------------------------------------------------------------
// F. Governance / regression (checklist 46-52)
// ---------------------------------------------------------------------------

#[test]
fn checklist_46_51_maturity_and_release_gates_stay_closed() {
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
    let closure = af_spec::runtime_closure::closure_counts();
    assert_eq!(
        closure
            .get(&af_spec::runtime_closure::FieldClosureState::FieldClosed)
            .copied()
            .unwrap_or(0),
        0
    );
    let approval = af_spec::runtime_version_wire_binding::approval_evidence_p17_json();
    assert!(approval.contains("\"ratified_decisions\": 0"));
    assert!(approval.contains("\"machine_registered\": 0"));
    assert!(approval.contains("\"field_closed\": 0"));
    assert!(approval.contains("RELEASE_BLOCKED"));
}

#[test]
fn checklist_52_full_layer_validates_clean() {
    assert!(validate_lockgraph_preflight().is_empty());
    assert_eq!(APPROVAL_EVIDENCE_P17.len(), 6);
}

#[test]
fn projections_match_embedded_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-lockgraph-preflight");
    assert_eq!(
        std::fs::read_to_string(dir.join("entry-surfaces.draft.json")).unwrap(),
        af_spec::runtime_lockgraph_entry_audit::entry_surfaces_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("edge-identity.draft.json")).unwrap(),
        af_spec::runtime_lockgraph_entry_audit::edge_identity_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("patch-impact.draft.json")).unwrap(),
        af_spec::runtime_contract_preflight::patch_impact_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("version-wire-binding.draft.json")).unwrap(),
        af_spec::runtime_version_wire_binding::version_wire_binding_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("baseline-replay.draft.json")).unwrap(),
        af_spec::runtime_version_wire_binding::baseline_replay_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("eventkey-review.draft.json")).unwrap(),
        af_spec::runtime_version_wire_binding::eventkey_review_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("approval-evidence-p17.draft.json")).unwrap(),
        af_spec::runtime_version_wire_binding::approval_evidence_p17_json()
    );
}

// ---------------------------------------------------------------------------
// Independent oracle + tamper negatives
// ---------------------------------------------------------------------------

#[test]
fn independent_expected_passes() {
    let verdicts = run_lockgraph_preflight_oracle(&repo_root()).expect("corpus loads");
    assert_eq!(verdicts.len(), 55);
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
        if case["case_id"] == "ENT-D3" {
            case["expected"]["expected_verdict"] = serde_json::json!("BOGUS_VERDICT");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = run_lockgraph_preflight_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("af-spec-rust-lockgraph-preflight (forbidden)");
    write_corpus(&dir, &corpus);
    let error = run_lockgraph_preflight_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "LEV-015");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = run_lockgraph_preflight_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "LEV-015");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = run_lockgraph_preflight_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "LEV-015");
}
