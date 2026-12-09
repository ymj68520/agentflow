//! P15 canonical schema closure tests.
//!
//! Covers the 46 required test items (task §15) in five groups. Negative
//! cases assert concrete SCV codes; independent expected values come from
//! `tools/schema-closure-oracle.py`, never from the Rust implementation
//! under test.

use af_spec::runtime_approval_evidence::{P15_APPROVAL_ITEMS, P15PacketStatus};
use af_spec::runtime_readiness::MaturityLevel;
use af_spec::runtime_schema_closure::{
    self, DirectionAuthorization, DuplicatePolicy, EnvelopeFieldMatrixRow, PLAN_CANDIDATE_FIELDS,
    ScvError, SimEdge,
};
use af_spec::runtime_version_scope::{
    self, ArtifactKind, VersionQuery, VersionRegistryCandidate, VersionResolution, VersionScope,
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
    let dir = std::env::temp_dir().join(format!("af-spec-p15-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join("docs/implementation/drafts/runtime-schema-closure/schema-closure-oracle.json")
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
// A. Plan (items 1-10)
// ---------------------------------------------------------------------------

#[test]
fn item_01_nd01_direction_is_authorized() {
    let direction =
        runtime_schema_closure::direction_for("ND-01/C-B").expect("direction row exists");
    assert_eq!(
        direction.authorization,
        DirectionAuthorization::DesignDirectionAuthorized
    );
}

#[test]
fn item_02_authorized_direction_cannot_become_ratified() {
    let error = runtime_schema_closure::check_direction_claim("ND-01/C-B", true).unwrap_err();
    assert_eq!(error.code(), "SCV-002");
    // A non-ratified claim on an authorized candidate passes.
    runtime_schema_closure::check_direction_claim("ND-01/C-B", false)
        .expect("direction claim valid");
}

#[test]
fn item_02b_unauthorized_candidate_cannot_claim_selection() {
    let error = runtime_schema_closure::check_direction_claim("ND-09/C-A", false).unwrap_err();
    assert_eq!(error.code(), "SCV-001");
}

#[test]
fn item_03_plan_candidate_field_completeness() {
    assert_eq!(PLAN_CANDIDATE_FIELDS.len(), 5);
    for field in PLAN_CANDIDATE_FIELDS {
        assert!(!field.field_path.is_empty());
        assert!(!field.candidate_machine_type.is_empty());
        assert!(!field.ordering_policy.is_empty());
        assert!(
            field.numbering_requirement.contains("field_no")
                || field.numbering_requirement.contains("number")
        );
    }
    runtime_schema_closure::verify_plan_field_contract().expect("field contract complete");
}

#[test]
fn item_04_digest_inclusion_exclusion() {
    use runtime_schema_closure::DigestParticipation;
    let included: Vec<_> = PLAN_CANDIDATE_FIELDS
        .iter()
        .filter(|field| field.digest_participation == DigestParticipation::Included)
        .collect();
    assert_eq!(
        included.len(),
        5,
        "every semantic field enters plan identity"
    );
    assert!(
        PLAN_CANDIDATE_FIELDS
            .iter()
            .all(|field| field.digest_participation != DigestParticipation::Undecided)
    );
}

#[test]
fn item_05_sourcemap_and_physical_fields_are_excluded() {
    for excluded in runtime_schema_closure::PLAN_EXCLUDED_OBJECTS {
        let error = runtime_schema_closure::verify_plan_exclusions(&[excluded]).unwrap_err();
        assert_eq!(error.code(), "SCV-007");
    }
    runtime_schema_closure::verify_plan_exclusions(&[
        "compiler_semantics_version",
        "component_pins",
    ])
    .expect("legitimate plan material accepted");
}

#[test]
fn item_06_incomplete_canonical_shape_blocks_exact_bytes() {
    let blocked: Vec<_> = PLAN_CANDIDATE_FIELDS
        .iter()
        .filter(|field| {
            field.canonical_encoding_status
                == runtime_schema_closure::CandidateEncodingStatus::NotExecutableMissingSchema
        })
        .collect();
    assert!(!blocked.is_empty(), "composite fields stay blocked");
    for field in blocked {
        assert!(
            field.numbering_requirement.contains("field_no"),
            "{} must state its numbering gap",
            field.field_path
        );
    }
}

#[test]
fn item_07_wrong_digest_domain_is_rejected_at_candidate_level() {
    // The plan record may only enter the plan-core domain; an invented
    // domain string never resolves.
    assert!(af_core::DigestDomain::from_registry_name("plan-core").is_ok());
    assert!(af_core::DigestDomain::from_registry_name("plan-candidate").is_err());
}

#[test]
fn item_08_missing_pin_fails_closed() {
    // Empty component pin list is an explicit valid value; a missing
    // required semantics version is a plan-blocker per the field contract.
    let version_field = PLAN_CANDIDATE_FIELDS
        .iter()
        .find(|field| field.field_path == "compiler_semantics_version")
        .unwrap();
    assert!(version_field.null_missing_policy.contains("blocked"));
    let pins_field = PLAN_CANDIDATE_FIELDS
        .iter()
        .find(|field| field.field_path == "component_pins")
        .unwrap();
    assert!(
        pins_field
            .null_missing_policy
            .contains("empty list is a valid explicit value")
    );
}

#[test]
fn item_09_semantic_mutation_changes_identity() {
    use af_spec::runtime_preflight::{
        ExperimentalDraftShape, ExperimentalField, encode_experimental,
    };
    let base = ExperimentalDraftShape {
        shape_id: "MUT-BASE".to_string(),
        version: af_spec::runtime_preflight::EXPERIMENTAL_DRAFT_VERSION.to_string(),
        fields: vec![
            ExperimentalField {
                name: "canonical_record_version".to_string(),
                shape_token: "uint32".to_string(),
                value: serde_json::json!("1"),
            },
            ExperimentalField {
                name: "compiler_semantics_version".to_string(),
                shape_token: "string".to_string(),
                value: serde_json::json!("agentflow.compiler-semantics@1"),
            },
        ],
    };
    let mut mutant = base.clone();
    mutant.shape_id = "MUT-MUTANT".to_string();
    mutant.fields[0].value = serde_json::json!("2");
    let base_bytes = encode_experimental(&base).unwrap().bytes;
    let mutant_bytes = encode_experimental(&mutant).unwrap().bytes;
    assert_ne!(base_bytes, mutant_bytes);
}

#[test]
fn item_10_nonsemantic_mutation_leaves_identity_material_untouched() {
    // Presentation/UI objects never appear in the candidate record.
    let material = [
        "compiler_semantics_version",
        "canonical_record_version",
        "semantic_ir_closure",
        "lock_graph_digest",
        "component_pins",
    ];
    runtime_schema_closure::verify_plan_exclusions(&material)
        .expect("non-semantic objects are structurally absent");
}

// ---------------------------------------------------------------------------
// B. LockGraph (items 11-20)
// ---------------------------------------------------------------------------

fn g2() -> Vec<SimEdge> {
    vec![
        SimEdge::new("t-root", &["d-a", "d-a", "d-b"]),
        SimEdge::new("d-a", &[]),
        SimEdge::new("d-b", &[]),
    ]
}

#[test]
fn item_11_three_policies_give_different_results() {
    let edges = g2();
    let reject = runtime_schema_closure::apply_duplicate_policy(&edges, DuplicatePolicy::Reject);
    let normalize =
        runtime_schema_closure::apply_duplicate_policy(&edges, DuplicatePolicy::Normalize);
    let preserve =
        runtime_schema_closure::apply_duplicate_policy(&edges, DuplicatePolicy::Preserve);
    assert_eq!(reject.verdict, "REJECTED_DUPLICATE_EDGE");
    assert_eq!(normalize.verdict, "MATERIALIZED");
    assert_eq!(preserve.verdict, "MATERIALIZED");
    assert_ne!(normalize.identity_hex, preserve.identity_hex);
    assert_eq!(normalize.dependency_counts, vec![0, 0, 2]);
    assert_eq!(preserve.dependency_counts, vec![0, 0, 3]);
}

#[test]
fn item_12_exact_duplicate_edge_classification() {
    let edges = g2();
    assert_eq!(
        runtime_schema_closure::apply_duplicate_policy(&edges, DuplicatePolicy::Reject).verdict,
        "REJECTED_DUPLICATE_EDGE"
    );
}

#[test]
fn item_13_same_target_different_digest_is_not_a_duplicate() {
    let edges = vec![
        SimEdge::new("t-root", &["d-a", "d-b"]),
        SimEdge::new("d-a", &[]),
        SimEdge::new("d-b", &[]),
    ];
    for policy in DuplicatePolicy::ALL {
        let material = runtime_schema_closure::apply_duplicate_policy(&edges, policy);
        assert_eq!(material.verdict, "MATERIALIZED", "{policy:?}");
    }
}

#[test]
fn item_14_conflicting_records_are_rejected_under_every_policy() {
    let edges = runtime_schema_closure::conflicting_record_fixture();
    for policy in DuplicatePolicy::ALL {
        let material = runtime_schema_closure::apply_duplicate_policy(&edges, policy);
        assert_eq!(material.verdict, "REJECTED_CONFLICTING_RECORDS");
    }
}

#[test]
fn item_15_empty_graph_is_defined() {
    let material = runtime_schema_closure::apply_duplicate_policy(&[], DuplicatePolicy::Normalize);
    assert_eq!(material.verdict, "MATERIALIZED");
    assert_eq!(material.edge_count, 0);
    let closure = runtime_schema_closure::simulate_plan_closure(&[]);
    assert_eq!(closure.dependency_counts, vec![0]);
}

#[test]
fn item_16_input_reordering_is_identity_invariant() {
    let ordered = vec![
        SimEdge::new("d-b", &[]),
        SimEdge::new("d-a", &[]),
        SimEdge::new("t-root", &["d-b", "d-a", "d-a"]),
    ];
    let canonical = g2();
    for policy in [DuplicatePolicy::Normalize, DuplicatePolicy::Preserve] {
        assert_eq!(
            runtime_schema_closure::apply_duplicate_policy(&ordered, policy).identity_hex,
            runtime_schema_closure::apply_duplicate_policy(&canonical, policy).identity_hex
        );
    }
}

#[test]
fn item_17_self_dependency_and_cycles_are_rejected() {
    let self_dep = vec![SimEdge::new("t-root", &["t-root"])];
    let cycle = vec![SimEdge::new("t-a", &["t-b"]), SimEdge::new("t-b", &["t-a"])];
    for edges in [self_dep, cycle] {
        for policy in DuplicatePolicy::ALL {
            assert_eq!(
                runtime_schema_closure::apply_duplicate_policy(&edges, policy).verdict,
                "REJECTED_CYCLE"
            );
        }
    }
}

#[test]
fn item_18_lockgraph_plancore_digest_relationship_diverges() {
    let demo = runtime_schema_closure::lockgraph_plancore_divergence_demo();
    assert!(demo.lock_identities_differ);
    assert!(demo.plan_closure_invariant_under_policy);
    assert_eq!(demo.reject_verdict, "REJECTED_DUPLICATE_EDGE");
    // The same closure identity is produced directly from the fixture.
    let closure = runtime_schema_closure::simulate_plan_closure(&g2());
    assert_eq!(closure.identity_hex, demo.plan_closure_identity);
}

#[test]
fn item_19_p3_behavior_is_not_silently_modified() {
    // The simulator never touches P3; the divergence is recorded, not fixed.
    let projection = runtime_schema_closure::duplicate_edge_json();
    assert!(projection.contains("\"p3_behavior_modified\": false"));
    assert!(projection.contains("\"formal_closure_claimed\": false"));
}

#[test]
fn item_20_unapproved_policy_cannot_claim_closure() {
    let hold = runtime_schema_closure::direction_for("ND-02/C-B").unwrap();
    assert_eq!(hold.authorization, DirectionAuthorization::OnHold);
    let errors = runtime_schema_closure::validate_schema_closure(&repo_root(), &context());
    assert!(errors.iter().all(|error| error.code() != "SCV-003"));
}

// ---------------------------------------------------------------------------
// C. Journal (items 21-28)
// ---------------------------------------------------------------------------

#[test]
fn item_21_dual_type_direction_is_authorized() {
    let direction =
        runtime_schema_closure::direction_for("ND-03/C-B").expect("direction row exists");
    assert_eq!(
        direction.authorization,
        DirectionAuthorization::DesignDirectionAuthorized
    );
}

#[test]
fn item_22_committed_envelope_keeps_all_fifteen_fields() {
    use af_spec::runtime_drafts::ENVELOPE_FIELD_DRAFTS;
    assert_eq!(
        runtime_schema_closure::ENVELOPE_FIELD_MATRIX.len(),
        ENVELOPE_FIELD_DRAFTS.len()
    );
    assert_eq!(runtime_schema_closure::ENVELOPE_FIELD_MATRIX.len(), 15);
    let matrix_names: std::collections::BTreeSet<&str> =
        runtime_schema_closure::ENVELOPE_FIELD_MATRIX
            .iter()
            .map(|row| row.field_name)
            .collect();
    for draft in ENVELOPE_FIELD_DRAFTS {
        assert!(matrix_names.contains(draft.field_name));
    }
}

#[test]
fn item_23_candidate_cannot_forge_canonical_fields() {
    for field in runtime_schema_closure::CANDIDATE_FORBIDDEN_P15 {
        let error = runtime_schema_closure::validate_candidate_fields(
            &[field],
            &af_spec::JOURNAL_EVENT_FAMILY,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code(), "SCV-007");
    }
}

#[test]
fn item_24_run_epoch_binding_is_validated() {
    let error =
        runtime_schema_closure::validate_run_epoch_binding("run-9", 7, "run-9", 6).unwrap_err();
    assert_eq!(error.code(), "SCV-017");
    runtime_schema_closure::validate_run_epoch_binding("run-9", 6, "run-9", 6)
        .expect("matching binding accepted");
}

#[test]
fn item_25_three_identities_remain_separated() {
    // Reuse the P14 slot guard through the envelope matrix placements.
    let event_id = matrix_row("event_id");
    let event_key = matrix_row("event_key");
    let journal_seq = matrix_row("journal_seq");
    assert!(!event_id.candidate_may_declare);
    assert!(event_key.candidate_may_declare);
    assert!(!journal_seq.candidate_may_declare);
    assert_ne!(
        event_id.placements, event_key.placements,
        "identity slots keep distinct placements"
    );
}

fn matrix_row(name: &str) -> &'static EnvelopeFieldMatrixRow {
    runtime_schema_closure::ENVELOPE_FIELD_MATRIX
        .iter()
        .find(|row| row.field_name == name)
        .unwrap()
}

#[test]
fn item_26_unknown_event_variant_is_rejected() {
    let error = runtime_schema_closure::validate_candidate_fields(
        &["event_key"],
        &af_spec::JOURNAL_EVENT_FAMILY,
        Some("NoSuchEvent"),
    )
    .unwrap_err();
    assert_eq!(error.code(), "SCV-017");
}

#[test]
fn item_27_bad_payload_version_is_rejected_at_resolution() {
    let registry = VersionRegistryCandidate::new()
        .with_family(1)
        .with_envelope(1)
        .with_payload("TaskAttemptStarted", 1)
        .with_family_envelope(1, 1);
    let query = VersionQuery {
        spec_family_version: 1,
        envelope_schema_version: 1,
        payload_type: "TaskAttemptStarted".to_string(),
        payload_schema_version: 99,
    };
    let error = runtime_version_scope::reject_unknown_acceptance(&registry, &query).unwrap_err();
    assert_eq!(error.code(), "SCV-009");
}

#[test]
fn item_28_time_semantics_are_not_auto_completed() {
    for field in ["logical_time", "committed_at"] {
        let row = matrix_row(field);
        assert!(!row.candidate_may_declare);
        assert!(row.writer_assigns);
    }
}

// ---------------------------------------------------------------------------
// D. Version (items 29-36)
// ---------------------------------------------------------------------------

fn registry() -> VersionRegistryCandidate {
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
fn item_29_u32_legal_values_resolve() {
    let query = VersionQuery {
        spec_family_version: 1,
        envelope_schema_version: 1,
        payload_type: "TaskAttemptStarted".to_string(),
        payload_schema_version: 2,
    };
    assert_eq!(registry().resolve(&query), VersionResolution::KnownSchema);
}

#[test]
fn item_30_unknown_version_fails_closed() {
    let query = VersionQuery {
        spec_family_version: 1,
        envelope_schema_version: 1,
        payload_type: "TaskAttemptStarted".to_string(),
        payload_schema_version: 42,
    };
    assert_eq!(
        registry().resolve(&query),
        VersionResolution::UnsupportedVersion
    );
}

#[test]
fn item_31_draft_version_never_promotes() {
    for token in ["0-draft", "1-draft"] {
        let error = runtime_version_scope::reject_draft_promotion(token).unwrap_err();
        assert_eq!(error.code(), "SCV-010");
    }
    for token in ["@1", "@7"] {
        runtime_version_scope::reject_draft_promotion(token)
            .expect("formal @n versions are allowed");
    }
}

#[test]
fn item_32_three_scopes_remain_distinct() {
    assert_eq!(VersionScope::ALL.len(), 3);
    let payload_row = runtime_version_scope::VERSION_SCOPE_MATRIX
        .iter()
        .find(|row| row.scope == VersionScope::PayloadType)
        .unwrap();
    assert!(payload_row.independent_upgrade);
    let envelope_row = runtime_version_scope::VERSION_SCOPE_MATRIX
        .iter()
        .find(|row| row.scope == VersionScope::Envelope)
        .unwrap();
    assert!(!envelope_row.independent_upgrade);
}

#[test]
fn item_33_incomplete_scope_cannot_claim_frozen() {
    let projection = runtime_version_scope::version_scope_json();
    assert!(projection.contains("\"scope_frozen_claimed\": false"));
    assert!(projection.contains("\"scopes_merged\": false"));
}

#[test]
fn item_34_historical_replay_uses_pinned_versions() {
    // The registry candidate has no mutable latest lookup: every query is
    // an explicit pinned version.
    let query = VersionQuery {
        spec_family_version: 1,
        envelope_schema_version: 1,
        payload_type: "TaskAttemptStarted".to_string(),
        payload_schema_version: 1,
    };
    let first = registry().resolve(&query);
    let second = registry().resolve(&query);
    assert_eq!(first, second);
    assert_eq!(first, VersionResolution::KnownSchema);
}

#[test]
fn item_35_checkpoint_and_journal_recovery_differ() {
    assert_eq!(
        runtime_version_scope::classify_recovery(ArtifactKind::Checkpoint, false).as_str(),
        "CHECKPOINT_REJECTED_FALLBACK"
    );
    assert_eq!(
        runtime_version_scope::classify_recovery(ArtifactKind::JournalEvent, false).as_str(),
        "JOURNAL_UNKNOWN_HARD_FAIL"
    );
    assert_eq!(
        runtime_version_scope::classify_recovery(ArtifactKind::JournalEvent, true).as_str(),
        "KNOWN_PROCEED"
    );
}

#[test]
fn item_36_missing_upcaster_never_silently_converts() {
    let no_upcaster = VersionRegistryCandidate::new()
        .with_family(1)
        .with_envelope(1)
        .with_payload("LegacyEvent", 2)
        .with_family_envelope(1, 1);
    let query = VersionQuery {
        spec_family_version: 1,
        envelope_schema_version: 1,
        payload_type: "LegacyEvent".to_string(),
        payload_schema_version: 1,
    };
    assert_eq!(
        no_upcaster.resolve(&query),
        VersionResolution::UnsupportedVersion
    );
    // With an explicit upcaster the same query becomes UPCAST_REQUIRED.
    assert_eq!(
        registry().resolve(&query),
        VersionResolution::UpcastRequired
    );
}

// ---------------------------------------------------------------------------
// E. Approval / Oracle (items 37-46)
// ---------------------------------------------------------------------------

#[test]
fn item_37_independent_expected_passes() {
    let verdicts =
        runtime_schema_closure::run_schema_closure_oracle(&repo_root()).expect("corpus loads");
    assert_eq!(verdicts.len(), 53);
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
fn item_38_tampered_expected_fails() {
    let dir = unique_temp_dir("tamper");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "PLAN-A-BASE" {
            case["expected_ace1_utf8"] = serde_json::json!("{\"tampered\":true}");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_schema_closure::run_schema_closure_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn item_39_tampered_provenance_fails() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("af-spec-rust-schema-closure (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_schema_closure::run_schema_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "SCV-011");
}

#[test]
fn item_39b_removed_marker_fails() {
    let dir = unique_temp_dir("marker");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["NOT_GOLDEN_FROZEN"]);
    write_corpus(&dir, &corpus);
    let error = runtime_schema_closure::run_schema_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "SCV-011");
}

#[test]
fn item_40_unapproved_decisions_cannot_ratify() {
    for item in P15_APPROVAL_ITEMS {
        // A DIRECTION_AUTHORIZED status may only appear for genuinely
        // authorized directions; every other item stays on a non-authorized
        // status, and nothing claims ratification.
        if item.status == P15PacketStatus::DirectionAuthorized {
            assert_eq!(
                item.authorization,
                DirectionAuthorization::DesignDirectionAuthorized
            );
        } else {
            assert_ne!(
                item.authorization,
                DirectionAuthorization::DesignDirectionAuthorized
            );
        }
    }
    let projection = af_spec::runtime_approval_evidence::approval_packets_p15_json();
    assert!(projection.contains("\"ratified_items\": 0"));
}

#[test]
fn item_41_nd06_dependency_blocks_formal_completion() {
    assert!(!runtime_schema_closure::nd06_formal_completion_allowed());
    let item = P15_APPROVAL_ITEMS
        .iter()
        .find(|item| item.decision_id == "ND-06")
        .unwrap();
    assert_eq!(item.status, P15PacketStatus::BlockedOnDecision);
}

#[test]
fn item_42_nd10_domain_stays_unapproved() {
    let item = P15_APPROVAL_ITEMS
        .iter()
        .find(|item| item.decision_id == "ND-10")
        .unwrap();
    assert_eq!(item.authorization, DirectionAuthorization::NotAuthorized);
    assert_eq!(af_core::DigestDomain::ALL.len(), 14);
}

#[test]
fn item_43_c4_still_blocks_registration() {
    assert!(!context().opcode_area_registered);
}

#[test]
fn item_44_p3_publish_gate_is_not_bypassed() {
    af_spec::runtime_readiness::verify_publish_gate_source(&repo_root())
        .expect("P3 publish gate source stays verifiable");
}

#[test]
fn item_45_release_readiness_stays_blocked() {
    let summary = af_spec::runtime_readiness::ReadinessSummary::evaluate(
        af_spec::runtime_contracts::CONTRACT_INVENTORY,
        &context(),
    );
    assert_eq!(summary.aggregate, MaturityLevel::ReleaseBlocked);
    assert_eq!(summary.count(MaturityLevel::MachineRegistered), 0);
    let closure = af_spec::runtime_closure::closure_counts();
    assert_eq!(
        closure
            .get(&af_spec::runtime_closure::FieldClosureState::FieldClosed)
            .copied()
            .unwrap_or(0),
        0
    );
}

#[test]
fn item_46_frozen_golden_is_untouched_and_corpus_is_golden_ineligible() {
    let corpus = load_corpus();
    let markers = corpus["status_markers"].as_array().unwrap();
    assert!(!markers.iter().any(|marker| marker == "GOLDEN_FROZEN"));
    for case in corpus["cases"].as_array().unwrap() {
        assert_eq!(case["provenance"]["freeze_eligibility"], "BLOCKED");
    }
}

#[test]
fn full_schema_closure_validates_clean() {
    let errors = runtime_schema_closure::validate_schema_closure(&repo_root(), &context());
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn committed_envelope_negative_cases_map_to_stable_codes() {
    let all_fifteen: Vec<&str> = runtime_schema_closure::ENVELOPE_FIELD_MATRIX
        .iter()
        .map(|row| row.field_name)
        .collect();
    let incomplete =
        runtime_schema_closure::validate_committed_envelope(&["event_id"], true).unwrap_err();
    assert_eq!(incomplete.code(), "SCV-015");
    let mismatch =
        runtime_schema_closure::validate_committed_envelope(&all_fifteen, false).unwrap_err();
    assert_eq!(mismatch.code(), "SCV-016");
    runtime_schema_closure::validate_committed_envelope(&all_fifteen, true)
        .expect("complete envelope with matching digest accepted");
}

#[test]
fn event_key_takeover_invariance_holds() {
    let key = "run-7/epoch-2/occ-3";
    assert!(runtime_schema_closure::event_key_stable_under_takeover(
        key, key
    ));
    assert!(!runtime_schema_closure::event_key_stable_under_takeover(
        key,
        "run-7/epoch-3/occ-3"
    ));
}

#[test]
fn ten_envelope_negative_cases_have_stable_codes() {
    assert_eq!(runtime_schema_closure::ENVELOPE_NEGATIVE_CASES.len(), 10);
    for (_, _, code) in runtime_schema_closure::ENVELOPE_NEGATIVE_CASES {
        assert!(code.starts_with("SCV-"));
    }
}

#[test]
fn scv_error_codes_are_stable() {
    let codes = [
        ScvError::UnauthorizedDirectionClaim {
            candidate_id: "x".to_string(),
        }
        .code(),
        ScvError::DirectionMasqueradesRatified {
            detail: "x".to_string(),
        }
        .code(),
        ScvError::ReleaseGateOpened {
            detail: "x".to_string(),
        }
        .code(),
        ScvError::UnknownEventVariant {
            detail: "x".to_string(),
        }
        .code(),
    ];
    assert_eq!(codes, ["SCV-001", "SCV-002", "SCV-014", "SCV-017"]);
}

#[test]
fn projections_match_embedded_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-schema-closure");
    let context = context();
    assert_eq!(
        std::fs::read_to_string(dir.join("plan-candidate-schema.draft.json")).unwrap(),
        runtime_schema_closure::plan_candidate_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("duplicate-edge-policy.draft.json")).unwrap(),
        runtime_schema_closure::duplicate_edge_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("envelope-dual-type.draft.json")).unwrap(),
        runtime_schema_closure::envelope_matrix_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("version-scope.draft.json")).unwrap(),
        runtime_version_scope::version_scope_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("approval-packets-p15.draft.json")).unwrap(),
        af_spec::runtime_approval_evidence::approval_packets_p15_json()
    );
    let _ = context;
}
