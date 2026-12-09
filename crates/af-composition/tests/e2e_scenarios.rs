//! End-to-end scenarios A–H from the workbench goal, each driven through
//! the real parse → expand → compile_static → reducer path.

use af_composition::{
    HarnessConfig, RunRepository, WorkflowDocument, parse_module, plan_execute_review, react,
    router_specialist,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn run(
    document: &WorkflowDocument,
    map: &BTreeMap<String, String>,
    run_id: &str,
) -> af_composition::RunReport {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo.run_document(document, map, Some(run_id)).expect("run");
    repo.report(&handle.run_id).expect("report").clone()
}

#[test]
fn scenario_a_research_tool_writer_reuses_one_module_twice() {
    let path = format!(
        "{}/examples/module-research-writer.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let document =
        WorkflowDocument::parse(&std::fs::read_to_string(path).expect("read")).expect("parse");
    assert_eq!(document.provenance.as_ref().unwrap().instances.len(), 2);
    let report = run(&document, &inputs(&[("task", "tides")]), "scenario-a");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(report.invocations.len(), 4);
}

#[test]
fn scenario_b_react_immediate_multi_round_and_over_budget() {
    // Over-budget at one round reaches the fail-closed limit stop.
    let one = react(&HarnessConfig::bounded("b1", 1)).expect("react 1");
    let over = run(
        &WorkflowDocument::parse(&one.to_workflow_json()).unwrap(),
        &inputs(&[("task", "research tides")]),
        "scenario-b-limit",
    );
    assert_eq!(over.workflow_outcome.as_deref(), Some("failed"));

    // Two rounds run the tool branch then finalize.
    let two = react(&HarnessConfig::bounded("b2", 2)).expect("react 2");
    let happy = run(
        &WorkflowDocument::parse(&two.to_workflow_json()).unwrap(),
        &inputs(&[("task", "research tides")]),
        "scenario-b-happy",
    );
    assert_eq!(happy.workflow_outcome.as_deref(), Some("succeeded"));
    let selects = happy
        .journal_events
        .iter()
        .filter(|event| **event == "SelectCaseChosen")
        .count();
    assert_eq!(selects, 2);
}

#[test]
fn scenario_c_review_failure_drives_limited_retry_then_recovery() {
    let assembly = plan_execute_review(&HarnessConfig::bounded("c", 2), true);
    let document = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("parse");
    let report = run(&document, &inputs(&[("task", "review me")]), "scenario-c");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let flaky = report
        .invocations
        .iter()
        .filter(|call| call.component == "h-flaky")
        .count();
    assert_eq!(flaky, 2, "one retry means two failed attempts");
    assert!(
        report
            .invocations
            .iter()
            .any(|call| call.component == "h-recovery")
    );
}

#[test]
fn scenario_d_router_selects_one_specialist_from_structured_result() {
    let assembly = router_specialist(&HarnessConfig::bounded("d", 2), 3);
    let document = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("parse");
    let report = run(&document, &inputs(&[("task", "route me")]), "scenario-d");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        report
            .invocations
            .iter()
            .filter(|call| call.component == "h-specialist")
            .count(),
        1
    );
}

fn foreach_module_workflow() -> WorkflowDocument {
    let module = json!({
        "format": "agentflow.module.experimental",
        "format_version": 1,
        "id": "echo-module",
        "version": "1.0.0",
        "inputs": [{"name": "topic", "value_type": "string", "required": true, "default": null}],
        "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
        "params": [],
        "capabilities": ["echo-agent"],
        "body": {
            "root": "echo",
            "nodes": [
                {"id": "in-topic", "kind": "input", "name": "topic", "value_type": "string"},
                {"id": "echo", "kind": "agent", "component": "echo-agent"},
                {"id": "out-result", "kind": "output", "name": "result"}
            ],
            "edges": [
                {"from": "in-topic", "from_port": "out", "to": "echo", "to_port": "in"},
                {"from": "echo", "from_port": "out", "to": "out-result", "to_port": "in"}
            ]
        }
    });
    let digest = parse_module(&module.to_string())
        .expect("module")
        .digest_hex();
    let workflow = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "foreach-module",
        "root": "flow",
        "nodes": [
            {"id": "topic", "kind": "input", "name": "topic", "value_type": "string"},
            {"id": "flow", "kind": "sequence", "children": ["splitter", "scan"]},
            {"id": "splitter", "kind": "tool", "component": "splitter"},
            {"id": "scan", "kind": "loop", "items": [], "body": "m1"},
            {"id": "m1", "kind": "module", "module": "echo-module", "version": "1.0.0",
             "digest": digest, "bindings": {}}
        ],
        "edges": [
            {"from": "topic", "from_port": "out", "to": "splitter", "to_port": "in"},
            {"from": "splitter", "from_port": "items", "to": "scan", "to_port": "source"},
            {"from": "scan", "from_port": "item", "to": "m1", "to_port": "topic"}
        ],
        "modules": [module],
        "components": [
            {"name": "splitter", "version": "sim-1", "role": "tool", "behavior": "echo",
             "prefix": "", "assembly_pin": "experimental-sim/splitter@sim-1", "support": "simulated"},
            {"name": "echo-agent", "version": "sim-1", "role": "agent", "behavior": "prefix",
             "prefix": "echoed", "assembly_pin": "experimental-sim/echo-agent@sim-1",
             "support": "simulated"}
        ]
    });
    WorkflowDocument::parse(&workflow.to_string()).expect("parse")
}

#[test]
fn scenario_e_foreach_invokes_a_module_once_per_iteration_with_isolation() {
    let document = foreach_module_workflow();
    let report = run(
        &document,
        &inputs(&[("topic", "alpha,beta,gamma")]),
        "scenario-e",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let module_calls: Vec<&str> = report
        .invocations
        .iter()
        .filter(|call| call.node_id.contains("m1__echo"))
        .map(|call| call.node_id.as_str())
        .collect();
    assert_eq!(module_calls.len(), 3, "one module invocation per item");
    // Every iteration gets its own occurrence path.
    let distinct_occurrences: std::collections::BTreeSet<&str> = report
        .instances
        .iter()
        .map(|instance| instance.key.as_str())
        .collect();
    assert!(distinct_occurrences.len() >= 3);
    let values: Vec<&str> = report
        .outputs
        .iter()
        .filter(|output| output.node_id.contains("m1__echo"))
        .map(|output| output.value.as_str())
        .collect();
    for item in ["alpha", "beta", "gamma"] {
        assert!(
            values.iter().any(|value| value.contains(item)),
            "missing iteration output for {item}: {values:?}"
        );
    }
}

#[test]
fn scenario_f_same_module_runs_independently_in_two_repositories() {
    let document = foreach_module_workflow();
    let first = run(&document, &inputs(&[("topic", "one,two")]), "scenario-f-1");
    let second = run(
        &document,
        &inputs(&[("topic", "three,four,five")]),
        "scenario-f-2",
    );
    assert_ne!(first.run_id, second.run_id);
    assert_ne!(first.live_projection_hex, second.live_projection_hex);
}

#[test]
fn scenario_g_module_run_can_be_cancelled_before_start() {
    let mut document = foreach_module_workflow();
    document.cancel_before_start = true;
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &document,
            &inputs(&[("topic", "alpha,beta")]),
            Some("scenario-g"),
        )
        .expect("run accepts the cancel request");
    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("cancelled".to_owned())
    );
    // No handler ever ran.
    let attempts = repo.attempts(&handle.run_id).expect("attempts");
    assert!(attempts.is_empty());
    let cancellation = repo.cancellation(&handle.run_id).expect("cancel view");
    assert!(cancellation.terminal_cancelled);
}

#[test]
fn scenario_h_negative_conditions_all_fail_closed() {
    // 1. Recursive module reference.
    let recursive = json!({
        "format": "agentflow.module.experimental", "format_version": 1,
        "id": "looping", "version": "1.0.0",
        "inputs": [{"name": "topic", "value_type": "string", "required": true, "default": null}],
        "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
        "params": [], "capabilities": [],
        "body": {"root": "self-call", "nodes": [
            {"id": "in-topic", "kind": "input", "name": "topic", "value_type": "string"},
            {"id": "self-call", "kind": "module", "module": "looping", "version": "1.0.0",
             "digest": "x", "bindings": {}},
            {"id": "out-result", "kind": "output", "name": "result"}],
            "edges": [
                {"from": "in-topic", "from_port": "out", "to": "self-call", "to_port": "topic"},
                {"from": "self-call", "from_port": "result", "to": "out-result", "to_port": "in"}]}
    });
    let mut library = af_composition::ModuleLibrary::new();
    library
        .register(parse_module(&recursive.to_string()).unwrap())
        .unwrap();
    assert_eq!(
        library.validate_references().unwrap_err().code(),
        "module_reference_cycle"
    );

    // 2. Type mismatch across a module boundary.
    let document = foreach_module_workflow();
    let mut value: Value = serde_json::from_str(&document.export()).unwrap();
    value["edges"][2]["to_port"] = json!("missing-port");
    assert_eq!(
        WorkflowDocument::parse(&value.to_string())
            .expect_err("unknown port")
            .code(),
        "module_port_unknown"
    );

    // 3. Module version/digest substitution.
    let mut value: Value = serde_json::from_str(&document.export()).unwrap();
    for node in value["nodes"].as_array_mut().unwrap() {
        if node["kind"] == "module" {
            node["digest"] = json!("0".repeat(64));
        }
    }
    assert_eq!(
        WorkflowDocument::parse(&value.to_string())
            .expect_err("stale digest")
            .code(),
        "module_version_replaced"
    );

    // 4. Budget overrun.
    let assembly = react(&HarnessConfig::bounded("h-budget", 1)).expect("react");
    let mut budget_doc = serde_json::from_str::<Value>(&assembly.to_workflow_json()).unwrap();
    budget_doc["budgets"] = json!({"model_calls": 0});
    let report = run(
        &WorkflowDocument::parse(&budget_doc.to_string()).unwrap(),
        &inputs(&[("task", "research tides")]),
        "scenario-h-budget",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(!report.budget_refusals.is_empty());
}
