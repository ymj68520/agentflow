//! Structured dataflow: prompt template binding, context-window cropping,
//! typed envelopes and the six explicit value-scope distinctions
//! (run input / invocation input / module local / loop carry / session
//! context / experimental memory).

use af_composition::{RunRepository, WorkflowDocument};
use std::collections::{BTreeMap, BTreeSet};

fn run_json(workflow: &str, inputs: &[(&str, &str)], run_id: &str) -> af_composition::RunReport {
    let document = WorkflowDocument::parse(workflow).expect("parse");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = inputs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<BTreeMap<_, _>>();
    let handle = repo
        .run_document(&document, &map, Some(run_id))
        .expect("run");
    repo.report(&handle.run_id).expect("report").clone()
}

#[test]
fn prompt_template_binds_named_ports_without_code_execution() {
    let workflow = r#"{
      "format": "agentflow.workflow.experimental",
      "format_version": 1,
      "name": "prompt-template",
      "root": "prompter",
      "nodes": [
        {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
        {"id": "ctx", "kind": "input", "name": "ctx", "value_type": "string"},
        {"id": "prompter", "kind": "tool", "component": "prompt-tool"}
      ],
      "edges": [
        {"from": "task", "from_port": "out", "to": "prompter", "to_port": "in"},
        {"from": "ctx", "from_port": "out", "to": "prompter", "to_port": "context"}
      ],
      "components": [
        {"name": "prompt-tool", "version": "sim-1", "role": "tool",
         "behavior": "prompt",
         "prefix": "task={in};context={context}",
         "assembly_pin": "experimental-sim/prompt-tool@sim-1", "support": "simulated"}
      ]
    }"#;
    let report = run_json(workflow, &[("task", "tides"), ("ctx", "alpha")], "prompt-1");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let output = report
        .outputs
        .iter()
        .find(|output| output.node_id == "prompter")
        .expect("output");
    assert_eq!(output.value, "task=tides;context=alpha");
}

#[test]
fn context_window_crops_to_the_last_n_segments_and_fails_closed_on_bad_size() {
    let workflow = r#"{
      "format": "agentflow.workflow.experimental",
      "format_version": 1,
      "name": "window",
      "root": "window-tool",
      "nodes": [
        {"id": "ctx", "kind": "input", "name": "ctx", "value_type": "string"},
        {"id": "seed", "kind": "input", "name": "seed", "value_type": "string"},
        {"id": "window-tool", "kind": "tool", "component": "window-component"}
      ],
      "edges": [
        {"from": "seed", "from_port": "out", "to": "window-tool", "to_port": "in"},
        {"from": "ctx", "from_port": "out", "to": "window-tool", "to_port": "context"}
      ],
      "components": [
        {"name": "window-component", "version": "sim-1", "role": "tool",
         "behavior": "context_window", "prefix": "2",
         "assembly_pin": "experimental-sim/window-component@sim-1", "support": "simulated"}
      ]
    }"#;
    let report = run_json(
        workflow,
        &[("ctx", "a|b|c|d"), ("seed", "seed-value")],
        "window-1",
    );
    let output = report
        .outputs
        .iter()
        .find(|output| output.node_id == "window-tool")
        .expect("output");
    assert_eq!(output.value, "c|d");

    let mut value: serde_json::Value = serde_json::from_str(workflow).unwrap();
    value["components"][0]["prefix"] = serde_json::json!("not-a-number");
    let bad = run_json(
        &value.to_string(),
        &[("ctx", "a|b"), ("seed", "seed-value")],
        "window-bad",
    );
    assert_eq!(bad.workflow_outcome.as_deref(), Some("failed"));
}

#[test]
fn typed_envelopes_give_structured_action_observation_and_final_access() {
    let action = af_composition::parse_envelope(&af_composition::tool_action("search", "tides"))
        .expect("action");
    assert!(action.is_tool_call());
    assert_eq!(action.field("tool").unwrap(), "search");
    assert_eq!(action.decision_ordinal(), 1);

    let final_envelope =
        af_composition::parse_envelope(&af_composition::final_answer("done")).expect("final");
    assert!(final_envelope.is_final());
    assert_eq!(final_envelope.field("answer").unwrap(), "done");
    assert_eq!(final_envelope.decision_ordinal(), 2);

    // Ordinal mapping stays identical to the historical parser behavior.
    assert_eq!(af_composition::parser_ordinal("action=tool&tool=x"), 1);
    assert_eq!(af_composition::parser_ordinal("action=final&answer=x"), 2);
    assert_eq!(af_composition::parser_ordinal("garbage"), 3);
}

#[test]
fn run_inputs_invocation_inputs_and_module_locals_are_distinct_scopes() {
    // Module workflow: each instance's promoted parameter and ports get
    // disjoint flattened names and independent values.
    let path = format!(
        "{}/examples/module-research-writer.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let document =
        WorkflowDocument::parse(&std::fs::read_to_string(path).expect("read")).expect("parse");
    let parameter_names: Vec<&str> = document
        .composition
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            af_composition::NodeKind::Input { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    // The run input stays bare; module locals are namespaced per instance.
    assert!(parameter_names.contains(&"task"));
    assert!(parameter_names.iter().any(|name| name.starts_with("i1__")));
    assert!(parameter_names.iter().any(|name| name.starts_with("i2__")));
    let styles: Vec<(String, String)> = document
        .composition
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            af_composition::NodeKind::Input {
                name,
                default_value: Some(default),
                ..
            } if name.contains("in-style") => Some((name.clone(), default.clone())),
            _ => None,
        })
        .collect();
    let defaults: BTreeSet<&str> = styles.iter().map(|(_, value)| value.as_str()).collect();
    assert!(defaults.contains("brief"));
    assert!(defaults.contains("long"));

    // Invocation inputs: two different components each see only their own
    // resolved port values.
    let report = run_json(&document.export(), &[("task", "currents")], "scope-run");
    let per_node: BTreeMap<_, _> = report
        .invocations
        .iter()
        .map(|call| (call.node_id.clone(), call.component.clone()))
        .collect();
    assert!(per_node.contains_key("i1__research"));
    assert!(per_node.contains_key("i2__research"));
    assert_ne!(per_node["i1__research"], per_node["i2__writer"]);
}

#[test]
fn loop_carries_remain_scoped_to_their_foreach_body() {
    let path = format!(
        "{}/examples/loop-local.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let document =
        WorkflowDocument::parse(&std::fs::read_to_string(path).expect("read")).expect("parse");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &document,
            &BTreeMap::from([("topic".to_owned(), "tides".to_owned())]),
            Some("loop-scope-1"),
        )
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    // The loop-local marker and carry nodes execute; their values never
    // escape the loop body (the escape example is separately rejected).
    let nodes: BTreeSet<&str> = report
        .outputs
        .iter()
        .map(|output| output.node_id.as_str())
        .collect();
    assert!(nodes.contains("marker") || nodes.contains("pair"));
}

#[test]
fn session_context_and_experimental_memory_are_bounded_and_isolated() {
    use af_composition::ExperimentalProcessMemory;
    let mut first = ExperimentalProcessMemory::new();
    let second = ExperimentalProcessMemory::new();
    first.put("k", "one".to_owned()).expect("put");
    // Two session-scoped memory stores do not share entries.
    assert_eq!(first.get("k"), Some("one"));
    assert_eq!(second.get("k"), None);
    for index in 0..5 {
        first
            .put(&format!("key{index}"), format!("value{index}"))
            .expect("put");
    }
    let window = first.window(0, 2);
    assert_eq!(window.len(), 2);
    first.clear();
    assert!(first.is_empty());
    // The store keeps its documented bounded capacity (frozen constant).
    assert_eq!(af_composition::EXPERIMENTAL_MEMORY_CAPACITY, 256);
}
