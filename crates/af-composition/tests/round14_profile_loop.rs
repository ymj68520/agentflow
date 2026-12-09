//! Compile-time loop expansion does not mint a per-round profile. Both expanded
//! model rounds keep the original sealed identity. The same binding is not
//! overwritten. A later version of that profile id is rejected. New target.
//! Does not re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::adapter_profile::{profile_from_value, seal_profiles};
use af_composition::document::COMPILE_TIME_BOUNDED_UNROLLING;
use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, example_adapter_registry,
};
use serde_json::{Value, json};

fn profile_document(version: &str, default_tool: &str) -> Value {
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "round-seal",
        "profile_version": version,
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": default_tool, "final_on_observation": "true"},
        "tool_catalog": ["search", "echo"],
        "tool_call_limit": 2,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": 4,
        "tool_budget": 4
    })
}

fn loop_document(second_version: Option<&str>) -> Value {
    let mut nodes = vec![
        json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
        json!({
            "id": "model",
            "kind": "model",
            "component": "loop-model",
            "profile": "round-seal",
            "profile_version": "1.0.0",
            "behavior": "react_model",
            "prefix": "search",
            "version": "1.0.0"
        }),
        json!({"id": "parser", "kind": "parser", "component": "loop-parser", "behavior": "react_parser", "version": "1.0.0"}),
        json!({
            "id": "decide",
            "kind": "decision",
            "selector": 0,
            "cases": [
                {"ordinal": 1, "child": "ignored"},
                {"ordinal": 2, "child": "finish"},
                {"ordinal": 3, "child": "unknown"}
            ]
        }),
        json!({"id": "finish", "kind": "tool", "component": "loop-stop", "behavior": "echo", "version": "1.0.0"}),
        json!({"id": "unknown", "kind": "tool", "component": "loop-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/BadAction", "version": "1.0.0"}),
        json!({"id": "tool", "kind": "tool", "component": "loop-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "1.0.0"}),
        json!({"id": "context", "kind": "context", "component": "loop-ctx", "behavior": "join", "prefix": "ctx", "version": "1.0.0"}),
        json!({"id": "limit", "kind": "tool", "component": "loop-limit", "behavior": "fail", "failure": "agentflow.test.semantic@1/StepBudget", "version": "1.0.0"}),
    ];
    let mut turn = vec!["model", "parser", "decide"];
    if second_version.is_some() {
        nodes.push(json!({
            "id": "other",
            "kind": "model",
            "component": "loop-model",
            "profile": "round-seal",
            "profile_version": second_version,
            "behavior": "react_model",
            "prefix": "search",
            "version": "1.0.0"
        }));
        turn.insert(1, "other");
    }
    nodes.push(json!({
        "id": "rounds",
        "kind": "bounded_loop",
        "max_steps": 2,
        "turn": turn,
        "continue_path": ["tool", "context"],
        "decision": "decide",
        "continue_ordinal": 1,
        "limit": "limit",
        "carry": [{"from": "context", "from_port": "out", "to": "model", "to_port": "context"}]
    }));
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "profile-loop",
        "version": "1.0.0",
        "root": "rounds",
        "lowering": COMPILE_TIME_BOUNDED_UNROLLING,
        "nodes": nodes,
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
    })
}

#[test]
fn expanded_rounds_keep_the_sealed_profile_and_reject_a_version_rewrite() {
    let conflict = assemble_user_harness(&loop_document(Some("2.0.0")).to_string())
        .expect_err("a later version must not be expanded onto the same component");
    assert_eq!(
        conflict.code(),
        "profile_component_conflict",
        "expansion must reject the version, not keep the first and rewrite later rounds: {}",
        conflict.message()
    );
    assert!(
        conflict.message().contains("1.0.0") && conflict.message().contains("2.0.0"),
        "the refusal must name both versions: {}",
        conflict.message()
    );

    let assembled = assemble_user_harness(&loop_document(None).to_string()).expect("assemble");
    assert_eq!(assembled.harness.lowering, COMPILE_TIME_BOUNDED_UNROLLING);
    assert!(assembled.assembly.bounded_unrolling);
    let model_rounds = assembled
        .source_map
        .iter()
        .find(|row| row.user_node == "model")
        .expect("model source");
    assert_eq!(
        model_rounds.lowered.len(),
        2,
        "the loop must expand into two model rounds: {:?}",
        model_rounds.lowered
    );
    assert_eq!(
        assembled.profile_bindings.len(),
        1,
        "expansion must keep one binding, not overwrite or duplicate it: {:?}",
        assembled.profile_bindings_json()
    );
    let binding = &assembled.profile_bindings[0];
    assert_eq!(binding.component, "loop-model");
    assert_eq!(binding.profile_id, "round-seal");
    assert_eq!(binding.profile_version, "1.0.0");

    let registry = example_adapter_registry().expect("registry");
    let original = profile_from_value(&profile_document("1.0.0", "search"), &registry).expect("v1");
    let original_digest = original.profile_digest.clone();
    let replacement =
        profile_from_value(&profile_document("2.0.0", "echo"), &registry).expect("v2");
    assert_ne!(replacement.profile_digest, original_digest);
    let mut profiles = af_composition::adapter_profile::ProfileStore::new();
    profiles.register(original.clone()).expect("register v1");
    profiles.register(replacement.clone()).expect("register v2");
    let adapters = BTreeMap::from([("loop-model".to_owned(), "react-model".to_owned())]);
    let overwrite = seal_profiles(
        &profiles,
        &registry,
        &[
            ("loop-model", "round-seal", "1.0.0"),
            ("loop-model", "round-seal", "2.0.0"),
        ],
        &adapters,
    )
    .expect_err("seal overwrite");
    assert_eq!(overwrite.code(), "profile_version_conflict");
    let kept = seal_profiles(
        &profiles,
        &registry,
        &[
            ("loop-model", "round-seal", "1.0.0"),
            ("loop-model", "round-seal", "1.0.0"),
        ],
        &adapters,
    )
    .expect("identical seal");
    assert_eq!(kept.seals.len(), 1);
    assert_eq!(
        kept.seals["loop-model"].profile_digest, original_digest,
        "repeating the same binding must not replace the digest"
    );

    let document = af_composition::WorkflowDocument::parse(&assembled.assembly.to_workflow_json())
        .expect("parse");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    runtime
        .profiles_mut()
        .register(original)
        .expect("runtime v1");
    runtime
        .profiles_mut()
        .register(replacement)
        .expect("runtime v2");
    let definition = AgentDefinition::new(
        "profile-loop-agent",
        "1.0.0",
        document,
        "task",
        "answer",
        vec![AgentAdapterBinding {
            component: "loop-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["profile-loop".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let instance = runtime
        .instantiate("profile-loop-agent", "1.0.0", "primary")
        .expect("instance");
    let seal = runtime
        .seal_instance_profiles(&instance, &[("loop-model", "round-seal", "1.0.0")])
        .expect("seal");
    let session = runtime.open_session(&instance, "conv").expect("session");
    let run = runtime
        .submit_task(&session, "weather report", Some("profile-loop"))
        .expect("submit");
    runtime
        .run_task_to_terminal(&session, &run, 16)
        .expect("run");
    let (outcome, model_calls, extra_branch, live_hex) = {
        let report = runtime.repository().report(&run).expect("report");
        assert_eq!(
            report.workflow_outcome.as_deref(),
            Some("succeeded"),
            "{:?}",
            report.invocations
        );
        let model_calls: Vec<_> = report
            .invocations
            .iter()
            .filter(|call| call.component == "loop-model")
            .map(|call| call.node_id.clone())
            .collect();
        let extra_branch = report
            .invocations
            .iter()
            .any(|call| call.component == "loop-unknown" || call.component == "loop-limit");
        (
            report.workflow_outcome.clone(),
            model_calls,
            extra_branch,
            report.live_projection_hex.clone(),
        )
    };
    assert_eq!(outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        model_calls.len(),
        2,
        "each expanded round must call the sealed model once: {model_calls:?}"
    );
    assert_ne!(
        model_calls[0], model_calls[1],
        "rounds must be distinct nodes"
    );
    assert!(
        !extra_branch,
        "a version rewrite must not open the unknown or limit branch"
    );
    let traces = runtime.decision_log();
    assert_eq!(
        traces.len(),
        2,
        "each round needs its own decision: {traces:?}"
    );
    assert!(
        traces
            .iter()
            .all(|trace| trace.component == "loop-model" && trace.profile_digest == original_digest),
        "both rounds must keep the original seal, not version 2.0.0: {traces:?}"
    );
    assert_eq!(traces[0].tool.as_deref(), Some("search"));
    assert!(
        traces[1].final_answer.is_some(),
        "the second round must stop on the first observation, not select echo: {traces:?}"
    );
    assert!(
        traces
            .iter()
            .all(|trace| trace.tool.as_deref() != Some("echo")),
        "version 2.0.0 must not be applied to a later round: {traces:?}"
    );
    let swap = runtime
        .seal_instance_profiles(&instance, &[("loop-model", "round-seal", "2.0.0")])
        .expect_err("post-run rewrite");
    assert_eq!(swap.code(), "profile_swap_rejected");
    let still = runtime
        .instance(&instance)
        .and_then(|row| row.profile_seal.as_ref())
        .map(|row| row.digest.clone())
        .unwrap_or_default();
    assert_eq!(still, seal);
    let replay = runtime.repository().replay_recorded(&run).expect("replay");
    assert_eq!(replay.handler_calls, 0);
    assert!(replay.matches, "{:?}", replay.error);
    let record = json!({
        "source": "committed-store",
        "lowering": COMPILE_TIME_BOUNDED_UNROLLING,
        "binding": {
            "component": binding.component,
            "profile_id": binding.profile_id,
            "profile_version": binding.profile_version,
        },
        "rounds": model_calls,
        "profile_digest": original_digest,
        "tools": traces.iter().map(|trace| trace.tool.clone()).collect::<Vec<_>>(),
        "refused": ["profile_component_conflict", "profile_version_conflict", "profile_swap_rejected"],
        "seal": seal,
        "live": live_hex,
        "replay": replay.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("profile-loop.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("PROFILE_LOOP {record}");
}
