//! A user workflow file must enter through validation, compile admission, and
//! the reference runtime. The file format is experimental, not a wire ABI.

use std::collections::BTreeMap;
use std::process::Command;

use af_composition::{WorkflowDocument, inspect_document, run_document};

fn example() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/research-tool-writer.workflow.json"
    ))
    .expect("example workflow")
}

fn inputs() -> BTreeMap<String, String> {
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "tide-pools".to_owned());
    inputs.insert("brief".to_owned(), "field-notes".to_owned());
    inputs
}

#[test]
fn example_file_validates_compiles_runs_and_replays() {
    let document = WorkflowDocument::parse(&example()).expect("parse example");
    assert_eq!(document.composition.name, "research-tool-writer");
    let world = af_composition::CompileWorld::load().expect("world");
    let admission = inspect_document(&world, &document).expect("inspect");
    assert_eq!(admission.publish_blockers().len(), 3);
    assert_eq!(admission.reducer_revision(), "reference-reducer-closure@2");
    let report = run_document(&world, &document, &inputs()).expect("run");
    assert!(report.binding_verified);
    assert!(report.publish_gate_closed);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(report.invocations.len(), 3);
    let writer = report
        .outputs
        .iter()
        .find(|output| output.node_id == "writer")
        .expect("writer output");
    assert_eq!(
        writer.value,
        "summary:notes:field-notes:tide-pools|sources:notes:field-notes:tide-pools"
    );
    let exported = document.export();
    let again = WorkflowDocument::parse(&exported).expect("reparse export");
    assert_eq!(again.composition.name, document.composition.name);
    assert_eq!(again.components.len(), 3);
}

#[test]
fn wrong_format_unregistered_component_and_illegal_graph_are_rejected() {
    let error = WorkflowDocument::parse(r#"{"format":"wire","format_version":1}"#)
        .expect_err("wire format");
    assert_eq!(error.code(), "workflow_format_rejected");
    let mut versioned = example().replace("\"format_version\": 1", "\"format_version\": 2");
    let error = WorkflowDocument::parse(&versioned).expect_err("version 2");
    assert_eq!(error.code(), "workflow_format_rejected");
    versioned = example().replace(
        "experimental-sim/research-agent@sim-1",
        "sha256/component-contract/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    );
    let error = WorkflowDocument::parse(&versioned).expect_err("production pin");
    assert_eq!(error.code(), "production_pin_refused");
    let illegal = r#"{
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "illegal",
        "root": "lookup",
        "nodes": [{"id": "lookup", "kind": "tool", "component": "missing"}],
        "edges": [],
        "components": [{
            "name": "missing",
            "version": "sim-1",
            "role": "tool",
            "behavior": "echo",
            "support": "simulated",
            "assembly_pin": "experimental-sim/missing@sim-1"
        }]
    }"#;
    let document = WorkflowDocument::parse(illegal).expect("illegal parses");
    let error = document
        .composition
        .validate()
        .expect_err("missing tool input");
    assert_eq!(error.code(), "missing_input");
}

#[test]
fn file_dynamic_select_lets_the_reducer_choose_the_case() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/dynamic-select.workflow.json"
    ))
    .expect("dynamic select workflow");
    let document = WorkflowDocument::parse(&text).expect("parse");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "2".to_owned());
    let report = run_document(&world, &document, &inputs).expect("run");
    assert!(report.binding_verified);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    let calls = report
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect::<Vec<_>>();
    assert_eq!(calls, vec!["chooser", "right-tool"]);
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "SelectCaseChosen")
    );
}

#[test]
fn cli_catalog_validate_and_run_the_example() {
    let catalog = Command::new(env!("CARGO_BIN_EXE_af-compose"))
        .arg("catalog")
        .output()
        .expect("catalog");
    assert!(catalog.status.success());
    let catalog_text = String::from_utf8(catalog.stdout).expect("catalog utf8");
    assert!(catalog_text.contains("schema\tcomposition-catalog-v1"));
    assert!(catalog_text.contains("kind\tagent"));
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/research-tool-writer.workflow.json"
    );
    let validated = Command::new(env!("CARGO_BIN_EXE_af-compose"))
        .args(["validate", path])
        .output()
        .expect("validate");
    assert!(
        validated.status.success(),
        "{}",
        String::from_utf8_lossy(&validated.stderr)
    );
    let ran = Command::new(env!("CARGO_BIN_EXE_af-compose"))
        .args([
            "run",
            path,
            "--input",
            "topic=tide-pools",
            "--input",
            "brief=field-notes",
        ])
        .output()
        .expect("run");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let text = String::from_utf8(ran.stdout).expect("run utf8");
    assert!(text.contains("binding_verified=true"));
    assert!(text.contains("publish_gate_closed=true"));
    assert!(text.contains("recovery_matches=true"));
    assert!(text.contains(
        "writer=summary:notes:field-notes:tide-pools|sources:notes:field-notes:tide-pools"
    ));
    assert!(text.contains("reducer_revision=reference-reducer-closure@2"));
    let replayed = Command::new(env!("CARGO_BIN_EXE_af-compose"))
        .args([
            "replay-demo",
            path,
            "--input",
            "topic=tide-pools",
            "--input",
            "brief=field-notes",
        ])
        .output()
        .expect("replay-demo");
    assert!(
        replayed.status.success(),
        "{}",
        String::from_utf8_lossy(&replayed.stderr)
    );
    let replay = String::from_utf8(replayed.stdout).expect("replay utf8");
    assert!(replay.contains("replay_demo=fresh_run_then_full_journal"));
    assert!(replay.contains("replay_scope=in_process_store_model"));
    assert!(replay.contains("replay_handler_calls=0"));
}
