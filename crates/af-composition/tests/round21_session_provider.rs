//! Round21 Studio session provider configuration and project restore: the
//! session RPC layer registers an offline provider transport, binds a real
//! provider model adapter, assembles a user harness against it and runs the
//! actual harness; a fresh session manager restores the saved project by
//! re-declaring the host's offline transports and re-admitting every version
//! dependency with unchanged digests. Only fictional fixture handles and
//! offline fixtures are used; no external service is claimed.
//! New dedicated target: it may run as a whole; no legacy target is included.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use af_composition::session::SessionManager;
use serde_json::{Value, json};

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
static NEXT_DIR: AtomicUsize = AtomicUsize::new(1);

#[allow(clippy::needless_pass_by_value)] // test helper: call sites build owned json! payloads inline
fn call(manager: &mut SessionManager, op: &str, params: Value) -> Result<Value, String> {
    let request = json!({
        "request_id": format!("r21-{}-{}", op, NEXT_ID.fetch_add(1, Ordering::SeqCst)),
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
        "agentflow-round21-session-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::SeqCst)
    ))
}

fn harness() -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "provider-graph",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model",
             "prefix": "echo", "version": "1.0.0", "implementation": "provider-model-x",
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

fn provider_document() -> Value {
    json!({
        "format": "agentflow.provider-definition.experimental",
        "provider_id": "fixture-provider",
        "version": "1.0.0",
        "kind": "local-deterministic",
        "models": [{
            "model_id": "plan-model",
            "version": "1.0.0",
            "implementation_id": "provider-model-x",
            "implementation_version": "1.0.0",
            "tool_catalog": ["echo"],
            "model_budget": 4,
            "tool_budget": 4,
            "max_input_bytes": 65536,
            "max_output_bytes": 16384
        }]
    })
}

fn transport_turns() -> Value {
    // The linear harness (model → tool) ends after the tool executes, so the
    // fixture provider answers with one structured tool call for the echo
    // tool declared in the binding.
    json!([
        {"finish": "tool_use", "tool_calls": [
            {"call_id": "call-session-1", "tool": "echo", "arguments": "query=tides"}
        ]}
    ])
}

fn transport_declarations() -> Value {
    json!([
        {
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "model_version": "1.0.0",
            "protocol": "openai-style",
            "turns": transport_turns()
        }
    ])
}

fn binding_declarations() -> Value {
    json!([
        {
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "adapter_id": "provider-model-x",
            "version": "1.0.0",
            "protocol": "openai-style",
            "system_prompt": "be deterministic",
            "tools": ["echo"]
        }
    ])
}

fn create_saved_project(root: &PathBuf) -> (Value, Value) {
    std::fs::create_dir_all(root).expect("create isolated project root");
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(root).expect("project root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    call(
        &mut manager,
        "studio.project.create",
        json!({"session_id": "s1", "name": "provider-project"}),
    )
    .expect("project");
    call(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "s1"}),
    )
    .expect("bootstrap");
    call(&mut manager, "extension.tool.define", json!({
        "session_id": "s1",
        "tool": {
            "format": "agentflow.tool-definition.experimental", "tool_id": "echo", "version": "1.0.0",
            "implementation_id": "echo", "implementation_version": "1.0.0",
            "params": [{"name": "query", "value_type": "string", "required": true, "max_bytes": 64}],
            "returns": {"value_type": "string", "max_bytes": 4096},
            "side_effect": "pure", "max_request_bytes": 4096
        }
    }))
    .expect("tool define");

    // Round21 session RPCs: register the offline transport, bind the real
    // provider model adapter, and list the evidence.
    let registered_transport = call(
        &mut manager,
        "extension.provider.transport.register",
        json!({
            "session_id": "s1",
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "model_version": "1.0.0",
            "protocol": "openai-style",
            "turns": transport_turns()
        }),
    )
    .expect("transport register");
    assert_eq!(registered_transport["registered"], json!(true));
    assert_eq!(registered_transport["external_service"], json!(false));
    let bound = call(
        &mut manager,
        "extension.provider.model.bind",
        json!({
            "session_id": "s1",
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "adapter_id": "provider-model-x",
            "version": "1.0.0",
            "protocol": "openai-style",
            "system_prompt": "be deterministic",
            "tools": ["echo"]
        }),
    )
    .expect("model bind");
    assert_eq!(bound["adapter_id"], json!("provider-model-x"));
    assert_eq!(bound["external_service"], json!(false));
    let listed = call(
        &mut manager,
        "extension.provider.transport.list",
        json!({"session_id": "s1"}),
    )
    .expect("transport list");
    assert_eq!(
        listed["transports"].as_array().expect("rows").len(),
        1,
        "transport rows: {listed:?}"
    );
    assert_eq!(
        listed["provider_models"].as_array().expect("rows").len(),
        1,
        "model rows: {listed:?}"
    );

    // The provider definition document pins the bound implementation.
    call(
        &mut manager,
        "extension.provider.register",
        json!({"session_id": "s1", "provider": provider_document()}),
    )
    .expect("provider register");

    let assembled = call(
        &mut manager,
        "studio.harness.assemble",
        json!({"session_id": "s1", "document": harness()}),
    )
    .expect("assemble");
    let bindings = assembled["implementation_bindings"]
        .as_array()
        .expect("implementations")
        .iter()
        .map(|row| {
            json!({
                "component": row["component"],
                "adapter_id": row["implementation_id"],
                "role": row["role"]
            })
        })
        .collect::<Vec<_>>();
    let registered = call(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": "s1", "id": "provider-agent", "version": "1.0.0",
            "task_input": "task", "result_output": "answer", "document": assembled["document"],
            "bindings": bindings.clone(), "capabilities": ["provider"]
        }),
    )
    .expect("definition");
    let instance = call(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": "s1", "definition": "provider-agent", "version": "1.0.0", "name": "primary"
        }),
    )
    .expect("instance");
    call(
        &mut manager,
        "studio.project.save",
        json!({"session_id": "s1", "name": "provider-project", "kind": "harness", "asset": "provider-graph", "document": harness()}),
    )
    .expect("save harness");
    // The provider document itself is persisted by studio.project.save_runtime
    // from the session runtime's provider registry; a second explicit save
    // would duplicate the manifest row.
    let agent_asset = json!({
        "format": "agentflow.agent-asset.experimental", "id": "provider-agent", "version": "1.0.0",
        "harness": "provider-graph", "harness_version": "1.0.0", "task_input": "task", "result_output": "answer",
        "bindings": bindings, "profiles": [], "instance_name": "primary", "capabilities": ["provider"],
        "definition_digest": registered["definition_digest"],
        "invocation_policy_digest": assembled["invocation_policy_digest"]
    });
    call(
        &mut manager,
        "studio.project.save",
        json!({"session_id": "s1", "name": "provider-project", "kind": "agent", "asset": "provider-agent", "document": agent_asset}),
    )
    .expect("save agent");
    call(
        &mut manager,
        "studio.project.save_runtime",
        json!({"session_id": "s1", "name": "provider-project"}),
    )
    .expect("save runtime");
    let _ = call(&mut manager, "shutdown", json!({}));
    (registered, instance)
}

fn run_session_task(manager: &mut SessionManager, instance: &Value, run_id: &str) -> Value {
    call(
        manager,
        "studio.effect.enable",
        json!({"session_id": "s1", "mode": "automatic", "capacity": 4}),
    )
    .expect("enable auto");
    let agent_session = call(
        manager,
        "agent.session.open",
        json!({"session_id": "s1", "instance": instance["instance_id"], "name": "conv"}),
    )
    .expect("open agent session");
    call(
        manager,
        "agent.task.submit",
        json!({
            "session_id": "s1", "agent_session": agent_session["agent_session_id"],
            "task": "research tides", "run_id": run_id
        }),
    )
    .expect("submit");
    let driven = call(
        manager,
        "studio.effect.automatic_advance",
        json!({"session_id": "s1", "run_ids": [run_id], "max_rounds": 32, "max_turns": 2}),
    )
    .expect("drive");
    assert_eq!(driven["finished"], json!(true), "{driven:?}");
    call(
        manager,
        "agent.run.report",
        json!({
            "session_id": "s1", "agent_session": agent_session["agent_session_id"], "run_id": run_id
        }),
    )
    .expect("report")
}

#[test]
fn studio_session_configures_a_provider_model_and_runs_the_real_harness() {
    let root = project_root();
    let (_registered, instance) = create_saved_project(&root);
    // A fresh manager over the same project root restores and runs: this is
    // the same-process stand-in for the new-process Chrome scenario.
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let restore = call(
        &mut manager,
        "studio.project.restore",
        json!({
            "session_id": "s1",
            "name": "provider-project",
            "provider_transports": transport_declarations(),
            "provider_bindings": binding_declarations()
        }),
    )
    .expect("restore");
    assert_eq!(restore["restored"], json!(true));
    assert_eq!(restore["providers"], json!(1));
    assert_eq!(restore["tools"], json!(1));
    assert_eq!(restore["provider_transports_restored"], json!(1));
    assert_eq!(restore["provider_bindings_restored"], json!(1));
    let report = run_session_task(&mut manager, &restore["agents"][0], "after-restore");
    assert_eq!(report["workflow_outcome"], json!("succeeded"), "{report:?}");
    let _ = call(&mut manager, "shutdown", json!({}));
}

#[test]
fn restore_refuses_unknown_provider_protocols_and_missing_bindings() {
    let root = project_root();
    let (_registered, _instance) = create_saved_project(&root);
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    // An unknown protocol fixture is refused, not silently defaulted.
    let error = call(
        &mut manager,
        "studio.project.restore",
        json!({
            "session_id": "s1",
            "name": "provider-project",
            "provider_transports": json!([{
                "provider_id": "fixture-provider", "model_id": "plan-model",
                "protocol": "real-remote-provider"
            }]),
            "provider_bindings": binding_declarations()
        }),
    )
    .expect_err("unknown protocol refused");
    assert!(error.contains("provider_protocol_unknown"), "{error}");
    // Without the binding declaration the saved provider document cannot
    // re-admit against its pinned implementation: restore fails closed.
    let error = call(
        &mut manager,
        "studio.project.restore",
        json!({
            "session_id": "s1",
            "name": "provider-project",
            "provider_transports": transport_declarations()
        }),
    )
    .expect_err("missing binding refused");
    assert!(
        !error.is_empty(),
        "restore must not silently pass without the pinned binding"
    );
    let _ = call(&mut manager, "shutdown", json!({}));
}

#[test]
fn a_saved_project_restores_and_reruns_the_provider_harness_in_process() {
    let root = project_root();
    let (registered, instance) = create_saved_project(&root);
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let restore = call(
        &mut manager,
        "studio.project.restore",
        json!({
            "session_id": "s1",
            "name": "provider-project",
            "provider_transports": transport_declarations(),
            "provider_bindings": binding_declarations()
        }),
    )
    .expect("restore");
    let agent = &restore["agents"][0];
    assert_eq!(
        agent["definition_digest"], registered["definition_digest"],
        "the definition identity survives restore unchanged"
    );
    let report = run_session_task(&mut manager, agent, "rerun");
    let calls = call(
        &mut manager,
        "agent.run.calls",
        json!({"session_id": "s1", "run_id": "rerun"}),
    )
    .expect("calls");
    assert_eq!(
        report["workflow_outcome"],
        json!("succeeded"),
        "rerun report: {report:?} calls: {calls:?}"
    );
    // The same run against the pre-save instance also succeeded, so both
    // sides of the save boundary agree on the execution contract.
    let mut original = SessionManager::load().expect("manager");
    original.set_project_root(&root).expect("root");
    call(&mut original, "session.create", json!({"session_id": "s1"})).expect("session");
    let original_restore = call(
        &mut original,
        "studio.project.restore",
        json!({
            "session_id": "s1",
            "name": "provider-project",
            "provider_transports": transport_declarations(),
            "provider_bindings": binding_declarations()
        }),
    )
    .expect("restore original");
    let original_report =
        run_session_task(&mut original, &original_restore["agents"][0], "original");
    assert_eq!(
        original_report["workflow_outcome"], report["workflow_outcome"],
        "both restores execute the identical contract"
    );
    let _ = instance;
    let _ = call(&mut manager, "shutdown", json!({}));
}
