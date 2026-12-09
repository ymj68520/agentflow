//! Round 14 harness composition cases that the iterate-trace target does not cover.
//! New target: may be run as a whole.

use af_composition::adapter_profile::profile_from_value;
use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, RunRepository,
    WorkflowDocument, example_adapter_registry,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn workflow(document: Value) -> String {
    assemble_user_harness(&document.to_string())
        .expect("assemble")
        .assembly
        .to_workflow_json()
}

fn run_id(document: Value, run_id: &str) -> af_composition::RunReport {
    let parsed = WorkflowDocument::parse(&workflow(document)).expect("parse");
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&parsed, &BTreeMap::new(), Some(run_id))
        .unwrap_or_else(|error| panic!("{run_id}: {error}"));
    repo.report(&handle.run_id).expect("report").clone()
}

#[test]
fn outer_foreach_inner_while_reads_the_outer_item() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "outer-inner",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "model", "kind": "model", "component": "seen-model", "behavior": "prefix", "prefix": "seen", "version": "1.0.0"},
            {
                "id": "inner",
                "kind": "bounded_while",
                "body": "model",
                "max_iterations": 3,
                "initial_carry": "go",
                "continue_token": "go"
            },
            {"id": "outer", "kind": "foreach", "items": ["alpha", "beta"], "body": "inner"}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "model", "to_port": "in"}
        ]
    });
    let text = workflow(document);
    assert!(text.contains("while"), "inner loop must lower to While IR");
    assert!(!text.contains("bounded_unrolling"));
    let report = run_id(
        json!({
            "format": "agentflow.user-harness.experimental",
            "id": "outer-inner",
            "version": "1.0.0",
            "root": "outer",
            "nodes": [
                {"id": "model", "kind": "model", "component": "seen-model", "behavior": "prefix", "prefix": "seen", "version": "1.0.0"},
                {
                    "id": "inner",
                    "kind": "bounded_while",
                    "body": "model",
                    "max_iterations": 3,
                    "initial_carry": "go",
                    "continue_token": "go"
                },
                {"id": "outer", "kind": "foreach", "items": ["alpha", "beta"], "body": "inner"}
            ],
            "edges": [
                {"from": "outer", "from_port": "item", "to": "model", "to_port": "in"}
            ]
        }),
        "outer-inner",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let inputs: Vec<_> = report
        .invocations
        .iter()
        .filter_map(|call| call.inputs.get("in").cloned())
        .collect();
    assert_eq!(inputs, vec!["alpha", "beta"]);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn foreach_handle_recovers_the_inner_failure() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "recover-loop",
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
    let report = run_id(document, "recover-loop");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let recovered = report
        .invocations
        .iter()
        .filter(|call| call.component == "recovery-agent")
        .count();
    assert_eq!(recovered, 2, "{:?}", report.invocations);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
}

#[test]
fn bounded_while_cancel_after_one_call_skips_later_rounds() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-cancel",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "tool",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go"
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "tool", "to_port": "in"}
        ]
    });
    let parsed = WorkflowDocument::parse(&workflow(document)).expect("parse");
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .prepare_run(&parsed, &BTreeMap::new(), Some("while-cancel"))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    for _ in 0..24 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        let done = repo
            .iterate_turn(&handle.run_id)
            .expect("trace")
            .instances
            .iter()
            .any(|row| row.opcode == "invoke" && row.lifecycle == "terminal");
        if done || view.terminal.is_some() {
            break;
        }
    }
    let view = repo.cancel_run(&handle.run_id).expect("cancel");
    assert_eq!(view.terminal.as_deref(), Some("cancelled"));
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.invocations.len(), 1, "{:?}", report.invocations);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn two_agents_keep_distinct_seals_and_a_later_version_cannot_replace_them() {
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "shared-loop",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "model", "component": "h-model", "version": "1.0.0"},
            {"id": "scan", "kind": "foreach", "items": ["once"], "body": "model"}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "scan", "from_port": "item", "to": "model", "to_port": "context"}
        ]
    });
    let assembled = assemble_user_harness(&harness.to_string()).expect("assemble");
    let document = WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse");
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        example_adapter_registry().expect("registry"),
    );
    for (id, tool_name) in [("search-first", "search"), ("echo-route", "echo")] {
        let profile = profile_from_value(
            &json!({
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": id,
                "profile_version": "1.0.0",
                "implementation_id": "react-model",
                "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": tool_name, "final_on_observation": "true"},
                "tool_catalog": ["search", "echo"],
                "tool_call_limit": 1,
                "prompt_template": "task={task}",
                "context_fields": ["task"],
                "input_type": "string",
                "output_type": "string",
                "failure_types": ["capability"],
                "model_budget": 4,
                "tool_budget": 4
            }),
            runtime.registry_mut(),
        )
        .expect(id);
        runtime.profiles_mut().register(profile).expect(id);
    }
    let definition = AgentDefinition::new(
        "loop-agent",
        "1.0.0",
        document,
        "task",
        "answer",
        vec![AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["loop".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let left = runtime
        .instantiate("loop-agent", "1.0.0", "left")
        .expect("left");
    let right = runtime
        .instantiate("loop-agent", "1.0.0", "right")
        .expect("right");
    let left_seal = runtime
        .seal_instance_profiles(&left, &[("h-model", "search-first", "1.0.0")])
        .expect("seal left");
    let right_seal = runtime
        .seal_instance_profiles(&right, &[("h-model", "echo-route", "1.0.0")])
        .expect("seal right");
    assert_ne!(left_seal, right_seal);
    let replacement = profile_from_value(
        &json!({
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": "search-first",
            "profile_version": "2.0.0",
            "implementation_id": "react-model",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": "echo", "final_on_observation": "true"},
            "tool_catalog": ["search", "echo"],
            "tool_call_limit": 1,
            "prompt_template": "task={task}",
            "context_fields": ["task"],
            "input_type": "string",
            "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": 4,
            "tool_budget": 4
        }),
        runtime.registry_mut(),
    )
    .expect("v2");
    runtime
        .profiles_mut()
        .register(replacement)
        .expect("register v2");
    let error = runtime
        .seal_instance_profiles(&left, &[("h-model", "search-first", "2.0.0")])
        .expect_err("compiled seal must not be replaced");
    assert_eq!(error.code(), "profile_swap_rejected");
    let kept = runtime
        .instance(&left)
        .and_then(|instance| instance.profile_seal.as_ref())
        .map(|seal| seal.digest.clone())
        .unwrap_or_default();
    assert_eq!(kept, left_seal);
}

#[test]
fn module_inside_foreach_does_not_reuse_the_outer_item_as_its_local() {
    let module = json!({
        "format": "agentflow.module.experimental",
        "format_version": 1,
        "id": "local-mod",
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
    let digest = af_composition::parse_module(&module.to_string())
        .expect("module")
        .digest_hex();
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "mod-loop",
        "version": "1.0.0",
        "root": "scan",
        "modules": [module],
        "components": [{
            "name": "echo-tool", "version": "1.0.0", "role": "tool", "behavior": "prefix", "prefix": "mod"
        }],
        "nodes": [
            {"id": "box", "kind": "module", "module": "local-mod", "version": "1.0.0", "digest": digest},
            {"id": "scan", "kind": "foreach", "items": ["alpha", "beta"], "body": "box"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "box", "to_port": "task"}
        ]
    });
    let report = run_id(document, "mod-loop");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let values: Vec<_> = report
        .invocations
        .iter()
        .map(|call| call.handler_output.clone().unwrap_or_default())
        .collect();
    assert_eq!(values, vec!["mod:alpha", "mod:beta"]);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
}
