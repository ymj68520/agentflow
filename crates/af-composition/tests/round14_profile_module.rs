//! Module expansion keeps one component seal. Both instance nodes use that
//! identity. A different version of the same profile id is refused before
//! expansion can drop it. New target. Does not re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::adapter_profile::{profile_from_value, seal_profiles};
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

fn module_body(second_version: Option<&str>) -> Value {
    let mut nodes = vec![
        json!({"id": "in-task", "kind": "input", "name": "task", "value_type": "string"}),
        json!({
            "id": "model",
            "kind": "agent",
            "component": "mod-model",
            "profile": "round-seal",
            "profile_version": "1.0.0"
        }),
        json!({"id": "out-result", "kind": "output", "name": "result"}),
    ];
    if second_version.is_some() {
        nodes.insert(
            2,
            json!({
                "id": "other",
                "kind": "agent",
                "component": "mod-model",
                "profile": "round-seal",
                "profile_version": second_version
            }),
        );
    }
    json!({
        "format": "agentflow.module.experimental",
        "format_version": 1,
        "id": "seal-mod",
        "version": "1.0.0",
        "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
        "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
        "params": [],
        "capabilities": ["mod-model"],
        "body": {
            "root": "model",
            "nodes": nodes,
            "edges": [
                {"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"},
                {"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}
            ]
        }
    })
}

fn harness(module: &Value, digest: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "profile-module",
        "version": "1.0.0",
        "root": "main",
        "modules": [module],
        "components": [{
            "name": "mod-model",
            "version": "1.0.0",
            "role": "agent",
            "behavior": "react_model",
            "prefix": "search"
        }],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "left", "kind": "module", "module": "seal-mod", "version": "1.0.0", "digest": digest},
            {"id": "right", "kind": "module", "module": "seal-mod", "version": "1.0.0", "digest": digest},
            {"id": "main", "kind": "sequence", "children": ["left", "right"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "left", "to_port": "task"},
            {"from": "task", "from_port": "out", "to": "right", "to_port": "task"}
        ]
    })
}

#[test]
fn expanded_module_instances_keep_the_sealed_profile() {
    let conflict_module = module_body(Some("2.0.0"));
    let conflict_digest = af_composition::parse_module(&conflict_module.to_string())
        .expect("conflict module")
        .digest_hex();
    let conflict = assemble_user_harness(&harness(&conflict_module, &conflict_digest).to_string())
        .expect_err("expansion must not keep one version and drop the other");
    assert_eq!(
        conflict.code(),
        "profile_component_conflict",
        "a later version must be refused before expansion drops the field: {}",
        conflict.message()
    );
    assert!(
        conflict.message().contains("1.0.0") && conflict.message().contains("2.0.0"),
        "the refusal must name both versions: {}",
        conflict.message()
    );

    let module = module_body(None);
    let digest = af_composition::parse_module(&module.to_string())
        .expect("module")
        .digest_hex();
    let assembled =
        assemble_user_harness(&harness(&module, &digest).to_string()).expect("assemble");
    assert_eq!(
        assembled.profile_bindings.len(),
        1,
        "two instances must keep one binding: {:?}",
        assembled.profile_bindings_json()
    );
    let binding = &assembled.profile_bindings[0];
    assert_eq!(binding.component, "mod-model");
    assert_eq!(binding.profile_id, "round-seal");
    assert_eq!(binding.profile_version, "1.0.0");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        !workflow.contains("2.0.0"),
        "the kept document must not rewrite the seal to a later version"
    );

    let registry = example_adapter_registry().expect("registry");
    let original = profile_from_value(&profile_document("1.0.0", "search"), &registry).expect("v1");
    let original_digest = original.profile_digest.clone();
    let replacement =
        profile_from_value(&profile_document("2.0.0", "echo"), &registry).expect("v2");
    assert_ne!(replacement.profile_digest, original_digest);
    let mut profiles = af_composition::adapter_profile::ProfileStore::new();
    profiles.register(original.clone()).expect("register v1");
    profiles.register(replacement.clone()).expect("register v2");
    let adapters = BTreeMap::from([("mod-model".to_owned(), "react-model".to_owned())]);
    let overwrite = seal_profiles(
        &profiles,
        &registry,
        &[
            ("mod-model", "round-seal", "1.0.0"),
            ("mod-model", "round-seal", "2.0.0"),
        ],
        &adapters,
    )
    .expect_err("seal overwrite");
    assert_eq!(overwrite.code(), "profile_version_conflict");
    let kept = seal_profiles(
        &profiles,
        &registry,
        &[
            ("mod-model", "round-seal", "1.0.0"),
            ("mod-model", "round-seal", "1.0.0"),
        ],
        &adapters,
    )
    .expect("identical seal");
    assert_eq!(kept.seals.len(), 1);
    assert_eq!(kept.seals["mod-model"].profile_digest, original_digest);

    let document = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let provenance = document.provenance.as_ref().expect("provenance");
    assert_eq!(
        provenance.instances.len(),
        2,
        "expansion must record both instances"
    );
    let expanded: Vec<_> = provenance
        .origins
        .iter()
        .filter(|row| row.origin_node == "model")
        .map(|row| row.flattened_node.clone())
        .collect();
    assert!(
        expanded.iter().any(|id| id.contains("left"))
            && expanded.iter().any(|id| id.contains("right")),
        "each instance must expand its own model node: {expanded:?}"
    );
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
        "profile-module-agent",
        "1.0.0",
        document,
        "task",
        "answer",
        vec![AgentAdapterBinding {
            component: "mod-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["profile-module".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let instance = runtime
        .instantiate("profile-module-agent", "1.0.0", "primary")
        .expect("instance");
    let seal = runtime
        .seal_instance_profiles(&instance, &[("mod-model", "round-seal", "1.0.0")])
        .expect("seal");
    let session = runtime.open_session(&instance, "conv").expect("session");
    let run = runtime
        .submit_task(&session, "weather report", Some("profile-module"))
        .expect("submit");
    runtime
        .run_task_to_terminal(&session, &run, 16)
        .expect("run");
    let (model_calls, live_hex) = {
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
            .filter(|call| call.component == "mod-model")
            .map(|call| call.node_id.clone())
            .collect();
        (model_calls, report.live_projection_hex.clone())
    };
    assert!(
        model_calls.iter().any(|id| id.contains("left"))
            && model_calls.iter().any(|id| id.contains("right")),
        "each expanded instance must call the sealed model: {model_calls:?}"
    );
    assert_eq!(model_calls.len(), 2, "no extra model call: {model_calls:?}");
    let traces = runtime.decision_log();
    assert_eq!(
        traces.len(),
        2,
        "each instance needs its own decision: {traces:?}"
    );
    assert!(
        traces.iter().all(|trace| {
            trace.component == "mod-model" && trace.profile_digest == original_digest
        }),
        "both instances must keep the original seal: {traces:?}"
    );
    assert!(
        traces
            .iter()
            .all(|trace| trace.tool.as_deref() == Some("search")),
        "version 2.0.0 must not rewrite a later instance to echo: {traces:?}"
    );
    let swap = runtime
        .seal_instance_profiles(&instance, &[("mod-model", "round-seal", "2.0.0")])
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
        "binding": {
            "component": binding.component,
            "profile_id": binding.profile_id,
            "profile_version": binding.profile_version,
        },
        "rounds": model_calls,
        "profile_digest": original_digest,
        "refused": ["profile_component_conflict", "profile_version_conflict", "profile_swap_rejected"],
        "seal": seal,
        "live": live_hex,
        "replay": replay.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("profile-module.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("PROFILE_MODULE {record}");
}
