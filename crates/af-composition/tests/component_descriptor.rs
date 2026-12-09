//! Component descriptors, version-pin rejection and session-scoped context
//! memory windowing.

use af_composition::{WorkflowDocument, component_descriptor, component_descriptors};
use serde_json::{Value, json};

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("workflow file");
    WorkflowDocument::parse(&text).expect("parse")
}

#[test]
fn descriptor_binds_identity_pin_binding_ports_and_resources() {
    let document = load("react-bounded");
    let descriptor = component_descriptor(&document, "react-tool").expect("descriptor");
    assert_eq!(descriptor["identity"]["name"], json!("react-tool"));
    assert_eq!(descriptor["identity"]["version"], json!("sim-1"));
    assert_eq!(
        descriptor["assembly_pin"],
        json!("experimental-sim/react-tool@sim-1")
    );
    assert_eq!(
        descriptor["implementation"]["behavior"],
        json!("react_tool")
    );
    assert_eq!(descriptor["implementation"]["support"], json!("simulated"));
    assert_eq!(descriptor["role"], json!("tool"));
    assert_eq!(descriptor["kind"], json!("tool"));
    assert_eq!(descriptor["lowers_to"], json!("invoke"));
    assert_eq!(
        descriptor["failure_pin"],
        json!("agentflow.test.semantic@1/UnknownTool")
    );
    assert_eq!(descriptor["resources"]["tool_catalog"], json!(["search"]));
    let ports = descriptor["ports"].as_array().expect("ports");
    assert!(ports.iter().any(|port| port["name"] == json!("in")));
    assert!(ports.iter().any(|port| port["name"] == json!("code")));
    // Descriptors never claim a production digest.
    assert!(descriptor["non_claims"].is_array());
}

#[test]
fn descriptors_cover_every_registered_component() {
    let document = load("react-bounded");
    let rows = component_descriptors(&document);
    assert_eq!(rows.len(), document.components.len());
    let names: Vec<&str> = rows
        .iter()
        .map(|row| row["identity"]["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"react-model"));
    assert!(names.contains(&"fail-limit"));
}

#[test]
fn unknown_component_is_rejected() {
    let document = load("workflow-output");
    let error = component_descriptor(&document, "ghost").expect_err("unknown");
    assert_eq!(error.code(), "component_unknown");
}

#[test]
fn version_and_assembly_pin_mismatches_fail_admission() {
    let path = format!(
        "{}/examples/workflow-output.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut value: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    // Bump the version without the matching assembly pin.
    value["components"][0]["version"] = json!("sim-2");
    let error = WorkflowDocument::parse(&value.to_string())
        .and_then(|document| {
            af_composition::inspect_document(
                &af_composition::CompileWorld::load().expect("world"),
                &document,
            )
        })
        .expect_err("pin mismatch must fail");
    assert_eq!(error.code(), "component_pin_rejected");

    // A pin claiming a production digest is refused outright.
    value["components"][0]["version"] = json!("sim-1");
    value["components"][0]["assembly_pin"] = json!("component-contract/abc");
    let error =
        WorkflowDocument::parse(&value.to_string()).expect_err("production pin refused at parse");
    assert_eq!(error.code(), "production_pin_refused");
}

#[test]
fn catalog_descriptor_exposes_the_closed_kind_table() {
    let rows = af_composition::catalog_descriptor();
    let kinds: Vec<&str> = rows
        .iter()
        .map(|row| row["kind"].as_str().unwrap())
        .collect();
    for expected in [
        "input", "agent", "tool", "sequence", "branch", "retry", "handle", "parallel", "loop",
        "output",
    ] {
        assert!(kinds.contains(&expected), "missing kind {expected}");
    }
    let branch = rows
        .iter()
        .find(|row| row["kind"] == json!("branch"))
        .expect("branch row");
    assert_eq!(branch["lowers_to"], json!("select"));
}

#[test]
fn session_memory_window_is_bounded_and_session_scoped() {
    let mut manager = af_composition::SessionManager::load().expect("manager");
    let dispatch =
        |manager: &mut af_composition::SessionManager, request: Value| manager.dispatch(&request);
    dispatch(
        &mut manager,
        json!({"request_id": "c", "op": "session.create", "params": {"session_id": "s1"}}),
    );
    dispatch(
        &mut manager,
        json!({"request_id": "c2", "op": "session.create", "params": {"session_id": "s2"}}),
    );
    for index in 0..5 {
        let response = dispatch(
            &mut manager,
            json!({"request_id": "p", "op": "memory.put", "params": {
                "session_id": "s1", "key": format!("key-{index:02}"), "value": "v"
            }}),
        );
        assert_eq!(response["ok"], json!(true), "{response}");
    }
    let page = dispatch(
        &mut manager,
        json!({"request_id": "w", "op": "memory.window", "params": {
            "session_id": "s1", "offset": 2, "limit": 2
        }}),
    );
    assert_eq!(page["ok"], json!(true));
    assert_eq!(page["data"]["total"], json!(5));
    let entries = page["data"]["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["key"], json!("key-02"));
    assert_eq!(entries[1]["key"], json!("key-03"));

    // The second session never sees s1's context.
    let other = dispatch(
        &mut manager,
        json!({"request_id": "g", "op": "memory.window", "params": {
            "session_id": "s2", "offset": 0, "limit": 8
        }}),
    );
    assert_eq!(other["data"]["total"], json!(0));

    // Component descriptors travel the session protocol.
    let document: Value = serde_json::from_str(
        &std::fs::read_to_string(format!(
            "{}/examples/react-bounded.workflow.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("read"),
    )
    .expect("json");
    let described = dispatch(
        &mut manager,
        json!({"request_id": "d", "op": "component.describe", "params": {
            "session_id": "s1", "document": document, "component": "react-model"
        }}),
    );
    assert_eq!(described["ok"], json!(true), "{described}");
    assert_eq!(
        described["data"]["implementation"]["behavior"],
        json!("react_model")
    );
}

#[test]
fn context_carrying_workflow_passes_the_brief_between_agents() {
    // Workflow E: the second agent reads the assembled context of the first.
    let text = r#"{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "session-context",
  "root": "flow",
  "nodes": [
    {"id": "brief", "kind": "input", "name": "brief", "value_type": "string", "default": "field-notes"},
    {"id": "flow", "kind": "sequence", "children": ["first", "second"]},
    {"id": "first", "kind": "agent", "component": "first-agent"},
    {"id": "second", "kind": "agent", "component": "second-agent"}
  ],
  "edges": [
    {"from": "brief", "from_port": "out", "to": "first", "to_port": "in"},
    {"from": "first", "from_port": "out", "to": "second", "to_port": "in"},
    {"from": "first", "from_port": "out", "to": "second", "to_port": "context"}
  ],
  "components": [
    {"name": "first-agent", "version": "sim-1", "role": "agent",
     "behavior": "prefix", "prefix": "scouted",
     "assembly_pin": "experimental-sim/first-agent@sim-1", "support": "simulated"},
    {"name": "second-agent", "version": "sim-1", "role": "agent",
     "behavior": "pair",
     "assembly_pin": "experimental-sim/second-agent@sim-1", "support": "simulated"}
  ]
}"#;
    let document = WorkflowDocument::parse(text).expect("parse");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = af_composition::RunRepository::new(world);
    let handle = repo
        .run_document(
            &document,
            &std::collections::BTreeMap::from([("brief".to_owned(), "tide-pools".to_owned())]),
            Some("context-run"),
        )
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let second = report
        .outputs
        .iter()
        .find(|output| output.node_id == "second")
        .expect("second agent output");
    // pair behavior: context|input — the context port carries the first turn.
    assert_eq!(second.value, "scouted:tide-pools|scouted:tide-pools");
}
