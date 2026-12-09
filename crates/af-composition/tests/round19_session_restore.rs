//! Round19 Session API and atomic authoring-asset restore. New dedicated target.
//! The two-manager test is an in-process fresh-runtime model; actual process
//! restart coverage belongs to the dedicated Chrome scenario.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use af_composition::session::SessionManager;
use serde_json::{Value, json};

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
static NEXT_DIR: AtomicUsize = AtomicUsize::new(1);

#[allow(clippy::needless_pass_by_value)] // test helper: call sites build owned json! payloads inline
fn call(manager: &mut SessionManager, op: &str, params: Value) -> Result<Value, String> {
    let request = json!({
        "request_id": format!("r19-{}-{}", op, NEXT_ID.fetch_add(1, Ordering::SeqCst)),
        "op": op,
        "params": params,
    });
    let envelope = manager.dispatch(&request);
    if envelope.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(envelope.get("data").cloned().unwrap_or(Value::Null))
    } else {
        let error = envelope.get("error").cloned().unwrap_or(Value::Null);
        Err(format!(
            "{}: {}",
            error["code"].as_str().unwrap_or("?"),
            error["message"].as_str().unwrap_or("")
        ))
    }
}

fn project_root() -> PathBuf {
    std::env::temp_dir().join(format!(
        "agentflow-round19-session-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::SeqCst)
    ))
}

fn harness() -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "restore-graph",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model",
             "prefix": "echo", "version": "1.0.0", "implementation": "local-model",
             "profile": "restore-profile", "profile_version": "1.0.0",
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0",
             "implementation": "echo", "policy": {"completion_timeout_ms": 7000, "max_pending": 1, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 4, "invocations": 8, "advance_turns": 128}
    })
}

fn profile() -> Value {
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "restore-profile",
        "profile_version": "1.0.0",
        "implementation_id": "local-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "echo", "final_on_observation": "false"},
        "tool_catalog": ["echo"],
        "tool_call_limit": 4,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": 8,
        "tool_budget": 8
    })
}

fn create_saved_project(root: &PathBuf) -> (Value, String, String) {
    std::fs::create_dir_all(root).expect("create isolated project root");
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(root).expect("project root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    call(
        &mut manager,
        "studio.project.create",
        json!({"session_id": "s1", "name": "restore-project"}),
    )
    .expect("project");
    call(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "s1"}),
    )
    .expect("bootstrap");
    call(
        &mut manager,
        "extension.model.register",
        json!({
            "session_id": "s1", "model_id": "local-model", "version": "1.0.0",
            "provider_id": "restore-provider", "provider_version": "1.0.0",
            "tool_catalog": ["echo"], "model_budget": 8, "tool_budget": 8
        }),
    )
    .expect("model register");
    call(&mut manager, "extension.tool.define", json!({
        "session_id": "s1",
        "tool": {
            "format": "agentflow.tool-definition.experimental", "tool_id": "echo", "version": "1.0.0",
            "implementation_id": "echo", "implementation_version": "1.0.0", "params": [],
            "returns": {"value_type": "string", "max_bytes": 4096},
            "side_effect": "pure", "max_request_bytes": 4096
        }
    })).expect("tool define");
    let registered_profile = call(
        &mut manager,
        "studio.profile.register",
        json!({"session_id": "s1", "profile": profile()}),
    )
    .expect("profile");
    let assembled = call(
        &mut manager,
        "studio.harness.assemble",
        json!({"session_id": "s1", "document": harness()}),
    )
    .expect("assemble");
    let implementations = assembled["implementation_bindings"]
        .as_array()
        .expect("implementations");
    let bindings = implementations.iter().map(|row| json!({
        "component": row["component"], "adapter_id": row["implementation_id"], "role": row["role"]
    })).collect::<Vec<_>>();
    let registered = call(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": "s1", "id": "restore-agent", "version": "1.0.0",
            "task_input": "task", "result_output": "answer", "document": assembled["document"],
            "bindings": bindings.clone(), "capabilities": ["restore"]
        }),
    )
    .expect("definition");
    let instance = call(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": "s1", "definition": "restore-agent", "version": "1.0.0", "name": "primary"
        }),
    )
    .expect("instance");
    let profile_pairs = vec![
        json!({"component": "model-a", "profile_id": "restore-profile", "profile_version": "1.0.0"}),
    ];
    let seal = call(&mut manager, "studio.instance.seal", json!({
        "session_id": "s1", "instance_id": instance["instance_id"], "profiles": profile_pairs.clone()
    })).expect("seal");
    call(&mut manager, "studio.project.save", json!({
        "session_id": "s1", "name": "restore-project", "kind": "harness", "asset": "restore-graph", "document": harness()
    })).expect("save harness");
    let agent_asset = json!({
        "format": "agentflow.agent-asset.experimental", "id": "restore-agent", "version": "1.0.0",
        "harness": "restore-graph", "harness_version": "1.0.0", "task_input": "task", "result_output": "answer",
        "bindings": bindings, "profiles": profile_pairs, "instance_name": "primary", "capabilities": ["restore"],
        "definition_digest": registered["definition_digest"],
        "profile_digest": seal["profile_digest"],
        "invocation_policy_digest": assembled["invocation_policy_digest"]
    });
    call(&mut manager, "studio.project.save", json!({
        "session_id": "s1", "name": "restore-project", "kind": "agent", "asset": "restore-agent", "document": agent_asset
    })).expect("save agent");
    let saved = call(
        &mut manager,
        "studio.project.save_runtime",
        json!({"session_id": "s1", "name": "restore-project"}),
    )
    .expect("save runtime");
    assert_eq!(saved["frontend_state_required"], json!(false));
    assert!(
        saved["saved"].as_array().expect("saved assets").len() >= 3,
        "{saved:?}"
    );

    call(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": "s1", "mode": "automatic", "capacity": 4}),
    )
    .expect("enable auto");
    let agent_session = call(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": "s1", "instance": instance["instance_id"], "name": "before"
        }),
    )
    .expect("open before");
    let submitted = call(&mut manager, "agent.task.submit", json!({
        "session_id": "s1", "agent_session": agent_session["agent_session_id"], "task": "restore-me", "run_id": "before"
    })).expect("submit before");
    assert_eq!(submitted["run_id"], json!("before"));
    let driven = call(
        &mut manager,
        "studio.effect.automatic_advance",
        json!({
            "session_id": "s1", "run_ids": ["before"], "max_rounds": 32, "max_turns": 2
        }),
    )
    .expect("drive before");
    assert_eq!(driven["finished"], json!(true), "{driven:?}");
    let calls = call(
        &mut manager,
        "agent.run.calls",
        json!({"session_id": "s1", "run_id": "before"}),
    )
    .expect("calls before");
    let report = call(&mut manager, "agent.run.report", json!({"session_id": "s1", "agent_session": agent_session["agent_session_id"], "run_id": "before"})).expect("report before");
    let signature = json!({
        "calls": calls["calls"],
        "outcome": report["workflow_outcome"],
        "definition_digest": registered["definition_digest"],
        "profile_digest": registered_profile["profile_digest"],
        "profile_seal": seal["profile_digest"],
        "policy_digest": assembled["invocation_policy_digest"],
    });
    let _ = call(&mut manager, "shutdown", json!({}));
    (
        signature,
        instance["instance_id"]
            .as_str()
            .expect("instance id")
            .to_owned(),
        agent_session["agent_session_id"]
            .as_str()
            .expect("session id")
            .to_owned(),
    )
}

#[test]
fn fresh_manager_restores_complete_assets_and_repeats_real_automatic_result() {
    let root = project_root();
    let (before, old_instance, old_agent_session) = create_saved_project(&root);
    let mut restored = SessionManager::load().expect("fresh manager");
    restored.set_project_root(&root).expect("root");
    call(&mut restored, "session.create", json!({"session_id": "s1"})).expect("fresh session");
    let restore = call(
        &mut restored,
        "studio.project.restore",
        json!({"session_id": "s1", "name": "restore-project"}),
    )
    .expect("restore");
    assert_eq!(restore["restored"], json!(true));
    assert_eq!(restore["frontend_state_required"], json!(false));
    assert_eq!(restore["runtime_runs_restored"], json!(false));
    assert_eq!(restore["cross_process_semantic_replay"], json!("BLOCKED"));
    assert_eq!(restore["providers"], json!(1));
    assert_eq!(restore["tools"], json!(1));
    assert_eq!(restore["profiles"], json!(1));
    let agent = &restore["agents"][0];
    assert_eq!(agent["definition_digest"], before["definition_digest"]);
    assert_eq!(agent["profile_digest"], before["profile_seal"]);
    assert_eq!(agent["invocation_policy_digest"], before["policy_digest"]);
    assert_eq!(agent["instance_id"], json!(old_instance));
    assert_ne!(
        old_agent_session, "",
        "old session residue is not used by restore"
    );

    call(
        &mut restored,
        "studio.effect.enable",
        json!({"session_id": "s1", "mode": "automatic", "capacity": 4}),
    )
    .expect("enable restored auto");
    let agent_session = call(
        &mut restored,
        "agent.session.open",
        json!({
            "session_id": "s1", "instance": agent["instance_id"], "name": "after"
        }),
    )
    .expect("open after");
    call(&mut restored, "agent.task.submit", json!({
        "session_id": "s1", "agent_session": agent_session["agent_session_id"], "task": "restore-me", "run_id": "after"
    })).expect("submit after");
    let driven = call(
        &mut restored,
        "studio.effect.automatic_advance",
        json!({
            "session_id": "s1", "run_ids": ["after"], "max_rounds": 32, "max_turns": 2
        }),
    )
    .expect("drive after");
    assert_eq!(driven["finished"], json!(true), "{driven:?}");
    let calls = call(
        &mut restored,
        "agent.run.calls",
        json!({"session_id": "s1", "run_id": "after"}),
    )
    .expect("calls after");
    let normalized_after = calls["calls"].as_array().expect("after calls").iter().map(|row| json!({
        "component": row["component"], "adapter_id": row["adapter_id"], "implementation_digest": row["implementation_digest"],
        "profile_digest": row["profile_digest"], "outcome": row["outcome"], "request_digest": row["request_digest"]
    })).collect::<Vec<_>>();
    let normalized_before = before["calls"].as_array().expect("before calls").iter().map(|row| json!({
        "component": row["component"], "adapter_id": row["adapter_id"], "implementation_digest": row["implementation_digest"],
        "profile_digest": row["profile_digest"], "outcome": row["outcome"], "request_digest": row["request_digest"]
    })).collect::<Vec<_>>();
    assert_eq!(
        normalized_after, normalized_before,
        "graph/config identity and real call results must survive restore"
    );
    let report = call(&mut restored, "agent.run.report", json!({"session_id": "s1", "agent_session": agent_session["agent_session_id"], "run_id": "after"})).expect("report after");
    assert_eq!(report["workflow_outcome"], before["outcome"]);
    let deliveries = call(
        &mut restored,
        "studio.effect.delivery_log",
        json!({"session_id": "s1", "run_id": "after"}),
    )
    .expect("delivery evidence");
    assert!(
        deliveries["deliveries"]
            .as_array()
            .expect("deliveries")
            .iter()
            .any(|row| row["source"] == "transport")
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn session_checked_completion_requires_run_token_and_automatic_rejects_injection() {
    let root = project_root();
    let (_before, _instance, _session) = create_saved_project(&root);
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let restored = call(
        &mut manager,
        "studio.project.restore",
        json!({"session_id": "s1", "name": "restore-project"}),
    )
    .expect("restore");
    call(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": "s1", "mode": "automatic"}),
    )
    .expect("enable");
    let agent_session = call(&mut manager, "agent.session.open", json!({"session_id": "s1", "instance": restored["agents"][0]["instance_id"], "name": "checked"})).expect("agent session");
    call(&mut manager, "agent.task.submit", json!({"session_id": "s1", "agent_session": agent_session["agent_session_id"], "task": "checked", "run_id": "checked"})).expect("submit");
    let mut pending = Value::Null;
    for _ in 0..16 {
        call(&mut manager, "agent.task.advance", json!({"session_id": "s1", "agent_session": agent_session["agent_session_id"], "run_id": "checked", "max_turns": 1})).expect("advance");
        pending = call(
            &mut manager,
            "studio.effect.pending",
            json!({"session_id": "s1", "run_id": "checked"}),
        )
        .expect("pending");
        if !pending["pending"]
            .as_array()
            .expect("pending rows")
            .is_empty()
        {
            break;
        }
    }
    let row = &pending["pending"][0];
    assert!(
        row["completion_token"]
            .as_str()
            .is_some_and(|token| !token.is_empty())
    );
    assert!(
        row["request_digest"]
            .as_str()
            .is_some_and(|digest| !digest.is_empty())
    );
    // Phased deadlines: while the attempt is only queued the completion
    // boundary has not been entered, so it is absent (null) rather than a
    // dispatch-anchored number.
    assert_eq!(
        row["monotonic_deadlines"]["completion"],
        Value::Null,
        "a completion deadline of a phase the attempt never entered must not exist"
    );
    assert_eq!(
        row["deadline_anchors"]["completion"],
        json!("transport_completed_at_ms")
    );
    let refused = call(
        &mut manager,
        "studio.effect.complete",
        json!({
            "session_id": "s1", "run_id": "checked", "invocation_id": row["invocation_id"],
            "request_digest": row["request_digest"], "completion_token": row["completion_token"],
            "source": "manual_recovery", "output": "fake"
        }),
    )
    .expect("checked refusal");
    assert_eq!(refused["disposition"], json!("wrong_completion_source"));
    assert_eq!(refused["transport_authority"], json!(false));
    let finished = call(
        &mut manager,
        "studio.effect.automatic_advance",
        json!({"session_id": "s1", "run_ids": ["checked"], "max_rounds": 32, "max_turns": 2}),
    )
    .expect("automatic finish");
    assert_eq!(finished["finished"], json!(true));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn restore_rejects_missing_bindings_without_default_model_fallback() {
    let root = project_root();
    let _ = create_saved_project(&root);
    let agent_path = root.join("restore-project/agents/restore-agent.agent.json");
    let text = std::fs::read_to_string(&agent_path).expect("saved agent");
    let mut asset: Value = serde_json::from_str(&text).expect("agent json");
    asset.as_object_mut().expect("object").remove("bindings");
    std::fs::write(&agent_path, asset.to_string()).expect("write negative fixture");
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let error = call(
        &mut manager,
        "studio.project.restore",
        json!({"session_id": "s1", "name": "restore-project"}),
    )
    .expect_err("missing bindings");
    assert!(error.starts_with("adapter_restore_incomplete:"), "{error}");
    let registry = call(
        &mut manager,
        "agent.registry.snapshot",
        json!({"session_id": "s1"}),
    )
    .expect("empty registry");
    assert_eq!(
        registry["model_adapters"],
        json!(0),
        "failed atomic restore cannot leave defaults behind"
    );
    let _ = std::fs::remove_dir_all(root);
}
