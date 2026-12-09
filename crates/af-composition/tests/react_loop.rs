//! Model-driven bounded ReAct loop: structured actions, reducer-evaluated
//! decisions, early termination through the SELECT latch, fail-closed
//! unknown/tool/parse paths, and pre-dispatch budget integration.
//!
//! The simulator model decides from the assembled transcript (the context
//! port); tests provide only the task and the tool catalog, never per-round
//! branch instructions. Every model, parse and tool step is a real INVOKE/
//! SELECT observable in the canonical journal.

use std::collections::BTreeMap;

use af_composition::{RunRepository, WorkflowDocument};

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("workflow file");
    WorkflowDocument::parse(&text).expect("parse")
}

fn run(
    document: &WorkflowDocument,
    inputs: &[(&str, &str)],
    run_id: &str,
) -> af_composition::RunReport {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = inputs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect::<BTreeMap<_, _>>();
    let handle = repo
        .run_document(document, &map, Some(run_id))
        .expect("run");
    repo.report(&handle.run_id).expect("report").clone()
}

#[test]
fn model_decides_tool_then_final_and_unselected_rounds_never_run() {
    let document = load("react-bounded");
    let report = run(&document, &[("task", "research tides")], "react-1");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));

    // The model's structured actions and the parser's int64 decisions are
    // both visible as ordinary invocations.
    let components: Vec<&str> = report
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect();
    assert!(components.contains(&"react-model"), "{components:?}");
    assert!(components.contains(&"react-parser"));
    assert!(components.contains(&"react-tool"));
    assert!(components.contains(&"stop-echo"));
    let model_calls = components
        .iter()
        .filter(|name| **name == "react-model")
        .count();
    assert_eq!(model_calls, 2, "exactly two model turns: {components:?}");

    // Two reducer SELECT decisions and no invented control semantics.
    let selects = report
        .journal_events
        .iter()
        .filter(|event| **event == "SelectCaseChosen")
        .count();
    assert_eq!(selects, 2);

    // Early termination: bounded-round and fail-closed nodes are never called.
    assert!(
        !components.contains(&"fail-limit"),
        "the second model finalizes, so the step-budget node never runs"
    );
    assert!(
        !components.contains(&"fail-unknown"),
        "no unknown action occurs on the happy path"
    );

    // The final answer carries the tool observation the model consumed.
    let final_output = report
        .outputs
        .iter()
        .find(|output| output.node_id == "finish2")
        .expect("final output");
    assert!(
        final_output
            .value
            .contains("action=final&answer=search:research tides"),
        "unexpected final output: {}",
        final_output.value
    );

    // Recorded replay stays handler-free and matches the live projection.
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = BTreeMap::from([("task".to_owned(), "research tides".to_owned())]);
    let handle = repo
        .run_document(&document, &map, Some("react-1-replay"))
        .expect("run");
    let replay = repo.replay_recorded(&handle.run_id).expect("replay");
    assert_eq!(replay.handler_calls, 0);
    assert!(replay.matches);
}

#[test]
fn empty_task_drives_unknown_action_into_fail_closed_terminal() {
    let document = load("react-bounded");
    let report = run(&document, &[("task", "")], "react-unknown");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    let components: Vec<&str> = report
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect();
    // The unknown branch is selected; its fail component runs once.
    assert!(components.contains(&"fail-unknown"), "{components:?}");
    assert!(!components.contains(&"react-tool"));
    assert!(!components.contains(&"fail-limit"));
}

#[test]
fn tool_outside_catalog_fails_with_the_pinned_unknown_tool_failure() {
    // Rewrite the catalog so "search" is not registered.
    let path = format!(
        "{}/examples/react-bounded.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    for component in value["components"].as_array_mut().expect("components") {
        if component["name"] == "react-tool" {
            component["tool_catalog"] = serde_json::json!(["atlas"]);
        }
    }
    let document = WorkflowDocument::parse(&value.to_string()).expect("parse");
    let report = run(&document, &[("task", "research tides")], "react-bad-tool");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    let failed = report
        .invocations
        .iter()
        .find(|call| call.component == "react-tool")
        .expect("react-tool was attempted");
    assert_eq!(failed.outcome, "failed");
    assert_eq!(
        failed.failure.as_deref(),
        Some("agentflow.test.semantic@1/UnknownTool")
    );
    // The model never gets a second turn because the tool path fails closed.
    let model_calls = report
        .invocations
        .iter()
        .filter(|call| call.component == "react-model")
        .count();
    assert_eq!(model_calls, 1);
}

#[test]
fn model_budget_of_one_refuses_the_second_model_before_started() {
    let path = format!(
        "{}/examples/react-bounded.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    value["budgets"]["model_calls"] = serde_json::json!(1);
    let document = WorkflowDocument::parse(&value.to_string()).expect("parse");
    let report = run(&document, &[("task", "research tides")], "react-budget");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));

    // Exactly one model call ran; the second was refused at preparation.
    let model_calls = report
        .invocations
        .iter()
        .filter(|call| call.component == "react-model")
        .count();
    assert_eq!(model_calls, 1);
    let refusal = report
        .budget_refusals
        .iter()
        .find(|refusal| refusal.budget == "model_calls")
        .expect("model budget refusal");
    assert_eq!(refusal.stage, "pre_dispatch");
    assert_eq!(refusal.limit, 1);
    assert_eq!(refusal.observed, 1);
    assert_eq!(refusal.node_id, "model2");
    // The refused occurrence never schedules any attempt: every attempt view
    // belongs to the one model turn that was admitted before the cap.
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = BTreeMap::from([("task".to_owned(), "research tides".to_owned())]);
    let handle = repo
        .run_document(&document, &map, Some("react-budget-view"))
        .expect("run");
    let attempts = repo.attempts(&handle.run_id).expect("attempts");
    let model_attempts = attempts
        .iter()
        .filter(|attempt| attempt.occurrence == refusal.occurrence)
        .count();
    assert_eq!(
        model_attempts, 0,
        "refused occurrence has no attempt: {attempts:?}"
    );
    let instances = repo.instances(&handle.run_id).expect("instances");
    let refused_instance = instances
        .iter()
        .find(|view| view.occurrence == refusal.occurrence)
        .expect("the preparation refusal still materializes an instance");
    assert_eq!(refused_instance.outcome, Some("failed"));
    assert_eq!(refused_instance.lifecycle, "terminal");
}

#[test]
fn model_budget_boundary_of_two_converges() {
    let path = format!(
        "{}/examples/react-bounded.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    value["budgets"]["model_calls"] = serde_json::json!(2);
    let document = WorkflowDocument::parse(&value.to_string()).expect("parse");
    let report = run(&document, &[("task", "research tides")], "react-boundary");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.budget_refusals.is_empty());
}

#[test]
fn bad_action_envelope_reaches_the_react_tool_failure_path() {
    // A react_tool receiving a non-tool action fails with the bad-action pin.
    let text = r#"{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "react-bad-action",
  "root": "call",
  "nodes": [
    {"id": "task", "kind": "input", "name": "task"},
    {"id": "call", "kind": "tool", "component": "react-tool"}
  ],
  "edges": [
    {"from": "task", "from_port": "out", "to": "call", "to_port": "in"}
  ],
  "components": [
    {"name": "react-tool", "version": "sim-1", "role": "tool",
     "behavior": "react_tool", "tool_catalog": ["search"],
     "assembly_pin": "experimental-sim/react-tool@sim-1", "support": "simulated"}
  ]
}"#;
    let document = WorkflowDocument::parse(text).expect("parse");
    let report = run(
        &document,
        &[("task", "action=final&answer=x")],
        "bad-action",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    let failed = &report.invocations[0];
    assert_eq!(failed.component, "react-tool");
    assert_eq!(failed.outcome, "failed");
    assert_eq!(
        failed.failure.as_deref(),
        Some("agentflow.test.semantic@1/BadAction")
    );
}

#[test]
fn bounded_examples_carry_the_compile_time_unrolling_marker() {
    use af_composition::document::COMPILE_TIME_BOUNDED_UNROLLING;
    for name in ["react-bounded", "agent-loop-bounded"] {
        let path = format!(
            "{}/examples/{name}.workflow.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(path).expect("workflow file");
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(
            value["lowering"].as_str(),
            Some(COMPILE_TIME_BOUNDED_UNROLLING),
            "{name} must declare its bounded-unrolling lowering honestly"
        );
        // The advisory annotation must not change the parsed graph behavior.
        let parsed = WorkflowDocument::parse(&text).expect("parse with annotation");
        assert_eq!(parsed.composition.name, name);
    }
}

#[test]
fn immediate_final_model_finishes_with_zero_business_tool_calls() {
    let document = load("react-immediate-final");
    let report = run(&document, &[("task", "summarize tides")], "react-immediate");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));

    let components: Vec<&str> = report
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect();
    // The model returns action=final on its first turn: the tool branch is
    // never selected, so no business tool (react-tool) invocation exists.
    assert!(!components.contains(&"react-tool"), "{components:?}");
    assert!(!components.contains(&"fail-limit"), "{components:?}");
    assert!(!components.contains(&"fail-unknown"), "{components:?}");
    assert_eq!(
        components
            .iter()
            .filter(|name| **name == "final-model")
            .count(),
        1,
        "exactly one model turn: {components:?}"
    );
    let selects = report
        .journal_events
        .iter()
        .filter(|event| **event == "SelectCaseChosen")
        .count();
    assert_eq!(selects, 1, "one reducer decision selects the final branch");
    let final_output = report
        .outputs
        .iter()
        .find(|output| output.node_id == "finish1")
        .expect("final output");
    assert!(
        final_output
            .value
            .contains("action=final&answer=summarize tides"),
        "unexpected final output: {}",
        final_output.value
    );

    // After Final, no further business call can exist: handler-free replay
    // over the recorded journal reproduces the same projection.
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = BTreeMap::from([("task".to_owned(), "summarize tides".to_owned())]);
    let handle = repo
        .run_document(&document, &map, Some("react-immediate-replay"))
        .expect("run");
    let replay = repo.replay_recorded(&handle.run_id).expect("replay");
    assert_eq!(replay.handler_calls, 0);
    assert!(replay.matches);
}

#[test]
fn immediate_final_empty_task_still_fails_closed_on_the_unknown_branch() {
    let document = load("react-immediate-final");
    let report = run(&document, &[("task", "")], "react-immediate-empty");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    let components: Vec<&str> = report
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect();
    assert!(components.contains(&"fail-unknown"), "{components:?}");
    assert!(!components.contains(&"react-tool"), "{components:?}");
}
