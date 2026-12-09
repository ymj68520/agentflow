//! Round 13: user graph lowering. This target is new and may be run as a whole.
//! It does not call the fixed ReAct template generator.

use af_composition::document::COMPILE_TIME_BOUNDED_UNROLLING;
use af_composition::structured::project_admitted_string;
use af_composition::user_harness::{assemble_user_harness, map_bound_outputs};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, AuthoringProject, CompileWorld,
    RunRepository, WorkflowDocument, contract_for, example_adapter_registry, inspect_document,
    unified_catalog_json,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn run_with(document: &str, inputs: &[(&str, &str)], run_id: &str) -> af_composition::RunReport {
    let parsed = WorkflowDocument::parse(document).expect("parse");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let inputs = inputs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect::<BTreeMap<_, _>>();
    let handle = repo
        .run_document(&parsed, &inputs, Some(run_id))
        .unwrap_or_else(|error| panic!("run {run_id}: {error}"));
    repo.report(&handle.run_id).expect("report").clone()
}

fn run(document: &str, task: &str, run_id: &str) -> af_composition::RunReport {
    run_with(document, &[("task", task)], run_id)
}

fn components(report: &af_composition::RunReport) -> Vec<&str> {
    report
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect()
}

fn bound(report: &af_composition::RunReport, node: &str) -> String {
    report
        .outputs
        .iter()
        .find(|row| row.node_id == node)
        .map(|row| row.value.clone())
        .unwrap_or_default()
}

fn two_model_graph(order: &[&str]) -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "two-models",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "prefix", "prefix": "A", "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "m2", "kind": "model", "component": "model-b", "behavior": "prefix", "prefix": "B", "version": "1.0.0"},
            {"id": "t2", "kind": "tool", "component": "tool-b", "behavior": "prefix", "prefix": "TB", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": order}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "m2", "from_port": "out", "to": "t2", "to_port": "in"}
        ]
    })
    .to_string()
}

#[test]
fn parts_checklist_is_not_rewritten_into_react() {
    let legacy = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "legacy",
        "version": "1.0.0",
        "parts": ["input", "model", "decision", "tool", "context", "final"],
        "edges": [{"from": "input", "to": "model"}]
    });
    let error = assemble_user_harness(&legacy.to_string()).expect_err("parts");
    assert_eq!(error.code(), "harness_graph_required");
    let mut named = two_model_graph(&["m1", "t1", "m2", "t2"]);
    let mut value: Value = serde_json::from_str(&named).expect("json");
    value["template"] = json!("react");
    named = value.to_string();
    let error = assemble_user_harness(&named).expect_err("template");
    assert_eq!(error.code(), "harness_template_refused");
    let error = assemble_user_harness(
        &json!({
            "format": "agentflow.user-harness.experimental",
            "id": "loop",
            "version": "1.0.0",
            "root": "w",
            "nodes": [{"id": "w", "kind": "while"}]
        })
        .to_string(),
    )
    .expect_err("while");
    assert_eq!(error.code(), "dynamic_while_unsupported");
}

#[test]
fn two_models_and_two_tools_follow_the_user_graph() {
    let assembled =
        assemble_user_harness(&two_model_graph(&["m1", "t1", "m2", "t2"])).expect("assemble");
    assert_eq!(assembled.harness.lowering, "direct");
    assert!(!assembled.assembly.bounded_unrolling);
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        !workflow.contains("h-model"),
        "must not inject the react template"
    );
    let report = run(&workflow, "tides", "two-models");
    assert_eq!(
        components(&report),
        vec!["model-a", "tool-a", "model-b", "tool-b"]
    );
    assert_eq!(bound(&report, "t2"), "TB:B:A:tides:tides");
    let world = CompileWorld::load().expect("world");
    let document = WorkflowDocument::parse(&workflow).expect("parse");
    let admission = inspect_document(&world, &document).expect("admit");
    assert!(!admission.plan_digest_hex().is_empty());
}

#[test]
fn reversing_edges_changes_plan_order_and_output() {
    let forward =
        assemble_user_harness(&two_model_graph(&["m1", "t1", "m2", "t2"])).expect("forward");
    let reversed_text = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "two-models",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "prefix", "prefix": "A", "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "m2", "kind": "model", "component": "model-b", "behavior": "prefix", "prefix": "B", "version": "1.0.0"},
            {"id": "t2", "kind": "tool", "component": "tool-b", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["m2", "t2", "m1", "t1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "m2", "from_port": "out", "to": "t2", "to_port": "in"},
            {"from": "t2", "from_port": "out", "to": "m1", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"}
        ]
    })
    .to_string();
    let reversed = assemble_user_harness(&reversed_text).expect("reversed");
    let world = CompileWorld::load().expect("world");
    let forward_doc = WorkflowDocument::parse(&forward.assembly.to_workflow_json()).expect("f");
    let reversed_doc = WorkflowDocument::parse(&reversed.assembly.to_workflow_json()).expect("r");
    let forward_plan = inspect_document(&world, &forward_doc)
        .expect("f admit")
        .plan_digest_hex()
        .to_owned();
    let reversed_plan = inspect_document(&world, &reversed_doc)
        .expect("r admit")
        .plan_digest_hex()
        .to_owned();
    assert_ne!(forward_plan, reversed_plan);
    let forward_report = run(&forward.assembly.to_workflow_json(), "tides", "order-a");
    let reversed_report = run(&reversed.assembly.to_workflow_json(), "tides", "order-b");
    assert_eq!(
        components(&forward_report),
        vec!["model-a", "tool-a", "model-b", "tool-b"]
    );
    assert_eq!(
        components(&reversed_report),
        vec!["model-b", "tool-b", "model-a", "tool-a"]
    );
    assert_ne!(bound(&forward_report, "t2"), bound(&reversed_report, "t1"));
}

#[test]
fn deleting_a_node_changes_the_plan() {
    let full = assemble_user_harness(&two_model_graph(&["m1", "t1", "m2", "t2"])).expect("full");
    let shorter = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "two-models",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "prefix", "prefix": "A", "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"}
        ]
    });
    let short = assemble_user_harness(&shorter.to_string()).expect("short");
    let world = CompileWorld::load().expect("world");
    let full_plan = inspect_document(
        &world,
        &WorkflowDocument::parse(&full.assembly.to_workflow_json()).expect("full doc"),
    )
    .expect("full admit")
    .plan_digest_hex()
    .to_owned();
    let short_plan = inspect_document(
        &world,
        &WorkflowDocument::parse(&short.assembly.to_workflow_json()).expect("short doc"),
    )
    .expect("short admit")
    .plan_digest_hex()
    .to_owned();
    assert_ne!(full_plan, short_plan);
    assert_eq!(
        components(&run(&short.assembly.to_workflow_json(), "tides", "short")),
        vec!["model-a", "tool-a"]
    );
}

#[test]
fn adding_a_branch_skips_the_unselected_tool() {
    let text = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "branched",
        "version": "1.0.0",
        "root": "choose",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "left", "kind": "tool", "component": "left-tool", "behavior": "prefix", "prefix": "L", "version": "1.0.0"},
            {"id": "right", "kind": "tool", "component": "right-tool", "behavior": "prefix", "prefix": "R", "version": "1.0.0"},
            {"id": "choose", "kind": "select", "selector": 2, "cases": [
                {"ordinal": 1, "child": "left"},
                {"ordinal": 2, "child": "right"}
            ]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "left", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "right", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&text.to_string()).expect("assemble");
    let report = run(&assembled.assembly.to_workflow_json(), "tides", "branch");
    assert_eq!(components(&report), vec!["right-tool"]);
    assert_eq!(bound(&report, "right"), "R:tides");
}

#[test]
fn bounded_loop_body_feeds_observation_and_final_stops() {
    let text = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "looped",
        "version": "1.0.0",
        "root": "rounds",
        "lowering": COMPILE_TIME_BOUNDED_UNROLLING,
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "model", "component": "h-model", "behavior": "react_model", "prefix": "search", "version": "sim-1"},
            {"id": "parser", "kind": "parser", "component": "h-parser", "behavior": "react_parser", "version": "sim-1"},
            {"id": "decide", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "ignored"},
                {"ordinal": 2, "child": "finish"},
                {"ordinal": 3, "child": "unknown"}
            ]},
            {"id": "finish", "kind": "tool", "component": "h-stop", "behavior": "echo", "version": "sim-1"},
            {"id": "unknown", "kind": "tool", "component": "h-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/BadAction", "version": "sim-1"},
            {"id": "tool", "kind": "tool", "component": "h-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "sim-1"},
            {"id": "context", "kind": "context", "component": "h-ctx", "behavior": "join", "prefix": "ctx", "version": "sim-1"},
            {"id": "limit", "kind": "tool", "component": "h-limit", "behavior": "fail", "failure": "agentflow.test.semantic@1/StepBudget", "version": "sim-1"},
            {"id": "rounds", "kind": "bounded_loop", "max_steps": 2, "turn": ["model", "parser", "decide"],
             "continue_path": ["tool", "context"], "decision": "decide", "continue_ordinal": 1, "limit": "limit",
             "carry": [{"from": "context", "from_port": "out", "to": "model", "to_port": "context"}]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "parser", "to_port": "in"},
            {"from": "parser", "from_port": "code", "to": "decide", "to_port": "selector"},
            {"from": "model", "from_port": "out", "to": "finish", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "unknown", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"},
            {"from": "tool", "from_port": "out", "to": "context", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "context", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "limit", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&text.to_string()).expect("assemble");
    assert!(assembled.assembly.bounded_unrolling);
    assert_eq!(assembled.harness.lowering, COMPILE_TIME_BOUNDED_UNROLLING);
    assert!(
        assembled
            .source_map
            .iter()
            .any(|row| row.user_node == "model" && row.lowered.len() == 2)
    );
    let report = run(&assembled.assembly.to_workflow_json(), "tides", "looped");
    let called = components(&report);
    assert_eq!(called.iter().filter(|name| **name == "h-model").count(), 2);
    assert_eq!(called.iter().filter(|name| **name == "h-tool").count(), 1);
    assert!(
        !called.contains(&"h-limit"),
        "final must not open the limit stop"
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
}

/// Case C. The loop body is the user's model, tool and context, unrolled at
/// compile time. It is not a while opcode and not a hidden `react()` rewrite.
/// The second model must be handed the first tool's handler reply. Final on
/// that observation must not enter the already-lowered continue path.
#[test]
fn case_c_observation_reaches_next_model_and_final_stops() {
    let text = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "case-c",
        "version": "1.0.0",
        "root": "rounds",
        "lowering": COMPILE_TIME_BOUNDED_UNROLLING,
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "model", "component": "h-model", "behavior": "react_model", "prefix": "search", "version": "sim-1"},
            {"id": "parser", "kind": "parser", "component": "h-parser", "behavior": "react_parser", "version": "sim-1"},
            {"id": "decide", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "ignored"},
                {"ordinal": 2, "child": "finish"},
                {"ordinal": 3, "child": "unknown"}
            ]},
            {"id": "finish", "kind": "tool", "component": "h-stop", "behavior": "echo", "version": "sim-1"},
            {"id": "unknown", "kind": "tool", "component": "h-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/BadAction", "version": "sim-1"},
            {"id": "tool", "kind": "tool", "component": "h-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "sim-1"},
            {"id": "context", "kind": "context", "component": "h-ctx", "behavior": "join", "prefix": "ctx", "version": "sim-1"},
            {"id": "limit", "kind": "tool", "component": "h-limit", "behavior": "fail", "failure": "agentflow.test.semantic@1/StepBudget", "version": "sim-1"},
            {"id": "rounds", "kind": "bounded_loop", "max_steps": 3, "turn": ["model", "parser", "decide"],
             "continue_path": ["tool", "context"], "decision": "decide", "continue_ordinal": 1, "limit": "limit",
             "carry": [{"from": "context", "from_port": "out", "to": "model", "to_port": "context"}]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "parser", "to_port": "in"},
            {"from": "parser", "from_port": "code", "to": "decide", "to_port": "selector"},
            {"from": "model", "from_port": "out", "to": "finish", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "unknown", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"},
            {"from": "tool", "from_port": "out", "to": "context", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "context", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "limit", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&text.to_string()).expect("assemble");
    assert_eq!(assembled.harness.lowering, COMPILE_TIME_BOUNDED_UNROLLING);
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        !workflow.contains("while"),
        "bounded unrolling must not invent a while opcode"
    );
    let tool_lowered = assembled
        .source_map
        .iter()
        .find(|row| row.user_node == "tool")
        .expect("tool source");
    assert!(
        tool_lowered.lowered.iter().any(|id| id == "tool-s2"),
        "the continue path after an early final must still be lowered, not deleted: {tool_lowered:?}"
    );
    let report = run(&workflow, "tides", "case-c");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let observation = report
        .invocations
        .iter()
        .find(|call| call.node_id == "tool-s1")
        .and_then(|call| call.handler_output.clone())
        .expect("first tool reply");
    assert!(
        observation.contains("obs="),
        "tool reply must be an observation, got {observation}"
    );
    let first_model = report
        .invocations
        .iter()
        .find(|call| call.node_id == "model-s1")
        .expect("first model");
    assert!(
        !first_model
            .inputs
            .get("context")
            .is_some_and(|value| value.contains("obs=")),
        "the first model has no prior observation"
    );
    let next_model = report
        .invocations
        .iter()
        .find(|call| call.node_id == "model-s2")
        .expect("second model");
    let carried = next_model
        .inputs
        .get("context")
        .expect("second model context");
    assert!(
        carried.contains(&observation),
        "second model must consume the tool reply {observation}, got {carried}"
    );
    assert_eq!(
        next_model.handler_output.as_deref(),
        Some("action=final&answer=search:tides"),
        "final answer must be the observation payload, not a fixed string"
    );
    let later = report
        .invocations
        .iter()
        .skip_while(|call| call.node_id != "model-s2")
        .skip(1)
        .map(|call| call.node_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        later,
        vec!["parser-s2", "finish-s2"],
        "after final, only the same-turn classifier and the selected terminal may run"
    );
    for forbidden in [
        "tool-s2",
        "context-s2",
        "model-s3",
        "parser-s3",
        "limit-s1",
        "limit-s2",
        "limit-s3",
    ] {
        assert!(
            !report
                .invocations
                .iter()
                .any(|call| call.node_id == forbidden),
            "{forbidden} ran after final: {:?}",
            report
                .invocations
                .iter()
                .map(|call| &call.node_id)
                .collect::<Vec<_>>()
        );
    }
}

/// Field access, list-element binding and multi-node output mapping stay on
/// admitted strings. A JSON object is not decoded into a record.
#[test]
fn field_element_and_output_map_stay_on_admitted_strings() {
    let text = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "typed-flow",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "env", "kind": "input", "name": "env", "value_type": "string"},
            {"id": "row", "kind": "input", "name": "row", "value_type": "string"},
            {"id": "pick", "kind": "tool", "component": "echo-pick", "behavior": "echo", "version": "1.0.0"},
            {"id": "nth", "kind": "tool", "component": "echo-nth", "behavior": "echo", "version": "1.0.0"},
            {"id": "both", "kind": "tool", "component": "join-both", "behavior": "join", "prefix": "map", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["pick", "nth", "both"]}
        ],
        "edges": [
            {"from": "env", "from_port": "out", "to": "pick", "to_port": "in", "field": "args"},
            {"from": "row", "from_port": "out", "to": "nth", "to_port": "in", "index": 1},
            {"from": "pick", "from_port": "out", "to": "both", "to_port": "in"},
            {"from": "nth", "from_port": "out", "to": "both", "to_port": "context"}
        ],
        "output_map": [
            {"name": "picked", "node": "pick", "port": "out"},
            {"name": "element", "node": "nth", "port": "out"},
            {"name": "mapped", "node": "both", "port": "out"}
        ]
    });
    let assembled = assemble_user_harness(&text.to_string()).expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        !workflow.contains("\"value_type\":\"record\""),
        "field access must not declare a record value type"
    );
    let document = WorkflowDocument::parse(&workflow).expect("parse");
    let report = run_with(
        &workflow,
        &[
            ("env", "action=tool&tool=search&args=tides"),
            ("row", "alpha,beta,gamma"),
        ],
        "typed-flow",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let mapped = map_bound_outputs(&report.outputs, &document.output_map).expect("map");
    assert_eq!(mapped.get("picked").map(String::as_str), Some("tides"));
    assert_eq!(mapped.get("element").map(String::as_str), Some("beta"));
    assert_eq!(
        mapped.get("mapped").map(String::as_str),
        Some("map:beta|tides"),
        "the join must consume both node outputs, not a reconstructed record"
    );
    let refused =
        project_admitted_string("{\"args\":\"tides\"}", Some("args"), None).expect_err("json");
    assert_eq!(refused.code(), "json_string_is_not_record");
    let rejected = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "json-field",
        "version": "1.0.0",
        "root": "pick",
        "nodes": [
            {"id": "env", "kind": "input", "name": "env", "value_type": "string"},
            {"id": "pick", "kind": "tool", "component": "echo-pick", "behavior": "echo", "version": "1.0.0"}
        ],
        "edges": [
            {"from": "env", "from_port": "out", "to": "pick", "to_port": "in", "field": "args"}
        ]
    });
    let rejected = assemble_user_harness(&rejected.to_string()).expect("assemble refusal");
    let parsed = WorkflowDocument::parse(&rejected.assembly.to_workflow_json()).expect("parse");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let mut inputs = BTreeMap::new();
    inputs.insert("env".to_owned(), "{\"args\":\"tides\"}".to_owned());
    let error = repo
        .run_document(&parsed, &inputs, Some("json-field"))
        .expect_err("json string must not be read as a record");
    assert_eq!(error.code(), "json_string_is_not_record");
}

#[test]
fn foreach_nested_loops_and_zero_entry_branch() {
    let nested = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "nested",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "inner", "kind": "foreach", "items": ["1"], "body": "tool"},
            {"id": "outer", "kind": "foreach", "items": ["a", "b"], "body": "inner"}
        ],
        "edges": [
            {"from": "inner", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&nested.to_string()).expect("nested");
    assert_eq!(assembled.harness.lowering, "iterate");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        workflow.contains("\"body\":\"inner\""),
        "nesting must not be rewritten away"
    );
    // The reference reducer does not latch a terminal for ITERATE-inside-ITERATE.
    // A foreach nested under a sequence does close, and that is the runtime check.
    let sequenced = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "loop-body",
        "version": "1.0.0",
        "root": "wrap",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["a", "b"], "body": "tool"},
            {"id": "wrap", "kind": "sequence", "children": ["scan"]}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let body = assemble_user_harness(&sequenced.to_string()).expect("body");
    let report = run_with(&body.assembly.to_workflow_json(), &[], "loop-body");
    assert_eq!(components(&report), vec!["echo-tool", "echo-tool"]);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let zero = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "zero",
        "version": "1.0.0",
        "root": "gate",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "body", "kind": "tool", "component": "body-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "skip", "kind": "tool", "component": "skip-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "gate", "kind": "branch", "selector": 2, "cases": [
                {"ordinal": 1, "child": "body"},
                {"ordinal": 2, "child": "skip"}
            ]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "body", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "skip", "to_port": "in"}
        ]
    });
    let skipped = assemble_user_harness(&zero.to_string()).expect("zero");
    let report = run(&skipped.assembly.to_workflow_json(), "tides", "zero");
    assert_eq!(components(&report), vec!["skip-tool"]);
}

#[test]
fn illegal_graphs_and_budget_are_refused() {
    let mismatch = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "bad-type",
        "version": "1.0.0",
        "root": "gate",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "left", "kind": "tool", "component": "left-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "right", "kind": "tool", "component": "right-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "gate", "kind": "branch", "selector": 0, "cases": [
                {"ordinal": 1, "child": "left"},
                {"ordinal": 2, "child": "right"}
            ]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "gate", "to_port": "selector"},
            {"from": "task", "from_port": "out", "to": "left", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "right", "to_port": "in"}
        ]
    });
    let error = assemble_user_harness(&mismatch.to_string()).expect_err("type");
    assert_eq!(error.code(), "port_type_mismatch");
    let behavior = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "bad-behavior",
        "version": "1.0.0",
        "root": "m",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m", "kind": "model", "component": "model-a", "behavior": "openai", "version": "1.0.0"}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "m", "to_port": "in"}]
    });
    let error = assemble_user_harness(&behavior.to_string()).expect_err("behavior");
    assert_eq!(error.code(), "component_behavior_rejected");
    let record = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "record",
        "version": "1.0.0",
        "root": "out",
        "nodes": [{"id": "task", "kind": "input", "name": "task", "value_type": "record"}]
    });
    let error = assemble_user_harness(&record.to_string()).expect_err("record");
    assert_eq!(error.code(), "json_string_is_not_record");
    let join = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "join",
        "version": "1.0.0",
        "root": "both",
        "nodes": [
            {"id": "a", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "b", "kind": "tool", "component": "tool-b", "behavior": "echo", "version": "1.0.0"},
            {"id": "both", "kind": "parallel", "branches": ["a", "b"], "value_join": true}
        ]
    });
    let error = assemble_user_harness(&join.to_string()).expect_err("join");
    assert_eq!(error.code(), "parallel_value_join_refused");
    let budgeted = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "tight",
        "version": "1.0.0",
        "root": "main",
        "budgets": {"model_calls": 0},
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "prefix", "prefix": "A", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}]
    });
    let assembled = assemble_user_harness(&budgeted.to_string()).expect("budget assemble");
    let report = run(&assembled.assembly.to_workflow_json(), "tides", "budget");
    assert!(!report.budget_refusals.is_empty());
    assert!(
        components(&report).is_empty(),
        "refused model must not be called"
    );
    let mut cancel = serde_json::from_str::<Value>(&budgeted.to_string()).expect("json");
    cancel["budgets"] = json!({});
    cancel["cancel"] = json!("before_start");
    cancel["id"] = json!("cancel-me");
    let assembled = assemble_user_harness(&cancel.to_string()).expect("cancel assemble");
    assert!(
        assembled
            .assembly
            .to_workflow_json()
            .contains("before_start")
    );
    let report = run(&assembled.assembly.to_workflow_json(), "tides", "cancel-me");
    assert_eq!(report.workflow_outcome.as_deref(), Some("cancelled"));
    assert!(
        components(&report).is_empty(),
        "cancel before start must not call the model"
    );
}

#[test]
fn config_version_and_profile_binding_enter_the_assembly() {
    let first = assemble_user_harness(&two_model_graph(&["m1", "t1", "m2", "t2"])).expect("v1");
    let mut tampered: Value =
        serde_json::from_str(&two_model_graph(&["m1", "t1", "m2", "t2"])).expect("json");
    tampered["nodes"][1]["prefix"] = json!("CHANGED");
    let second = assemble_user_harness(&tampered.to_string()).expect("v2");
    let world = CompileWorld::load().expect("world");
    let mut first_doc = WorkflowDocument::parse(&first.assembly.to_workflow_json()).expect("d1");
    let mut second_doc = WorkflowDocument::parse(&second.assembly.to_workflow_json()).expect("d2");
    assert_ne!(
        first_doc.seal_registry_digest().expect("seal 1"),
        second_doc.seal_registry_digest().expect("seal 2"),
        "component prefix is part of the registry identity, not a silent plan rewrite"
    );
    let _ = world;
    assert_ne!(
        bound(
            &run(&first.assembly.to_workflow_json(), "tides", "cfg-a"),
            "t2"
        ),
        bound(
            &run(&second.assembly.to_workflow_json(), "tides", "cfg-b"),
            "t2"
        )
    );
    let mut conflict = tampered.clone();
    conflict["nodes"][1]["version"] = json!("9.9.9");
    conflict["components"] = json!([{
        "name": "model-a", "version": "1.0.0", "role": "agent", "behavior": "prefix", "prefix": "A"
    }]);
    let error = assemble_user_harness(&conflict.to_string()).expect_err("version");
    assert_eq!(error.code(), "component_version_rejected");
    let mut profiled =
        serde_json::from_str::<Value>(&two_model_graph(&["m1", "t1", "m2", "t2"])).expect("json");
    profiled["nodes"][1]["profile"] = json!("profile-a");
    profiled["nodes"][3]["profile"] = json!("profile-b");
    let assembled = assemble_user_harness(&profiled.to_string()).expect("profiles");
    assert_eq!(assembled.profile_bindings.len(), 2);
    assert_ne!(
        assembled.profile_bindings[0].profile_id,
        assembled.profile_bindings[1].profile_id
    );
}

#[test]
fn module_scope_and_asset_pins() {
    let module = json!({
        "format": "agentflow.module.experimental",
        "format_version": 1,
        "id": "scope-mod",
        "version": "1.0.0",
        "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
        "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
        "params": [],
        "capabilities": ["echo-tool"],
        "body": {
            "root": "echo",
            "nodes": [
                {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                {"id": "echo", "kind": "tool", "component": "echo-tool"},
                {"id": "out-result", "kind": "output", "name": "result"}
            ],
            "edges": [
                {"from": "in-task", "from_port": "out", "to": "echo", "to_port": "in"},
                {"from": "echo", "from_port": "out", "to": "out-result", "to_port": "in"}
            ]
        }
    });
    let parsed = af_composition::parse_module(&module.to_string()).expect("module");
    let digest = parsed.digest_hex();
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "scoped",
        "version": "1.0.0",
        "root": "box",
        "modules": [module],
        "components": [{
            "name": "echo-tool", "version": "1.0.0", "role": "tool", "behavior": "prefix", "prefix": "mod"
        }],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "box", "kind": "module", "module": "scope-mod", "version": "1.0.0", "digest": digest}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "box", "to_port": "task"}
        ]
    });
    let assembled = assemble_user_harness(&harness.to_string()).expect("module harness");
    let report = run(&assembled.assembly.to_workflow_json(), "tides", "scoped");
    assert_eq!(components(&report), vec!["echo-tool"]);
    assert!(
        report
            .outputs
            .iter()
            .any(|row| row.value.contains("mod:tides")),
        "module-local prefix must be visible in a bound output"
    );
    let missing = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "missing-mod",
        "version": "1.0.0",
        "root": "box",
        "nodes": [{"id": "box", "kind": "module", "module": "nope", "version": "9.9.9", "digest": "abc"}]
    });
    let error = assemble_user_harness(&missing.to_string()).expect_err("missing");
    assert!(
        error.code() == "module_unknown"
            || error.code() == "module_version_unknown"
            || error.code() == "module_digest_rejected",
        "unexpected {}",
        error.code()
    );
    assert_eq!(contract_for("model").expect("model").lowers_to, "invoke");
    assert_eq!(
        contract_for("foreach").expect("foreach").lowers_to,
        "iterate"
    );
    assert!(unified_catalog_json()["rows"].as_array().unwrap().len() > 10);

    let root = std::env::temp_dir().join(format!("af-r13-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut project = AuthoringProject::create(&root, "r13").expect("project");
    let harness_text = two_model_graph(&["m1", "t1", "m2", "t2"]);
    project.save_harness("graph", &harness_text).expect("save");
    let pin = AuthoringProject::asset_digest(&harness_text);
    let agent = json!({
        "format": "agentflow.agent-asset.experimental",
        "id": "worker",
        "harness": "graph",
        "harness_version": "1.0.0"
    });
    project
        .save_agent("worker", &agent.to_string())
        .expect("agent");
    let error = project
        .delete_asset("harness", "graph")
        .expect_err("referenced");
    assert_eq!(error.code(), "asset_referenced");
    let run_old = json!({
        "format": "agentflow.run-configuration.experimental",
        "id": "run-old",
        "orchestration": "none",
        "orchestration_digest": "orch",
        "profile_digest": "profile",
        "harness": "graph",
        "harness_digest": pin
    });
    project
        .save_run_config("run-old", &run_old.to_string())
        .expect("run");
    let edited = two_model_graph(&["m2", "t2", "m1", "t1"]);
    project.save_harness("graph", &edited).expect("edit");
    let stored = project
        .read_asset("run_config", "run-old")
        .expect("read run");
    assert!(
        stored.contains(&pin),
        "old run config keeps the original harness digest"
    );
    assert_ne!(AuthoringProject::asset_digest(&edited), pin);
    let old_doc = assemble_user_harness(&harness_text).expect("old graph");
    let held = old_doc.assembly.to_workflow_json();
    let old_report = run(&held, "tides", "old-run");
    assert_eq!(
        components(&old_report),
        vec!["model-a", "tool-a", "model-b", "tool-b"]
    );
    assert_ne!(
        held, edited,
        "editing the asset text does not rewrite the held run document"
    );
    let report = project.dependency_report().expect("report");
    assert!(
        report["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "none")
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn asset_binding_multi_agent_cycle_and_new_run() {
    let root = std::env::temp_dir().join(format!("af-r13-bind-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut project = AuthoringProject::create(&root, "bind").expect("project");
    let original = two_model_graph(&["m1", "t1", "m2", "t2"]);
    project.save_harness("graph", &original).expect("harness");
    let pin = AuthoringProject::asset_digest(&original);
    for id in ["alpha", "beta"] {
        let agent = json!({
            "format": "agentflow.agent-asset.experimental",
            "id": id,
            "harness": "graph",
            "harness_version": "1.0.0"
        });
        project.save_agent(id, &agent.to_string()).expect(id);
    }
    let dependents = project.dependents("harness", "graph").expect("dependents");
    assert_eq!(dependents.len(), 2, "{dependents:?}");
    assert!(dependents.iter().any(|row| row.contains("alpha")));
    assert!(dependents.iter().any(|row| row.contains("beta")));
    let error = project
        .delete_asset("harness", "graph")
        .expect_err("two agents hold the harness");
    assert_eq!(error.code(), "asset_referenced");
    let orchestration = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "bind-collab",
        "version": "1.0.0",
        "entry_task": "tides",
        "agents": [{
            "node": "worker",
            "definition": "worker",
            "version": "1.0.0",
            "instance_name": "primary",
            "capabilities": []
        }],
        "steps": [{
            "id": "t1",
            "kind": "task",
            "agent": "worker",
            "input": "tides",
            "max_turns": 4
        }],
        "edges": [],
        "budget": {
            "max_delegations": 4,
            "max_depth": 2,
            "max_tasks": 4,
            "max_turns_per_run": 4,
            "model_calls": 8,
            "tool_calls": 8
        }
    });
    project
        .save_orchestration("bind-collab", &orchestration.to_string())
        .expect("orchestration");
    let run_old = json!({
        "format": "agentflow.run-configuration.experimental",
        "id": "run-old",
        "orchestration": "bind-collab",
        "orchestration_digest": "orch",
        "profile_digest": "profile",
        "harness": "graph",
        "harness_digest": pin
    });
    project
        .save_run_config("run-old", &run_old.to_string())
        .expect("old run");
    let edited = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "two-models",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "prefix", "prefix": "A", "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "m2", "kind": "model", "component": "model-b", "behavior": "prefix", "prefix": "B", "version": "1.0.0"},
            {"id": "t2", "kind": "tool", "component": "tool-b", "behavior": "prefix", "prefix": "TB", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["m2", "t2", "m1", "t1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "m2", "from_port": "out", "to": "t2", "to_port": "in"},
            {"from": "t2", "from_port": "out", "to": "m1", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"}
        ]
    })
    .to_string();
    project.save_harness("graph", &edited).expect("edit");
    let stored = project.read_asset("run_config", "run-old").expect("read");
    assert!(
        stored.contains(&pin),
        "old run configuration keeps the original harness digest"
    );
    let held = assemble_user_harness(&original)
        .expect("held")
        .assembly
        .to_workflow_json();
    assert_eq!(
        components(&run(&held, "tides", "held-run")),
        vec!["model-a", "tool-a", "model-b", "tool-b"]
    );
    let (fresh, fresh_pin) = project
        .bind_harness_for_new_run("graph")
        .expect("new run reads the current asset");
    assert_ne!(fresh_pin, pin);
    assert_eq!(AuthoringProject::asset_digest(&fresh), fresh_pin);
    let admitted = assemble_user_harness(&fresh).expect("reassemble");
    let mut document =
        WorkflowDocument::parse(&admitted.assembly.to_workflow_json()).expect("admit");
    let _ = document.seal_registry_digest().expect("seal");
    assert_eq!(
        components(&run(
            &admitted.assembly.to_workflow_json(),
            "tides",
            "new-run"
        )),
        vec!["model-b", "tool-b", "model-a", "tool-a"]
    );
    assert!(
        project
            .read_asset("run_config", "run-old")
            .expect("still old")
            .contains(&pin)
    );
    let _ = std::fs::remove_dir_all(&root);

    let missing_root = std::env::temp_dir().join(format!("af-r13-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&missing_root);
    let mut missing = AuthoringProject::create(&missing_root, "miss").expect("missing project");
    let dangling = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "dangling",
        "version": "1.0.0",
        "module": "absent"
    });
    missing
        .save_harness("dangling", &dangling.to_string())
        .expect("save dangling");
    let error = missing.admit_dependencies().expect_err("missing module");
    assert_eq!(error.code(), "missing_dependency");
    let _ = std::fs::remove_dir_all(&missing_root);

    let cycle_root = std::env::temp_dir().join(format!("af-r13-cycle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cycle_root);
    let mut cycled = AuthoringProject::create(&cycle_root, "cycle").expect("cycle project");
    let left = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "left",
        "harness": "right"
    });
    let right = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "right",
        "harness": "left"
    });
    cycled
        .save_harness("left", &left.to_string())
        .expect("left");
    cycled
        .save_harness("right", &right.to_string())
        .expect("right");
    let error = cycled.admit_dependencies().expect_err("cycle");
    assert_eq!(error.code(), "dependency_cycle");
    let _ = std::fs::remove_dir_all(&cycle_root);
}

#[test]
fn one_iteration_and_recovery_trace_real_invocations() {
    let once = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "once",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["only"], "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&once.to_string()).expect("once");
    let report = run_with(&assembled.assembly.to_workflow_json(), &[], "once-run");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(components(&report), vec!["echo-tool"]);
    let trace = af_composition::user_harness::trace_invocations(
        &assembled.source_map,
        &report.invocations,
        &report.outputs,
    );
    assert_eq!(trace.len(), 1, "{trace:?}");
    assert_eq!(trace[0]["user_node"], "tool");
    assert_eq!(trace[0]["opcode"], "invoke");
    assert_eq!(trace[0]["attempt"], 1);
    assert_eq!(trace[0]["outcome"], "succeeded");
    assert_eq!(trace[0]["output"], "only");
    assert!(
        trace[0]["occurrence"]
            .as_str()
            .unwrap_or("")
            .contains("iter"),
        "occurrence must come from the run, got {}",
        trace[0]["occurrence"]
    );

    let recover = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "recover",
        "version": "1.0.0",
        "root": "guarded",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "flaky", "kind": "tool", "component": "flaky-tool", "behavior": "fail", "failure": "agentflow.test.semantic@1/User", "version": "sim-1"},
            {"id": "again", "kind": "retry", "child": "flaky"},
            {"id": "recovery", "kind": "model", "component": "recovery-agent", "behavior": "prefix", "prefix": "recovered", "version": "sim-1"},
            {"id": "guarded", "kind": "handle", "child": "again", "handler": "recovery", "failure": {
                "specification_id": "agentflow.test.semantic@1",
                "type_name": "User",
                "digest_hex": "4db8cdf6ac53afcb0b011496db71d941304ebe57e2a6c1529bc27af754b40e5c"
            }}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "flaky", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "recovery", "to_port": "in"}
        ]
    });
    let recovered = assemble_user_harness(&recover.to_string()).expect("recover");
    let report = run(
        &recovered.assembly.to_workflow_json(),
        "storm",
        "recover-run",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let called = components(&report);
    assert!(called.contains(&"flaky-tool"), "{called:?}");
    assert!(called.contains(&"recovery-agent"), "{called:?}");
    let trace = af_composition::user_harness::trace_invocations(
        &recovered.source_map,
        &report.invocations,
        &report.outputs,
    );
    let failed = trace
        .iter()
        .find(|row| row["user_node"] == "flaky")
        .expect("flaky trace");
    assert_eq!(failed["opcode"], "invoke");
    assert_eq!(failed["outcome"], "failed");
    assert_eq!(failed["attempt"], 1);
    assert!(
        failed["failure"].as_str().unwrap_or("").contains("User"),
        "{failed}"
    );
    let handler = trace
        .iter()
        .find(|row| row["user_node"] == "recovery")
        .expect("recovery trace");
    assert_eq!(handler["opcode"], "invoke");
    assert_eq!(handler["outcome"], "succeeded");
    assert!(
        handler["output"]
            .as_str()
            .unwrap_or("")
            .contains("recovered")
    );
    assert!(trace.iter().all(|row| row["user_node"] != "again"));

    let mut manager = af_composition::SessionManager::load().expect("manager");
    let created = manager.dispatch(&json!({
        "request_id": "c",
        "op": "session.create",
        "params": {"session_id": "trace-session"}
    }));
    assert_eq!(created["ok"], true, "{created}");
    let workflow: Value =
        serde_json::from_str(&assembled.assembly.to_workflow_json()).expect("workflow");
    let prepared = manager.dispatch(&json!({
        "request_id": "p",
        "op": "run.prepare",
        "params": {
            "session_id": "trace-session",
            "run_id": "once-run",
            "document": workflow,
            "inputs": {}
        }
    }));
    assert_eq!(prepared["ok"], true, "{prepared}");
    let started = manager.dispatch(&json!({
        "request_id": "s",
        "op": "run.start",
        "params": {"session_id": "trace-session", "run_id": "once-run"}
    }));
    assert_eq!(started["ok"], true, "{started}");
    let traced = manager.dispatch(&json!({
        "request_id": "t",
        "op": "studio.harness.trace",
        "params": {
            "session_id": "trace-session",
            "run_id": "once-run",
            "document": once
        }
    }));
    assert_eq!(traced["ok"], true, "{traced}");
    let nodes = traced["data"]["nodes"].as_array().expect("nodes");
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0]["opcode"], "invoke");
    assert_eq!(nodes[0]["attempt"], 1);
    assert_eq!(nodes[0]["output"], "only");
    assert_eq!(traced["data"]["terminal"], "succeeded");
}

#[test]
fn trace_records_ports_branch_and_carry_without_inventing_calls() {
    let text = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "branched",
        "version": "1.0.0",
        "root": "choose",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "left", "kind": "tool", "component": "left-tool", "behavior": "prefix", "prefix": "L", "version": "1.0.0"},
            {"id": "right", "kind": "tool", "component": "right-tool", "behavior": "prefix", "prefix": "R", "version": "1.0.0"},
            {"id": "choose", "kind": "select", "selector": 2, "cases": [
                {"ordinal": 1, "child": "left"},
                {"ordinal": 2, "child": "right"}
            ]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "left", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "right", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&text.to_string()).expect("assemble");
    let report = run_with(
        &assembled.assembly.to_workflow_json(),
        &[("task", "tides")],
        "branch-trace",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(components(&report), vec!["right-tool"]);
    let nodes = af_composition::user_harness::trace_invocations(
        &assembled.source_map,
        &report.invocations,
        &report.outputs,
    );
    assert!(
        nodes.iter().all(|row| row["user_node"] != "left"),
        "uninvoked left must not be fabricated: {nodes:?}"
    );
    let model_doc = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "model-io",
        "version": "1.0.0",
        "root": "model",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "model", "component": "right-model", "behavior": "prefix", "prefix": "R", "version": "1.0.0", "profile": "profile-a"}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "model", "to_port": "context"}
        ]
    });
    let model_assembly = assemble_user_harness(&model_doc.to_string()).expect("model");
    let model_report = run_with(
        &model_assembly.assembly.to_workflow_json(),
        &[("task", "tides")],
        "model-run",
    );
    let model_nodes = af_composition::user_harness::trace_invocations(
        &model_assembly.source_map,
        &model_report.invocations,
        &model_report.outputs,
    );
    let model = model_nodes
        .iter()
        .find(|row| row["user_node"] == "model")
        .expect("model");
    assert_eq!(model["inputs"]["in"], "tides");
    assert_eq!(model["inputs"]["context"], "tides");
    assert_eq!(model["handler_output"], "R:tides:tides");
    let carried = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "carry",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            {"id": "echo", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["z"], "body": "echo"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "echo", "to_port": "in"}
        ]
    });
    let carry_assembly = assemble_user_harness(&carried.to_string()).expect("carry");
    let carry_report = run_with(
        &carry_assembly.assembly.to_workflow_json(),
        &[],
        "carry-direct",
    );
    let carry_nodes = af_composition::user_harness::trace_invocations(
        &carry_assembly.source_map,
        &carry_report.invocations,
        &carry_report.outputs,
    );
    let tool = carry_nodes
        .iter()
        .find(|row| row["user_node"] == "echo")
        .expect("tool");
    assert_eq!(tool["inputs"]["in"], "z");
    assert_eq!(tool["handler_output"], "z");

    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document =
        WorkflowDocument::parse(&carry_assembly.assembly.to_workflow_json()).expect("parse");
    let handle = repo
        .run_document(&document, &BTreeMap::new(), Some("carry-run"))
        .expect("run");
    let facts = repo.control_facts(&handle.run_id).expect("facts");
    let branch_doc =
        WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("branch parse");
    let branch_handle = repo
        .run_document(
            &branch_doc,
            &BTreeMap::from([("task".to_owned(), "tides".to_owned())]),
            Some("branch-run"),
        )
        .expect("branch run");
    let branch_facts = repo
        .control_facts(&branch_handle.run_id)
        .expect("branch facts");
    let chosen = branch_facts
        .branches
        .iter()
        .find(|row| row.node_id == "choose")
        .expect("branch");
    assert_eq!(chosen.ordinal, 2);
    assert_eq!(chosen.child.as_deref(), Some("right"));
    assert!(
        facts.carries.iter().any(|row| {
            row.node_id == "scan" && (row.port == "item" || row.port == "local") && row.value == "z"
        }),
        "loop carry must come from a bound slot, got {:?}",
        facts.carries
    );

    let mut manager = af_composition::SessionManager::load().expect("manager");
    let created = manager.dispatch(&json!({
        "request_id": "c",
        "op": "session.create",
        "params": {"session_id": "facts-session"}
    }));
    assert_eq!(created["ok"], true, "{created}");
    let workflow: Value =
        serde_json::from_str(&assembled.assembly.to_workflow_json()).expect("json");
    let prepared = manager.dispatch(&json!({
        "request_id": "p",
        "op": "run.prepare",
        "params": {
            "session_id": "facts-session",
            "run_id": "facts-run",
            "document": workflow,
            "inputs": {"task": "tides"}
        }
    }));
    assert_eq!(prepared["ok"], true, "{prepared}");
    let started = manager.dispatch(&json!({
        "request_id": "s",
        "op": "run.start",
        "params": {"session_id": "facts-session", "run_id": "facts-run"}
    }));
    assert_eq!(started["ok"], true, "{started}");
    let traced = manager.dispatch(&json!({
        "request_id": "t",
        "op": "studio.harness.trace",
        "params": {
            "session_id": "facts-session",
            "run_id": "facts-run",
            "document": text
        }
    }));
    assert_eq!(traced["ok"], true, "{traced}");
    let traced_nodes = traced["data"]["nodes"].as_array().expect("nodes");
    assert!(traced_nodes.iter().all(|row| row["user_node"] != "left"));
    assert!(
        traced["data"]["branches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["ordinal"] == 2 && row["child"] == "right")
    );
    let carry_workflow: Value =
        serde_json::from_str(&carry_assembly.assembly.to_workflow_json()).expect("carry json");
    let carry_prepared = manager.dispatch(&json!({
        "request_id": "cp",
        "op": "run.prepare",
        "params": {
            "session_id": "facts-session",
            "run_id": "carry-run",
            "document": carry_workflow,
            "inputs": {}
        }
    }));
    assert_eq!(carry_prepared["ok"], true, "{carry_prepared}");
    let carry_started = manager.dispatch(&json!({
        "request_id": "cs",
        "op": "run.start",
        "params": {"session_id": "facts-session", "run_id": "carry-run"}
    }));
    assert_eq!(carry_started["ok"], true, "{carry_started}");
    let carry_traced = manager.dispatch(&json!({
        "request_id": "ct",
        "op": "studio.harness.trace",
        "params": {
            "session_id": "facts-session",
            "run_id": "carry-run",
            "document": carried
        }
    }));
    assert_eq!(carry_traced["ok"], true, "{carry_traced}");
    assert!(
        carry_traced["data"]["carries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["value"] == "z")
    );
    assert!(
        carry_traced["data"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["user_node"] == "echo" && row["inputs"]["in"] == "z")
    );
}

/// A user loop body is admitted once per budget, then later model and tool
/// calls are refused. Nested ITERATE still does not latch a terminal; this
/// test does not invent a close or a while opcode.
#[test]
fn loop_budget_refuses_later_calls_and_nested_iterate_stays_open() {
    let model_loop = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "model-budget",
        "version": "1.0.0",
        "root": "wrap",
        "budgets": {"model_calls": 1},
        "nodes": [
            {"id": "model", "kind": "model", "component": "model-a", "behavior": "prefix", "prefix": "A", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["a", "b"], "body": "model"},
            {"id": "wrap", "kind": "sequence", "children": ["scan"]}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "model", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&model_loop.to_string()).expect("model loop");
    assert_eq!(assembled.harness.lowering, "iterate");
    assert!(!assembled.assembly.to_workflow_json().contains("while"));
    let model_report = run_with(&assembled.assembly.to_workflow_json(), &[], "model-budget");
    assert_eq!(model_report.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(components(&model_report), vec!["model-a"]);
    assert!(
        model_report.budget_refusals.iter().any(|row| {
            row.budget == "model_calls" && row.component == "model-a" && row.node_id == "model"
        }),
        "later model must be refused, got {:?}",
        model_report.budget_refusals
    );

    let tool_loop = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "tool-budget",
        "version": "1.0.0",
        "root": "wrap",
        "budgets": {"tool_calls": 1},
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["c", "d"], "body": "tool"},
            {"id": "wrap", "kind": "sequence", "children": ["scan"]}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let tool_assembly = assemble_user_harness(&tool_loop.to_string()).expect("tool loop");
    let tool_report = run_with(
        &tool_assembly.assembly.to_workflow_json(),
        &[],
        "tool-budget",
    );
    assert_eq!(tool_report.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(components(&tool_report), vec!["tool-a"]);
    assert!(
        tool_report.budget_refusals.iter().any(|row| {
            row.budget == "tool_calls" && row.component == "tool-a" && row.node_id == "tool"
        }),
        "later tool must be refused, got {:?}",
        tool_report.budget_refusals
    );

    let nested = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "nested-open",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "inner", "kind": "foreach", "items": ["1"], "body": "tool"},
            {"id": "outer", "kind": "foreach", "items": ["a", "b"], "body": "inner"}
        ],
        "edges": [
            {"from": "inner", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let nested_assembly = assemble_user_harness(&nested.to_string()).expect("nested");
    assert_eq!(nested_assembly.harness.lowering, "iterate");
    let document =
        WorkflowDocument::parse(&nested_assembly.assembly.to_workflow_json()).expect("parse");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .prepare_run(&document, &BTreeMap::new(), Some("nested-open"))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    let view = repo.advance_run(&handle.run_id, 6).expect("advance");
    assert!(
        view.terminal.is_none(),
        "nested ITERATE must stay open; this test does not invent a close, got {:?}",
        view.terminal
    );
}

/// Case E. A custom harness nests an existing module twice. Boundary types are
/// checked by the module expander. Each instance keeps its own parameter slot
/// and its own wired input. This is not a while and not a ReAct rewrite.
#[test]
fn case_e_nested_module_types_and_local_scope() {
    let module = json!({
        "format": "agentflow.module.experimental",
        "format_version": 1,
        "id": "scope-mod",
        "version": "1.0.0",
        "inputs": [{"name": "topic", "value_type": "string", "required": true, "default": null}],
        "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
        "params": [{"name": "style", "value_type": "string", "default": "brief"}],
        "capabilities": ["echo-tool"],
        "body": {
            "root": "echo",
            "nodes": [
                {"id": "in-topic", "kind": "input", "name": "topic", "value_type": "string"},
                {"id": "in-style", "kind": "input", "name": "style", "value_type": "string"},
                {"id": "echo", "kind": "tool", "component": "echo-tool"},
                {"id": "out-result", "kind": "output", "name": "result"}
            ],
            "edges": [
                {"from": "in-topic", "from_port": "out", "to": "echo", "to_port": "in"},
                {"from": "in-style", "from_port": "out", "to": "echo", "to_port": "context"},
                {"from": "echo", "from_port": "out", "to": "out-result", "to_port": "in"}
            ]
        }
    });
    let parsed = af_composition::parse_module(&module.to_string()).expect("module");
    let digest = parsed.digest_hex();
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "case-e",
        "version": "1.0.0",
        "root": "main",
        "modules": [module.clone()],
        "components": [{
            "name": "echo-tool",
            "version": "1.0.0",
            "role": "tool",
            "behavior": "pair",
            "prefix": ""
        }],
        "nodes": [
            {"id": "left-in", "kind": "input", "name": "left-in", "value_type": "string"},
            {"id": "right-in", "kind": "input", "name": "right-in", "value_type": "string"},
            {"id": "outer-in", "kind": "input", "name": "outer-in", "value_type": "string"},
            {"id": "left", "kind": "module", "module": "scope-mod", "version": "1.0.0", "digest": digest, "bindings": {"style": "brief"}},
            {"id": "right", "kind": "module", "module": "scope-mod", "version": "1.0.0", "digest": digest, "bindings": {"style": "long"}},
            {"id": "echo", "kind": "tool", "component": "echo-tool"},
            {"id": "main", "kind": "sequence", "children": ["left", "right", "echo"]}
        ],
        "edges": [
            {"from": "left-in", "from_port": "out", "to": "left", "to_port": "topic"},
            {"from": "right-in", "from_port": "out", "to": "right", "to_port": "topic"},
            {"from": "outer-in", "from_port": "out", "to": "echo", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&harness.to_string()).expect("assemble");
    assert_eq!(assembled.harness.lowering, "direct");
    assert_eq!(
        contract_for("module").expect("module").lowers_to,
        "module_expansion"
    );
    let workflow = assembled.assembly.to_workflow_json();
    assert!(!workflow.contains("while"), "case E must not invent while");
    assert!(
        !workflow.contains("react_model"),
        "must not rewrite into react"
    );
    let document = WorkflowDocument::parse(&workflow).expect("parse");
    let provenance = document.provenance.as_ref().expect("provenance");
    assert_eq!(provenance.instances.len(), 2);
    assert_eq!(
        provenance.instances[0]
            .bindings
            .get("style")
            .map(String::as_str),
        Some("brief")
    );
    assert_eq!(
        provenance.instances[1]
            .bindings
            .get("style")
            .map(String::as_str),
        Some("long")
    );
    assert_eq!(
        provenance.instances[0].digest,
        provenance.instances[1].digest
    );
    let left_origin = provenance.origin_of("left__echo").expect("left origin");
    assert_eq!(
        left_origin.origin_module.as_deref(),
        Some("scope-mod@1.0.0")
    );
    assert_eq!(left_origin.origin_node, "echo");
    assert_eq!(left_origin.instance_path, vec!["left".to_owned()]);
    let outer_origin = provenance.origin_of("echo").expect("outer origin");
    assert_eq!(outer_origin.origin_module, None);
    assert!(outer_origin.instance_path.is_empty());
    let ids: Vec<&str> = document
        .composition
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    assert!(ids.contains(&"left__echo"));
    assert!(ids.contains(&"right__echo"));
    assert!(ids.contains(&"echo"));
    assert_eq!(
        ids.len(),
        ids.iter().collect::<std::collections::BTreeSet<_>>().len()
    );

    let report = run_with(
        &workflow,
        &[
            ("left-in", "tides"),
            ("right-in", "currents"),
            ("outer-in", "shore"),
        ],
        "case-e",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let by_node = report
        .invocations
        .iter()
        .map(|call| (call.node_id.as_str(), call))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        by_node["left__echo"].inputs.get("in").map(String::as_str),
        Some("tides")
    );
    assert_eq!(
        by_node["left__echo"]
            .inputs
            .get("context")
            .map(String::as_str),
        Some("brief")
    );
    assert!(
        !by_node["left__echo"]
            .inputs
            .values()
            .any(|value| value.contains("currents") || value.contains("long"))
    );
    assert_eq!(
        by_node["right__echo"].inputs.get("in").map(String::as_str),
        Some("currents")
    );
    assert_eq!(
        by_node["right__echo"]
            .inputs
            .get("context")
            .map(String::as_str),
        Some("long")
    );
    assert!(
        !by_node["right__echo"]
            .inputs
            .values()
            .any(|value| value.contains("tides") || value.contains("brief"))
    );
    assert_eq!(
        by_node["echo"].inputs.get("in").map(String::as_str),
        Some("shore")
    );
    assert_eq!(
        by_node["echo"].inputs.get("context").map(String::as_str),
        None
    );
    assert_eq!(
        by_node["left__echo"].handler_output.as_deref(),
        Some("brief|tides")
    );
    assert_eq!(
        by_node["right__echo"].handler_output.as_deref(),
        Some("long|currents")
    );
    assert_eq!(by_node["echo"].handler_output.as_deref(), Some("|shore"));

    let scoped = run_with(
        &workflow,
        &[
            ("left-in", "tides"),
            ("right-in", "currents"),
            ("outer-in", "shore"),
            ("left__in-style", "terse"),
        ],
        "case-e-slot",
    );
    let scoped_nodes = scoped
        .invocations
        .iter()
        .map(|call| (call.node_id.as_str(), call))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        scoped_nodes["left__echo"]
            .inputs
            .get("context")
            .map(String::as_str),
        Some("terse")
    );
    assert_eq!(
        scoped_nodes["right__echo"]
            .inputs
            .get("context")
            .map(String::as_str),
        Some("long")
    );

    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let leaked = [
        ("left-in", "tides"),
        ("right-in", "currents"),
        ("outer-in", "shore"),
        ("style", "leaked"),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect::<BTreeMap<_, _>>();
    let error = repo
        .run_document(&document, &leaked, Some("case-e-leak"))
        .expect_err("outer style is not a module slot");
    assert_eq!(error.code(), "undeclared_run_input");

    let mut mismatched = harness.clone();
    mismatched["nodes"][0]["value_type"] = json!("int64");
    let error = assemble_user_harness(&mismatched.to_string()).expect_err("type");
    assert_eq!(error.code(), "port_type_mismatch");

    let mut unknown = harness.clone();
    unknown["edges"][0]["to_port"] = json!("nope");
    let error = assemble_user_harness(&unknown.to_string()).expect_err("port");
    assert_eq!(error.code(), "module_port_unknown");

    let mut counted = module.clone();
    counted["id"] = json!("count-mod");
    counted["params"] = json!([{"name": "style", "value_type": "int64", "default": null}]);
    counted["body"]["nodes"][1]["value_type"] = json!("int64");
    let counted_parsed = af_composition::parse_module(&counted.to_string()).expect("count module");
    let mut bad_binding = harness.clone();
    bad_binding["id"] = json!("case-e-bad");
    bad_binding["modules"] = json!([counted]);
    bad_binding["nodes"][3]["module"] = json!("count-mod");
    bad_binding["nodes"][3]["digest"] = json!(counted_parsed.digest_hex());
    bad_binding["nodes"][3]["bindings"] = json!({"style": "nope"});
    bad_binding["nodes"][4]["module"] = json!("count-mod");
    bad_binding["nodes"][4]["digest"] = json!(counted_parsed.digest_hex());
    bad_binding["nodes"][4]["bindings"] = json!({"style": "nope"});
    let error = assemble_user_harness(&bad_binding.to_string()).expect_err("param type");
    assert_eq!(error.code(), "module_param_type_mismatch");
}

/// User-loop cancel, recovery, explicit carry and the total invocation budget.
/// Each graph is the user's. Carry is compile-time unrolling, not a while.
#[test]
fn user_loop_cancel_recovery_carry_and_total_budget() {
    let carried = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "loop-carry",
        "version": "1.0.0",
        "root": "rounds",
        "lowering": COMPILE_TIME_BOUNDED_UNROLLING,
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "model", "component": "carry-model", "behavior": "prefix", "prefix": "m", "version": "1.0.0"},
            {"id": "tool", "kind": "tool", "component": "carry-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "decide", "kind": "decision", "selector": 1, "cases": [
                {"ordinal": 1, "child": "ignored"},
                {"ordinal": 2, "child": "stop"}
            ]},
            {"id": "stop", "kind": "tool", "component": "stop-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "limit", "kind": "tool", "component": "limit-tool", "behavior": "fail", "failure": "agentflow.test.semantic@1/StepBudget", "version": "sim-1"},
            {"id": "rounds", "kind": "bounded_loop", "max_steps": 2, "turn": ["model", "decide"],
             "continue_path": ["tool"], "decision": "decide", "continue_ordinal": 1, "limit": "limit",
             "carry": [{"from": "tool", "from_port": "out", "to": "model", "to_port": "context"}]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "stop", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "limit", "to_port": "in"}
        ]
    });
    let carry_assembly = assemble_user_harness(&carried.to_string()).expect("carry");
    assert_eq!(
        carry_assembly.harness.lowering,
        COMPILE_TIME_BOUNDED_UNROLLING
    );
    let carry_workflow = carry_assembly.assembly.to_workflow_json();
    assert!(
        !carry_workflow.contains("while"),
        "carry unroll must not invent while"
    );
    let carry_document = WorkflowDocument::parse(&carry_workflow).expect("carry parse");
    assert!(
        carry_document.composition.edges.iter().any(|edge| {
            edge.from == "tool-s1"
                && edge.from_port == "out"
                && edge.to == "model-s2"
                && edge.to_port == "context"
        }),
        "explicit carry must be a data edge from the first tool to the next model"
    );
    let carry_report = run(&carry_workflow, "tides", "loop-carry");
    let carry_by_node = carry_report
        .invocations
        .iter()
        .map(|call| (call.node_id.as_str(), call))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(carry_by_node["model-s1"].inputs.get("context"), None);
    assert_eq!(
        carry_by_node["tool-s1"].handler_output.as_deref(),
        Some("m:tides")
    );
    assert_eq!(
        carry_by_node["model-s2"]
            .inputs
            .get("context")
            .map(String::as_str),
        Some("m:tides"),
        "second model must consume the explicit carry, not a reconstructed report"
    );

    let recover = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "loop-recover",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            {"id": "flaky", "kind": "tool", "component": "flaky-tool", "behavior": "fail", "failure": "agentflow.test.semantic@1/User", "version": "sim-1"},
            {"id": "recovery", "kind": "model", "component": "recovery-agent", "behavior": "prefix", "prefix": "recovered", "version": "sim-1"},
            {"id": "guarded", "kind": "handle", "child": "flaky", "handler": "recovery", "failure": {
                "specification_id": "agentflow.test.semantic@1",
                "type_name": "User",
                "digest_hex": "4db8cdf6ac53afcb0b011496db71d941304ebe57e2a6c1529bc27af754b40e5c"
            }},
            {"id": "scan", "kind": "foreach", "items": ["a", "b"], "body": "guarded"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "flaky", "to_port": "in"},
            {"from": "scan", "from_port": "item", "to": "recovery", "to_port": "in"}
        ]
    });
    let recover_assembly = assemble_user_harness(&recover.to_string()).expect("recover");
    assert_eq!(recover_assembly.harness.lowering, "iterate");
    let recover_workflow = recover_assembly.assembly.to_workflow_json();
    assert!(!recover_workflow.contains("while"));
    let recover_report = run_with(&recover_workflow, &[], "loop-recover");
    assert_eq!(
        recover_report.workflow_outcome.as_deref(),
        Some("succeeded")
    );
    let recover_called = components(&recover_report);
    assert_eq!(
        recover_called
            .iter()
            .filter(|name| **name == "flaky-tool")
            .count(),
        2,
        "each loop item must hit the failing body: {recover_called:?}"
    );
    assert_eq!(
        recover_called
            .iter()
            .filter(|name| **name == "recovery-agent")
            .count(),
        2,
        "each failure must take the existing recovery branch: {recover_called:?}"
    );
    assert!(
        recover_report
            .invocations
            .iter()
            .any(|call| { call.component == "flaky-tool" && call.outcome == "failed" })
    );
    assert!(recover_report.invocations.iter().all(|call| {
        call.component != "recovery-agent"
            || call
                .handler_output
                .as_deref()
                .is_some_and(|output| output.contains("recovered"))
    }));

    let cancel = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "loop-cancel",
        "version": "1.0.0",
        "root": "scan",
        "cancel": "before_start",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["a", "b"], "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let cancel_assembly = assemble_user_harness(&cancel.to_string()).expect("cancel");
    assert_eq!(cancel_assembly.harness.lowering, "iterate");
    assert!(cancel_assembly.assembly.cancel_before_start);
    let cancel_report = run_with(
        &cancel_assembly.assembly.to_workflow_json(),
        &[],
        "loop-cancel-before",
    );
    assert_eq!(cancel_report.workflow_outcome.as_deref(), Some("cancelled"));
    assert!(
        cancel_report.invocations.is_empty(),
        "before-start cancel must not enter the loop body: {:?}",
        cancel_report.invocations
    );
    assert!(
        cancel_report
            .journal_events
            .iter()
            .any(|event| event == "RunCancelRequested")
    );

    let mut running = cancel.clone();
    running.as_object_mut().expect("object").remove("cancel");
    let running_assembly = assemble_user_harness(&running.to_string()).expect("running cancel");
    let running_document =
        WorkflowDocument::parse(&running_assembly.assembly.to_workflow_json()).expect("parse");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .prepare_run(&running_document, &BTreeMap::new(), Some("loop-cancel-run"))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    let cancelled = repo.cancel_run(&handle.run_id).expect("cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));
    let cancel_view = repo.cancellation(&handle.run_id).expect("cancellation");
    assert!(cancel_view.terminal_cancelled);
    assert!(cancel_view.cancel_event_in_journal);
    let running_report = repo.report(&handle.run_id).expect("cancel report");
    assert_eq!(
        running_report.workflow_outcome.as_deref(),
        Some("cancelled")
    );
    assert!(
        running_report.invocations.is_empty(),
        "post-start cancel must not call the loop body: {:?}",
        running_report.invocations
    );

    let total = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "loop-total",
        "version": "1.0.0",
        "root": "scan",
        "budgets": {"invocations": 1, "tool_calls": 4, "model_calls": 0, "loop_iterations": 4, "retry_occurrences": 0},
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["a", "b"], "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let total_assembly = assemble_user_harness(&total.to_string()).expect("total");
    assert!(!total_assembly.assembly.to_workflow_json().contains("while"));
    let total_report = run_with(
        &total_assembly.assembly.to_workflow_json(),
        &[],
        "loop-total",
    );
    assert_eq!(total_report.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(total_report.invocations.len(), 1);
    assert_eq!(
        total_report.invocations[0]
            .inputs
            .get("in")
            .map(String::as_str),
        Some("a")
    );
    let refusal = total_report
        .budget_refusals
        .iter()
        .find(|row| row.budget == "invocations")
        .expect("total invocation refusal");
    assert_eq!(refusal.node_id, "tool");
    assert_eq!(refusal.limit, 1);
    assert_eq!(
        refusal.observed, 1,
        "the first loop call is the count that refuses the next"
    );
    assert!(
        refusal.occurrence.contains("iter"),
        "refusal must be the next loop item, got {}",
        refusal.occurrence
    );
}

/// A user foreach that has already run one item must cancel without calling
/// the next item. This is the existing cancel drain, not a while.
#[test]
fn foreach_cancel_after_one_item_skips_the_rest() {
    let text = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "loop-mid-cancel",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["a", "b"], "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&text.to_string()).expect("assemble");
    assert_eq!(assembled.harness.lowering, "iterate");
    assert!(!assembled.assembly.to_workflow_json().contains("while"));
    let document = WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .prepare_run(&document, &BTreeMap::new(), Some("loop-mid-cancel"))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    let mut finished_one = false;
    for _ in 0..16 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        if view.terminal.is_some() {
            panic!("foreach finished before cancel: {view:?}");
        }
        let attempts = repo.attempts(&handle.run_id).expect("attempts");
        let done = attempts
            .iter()
            .filter(|row| row.phase == "terminal")
            .count();
        assert!(
            done < 2,
            "second item completed before cancel: {attempts:?}"
        );
        if done == 1 {
            finished_one = true;
            break;
        }
    }
    assert!(finished_one, "first foreach item never completed");
    let journal = repo.journal_all(&handle.run_id).expect("journal");
    let keys: Vec<String> = journal
        .iter()
        .map(|event| format!("{}:{}:{}", event.seq, event.event_type, event.event_key))
        .collect();
    let cancelled = repo
        .cancel_run(&handle.run_id)
        .unwrap_or_else(|error| panic!("cancel after one item: {error}; journal={keys:?}"));
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"), "{keys:?}");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("cancelled"));
    assert_eq!(report.invocations.len(), 1, "{:?}", report.invocations);
    assert_eq!(
        report.invocations[0].inputs.get("in").map(String::as_str),
        Some("a")
    );
    assert!(
        report
            .invocations
            .iter()
            .all(|call| { call.inputs.get("in").map(String::as_str) != Some("b") })
    );
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "RunCancelRequested")
    );

    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .prepare_run(
            &document,
            &BTreeMap::new(),
            Some("loop-mid-cancel-inflight"),
        )
        .expect("prepare inflight");
    repo.start_driver(&handle.run_id).expect("start inflight");
    let mut started = false;
    for _ in 0..16 {
        let view = repo
            .advance_run(&handle.run_id, 1)
            .expect("advance inflight");
        if view.terminal.is_some() {
            panic!("foreach finished before in-flight cancel: {view:?}");
        }
        let journal = repo.journal_all(&handle.run_id).expect("journal");
        let has_start = journal
            .iter()
            .any(|event| event.event_type == "TaskAttemptStarted");
        let has_outcome = journal
            .iter()
            .any(|event| event.event_type == "TaskAttemptOutcome");
        if has_start && !has_outcome {
            started = true;
            break;
        }
    }
    assert!(started, "first item never reached a started attempt");
    let cancelled = repo.cancel_run(&handle.run_id).expect("inflight cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));
    let inflight = repo.report(&handle.run_id).expect("inflight report");
    assert_eq!(inflight.workflow_outcome.as_deref(), Some("cancelled"));
    assert!(
        inflight
            .invocations
            .iter()
            .all(|call| call.inputs.get("in").map(String::as_str) != Some("b")),
        "in-flight cancel must not call the second item: {:?}",
        inflight.invocations
    );
}

/// A user foreach under a sequence reaches a reducer terminal. ITERATE inside
/// ITERATE still does not. This test does not invent a close or a while.
#[test]
fn sequence_foreach_reaches_terminal_and_nested_iterate_stays_open() {
    let sequenced = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "seq-foreach",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["a", "b"], "body": "tool"},
            {"id": "main", "kind": "sequence", "children": ["scan"]}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let sequenced_assembly = assemble_user_harness(&sequenced.to_string()).expect("sequence");
    assert_eq!(sequenced_assembly.harness.lowering, "iterate");
    let sequenced_workflow = sequenced_assembly.assembly.to_workflow_json();
    assert!(!sequenced_workflow.contains("while"));
    let sequenced_document = WorkflowDocument::parse(&sequenced_workflow).expect("parse");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .prepare_run(&sequenced_document, &BTreeMap::new(), Some("seq-foreach"))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    let mut terminal = None;
    for _ in 0..24 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        if view.terminal.is_some() {
            terminal = view.terminal;
            break;
        }
    }
    assert_eq!(
        terminal.as_deref(),
        Some("succeeded"),
        "sequence foreach must terminal"
    );
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let seen: Vec<&str> = report
        .invocations
        .iter()
        .filter_map(|call| call.inputs.get("in").map(String::as_str))
        .collect();
    assert_eq!(seen, vec!["a", "b"], "{:?}", report.invocations);

    let nested = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "nested-still-open",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "inner", "kind": "foreach", "items": ["1"], "body": "tool"},
            {"id": "outer", "kind": "foreach", "items": ["a", "b"], "body": "inner"}
        ],
        "edges": [
            {"from": "inner", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let nested_assembly = assemble_user_harness(&nested.to_string()).expect("nested");
    assert_eq!(nested_assembly.harness.lowering, "iterate");
    assert!(
        !nested_assembly
            .assembly
            .to_workflow_json()
            .contains("while")
    );
    let nested_document =
        WorkflowDocument::parse(&nested_assembly.assembly.to_workflow_json()).expect("parse");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .prepare_run(
            &nested_document,
            &BTreeMap::new(),
            Some("nested-still-open"),
        )
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    // Six turns only showed the run was still open. That is not a deadlock.
    // Drive until a terminal outcome or a quiet cap, and record the trace.
    let mut terminal = None;
    let mut turns = 0u32;
    for _ in 0..48 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        turns += u32::try_from(view.turns_driven).unwrap_or(u32::MAX);
        if view.terminal.is_some() {
            terminal = view.terminal;
            break;
        }
        if view.turns_driven == 0 {
            break;
        }
    }
    let instances = repo.instances(&handle.run_id).unwrap_or_default();
    assert_eq!(
        terminal.as_deref(),
        Some("succeeded"),
        "nested ITERATE after {turns} turns, instances={instances:?}"
    );
}

/// Case D. One user harness is assembled once and bound to two agents. Each
/// agent seals a different AdapterProfile. The shared plan stays one identity;
/// the seals and the real tool choices do not overwrite each other. This is
/// not a while and not a ReAct rewrite.
#[test]
fn same_user_harness_two_agents_keep_distinct_profiles() {
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "shared-harness",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "model", "component": "h-model", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["model"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "model", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&harness.to_string()).expect("assemble");
    assert_eq!(assembled.harness.lowering, "direct");
    let workflow_json = assembled.assembly.to_workflow_json();
    assert!(!workflow_json.contains("while"));
    assert!(!workflow_json.contains("react_model"));
    let document = WorkflowDocument::parse(&workflow_json).expect("parse");
    let plan = inspect_document(&CompileWorld::load().expect("world"), &document)
        .expect("inspect")
        .plan_digest_hex()
        .to_owned();

    let registry = example_adapter_registry().expect("registry");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    for (id, config) in [
        (
            "search-first",
            json!({"default_tool": "search", "final_on_observation": "true"}),
        ),
        (
            "echo-route",
            json!({
                "default_tool": "search",
                "route_keyword": "weather",
                "route_tool": "echo",
                "final_on_observation": "true"
            }),
        ),
    ] {
        let profile = af_composition::adapter_profile::profile_from_value(
            &json!({
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": id,
                "profile_version": "1.0.0",
                "implementation_id": "react-model",
                "implementation_version": "1.0.0",
                "kind": "model",
                "config": config,
                "tool_catalog": ["search", "echo"],
                "tool_call_limit": 2,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string",
                "output_type": "string",
                "failure_types": ["capability"],
                "model_budget": 8,
                "tool_budget": 8
            }),
            runtime.registry_mut(),
        )
        .expect(id);
        runtime.profiles_mut().register(profile).expect(id);
    }

    let mut definition_digests = BTreeMap::new();
    for agent_id in ["search-agent", "echo-agent"] {
        let definition = AgentDefinition::new(
            agent_id,
            "1.0.0",
            document.clone(),
            "task",
            "answer",
            vec![AgentAdapterBinding {
                component: "h-model".to_owned(),
                adapter_id: "react-model".to_owned(),
                role: "agent".to_owned(),
            }],
            vec![agent_id.to_owned()],
        )
        .expect(agent_id);
        definition_digests.insert(agent_id.to_owned(), definition.definition_digest.clone());
        runtime.register_definition(definition).expect(agent_id);
    }
    assert_ne!(
        definition_digests["search-agent"], definition_digests["echo-agent"],
        "agent identity includes the agent id; the shared plan must still match"
    );
    let search_agent = runtime
        .instantiate("search-agent", "1.0.0", "search")
        .expect("search instance");
    let echo_agent = runtime
        .instantiate("echo-agent", "1.0.0", "echo")
        .expect("echo instance");
    let search_seal = runtime
        .seal_instance_profiles(&search_agent, &[("h-model", "search-first", "1.0.0")])
        .expect("seal search");
    let echo_seal = runtime
        .seal_instance_profiles(&echo_agent, &[("h-model", "echo-route", "1.0.0")])
        .expect("seal echo");
    assert_ne!(search_seal, echo_seal);

    let tool_for = |runtime: &mut AgentRuntime, instance: &str, run_id: &str| -> String {
        runtime.clear_decision_log();
        let session = runtime.open_session(instance, run_id).expect("session");
        let run = runtime
            .submit_task(&session, "weather report", Some(run_id))
            .expect("submit");
        runtime
            .run_task_to_terminal(&session, &run, 8)
            .expect("run");
        runtime
            .decision_log()
            .iter()
            .find_map(|trace| trace.tool.clone())
            .unwrap_or_default()
    };
    assert_eq!(
        tool_for(&mut runtime, &search_agent, "run-search"),
        "search"
    );
    assert_eq!(tool_for(&mut runtime, &echo_agent, "run-echo"), "echo");
    assert_eq!(
        tool_for(&mut runtime, &search_agent, "run-search-again"),
        "search",
        "the echo profile must not leak into the search agent"
    );
    let search_after = runtime
        .instance(&search_agent)
        .and_then(|instance| instance.profile_seal.as_ref())
        .map(|seal| seal.digest.clone())
        .unwrap_or_default();
    let echo_after = runtime
        .instance(&echo_agent)
        .and_then(|instance| instance.profile_seal.as_ref())
        .map(|seal| seal.digest.clone())
        .unwrap_or_default();
    assert_eq!(search_after, search_seal);
    assert_eq!(echo_after, echo_seal);
    assert_eq!(
        inspect_document(&CompileWorld::load().expect("world"), &document)
            .expect("reinspect")
            .plan_digest_hex(),
        plan
    );
}

/// Two model nodes in one user harness bind different AdapterProfiles. The
/// compile binding names each node. One run calls both; neither profile
/// replaces the other. This is not a while and does not close nested ITERATE.
#[test]
fn two_model_nodes_keep_distinct_profiles_in_one_harness() {
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "two-profile-nodes",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "left", "kind": "model", "component": "model-search", "profile": "search-first", "version": "1.0.0"},
            {"id": "right", "kind": "model", "component": "model-echo", "profile": "echo-route", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["left", "right"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "left", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "right", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&harness.to_string()).expect("assemble");
    assert_eq!(assembled.harness.lowering, "direct");
    let workflow_json = assembled.assembly.to_workflow_json();
    assert!(!workflow_json.contains("while"));
    assert!(!workflow_json.contains("react_model"));
    let bindings = assembled
        .profile_bindings
        .iter()
        .map(|row| {
            (
                row.node_id.as_str(),
                row.component.as_str(),
                row.profile_id.as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        bindings,
        vec![
            ("left", "model-search", "search-first"),
            ("right", "model-echo", "echo-route"),
        ]
    );
    let document = WorkflowDocument::parse(&workflow_json).expect("parse");
    let plan = inspect_document(&CompileWorld::load().expect("world"), &document)
        .expect("inspect")
        .plan_digest_hex()
        .to_owned();

    let registry = example_adapter_registry().expect("registry");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let mut profile_digests = BTreeMap::new();
    for (id, config) in [
        (
            "search-first",
            json!({"default_tool": "search", "final_on_observation": "true"}),
        ),
        (
            "echo-route",
            json!({
                "default_tool": "search",
                "route_keyword": "weather",
                "route_tool": "echo",
                "final_on_observation": "true"
            }),
        ),
    ] {
        let profile = af_composition::adapter_profile::profile_from_value(
            &json!({
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": id,
                "profile_version": "1.0.0",
                "implementation_id": "react-model",
                "implementation_version": "1.0.0",
                "kind": "model",
                "config": config,
                "tool_catalog": ["search", "echo"],
                "tool_call_limit": 4,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string",
                "output_type": "string",
                "failure_types": ["capability"],
                "model_budget": 8,
                "tool_budget": 8
            }),
            runtime.registry_mut(),
        )
        .expect(id);
        profile_digests.insert(id.to_owned(), profile.profile_digest.clone());
        runtime.profiles_mut().register(profile).expect(id);
    }
    let definition = AgentDefinition::new(
        "two-nodes",
        "1.0.0",
        document.clone(),
        "task",
        "answer",
        vec![
            AgentAdapterBinding {
                component: "model-search".to_owned(),
                adapter_id: "react-model".to_owned(),
                role: "agent".to_owned(),
            },
            AgentAdapterBinding {
                component: "model-echo".to_owned(),
                adapter_id: "react-model".to_owned(),
                role: "agent".to_owned(),
            },
        ],
        vec!["two-nodes".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let instance = runtime
        .instantiate("two-nodes", "1.0.0", "both")
        .expect("instance");
    let seal = runtime
        .seal_instance_profiles(
            &instance,
            &[
                ("model-search", "search-first", "1.0.0"),
                ("model-echo", "echo-route", "1.0.0"),
            ],
        )
        .expect("seal both");
    let session = runtime
        .open_session(&instance, "both-nodes")
        .expect("session");
    let run = runtime
        .submit_task(&session, "weather report", Some("run-two-nodes"))
        .expect("submit");
    runtime
        .run_task_to_terminal(&session, &run, 8)
        .expect("run");
    let traces = runtime.decision_log();
    let tool_of = |component: &str| -> String {
        traces
            .iter()
            .find(|trace| trace.component == component)
            .and_then(|trace| trace.tool.clone())
            .unwrap_or_default()
    };
    let digest_of = |component: &str| -> String {
        traces
            .iter()
            .find(|trace| trace.component == component)
            .map(|trace| trace.profile_digest.clone())
            .unwrap_or_default()
    };
    assert_eq!(tool_of("model-search"), "search");
    assert_eq!(tool_of("model-echo"), "echo");
    assert_eq!(digest_of("model-search"), profile_digests["search-first"]);
    assert_eq!(digest_of("model-echo"), profile_digests["echo-route"]);
    assert_ne!(digest_of("model-search"), digest_of("model-echo"));
    let sealed = runtime
        .instance(&instance)
        .and_then(|row| row.profile_seal.as_ref())
        .expect("seal remains");
    assert_eq!(sealed.digest, seal);
    assert!(sealed.seals.contains_key("model-search"));
    assert!(sealed.seals.contains_key("model-echo"));
    assert_eq!(
        inspect_document(&CompileWorld::load().expect("world"), &document)
            .expect("reinspect")
            .plan_digest_hex(),
        plan,
        "one node's profile must not rewrite the shared plan"
    );
}
