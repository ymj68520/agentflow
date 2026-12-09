//! P13 canonical material preflight, experimental draft encoding and
//! normative decision dossier tests. Negative cases assert concrete
//! EPV/NDV codes; expected bytes come from the independent Python oracle,
//! never from the Rust encoder under test.

use af_spec::runtime_decisions::{self, DecisionStatus};
use af_spec::runtime_drafts::CANDIDATE_FORBIDDEN_FIELDS;
use af_spec::runtime_preflight::{
    self, C10SubIssue, C11SubIssue, EXPERIMENTAL_DRAFT_VERSION, ExperimentalDraftShape,
    ExperimentalField, Participation, ParticipationAxis, PreflightError,
};
use af_spec::runtime_readiness::MaturityLevel;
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

fn shape(shape_id: &str, fields: Vec<(&str, &str, serde_json::Value)>) -> ExperimentalDraftShape {
    ExperimentalDraftShape {
        shape_id: shape_id.to_string(),
        version: EXPERIMENTAL_DRAFT_VERSION.to_string(),
        fields: fields
            .into_iter()
            .map(|(name, token, value)| ExperimentalField {
                name: name.to_string(),
                shape_token: token.to_string(),
                value,
            })
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// A. Canonical material (directions 1-10)
// ---------------------------------------------------------------------------

#[test]
fn preflight_inventory_validates_clean() {
    let errors = runtime_preflight::validate_preflight();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn c10_and_c11_sub_issue_taxonomies_are_closed() {
    assert_eq!(C10SubIssue::all().len(), 8);
    assert_eq!(C11SubIssue::all().len(), 7);
    let c10_ids: Vec<&str> = C10SubIssue::all().iter().map(|issue| issue.id()).collect();
    assert!(c10_ids.contains(&"C10-01"));
    assert!(c10_ids.contains(&"C10-08"));
    let c11_ids: Vec<&str> = C11SubIssue::all().iter().map(|issue| issue.id()).collect();
    assert!(c11_ids.contains(&"C11-01"));
    assert!(c11_ids.contains(&"C11-07"));
}

#[test]
fn all_fifteen_envelope_fields_have_seven_axis_participation() {
    assert_eq!(runtime_preflight::ENVELOPE_PREFLIGHT.len(), 15);
    for record in runtime_preflight::ENVELOPE_PREFLIGHT {
        let axes: std::collections::BTreeSet<&str> = record
            .participation
            .iter()
            .map(|(axis, _)| axis.id())
            .collect();
        for axis in ParticipationAxis::all() {
            assert!(
                axes.contains(axis.id()),
                "{} missing {}",
                record.field_name,
                axis.id()
            );
        }
        assert!(!record.sub_issues.is_empty());
    }
}

#[test]
fn time_fields_remain_undecided_on_digest_axes() {
    for name in ["logical_time", "committed_at"] {
        let record = runtime_preflight::ENVELOPE_PREFLIGHT
            .iter()
            .find(|record| record.field_name == name)
            .unwrap();
        let payload_digest = record
            .participation
            .iter()
            .find(|(axis, _)| axis.id() == "PAYLOAD_DIGEST")
            .map(|(_, state)| *state)
            .unwrap();
        assert_eq!(payload_digest, Participation::Undecided);
    }
}

#[test]
fn experimental_encoder_sorts_record_fields_by_nfc_key() {
    let input = shape(
        "EXP-ORD-RUST",
        vec![
            ("zeta", "bool", serde_json::json!(true)),
            ("alpha", "uint32", serde_json::json!("7")),
            ("middle", "string", serde_json::json!("ok")),
        ],
    );
    let result = runtime_preflight::encode_experimental(&input).expect("encodes");
    let text = String::from_utf8(result.bytes).unwrap();
    assert_eq!(text, r#"{"alpha":"7","middle":"ok","zeta":true}"#);
}

#[test]
fn experimental_bytes_are_stable_across_calls() {
    let input = shape(
        "STABLE",
        vec![
            ("a", "int64", serde_json::json!("-9001")),
            ("b", "bool", serde_json::json!(false)),
        ],
    );
    let first = runtime_preflight::encode_experimental(&input).unwrap();
    let second = runtime_preflight::encode_experimental(&input).unwrap();
    assert_eq!(first.bytes, second.bytes);
}

#[test]
fn unknown_version_is_rejected_with_epv_005() {
    let mut input = shape("V", vec![("a", "bool", serde_json::json!(true))]);
    input.version = "experimental-draft/9".to_string();
    let error = runtime_preflight::encode_experimental(&input).unwrap_err();
    assert_eq!(error.code(), "EPV-005");
}

#[test]
fn duplicate_field_is_rejected_with_epv_004() {
    let input = ExperimentalDraftShape {
        shape_id: "DUP".to_string(),
        version: EXPERIMENTAL_DRAFT_VERSION.to_string(),
        fields: vec![
            ExperimentalField {
                name: "a".to_string(),
                shape_token: "bool".to_string(),
                value: serde_json::json!(true),
            },
            ExperimentalField {
                name: "a".to_string(),
                shape_token: "bool".to_string(),
                value: serde_json::json!(false),
            },
        ],
    };
    let error = runtime_preflight::encode_experimental(&input).unwrap_err();
    assert_eq!(error.code(), "EPV-004");
}

#[test]
fn composite_shape_token_is_blocked_with_epv_003() {
    let input = shape(
        "COMPOSITE",
        vec![(
            "occurrence",
            "ComputationOccurrence",
            serde_json::json!("x"),
        )],
    );
    let error = runtime_preflight::encode_experimental(&input).unwrap_err();
    assert_eq!(error.code(), "EPV-003");
}

#[test]
fn non_canonical_integer_text_fails_with_epv_009() {
    let input = shape(
        "LEADING-ZERO",
        vec![("seq", "uint32", serde_json::json!("07"))],
    );
    let error = runtime_preflight::encode_experimental(&input).unwrap_err();
    assert_eq!(error.code(), "EPV-009");
}

#[test]
fn placeholder_and_debug_encoding_never_substitute() {
    // A JSON number where canonical text is required cannot be encoded.
    let input = shape("JSON-NUMBER", vec![("seq", "uint32", serde_json::json!(7))]);
    let error = runtime_preflight::encode_experimental(&input).unwrap_err();
    assert!(matches!(
        error,
        PreflightError::PlaceholderSubstitution { .. }
    ));
}

#[test]
fn bytes_field_uses_base64url_canonical_text() {
    let input = shape(
        "BYTES",
        vec![("digest", "bytes", serde_json::json!("AAH-_w"))],
    );
    let result = runtime_preflight::encode_experimental(&input).unwrap();
    let text = String::from_utf8(result.bytes).unwrap();
    assert_eq!(text, r#"{"digest":"AAH-_w"}"#);
}

// ---------------------------------------------------------------------------
// B. Journal (directions 11-20)
// ---------------------------------------------------------------------------

#[test]
fn fifteen_fields_remain_covered_without_loss() {
    let names: Vec<&str> = runtime_preflight::ENVELOPE_PREFLIGHT
        .iter()
        .map(|record| record.field_name)
        .collect();
    assert_eq!(names.len(), 15);
    for draft in af_spec::runtime_drafts::ENVELOPE_FIELD_DRAFTS {
        assert!(names.contains(&draft.field_name));
    }
}

#[test]
fn candidate_and_committed_authority_do_not_mix() {
    for forbidden in CANDIDATE_FORBIDDEN_FIELDS {
        let draft = af_spec::runtime_drafts::ENVELOPE_FIELD_DRAFTS
            .iter()
            .find(|field| field.field_name == *forbidden)
            .unwrap();
        assert!(draft.acceptance_assigned, "{forbidden}");
    }
}

#[test]
fn three_identities_remain_distinct_in_preflight() {
    let record_identity = |name: &str| {
        runtime_preflight::ENVELOPE_PREFLIGHT
            .iter()
            .find(|record| record.field_name == name)
            .unwrap()
    };
    let id_field = record_identity("event_id");
    let key_field = record_identity("event_key");
    let seq_field = record_identity("journal_seq");
    assert_ne!(id_field.field_id, key_field.field_id);
    assert_ne!(key_field.field_id, seq_field.field_id);
}

#[test]
fn payload_and_dedupe_materials_are_separate_axes() {
    let payload = runtime_preflight::ENVELOPE_PREFLIGHT
        .iter()
        .find(|record| record.field_name == "payload_digest")
        .unwrap();
    let dedupe = runtime_preflight::ENVELOPE_PREFLIGHT
        .iter()
        .find(|record| record.field_name == "dedupe_digest")
        .unwrap();
    let payload_axis = payload
        .participation
        .iter()
        .find(|(axis, _)| axis.id() == "PAYLOAD_DIGEST")
        .map(|(_, state)| *state)
        .unwrap();
    let dedupe_axis = dedupe
        .participation
        .iter()
        .find(|(axis, _)| axis.id() == "EVENT_KEY_DEDUPE")
        .map(|(_, state)| *state)
        .unwrap();
    assert_eq!(payload_axis, Participation::Included);
    assert_eq!(dedupe_axis, Participation::Included);
}

#[test]
fn event_closure_stays_reference_only() {
    for event in af_spec::runtime_drafts::EVENT_PAYLOAD_DRAFTS {
        assert!(!event.blocker.trim().is_empty());
    }
    assert_eq!(af_spec::opcodes::JOURNAL_EVENT_FAMILY.len(), 22);
}

// ---------------------------------------------------------------------------
// C. Independent oracle (directions 21-30)
// ---------------------------------------------------------------------------

#[test]
fn python_expected_matches_rust_actual_for_every_positive_case() {
    let verdicts = runtime_preflight::run_draft_encoding_oracle(&repo_root())
        .expect("draft oracle corpus loads");
    assert!(verdicts.len() >= 12);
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
fn tampered_expected_bytes_are_detected() {
    let dir = unique_temp_dir("p13-tamper");
    let target_dir = dir.join("docs/implementation/drafts/runtime-canonical-material");
    std::fs::create_dir_all(&target_dir).unwrap();
    let source = repo_root()
        .join("docs/implementation/drafts/runtime-canonical-material/draft-encoding-oracle.json");
    let mut corpus: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(source).unwrap()).unwrap();
    // Tamper one positive expected byte string.
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["expected_ace1_utf8"].is_string() {
            case["expected_ace1_utf8"] = serde_json::json!("{\"tampered\":true}");
            break;
        }
    }
    std::fs::write(
        target_dir.join("draft-encoding-oracle.json"),
        serde_json::to_string_pretty(&corpus).unwrap(),
    )
    .unwrap();
    let verdicts = runtime_preflight::run_draft_encoding_oracle(&dir)
        .expect("corpus parses but comparison runs");
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn removed_provenance_marker_is_rejected() {
    let dir = unique_temp_dir("p13-provenance");
    let target_dir = dir.join("docs/implementation/drafts/runtime-canonical-material");
    std::fs::create_dir_all(&target_dir).unwrap();
    let source = repo_root()
        .join("docs/implementation/drafts/runtime-canonical-material/draft-encoding-oracle.json");
    let mut corpus: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(source).unwrap()).unwrap();
    corpus["status_markers"] = serde_json::json!(["NOT_GOLDEN_FROZEN"]);
    std::fs::write(
        target_dir.join("draft-encoding-oracle.json"),
        serde_json::to_string_pretty(&corpus).unwrap(),
    )
    .unwrap();
    let error = runtime_preflight::run_draft_encoding_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "EPV-007");
}

#[test]
fn frozen_static_oracle_still_passes_alongside_draft_oracle() {
    let frozen = af_spec::runtime_oracle::run_frozen_hash_v1_oracle(&repo_root())
        .expect("frozen corpus loads");
    assert!(frozen.iter().all(|verdict| verdict.passed));
}

#[test]
fn draft_oracle_never_counts_as_frozen_golden() {
    let path = repo_root()
        .join("docs/implementation/drafts/runtime-canonical-material/draft-encoding-oracle.json");
    let corpus: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let markers = corpus["status_markers"].as_array().unwrap();
    assert!(markers.iter().any(|marker| marker == "NOT_GOLDEN_FROZEN"));
    assert!(!markers.iter().any(|marker| marker == "GOLDEN_FROZEN"));
}

#[test]
fn negative_cases_map_to_stable_epv_codes() {
    let verdicts = runtime_preflight::run_draft_encoding_oracle(&repo_root()).unwrap();
    let negative: Vec<_> = verdicts.iter().filter(|verdict| verdict.negative).collect();
    assert_eq!(negative.len(), 4);
    assert!(negative.iter().all(|verdict| verdict.passed));
}

#[test]
fn self_generated_expected_pseudo_independence_is_structurally_blocked() {
    // The corpus generator must be the independent Python tool, never a
    // Rust component; the provenance gate enforces this at load time.
    let dir = unique_temp_dir("p13-selfgen");
    let target_dir = dir.join("docs/implementation/drafts/runtime-canonical-material");
    std::fs::create_dir_all(&target_dir).unwrap();
    let source = repo_root()
        .join("docs/implementation/drafts/runtime-canonical-material/draft-encoding-oracle.json");
    let mut corpus: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(source).unwrap()).unwrap();
    corpus["generator_implementation"] = serde_json::json!("af-spec-runtime-encoder (forbidden)");
    std::fs::write(
        target_dir.join("draft-encoding-oracle.json"),
        serde_json::to_string_pretty(&corpus).unwrap(),
    )
    .unwrap();
    let error = runtime_preflight::run_draft_encoding_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "EPV-007");
}

#[test]
fn incomplete_runtime_shape_emits_no_full_exact_expected() {
    // Composite business payloads cannot be experimentally encoded.
    let input = shape(
        "INCOMPLETE",
        vec![("event", "TaskAttemptStarted", serde_json::json!({}))],
    );
    let error = runtime_preflight::encode_experimental(&input).unwrap_err();
    assert_eq!(error.code(), "EPV-003");
}

// ---------------------------------------------------------------------------
// D. Normative decisions (directions 31-38)
// ---------------------------------------------------------------------------

#[test]
fn dossier_contains_twelve_decisions_with_sources() {
    assert_eq!(runtime_decisions::NORMATIVE_DECISIONS.len(), 12);
    for decision in runtime_decisions::NORMATIVE_DECISIONS {
        assert!(!decision.normative_sources.is_empty());
        assert!(!decision.candidates.is_empty());
        assert!(decision.decision_id.starts_with("ND-"));
    }
}

#[test]
fn no_decision_is_ratified() {
    // The closed status enum has no RATIFIED variant; ReadyForNormativeReview
    // is an internal review state and must still carry an authorization gate.
    for decision in runtime_decisions::NORMATIVE_DECISIONS {
        assert!(!decision.authorization.trim().is_empty());
        assert!(matches!(
            decision.status,
            DecisionStatus::Open
                | DecisionStatus::ReadyForNormativeReview
                | DecisionStatus::BlockedMissingSource
                | DecisionStatus::ApprovalRequired
        ));
    }
    let errors = runtime_decisions::validate_decisions();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn every_decision_carries_impact_analysis() {
    for decision in runtime_decisions::NORMATIVE_DECISIONS {
        for candidate in decision.candidates {
            assert!(!candidate.bytes_impact.trim().is_empty());
            assert!(!candidate.compatibility_impact.trim().is_empty());
        }
    }
}

#[test]
fn dependency_dag_is_acyclic_and_ordered() {
    let stages = runtime_decisions::DEPENDENCY_STAGES;
    assert_eq!(stages.len(), 10);
    for (index, stage) in stages.iter().enumerate() {
        assert_eq!(stage.order as usize, index + 1);
    }
    assert!(runtime_decisions::validate_decisions().is_empty());
}

#[test]
fn golden_numbering_paradox_is_resolved_by_stage_ordering() {
    let position = |id: &str| {
        runtime_decisions::DEPENDENCY_STAGES
            .iter()
            .position(|stage| stage.stage_id == id)
            .unwrap()
    };
    assert!(position("independent-structural-expected") < position("numbering-authorize"));
    assert!(position("formal-afidl-abi-numbering") < position("exact-bytes-on-final-schema"));
    assert!(position("exact-bytes-on-final-schema") < position("golden-freeze"));
}

#[test]
fn c4_and_naming1_remain_visible_in_the_dossier() {
    let naming = runtime_decisions::NORMATIVE_DECISIONS
        .iter()
        .any(|decision| decision.decision_id == "ND-12");
    assert!(naming);
    assert!(!context().opcode_area_registered);
}

#[test]
fn experimental_success_does_not_change_release_readiness() {
    let summary = af_spec::runtime_readiness::ReadinessSummary::evaluate(
        af_spec::runtime_contracts::CONTRACT_INVENTORY,
        &context(),
    );
    assert_eq!(summary.aggregate, MaturityLevel::ReleaseBlocked);
    assert_eq!(summary.count(MaturityLevel::MachineRegistered), 0);
    assert_eq!(summary.count(MaturityLevel::ConformanceFrozen), 0);
}

#[test]
fn committed_projections_match_embedded_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-canonical-material");
    let preflight = std::fs::read_to_string(dir.join("preflight.draft.json")).unwrap();
    assert_eq!(preflight, runtime_preflight::preflight_json());
    let decisions = std::fs::read_to_string(dir.join("normative-decisions.draft.json")).unwrap();
    assert_eq!(decisions, runtime_decisions::decisions_json());
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("af-spec-p13-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}
