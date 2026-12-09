//! User-defined harness templates: generated graphs run through the real
//! parse → expand/validate → compile_static → reducer path. Every decision is
//! a reducer-evaluated SELECT over a model-produced structured envelope.

use af_composition::document::COMPILE_TIME_BOUNDED_UNROLLING;
use af_composition::{
    HarnessBuilder, HarnessConfig, HarnessPart, WorkflowDocument, generate_critique_refine,
    plan_execute_review, react, router_specialist,
};
use std::collections::BTreeMap;

fn run_json(workflow_json: &str, run_id: &str) -> af_composition::RunReport {
    let document = WorkflowDocument::parse(workflow_json).expect("generated workflow parses");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = af_composition::RunRepository::new(world);
    let inputs = BTreeMap::from([("task".to_owned(), "research tides".to_owned())]);
    let handle = repo
        .run_document(&document, &inputs, Some(run_id))
        .expect("run");
    repo.report(&handle.run_id).expect("report").clone()
}

fn components(report: &af_composition::RunReport) -> Vec<&str> {
    report
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect()
}

#[test]
fn react_harness_drives_real_model_decisions_and_latches_final() {
    let assembly = react(&HarnessConfig::bounded("react-b2", 2)).expect("react assembly");
    let json = assembly.to_workflow_json();
    assert!(json.contains(COMPILE_TIME_BOUNDED_UNROLLING));
    // Stable unrolled identities are part of the generated graph.
    assert!(json.contains("model1") && json.contains("decide2"));
    let report = run_json(&json, "harness-react");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));

    let called = components(&report);
    assert!(called.contains(&"h-model"));
    assert!(called.contains(&"h-parser"));
    assert!(
        called.contains(&"h-tool"),
        "the tool branch runs once: {called:?}"
    );
    assert!(called.contains(&"h-stop"));
    // The second model finalizes, so the step-budget stop never runs.
    assert!(!called.contains(&"h-limit"));
    assert!(!called.contains(&"h-unknown"));
    // Two reducer SELECT decisions, one per round.
    let selects = report
        .journal_events
        .iter()
        .filter(|event| **event == "SelectCaseChosen")
        .count();
    assert_eq!(selects, 2);
    // After the Final latch, no further model turn is possible: the recorded
    // replay is handler-free and reproduces the projection.
    assert!(report.recovery_matches);
}

#[test]
fn react_harness_over_budget_terminates_at_the_limit_stop() {
    // One round only: the model's tool action has no next round and selects
    // the fail-closed step-budget stop.
    let assembly = react(&HarnessConfig::bounded("react-b1", 1)).expect("assembly");
    let report = run_json(&assembly.to_workflow_json(), "harness-react-limit");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(components(&report).contains(&"h-limit"));
}

#[test]
fn round_count_is_configurable_with_stable_identities_and_a_size_cap() {
    let three = react(&HarnessConfig::bounded("react-b3", 3)).expect("assembly");
    let parsed = WorkflowDocument::parse(&three.to_workflow_json()).expect("parse");
    let ids: Vec<&str> = parsed
        .composition
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    assert!(ids.contains(&"model3"));
    assert!(ids.contains(&"decide3"));
    // Deterministic regeneration yields the same graph.
    let again = react(&HarnessConfig::bounded("react-b3", 3)).expect("again");
    assert_eq!(again.graph, three.graph);
    let too_large = HarnessConfig::bounded("bad", af_composition::HARNESS_MAX_ROUNDS + 1);
    assert_eq!(
        react(&too_large).expect_err("capped").code(),
        "harness_config_rejected"
    );
}

#[test]
fn plan_execute_review_accepts_on_the_first_pass() {
    let assembly = plan_execute_review(&HarnessConfig::bounded("per-happy", 2), false);
    let report = run_json(&assembly.to_workflow_json(), "harness-per-ok");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let called = components(&report);
    assert!(called.contains(&"h-planner"));
    assert!(called.contains(&"h-exec"));
    assert!(called.contains(&"h-parser"));
    assert!(called.contains(&"h-stop"));
    // No failure, no retry occurrence, no recovery.
    assert!(!called.contains(&"h-flaky"));
    assert!(!called.contains(&"h-recovery"));
}

#[test]
fn plan_execute_review_retries_then_recovers_and_review_accepts() {
    let assembly = plan_execute_review(&HarnessConfig::bounded("per-flaky", 2), true);
    let report = run_json(&assembly.to_workflow_json(), "harness-per-flaky");
    // The retry budget exhausts, HANDLE runs the recovery agent whose final
    // envelope the reviewer accepts.
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let called = components(&report);
    assert!(called.contains(&"h-flaky"));
    assert!(called.contains(&"h-recovery"));
    assert!(called.contains(&"h-stop"));
    // The flaky tool really did exhaust its retry occurrence.
    let flaky_attempts = report
        .invocations
        .iter()
        .filter(|call| call.component == "h-flaky")
        .count();
    assert_eq!(
        flaky_attempts, 2,
        "one retry means two attempts: {called:?}"
    );
    assert!(
        report
            .instances
            .iter()
            .any(|view| view.key.contains("occ.2")),
        "a retry occurrence must be visible: {:?}",
        report.instances
    );
}

#[test]
fn generate_critique_refine_accepts_immediately_without_refinement() {
    let assembly = generate_critique_refine(&HarnessConfig::bounded("gcr-final", 2), true);
    let report = run_json(&assembly.to_workflow_json(), "harness-gcr-final");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let called = components(&report);
    assert!(called.contains(&"h-generator"));
    assert!(!called.contains(&"h-refiner"), "refine branch stays closed");
}

#[test]
fn generate_critique_refine_runs_the_refine_pass_on_a_tool_envelope() {
    let assembly = generate_critique_refine(&HarnessConfig::bounded("gcr-refine", 2), false);
    let report = run_json(&assembly.to_workflow_json(), "harness-gcr-refine");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let called = components(&report);
    assert!(
        called.contains(&"h-refiner"),
        "the refine branch opens: {called:?}"
    );
    assert!(!called.contains(&"accept-stop"));
}

#[test]
fn router_selects_exactly_one_specialist_and_skips_the_others() {
    let assembly = router_specialist(&HarnessConfig::bounded("router-3", 2), 3);
    let report = run_json(&assembly.to_workflow_json(), "harness-router");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let specialist_calls = report
        .invocations
        .iter()
        .filter(|call| call.component == "h-specialist")
        .count();
    assert_eq!(specialist_calls, 1, "only the selected specialist runs");
    let selects = report
        .journal_events
        .iter()
        .filter(|event| **event == "SelectCaseChosen")
        .count();
    assert_eq!(selects, 1);
}

#[test]
fn a_user_assembled_harness_from_minimal_parts_runs_without_a_template() {
    // Fifth harness: free composition of Input → Prompt → Model → Parse →
    // Decision(stop/fail) using only the builder primitives.
    let mut builder = HarnessBuilder::new("free-harness");
    builder
        .input("task", "task", "string")
        .agent("prompt", "h-prompt")
        .agent("model", "h-model")
        .tool("parser", "h-parser")
        .branch(
            "decide",
            &[
                (1, "stop-ok1".to_owned()),
                (2, "stop-ok2".to_owned()),
                (3, "stop-bad".to_owned()),
            ],
        )
        .tool("stop-ok1", "h-stop")
        .tool("stop-ok2", "h-stop")
        .tool("stop-bad", "h-unknown")
        .sequence("flow", &["prompt", "model", "parser", "decide"])
        .connect("task", "out", "prompt", "in")
        .connect("prompt", "out", "model", "in")
        .connect("model", "out", "parser", "in")
        .connect("parser", "code", "decide", "selector")
        .connect("model", "out", "stop-ok1", "in")
        .connect("model", "out", "stop-ok2", "in")
        .connect("task", "out", "stop-bad", "in");
    builder
        .component(af_composition::ComponentSpec {
            name: "h-prompt".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: "prefix".to_owned(),
            prefix: "prompt".to_owned(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(af_composition::ComponentSpec {
            name: "h-model".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: "react_model_final".to_owned(),
            prefix: "search".to_owned(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(af_composition::ComponentSpec {
            name: "h-parser".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "react_parser".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(af_composition::ComponentSpec {
            name: "h-stop".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "echo".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(af_composition::ComponentSpec {
            name: "h-unknown".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "fail".to_owned(),
            prefix: String::new(),
            failure: Some("agentflow.test.semantic@1/BadAction".to_owned()),
            tool_catalog: Vec::new(),
        });
    let assembly = builder.finish(
        "flow",
        serde_json::json!({ "model_calls": 2, "tool_calls": 3, "invocations": 5 }),
    );
    let report = run_json(&assembly.to_workflow_json(), "harness-free");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(components(&report).contains(&"h-prompt"));
}

#[test]
fn harness_assembly_becomes_a_reusable_module_with_provenance() {
    let assembly = react(&HarnessConfig::bounded("react-module", 2)).expect("assembly");
    let module = assembly
        .as_module("react-harness", "1.0.0")
        .expect("harness module");
    let mut library = af_composition::ModuleLibrary::new();
    library.register(module.clone()).expect("register");
    let digest = module.digest_hex();
    let graph = af_composition::ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![
            af_composition::BodyNode::Native(af_composition::Node {
                id: "task".to_owned(),
                kind: af_composition::NodeKind::Input {
                    name: "task".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            }),
            af_composition::BodyNode::Instance(af_composition::ModuleInstance {
                id: "i1".to_owned(),
                module: "react-harness".to_owned(),
                version: "1.0.0".to_owned(),
                digest,
                skill_digest: None,
                bindings: BTreeMap::new(),
            }),
        ],
        edges: vec![af_composition::Edge {
            from: "task".to_owned(),
            from_port: "out".to_owned(),
            to: "i1".to_owned(),
            to_port: "task".to_owned(),
        }],
    };
    let expanded = library.expand(&graph, "harness-in-module").expect("expand");
    assert_eq!(expanded.provenance.instances.len(), 1);
    let origin = expanded
        .provenance
        .origins
        .iter()
        .find(|record| record.origin_node == "model1")
        .expect("model1 origin");
    assert_eq!(origin.origin_module.as_deref(), Some("react-harness@1.0.0"));
}

#[test]
fn harness_parts_map_to_the_frozen_opcodes_without_a_new_one() {
    let parts = [
        HarnessPart::Input,
        HarnessPart::Output,
        HarnessPart::Model,
        HarnessPart::Tool,
        HarnessPart::Prompt,
        HarnessPart::Context,
        HarnessPart::Parse,
        HarnessPart::Validate,
        HarnessPart::Decision,
        HarnessPart::Loop,
        HarnessPart::Retry,
        HarnessPart::Recovery,
        HarnessPart::Stop,
    ];
    assert_eq!(parts.len(), 13);
    for part in parts {
        let (_, opcode) = part.realization();
        assert_ne!(opcode, "harness_loop", "no new opcode is introduced");
    }
}
