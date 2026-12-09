//! P2 opcode normative-sheet conformance tests.
//!
//! Positive: the real repository passes every opcode check. Negative: mutated
//! copies of the artifacts must be rejected, proving the checker detects each
//! fault class instead of merely accepting well-formed input. Expected
//! outcomes are fixed by the frozen ABI rows and closed vocabularies — never
//! generated from a mutable implementation.

use af_spec::opcodes::{self, SheetsFile};
use af_spec::{SpecCheck, SpecError, model};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn abi_rows() -> Vec<model::AbiAssignmentJson> {
    let text = std::fs::read_to_string(repo_root().join("spec/registry/abi-numbers.json"))
        .expect("abi registry");
    let file: model::AbiFile = serde_json::from_str(&text).expect("abi registry parses");
    file.assignments
}

/// Copies the five opcode artifacts into a fresh temp root and applies a
/// mutation to one of them (identified by its repo-relative path).
fn fixture_root(mutate: &dyn Fn(&str, &mut Value)) -> (PathBuf, Vec<model::AbiAssignmentJson>) {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!("af-spec-opcodes-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&root).expect("temp root");
    let files = [
        "spec/tables/opcode-normative-sheets.json",
        "spec/execution/opcode-normative-sheets-v1.md",
        "spec/conformance/opcode/static-cases.json",
        "spec/conformance/opcode/scenario-corpus.json",
        "spec/conformance/opcode/runtime-golden.json",
    ];
    for relative in files {
        let target = root.join(relative);
        std::fs::create_dir_all(target.parent().unwrap()).expect("fixture dirs");
        let text = std::fs::read_to_string(repo_root().join(relative)).expect("fixture source");
        let is_json = std::path::Path::new(relative)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
        if is_json {
            let mut value: Value = serde_json::from_str(&text).expect("fixture json");
            mutate(relative, &mut value);
            std::fs::write(
                &target,
                serde_json::to_string_pretty(&value).unwrap() + "\n",
            )
            .expect("fixture write");
        } else {
            std::fs::write(&target, text).expect("fixture write");
        }
    }
    (root, abi_rows())
}

fn run_checks(root: &Path, rows: &[model::AbiAssignmentJson]) -> Vec<SpecError> {
    opcodes::check_all(root, rows)
}

fn expect_drift_containing(errors: &[SpecError], needle: &str) {
    assert!(
        errors.iter().any(|error| {
            error.to_string().contains(needle)
                || matches!(error, SpecError::TableDrift { detail, .. } if detail.contains(needle))
        }),
        "expected an error containing {needle:?}, got: {errors:#?}"
    );
}

#[test]
fn the_real_repository_passes_every_opcode_check() {
    let errors = run_checks(&repo_root(), &abi_rows());
    assert!(
        errors.is_empty(),
        "the real repository must pass the opcode checks: {errors:#?}"
    );
}

#[test]
fn the_full_spec_check_still_validates_the_whole_repository() {
    // Covers the frozen-corpus-stability requirement: the full repo run
    // verifies every registered content digest (including the frozen ACE1 /
    // digest corpora and the unchanged rule-areas table) plus all drift
    // checks. The 15 AF-OPCODE rules are deliberately NOT registered in the
    // live registry: adding the OPCODE rule area would mutate
    // spec/tables/rule-areas.json — a registered source whose content is
    // pinned by the frozen Analysis8 staging snapshot
    // (spec/conformance/g01-native-source-staging/) — and invalidate the
    // compiler semantics identity. Registration is BLOCKED pending an
    // authorized staging re-materialization; the opcode checks run through
    // the repo-mode drift wiring and do not depend on registry entries.
    let report = SpecCheck::repo(repo_root()).run();
    assert!(report.is_ok(), "spec-check must pass: {:#?}", report.errors);
    assert_eq!(
        report.rules, 531,
        "registry unchanged while the Analysis8 staging pin holds"
    );
    assert_eq!(report.missing_coverage, 0);
}

fn mutate_sheets(mutate: impl Fn(&mut Value)) -> Vec<SpecError> {
    let (root, rows) = fixture_root(&|relative, value| {
        if relative == "spec/tables/opcode-normative-sheets.json" {
            mutate(value);
        }
    });
    let errors = run_checks(&root, &rows);
    std::fs::remove_dir_all(&root).ok();
    errors
}

#[test]
fn removing_one_opcode_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"].as_array_mut().unwrap().remove(0);
    });
    expect_drift_containing(&errors, "exactly 13 opcodes");
    expect_drift_containing(&errors, "!= frozen ABI cases");
}

#[test]
fn adding_a_fourteenth_opcode_fails() {
    let errors = mutate_sheets(|value| {
        let mut extra = value["sheets"][0].clone();
        extra["opcode"] = Value::String("superflow".into());
        extra["case_no"] = Value::from(14);
        extra["symbolic_name"] = Value::String("SUPERFLOW@1".into());
        extra["ir_variant"] = Value::String("ComputationBody/superflow".into());
        value["sheets"].as_array_mut().unwrap().push(extra);
    });
    expect_drift_containing(&errors, "exactly 13 opcodes");
    expect_drift_containing(&errors, "!= frozen ABI cases");
}

#[test]
fn changing_a_frozen_case_number_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"][3]["case_no"] = Value::from(9);
    });
    expect_drift_containing(&errors, "!= frozen ABI cases");
}

#[test]
fn changing_a_frozen_case_name_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"][2]["opcode"] = Value::String("serial".into());
    });
    expect_drift_containing(&errors, "!= frozen ABI cases");
}

#[test]
fn duplicate_opcode_identity_fails() {
    let errors = mutate_sheets(|value| {
        let duplicate = value["sheets"][1].clone();
        value["sheets"].as_array_mut().unwrap().push(duplicate);
    });
    expect_drift_containing(&errors, "duplicate opcode identity");
}

#[test]
fn missing_required_section_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"][0]["sections"]
            .as_object_mut()
            .unwrap()
            .remove("entry_rule");
    });
    expect_drift_containing(&errors, "missing required section entry_rule");
}

#[test]
fn extra_unknown_section_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"][0]["sections"]["extras"] = serde_json::json!({"status": "frozen_constraints", "source_anchors": [], "references": [], "missing_machine_fields": []});
    });
    expect_drift_containing(&errors, "unknown section extras");
}

#[test]
fn unknown_internal_decision_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"][0]["sections"]["internal_decisions"]["references"] =
            serde_json::json!(["CustomerSatisfactionDecision"]);
    });
    expect_drift_containing(&errors, "CustomerSatisfactionDecision");
}

#[test]
fn unknown_runtime_command_fails() {
    let errors = mutate_sheets(|value| {
        let mut refs = value["sheets"][0]["sections"]["runtime_commands"]["references"]
            .as_array()
            .unwrap()
            .clone();
        refs.push(Value::String("RunTask".into()));
        value["sheets"][0]["sections"]["runtime_commands"]["references"] = Value::Array(refs);
    });
    expect_drift_containing(&errors, "RunTask");
}

#[test]
fn non_frozen_journal_event_fails() {
    let errors = mutate_sheets(|value| {
        let mut refs = value["sheets"][0]["sections"]["journal_dependencies"]["references"]
            .as_array()
            .unwrap()
            .clone();
        refs.push(Value::String("WorkerHeartbeat".into()));
        value["sheets"][0]["sections"]["journal_dependencies"]["references"] = Value::Array(refs);
    });
    expect_drift_containing(&errors, "WorkerHeartbeat");
}

#[test]
fn broken_decision_event_mapping_fails() {
    // INVOKE claims the ComputationRetryDecision concept; its confirmed
    // journal event name is RetryDecision, which INVOKE does not list.
    let errors = mutate_sheets(|value| {
        value["sheets"][0]["sections"]["internal_decisions"]["references"] =
            serde_json::json!(["ComputationRetryDecision"]);
    });
    expect_drift_containing(&errors, "maps to journal event");
}

#[test]
fn unresolvable_section_anchor_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"][0]["sections"]["entry_rule"]["source_anchors"] =
            serde_json::json!(["opcode-does-not-exist"]);
    });
    assert!(
        errors.iter().any(
            |error| matches!(error, SpecError::AnchorNotFound { anchor, .. } if anchor == "opcode-does-not-exist")
        ),
        "expected AnchorNotFound, got: {errors:#?}"
    );
}

#[test]
fn placeholder_content_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"][0]["sections"]["entry_rule"]["missing_machine_fields"] =
            serde_json::json!(["TBD: fill in the exact predicate"]);
    });
    expect_drift_containing(&errors, "placeholder token");
}

#[test]
fn machine_frozen_with_missing_fields_fails() {
    let errors = mutate_sheets(|value| {
        value["sheets"][0]["sections"]["static_inputs"]["missing_machine_fields"] =
            serde_json::json!(["suddenly missing"]);
    });
    expect_drift_containing(&errors, "must list no missing machine fields");
}

#[test]
fn scenario_referencing_unknown_opcode_fails() {
    let (root, rows) = fixture_root(&|relative, value| {
        if relative == "spec/conformance/opcode/scenario-corpus.json" {
            value["cases"][0]["opcode"] = Value::String("not-an-opcode".into());
        }
    });
    let errors = run_checks(&root, &rows);
    std::fs::remove_dir_all(&root).ok();
    expect_drift_containing(&errors, "unknown opcode");
}

#[test]
fn scenario_with_non_frozen_event_fails() {
    let (root, rows) = fixture_root(&|relative, value| {
        if relative == "spec/conformance/opcode/scenario-corpus.json" {
            let mut events = value["cases"][0]["event_sequence"]
                .as_array()
                .unwrap()
                .clone();
            events.push(Value::String("CommandAcked".into()));
            value["cases"][0]["event_sequence"] = Value::Array(events);
        }
    });
    let errors = run_checks(&root, &rows);
    std::fs::remove_dir_all(&root).ok();
    expect_drift_containing(&errors, "non-frozen journal event");
}

#[test]
fn missing_high_risk_case_fails() {
    let (root, rows) = fixture_root(&|relative, value| {
        if relative == "spec/conformance/opcode/scenario-corpus.json" {
            let cases = value["cases"].as_array_mut().unwrap();
            cases.retain(|case| {
                case["case_id"].as_str().unwrap()
                    != "opcode/scenario/parallel/fail-fast-waits-owned-children-closure"
            });
        }
    });
    let errors = run_checks(&root, &rows);
    std::fs::remove_dir_all(&root).ok();
    expect_drift_containing(&errors, "required high-risk case");
}

#[test]
fn golden_claiming_frozen_status_fails() {
    let (root, rows) = fixture_root(&|relative, value| {
        if relative == "spec/conformance/opcode/runtime-golden.json" {
            value["cases"][0]["status"] = Value::String("frozen".into());
        }
    });
    let errors = run_checks(&root, &rows);
    std::fs::remove_dir_all(&root).ok();
    expect_drift_containing(&errors, "only the closed draft vocabulary");
}

#[test]
fn static_case_with_unknown_validator_check_fails() {
    let (root, rows) = fixture_root(&|relative, value| {
        if relative == "spec/conformance/opcode/static-cases.json" {
            value["cases"][0]["validator_check"] = Value::String("vibes_based_check".into());
        }
    });
    let errors = run_checks(&root, &rows);
    std::fs::remove_dir_all(&root).ok();
    expect_drift_containing(&errors, "unknown validator check");
}

#[test]
fn sheets_file_still_parses_with_the_typed_model() {
    // Guard the serde model against silent drift: the real table must
    // deserialize into the typed model with all 13 sheets.
    let text = std::fs::read_to_string(repo_root().join(af_spec::opcodes::SHEETS_TABLE)).unwrap();
    let file: SheetsFile = serde_json::from_str(&text).unwrap();
    assert_eq!(file.sheets.len(), 13);
    assert_eq!(file.sheets[0].opcode, "invoke");
    assert_eq!(file.sheets[12].opcode, "call_subflow");
}
