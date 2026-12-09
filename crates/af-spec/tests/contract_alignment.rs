//! P16 contract alignment tests.
//!
//! Covers the ACV diagnostic family, the NORMALIZE preconditions and
//! properties, the three-scope version/replay model, the EventKey/DeliveryId
//! boundary and the independent oracle (task §15/§20). Negative cases assert
//! concrete stable codes, never just "some failure".

use af_spec::runtime_contract_alignment::{
    self, AcvError, EXPECTED_DIGEST_RELATIONS, EdgeRelationship, P16_DIRECTIONS,
    REVISED_EVENT_KEY_FIELDS,
};
use af_spec::runtime_schema_closure::{DuplicatePolicy, SimEdge, simulator_fixtures};
use af_spec::runtime_version_replay::{
    self, REPLAY_SCENARIOS, ReplayArtifact, ReplayVerdict, VersionBinding,
};
use af_spec::runtime_version_scope::{VersionRegistryCandidate, VersionScope};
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
    let dir = std::env::temp_dir().join(format!("af-spec-p16-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-contract-alignment/contract-alignment-oracle.json",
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
// Direction authorization (ACV-001/002)
// ---------------------------------------------------------------------------

#[test]
fn p16_directions_are_registered_and_not_ratified() {
    let decisions: Vec<&str> = P16_DIRECTIONS
        .iter()
        .map(|direction| direction.decision_id)
        .collect();
    assert!(decisions.contains(&"ND-02"));
    assert!(decisions.contains(&"ND-11"));
    for direction in P16_DIRECTIONS {
        assert_eq!(
            direction.authorization,
            af_spec::runtime_schema_closure::DirectionAuthorization::DesignDirectionAuthorized
        );
        assert!(!direction.scope_denied.is_empty());
    }
    // Ratified claims are rejected (ACV-002); unknown decisions are ACV-001.
    let ratified = runtime_contract_alignment::check_p16_direction("ND-02", true).unwrap_err();
    assert_eq!(ratified.code(), "ACV-002");
    let unknown = runtime_contract_alignment::check_p16_direction("ND-09", false).unwrap_err();
    assert_eq!(unknown.code(), "ACV-001");
    runtime_contract_alignment::check_p16_direction("ND-02", false)
        .expect("non-ratified direction claim is allowed");
}

// ---------------------------------------------------------------------------
// Edge identity (ACV-003) and relationship classification (ACV-004/005)
// ---------------------------------------------------------------------------

#[test]
fn edge_identity_remains_explicitly_incomplete() {
    assert!(!runtime_contract_alignment::edge_identity_complete());
    let undecided = runtime_contract_alignment::undecided_identity_components();
    assert!(undecided.contains(&"dependency_kind"));
    assert!(undecided.contains(&"resolution_constraints"));
    assert!(undecided.contains(&"semantic_qualifiers"));
    assert!(undecided.contains(&"source_declaration"));
    assert!(!undecided.is_empty());
}

#[test]
fn identical_duplicates_and_conflicts_are_distinguished() {
    let left = SimEdge::new("t-root", &["d-a", "d-a"]);
    let identical = SimEdge::new("t-root", &["d-a", "d-a"]);
    let conflict = SimEdge::new("t-root", &["d-b"]);
    assert_eq!(
        runtime_contract_alignment::classify_relationship(&left, &identical),
        EdgeRelationship::IdenticalDuplicate
    );
    assert_eq!(
        runtime_contract_alignment::classify_relationship(&left, &conflict),
        EdgeRelationship::Conflicting
    );
    let distinct = SimEdge::new("t-other", &["d-x"]);
    assert_eq!(
        runtime_contract_alignment::classify_relationship(&left, &distinct),
        EdgeRelationship::CompatibleDistinct
    );
}

#[test]
fn normalization_refuses_conflicts_before_dedup() {
    let conflicting = vec![
        SimEdge::new("t-root", &["d-a"]),
        SimEdge::new("t-root", &["d-b"]),
        SimEdge::new("d-a", &[]),
        SimEdge::new("d-b", &[]),
    ];
    let outcome = runtime_contract_alignment::normalize_edges(&conflicting);
    assert!(outcome.verdict.starts_with("REFUSED_"));
    assert!(outcome.edges.is_empty());
    assert!(runtime_contract_alignment::non_identical_same_target_is_refused());
}

#[test]
fn normalization_properties_hold_on_g2() {
    let g2 = simulator_fixtures()
        .into_iter()
        .find(|(label, _)| *label == "G2_EXACT_DUPLICATE")
        .expect("G2 fixture")
        .1;
    assert!(runtime_contract_alignment::normalize_is_idempotent(&g2));
    assert!(runtime_contract_alignment::normalize_is_permutation_invariant(&g2));
    assert!(runtime_contract_alignment::normalize_ignores_multiplicity(
        &g2
    ));
    let outcome = runtime_contract_alignment::normalize_edges(&g2);
    assert_eq!(outcome.verdict, "NORMALIZED");
    let root = outcome
        .edges
        .iter()
        .find(|edge| edge.target == "t-root")
        .unwrap();
    assert_eq!(root.dependencies, vec!["d-a", "d-b"]);
}

#[test]
fn cycles_and_self_dependencies_are_refused() {
    let self_dep = vec![SimEdge::new("t-root", &["t-root"])];
    assert_eq!(
        runtime_contract_alignment::normalize_edges(&self_dep).verdict,
        "REFUSED_INVALID_GRAPH"
    );
    let cycle = vec![SimEdge::new("t-a", &["t-b"]), SimEdge::new("t-b", &["t-a"])];
    assert_eq!(
        runtime_contract_alignment::normalize_edges(&cycle).verdict,
        "REFUSED_INVALID_GRAPH"
    );
    let empty = runtime_contract_alignment::normalize_edges(&[]);
    assert_eq!(empty.verdict, "NORMALIZED");
    assert!(empty.edges.is_empty());
}

#[test]
fn conflicts_are_never_masked() {
    let fixture = af_spec::runtime_schema_closure::conflicting_record_fixture();
    assert!(runtime_contract_alignment::conflicts_are_never_masked(
        &fixture
    ));
}

// ---------------------------------------------------------------------------
// Evidence classes and the review-only alignment patch (ACV-006/007)
// ---------------------------------------------------------------------------

#[test]
fn simulated_and_actual_evidence_classes_never_mix() {
    use runtime_contract_alignment::DigestEvidenceClass;
    let mismatch = runtime_contract_alignment::require_evidence_class(
        DigestEvidenceClass::SimulatedClosureIdentity,
        DigestEvidenceClass::ActualLockGraphDigest,
    )
    .unwrap_err();
    assert_eq!(mismatch.code(), "ACV-007");
    runtime_contract_alignment::require_evidence_class(
        DigestEvidenceClass::ActualPlanCoreDigest,
        DigestEvidenceClass::ActualPlanCoreDigest,
    )
    .expect("same class is valid");
    runtime_contract_alignment::alignment_patch_stays_review_only().expect("patch stays unapplied");
}

#[test]
fn digest_relations_cover_g_a_g_b_g_c() {
    let fixtures: Vec<&str> = EXPECTED_DIGEST_RELATIONS
        .iter()
        .map(|record| record.fixture)
        .collect();
    for fixture in ["G-A", "G-B", "G-C"] {
        assert!(fixtures.contains(&fixture), "missing fixture {fixture}");
    }
    let gb_lock = EXPECTED_DIGEST_RELATIONS
        .iter()
        .find(|record| {
            record.fixture == "G-B"
                && record.evidence_class
                    == runtime_contract_alignment::DigestEvidenceClass::ActualLockGraphDigest
        })
        .unwrap();
    assert_eq!(gb_lock.observed_relation, "EDGE_MATERIAL_EQUAL");
}

// ---------------------------------------------------------------------------
// Three-scope version contract (ACV-008/009/010/011)
// ---------------------------------------------------------------------------

#[test]
fn three_scopes_stay_separate() {
    assert_eq!(VersionScope::ALL.len(), 3);
    runtime_version_replay::reject_merged_scopes(1, 1, 1)
        .expect("three distinct scopes never merge");
    let projection = runtime_version_replay::version_replay_json();
    assert!(projection.contains("\"scopes_merged\": false"));
}

#[test]
fn replay_scenarios_r1_to_r10_are_complete() {
    assert_eq!(REPLAY_SCENARIOS.len(), 10);
    let ids: Vec<&str> = REPLAY_SCENARIOS.iter().map(|row| row.scenario).collect();
    for scenario in ["R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10"] {
        assert!(ids.contains(&scenario));
    }
}

fn replay_registry() -> VersionRegistryCandidate {
    VersionRegistryCandidate::new()
        .with_family(1)
        .with_envelope(1)
        .with_envelope(2)
        .with_payload("TaskAttemptStarted", 1)
        .with_payload("TaskAttemptStarted", 2)
        .with_payload("LegacyEvent", 2)
        .with_family_envelope(1, 1)
        .with_upcaster("LegacyEvent", 1)
}

#[test]
fn replay_verdicts_match_the_r1_r10_table() {
    let registry = replay_registry();
    let known = VersionBinding::new(1, 1, "TaskAttemptStarted", 2, "baseline-7");
    assert_eq!(
        runtime_version_replay::evaluate_replay(&registry, &known, ReplayArtifact::JournalEvent),
        ReplayVerdict::ReplayProceed
    );
    let unknown_payload = VersionBinding::new(1, 1, "TaskAttemptStarted", 9, "baseline-7");
    assert_eq!(
        runtime_version_replay::evaluate_replay(
            &registry,
            &unknown_payload,
            ReplayArtifact::JournalEvent
        ),
        ReplayVerdict::HardFail
    );
    // Unknown checkpoint falls back; unknown journal event hard fails.
    assert_eq!(
        runtime_version_replay::evaluate_replay(
            &registry,
            &unknown_payload,
            ReplayArtifact::Checkpoint
        ),
        ReplayVerdict::CheckpointRejectedFallback
    );
    // Upcast path requires the binding to reference the registered upcaster.
    let legacy_no_ref = VersionBinding::new(1, 1, "LegacyEvent", 1, "baseline-7");
    assert_eq!(
        runtime_version_replay::evaluate_replay(
            &registry,
            &legacy_no_ref,
            ReplayArtifact::JournalEvent
        ),
        ReplayVerdict::HardFail,
        "no silent conversion without a binding-level upcaster reference"
    );
    let mut legacy_with_ref = legacy_no_ref.clone();
    legacy_with_ref.upcaster_reference = Some("upcaster:LegacyEvent:1".to_string());
    assert_eq!(
        runtime_version_replay::evaluate_replay(
            &registry,
            &legacy_with_ref,
            ReplayArtifact::JournalEvent
        ),
        ReplayVerdict::UpcastRequired
    );
    // Unknown family refuses history open.
    let bad_family = VersionBinding::new(7, 1, "TaskAttemptStarted", 1, "baseline-7");
    assert_eq!(
        runtime_version_replay::evaluate_replay(
            &registry,
            &bad_family,
            ReplayArtifact::JournalEvent
        ),
        ReplayVerdict::RejectUnsupportedFamily
    );
}

#[test]
fn mutable_latest_and_draft_tokens_are_rejected() {
    let mutable = VersionBinding::new(1, 1, "TaskAttemptStarted", 1, "mutable-latest");
    let error = runtime_version_replay::reject_mutable_latest(&mutable).unwrap_err();
    assert_eq!(error.code(), "ACV-010");
    let safe = VersionBinding::new(1, 1, "TaskAttemptStarted", 1, "baseline-7");
    runtime_version_replay::reject_mutable_latest(&safe).expect("pinned baseline is allowed");
    for token in ["0-draft", "1-draft"] {
        let error = runtime_version_replay::reject_draft_replay(token).unwrap_err();
        assert_eq!(error.code(), "ACV-009");
    }
}

// ---------------------------------------------------------------------------
// EventKey / DeliveryId boundary (ACV-013)
// ---------------------------------------------------------------------------

#[test]
fn delivery_metadata_never_enters_event_key() {
    runtime_contract_alignment::verify_event_key_boundary(REVISED_EVENT_KEY_FIELDS)
        .expect("revised logical fields are clean");
    for delivery_field in runtime_contract_alignment::DELIVERY_ENVELOPE_FIELDS {
        let error =
            runtime_contract_alignment::verify_event_key_boundary(&["run_id", delivery_field])
                .unwrap_err();
        assert_eq!(error.code(), "ACV-013");
        assert!(matches!(error, AcvError::DeliveryIdInEventKey { .. }));
    }
}

#[test]
fn logical_key_is_stable_under_delivery_and_owner_changes() {
    let key = "run-7/epoch-2/occ-3";
    assert!(runtime_contract_alignment::logical_key_invariant(key, key));
    assert!(!runtime_contract_alignment::logical_key_invariant(
        key,
        "run-7/epoch-3/occ-3"
    ));
    // The P15 revision diff is recorded without mutating the P15 projection.
    assert!(!runtime_contract_alignment::P15_EVENT_KEY_REVISION_DIFF.is_empty());
}

// ---------------------------------------------------------------------------
// Cross-contract checker and master validator
// ---------------------------------------------------------------------------

#[test]
fn cross_contract_checks_have_no_unexpected_failures() {
    let verdicts = runtime_contract_alignment::run_cross_contract_checks();
    assert_eq!(
        verdicts.len(),
        runtime_contract_alignment::CROSS_CONTRACT_CHECKS.len()
    );
    assert_eq!(verdicts.len(), 12);
    let blocked: Vec<_> = verdicts
        .iter()
        .filter(|verdict| verdict.verdict == "BLOCKED_MISSING_MACHINE_CONTRACT")
        .collect();
    assert_eq!(blocked.len(), 1, "only CC-04 lacks a machine contract");
    assert_eq!(blocked[0].check_id, "CC-04");
    assert!(
        verdicts
            .iter()
            .filter(|verdict| verdict.verdict == "PASS")
            .count()
            == 11
    );
}

#[test]
fn full_contract_alignment_validates_clean() {
    let errors = runtime_contract_alignment::validate_contract_alignment(&repo_root(), &context());
    assert!(errors.is_empty(), "{errors:?}");
}

// ---------------------------------------------------------------------------
// Independent oracle (ACV-014) and tamper cases
// ---------------------------------------------------------------------------

#[test]
fn independent_expected_passes() {
    let verdicts = runtime_contract_alignment::run_contract_alignment_oracle(&repo_root())
        .expect("corpus loads");
    assert_eq!(verdicts.len(), 43);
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
        if case["case_id"] == "NORM-01" {
            case["expected_verdict"] = serde_json::json!("NORMALIZED_BOGUS");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_contract_alignment::run_contract_alignment_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("af-spec-rust-contract-alignment (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_contract_alignment::run_contract_alignment_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ACV-014");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_contract_alignment::run_contract_alignment_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ACV-014");
}

#[test]
fn release_gate_and_p15_projections_remain_intact() {
    // ACV-015/016: no registration mutation and the release gate stays closed.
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
    // P15 duplicate policy simulator still behaves (no second simulator created).
    assert_eq!(DuplicatePolicy::ALL.len(), 3);
}

#[test]
fn projections_match_embedded_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-contract-alignment");
    assert_eq!(
        std::fs::read_to_string(dir.join("duplicate-normalization.draft.json")).unwrap(),
        runtime_contract_alignment::duplicate_normalization_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("digest-propagation.draft.json")).unwrap(),
        runtime_contract_alignment::digest_propagation_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("event-key-boundary.draft.json")).unwrap(),
        runtime_contract_alignment::event_key_boundary_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("replay-safety.draft.json")).unwrap(),
        runtime_version_replay::version_replay_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("contract-alignment.draft.json")).unwrap(),
        runtime_contract_alignment::contract_alignment_json()
    );
}
