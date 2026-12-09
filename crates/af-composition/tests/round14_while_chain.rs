//! Native while body is Model then Tool. Observation updates the next guard.
//! New target: may be run as a whole. Does not re-run earlier Round 14 targets.

use af_composition::adapter_profile::profile_from_value;
use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, example_adapter_registry,
};
use serde_json::json;

#[test]
fn while_model_tool_observation_updates_carry_then_stops() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-chain",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": "model", "kind": "model", "component": "chain-model", "behavior": "prefix", "prefix": "thought", "version": "1.0.0"},
            {"id": "tool", "kind": "tool", "component": "chain-tool", "behavior": "prefix", "prefix": "obs", "version": "1.0.0"},
            {"id": "steps", "kind": "sequence", "children": ["model", "tool"]},
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "steps",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go"
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "model", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&document.to_string()).expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        workflow.contains("while"),
        "the chain must lower to IterateBody::While, not compile-time unrolling"
    );
    assert!(!workflow.contains("bounded_unrolling"));
    let parsed = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let mut repo = af_composition::RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(
            &parsed,
            &std::collections::BTreeMap::new(),
            Some("while-chain"),
        )
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("succeeded"),
        "{:?}",
        report.invocations
    );
    let calls: Vec<_> = report
        .invocations
        .iter()
        .map(|call| {
            (
                call.component.as_str(),
                call.inputs.get("in").map(String::as_str).unwrap_or(""),
                call.handler_output.as_deref().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        calls,
        vec![
            ("chain-model", "go", "thought:go"),
            ("chain-tool", "thought:go", "obs:thought:go"),
        ],
        "tool observation must change carry and the next guard must not call again: {calls:?}"
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
    println!(
        "WHILE_CHAIN calls={calls:?} live={} replay={}",
        report.live_projection_hex, report.replay_projection_hex
    );
}

#[test]
fn same_component_different_profile_id_is_rejected() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "profile-id-conflict",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "left", "kind": "model", "component": "think", "profile": "alpha", "profile_version": "1.0.0", "version": "1.0.0"},
            {"id": "right", "kind": "model", "component": "think", "profile": "beta", "profile_version": "1.0.0", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["left", "right"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "left", "to_port": "in"},
            {"from": "left", "from_port": "out", "to": "right", "to_port": "in"}
        ]
    });
    let error = assemble_user_harness(&document.to_string()).expect_err("conflict");
    assert_eq!(error.code(), "profile_component_conflict");
    println!("PROFILE_ID_CONFLICT {}", error.message());
}

#[test]
fn sealed_run_replay_keeps_the_original_profile_digest() {
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "sealed-loop",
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
    let document = af_composition::WorkflowDocument::parse(&assembled.assembly.to_workflow_json())
        .expect("parse");
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        example_adapter_registry().expect("registry"),
    );
    let profile = profile_from_value(
        &json!({
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": "search-first",
            "profile_version": "1.0.0",
            "implementation_id": "react-model",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": "search", "final_on_observation": "true"},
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
    .expect("v1");
    let original_digest = profile.profile_digest.clone();
    runtime
        .profiles_mut()
        .register(profile)
        .expect("register v1");
    let definition = AgentDefinition::new(
        "sealed-agent",
        "1.0.0",
        document,
        "task",
        "answer",
        vec![AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["sealed".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let instance = runtime
        .instantiate("sealed-agent", "1.0.0", "primary")
        .expect("instance");
    let seal = runtime
        .seal_instance_profiles(&instance, &[("h-model", "search-first", "1.0.0")])
        .expect("seal");
    let session = runtime.open_session(&instance, "conv").expect("session");
    let run = runtime
        .submit_task(&session, "weather report", Some("sealed-run"))
        .expect("submit");
    runtime
        .run_task_to_terminal(&session, &run, 8)
        .expect("run");
    let live_digest = runtime
        .decision_log()
        .iter()
        .map(|trace| trace.profile_digest.clone())
        .next()
        .expect("decision");
    assert_eq!(live_digest, original_digest);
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
    assert_ne!(replacement.profile_digest, original_digest);
    runtime
        .profiles_mut()
        .register(replacement)
        .expect("register v2");
    let replay = runtime.repository().replay_recorded(&run).expect("replay");
    assert_eq!(
        replay.handler_calls, 0,
        "replay must not re-decide with the new version"
    );
    assert!(replay.matches, "{:?}", replay.error);
    let kept = runtime
        .instance(&instance)
        .and_then(|row| row.profile_seal.as_ref())
        .map(|row| row.digest.clone())
        .unwrap_or_default();
    assert_eq!(kept, seal);
    let still = runtime
        .decision_log()
        .iter()
        .map(|trace| trace.profile_digest.clone())
        .collect::<Vec<_>>();
    assert!(
        still.iter().all(|digest| digest == &original_digest),
        "{still:?}"
    );
    println!(
        "SEALED_REPLAY run={run} seal={seal} profile_digest={original_digest} replay={}",
        replay.replay_projection_hex
    );
}
