//! Headless workbench backend test: drives the user-defined agent lifecycle
//! entirely through the SessionManager JSON envelope path that the stdio binary
//! and the loopback bridge expose, so the editor never bypasses the compiler,
//! admission or authority plane.

use af_composition::harness_template::react;
use af_composition::{HarnessConfig, SessionManager, WorkflowDocument};
use serde_json::{Value, json};

#[allow(clippy::needless_pass_by_value)]
fn dispatch(manager: &mut SessionManager, op: &str, params: Value) -> Value {
    let response = manager.dispatch(&json!({
        "request_id": format!("req-{op}"),
        "op": op,
        "params": params,
    }));
    assert!(
        response["ok"].as_bool().unwrap_or(false),
        "op {op} failed: {response}"
    );
    response["data"].clone()
}

fn react_document() -> Value {
    let assembly = react(&HarnessConfig::bounded("session-react", 2)).expect("harness");
    let document = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document");
    serde_json::from_str(&document.export()).expect("document json")
}

#[test]
fn full_agent_lifecycle_through_session_envelopes() {
    let mut manager = SessionManager::load().expect("manager");
    let created = dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "workbench"}),
    );
    let protocol_session = created["session_id"].as_str().unwrap().to_owned();
    let base = json!({"session_id": protocol_session});

    // 1. Bootstrap the deterministic built-in adapters.
    let boot = dispatch(&mut manager, "agent.registry.bootstrap", base.clone());
    assert!(boot["adapter_digest"].is_string());
    assert!(boot["model_adapters"].as_u64().unwrap() >= 2);

    // 2. Register an agent definition bound to a react harness.
    let document = react_document();
    let registered = dispatch(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": protocol_session,
            "id": "workbench-agent",
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": document,
            "bindings": [
                {"component": "h-model", "adapter_id": "react-model", "role": "agent"},
                {"component": "h-tool", "adapter_id": "search", "role": "tool"}
            ],
            "capabilities": ["research"]
        }),
    );
    assert!(registered["definition_digest"].is_string());

    // 3. Instantiate and open an agent session.
    let instance = dispatch(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": protocol_session,
            "definition": "workbench-agent",
            "version": "1.0.0",
            "name": "primary"
        }),
    );
    let instance_id = instance["instance_id"].as_str().unwrap().to_owned();

    let opened = dispatch(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": protocol_session,
            "instance": instance_id,
            "name": "conversation"
        }),
    );
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();

    // 4. Run a task to a terminal outcome in one envelope round trip.
    let run = dispatch(
        &mut manager,
        "agent.task.run",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "task": "research tides",
            "max_turns": 8
        }),
    );
    assert_eq!(run["terminal"].as_str(), Some("succeeded"));
    let run_id = run["run_id"].as_str().unwrap().to_owned();

    // 5. The conversation now carries the explicit input and a model fact.
    let conversation = dispatch(
        &mut manager,
        "agent.conversation",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session
        }),
    );
    let messages = conversation["messages"].as_array().expect("messages");
    assert!(
        messages
            .iter()
            .any(|message| message["role"] == "user" && message["content"] == "research tides")
    );
    assert!(messages.iter().any(|message| message["role"] == "model"));

    // 6. The same run is queryable through the agent run evidence envelope.
    let report = dispatch(
        &mut manager,
        "agent.run.report",
        json!({"session_id": protocol_session, "run_id": run_id}),
    );
    assert_eq!(report["workflow_outcome"].as_str(), Some("succeeded"));
    assert_eq!(report["recovery_matches"].as_bool(), Some(true));
    assert_eq!(
        report["tail_scope"].as_str(),
        Some("in_process_store_model")
    );

    // 7. Its journal is observable over the same envelope for the timeline.
    let journal = dispatch(
        &mut manager,
        "agent.run.journal",
        json!({"session_id": protocol_session, "run_id": run_id}),
    );
    assert!(journal["events"].as_array().unwrap().len() > 1);

    // 8. A second task in the same session is an independent run.
    let second = dispatch(
        &mut manager,
        "agent.task.run",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "task": "research currents",
            "max_turns": 8
        }),
    );
    assert_ne!(second["run_id"].as_str().unwrap(), run_id);

    manager.shutdown();
    assert!(manager.is_closed());
}

#[test]
fn agent_cancel_and_unknown_op_fail_closed() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "cancel-session"}),
    );
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "cancel-session"}),
    );
    dispatch(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": "cancel-session",
            "id": "cancel-agent",
            "version": "1.0.0",
            "document": react_document(),
            "bindings": [
                {"component": "h-model", "adapter_id": "react-model", "role": "agent"},
                {"component": "h-tool", "adapter_id": "search", "role": "tool"}
            ]
        }),
    );
    let instance = dispatch(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": "cancel-session",
            "definition": "cancel-agent",
            "version": "1.0.0",
            "name": "c"
        }),
    );
    let agent_session = dispatch(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": "cancel-session",
            "instance": instance["instance_id"].as_str().unwrap(),
            "name": "s"
        }),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let submitted = dispatch(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": "cancel-session",
            "agent_session": agent_session,
            "task": "research tides"
        }),
    );
    let run_id = submitted["run_id"].as_str().unwrap().to_owned();
    let cancelled = dispatch(
        &mut manager,
        "agent.task.cancel",
        json!({
            "session_id": "cancel-session",
            "agent_session": agent_session,
            "run_id": run_id
        }),
    );
    assert_eq!(cancelled["terminal"].as_str(), Some("cancelled"));

    // An unknown op is rejected rather than silently accepted.
    let response = manager.dispatch(&json!({
        "request_id": "bad",
        "op": "agent.frobnicate",
        "params": {"session_id": "cancel-session"}
    }));
    assert_eq!(response["ok"].as_bool(), Some(false));
    assert_eq!(response["error"]["code"].as_str(), Some("unknown_op"));
}

#[test]
fn wait_reason_and_session_wait_state_expose_the_full_vocabulary() {
    let mut manager = SessionManager::load().expect("manager");
    let created = dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "wait-vocab"}),
    );
    let protocol_session = created["session_id"].as_str().unwrap().to_owned();
    let base = json!({"session_id": protocol_session});
    dispatch(&mut manager, "agent.registry.bootstrap", base.clone());
    let document = react_document();
    dispatch(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": protocol_session,
            "id": "vocab-agent",
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": document,
            "bindings": [
                {"component": "h-model", "adapter_id": "react-model", "role": "agent"},
                {"component": "h-tool", "adapter_id": "search", "role": "tool"}
            ],
            "capabilities": ["research"]
        }),
    );
    let instance = dispatch(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": protocol_session,
            "definition": "vocab-agent",
            "version": "1.0.0",
            "name": "primary"
        }),
    );
    let instance_id = instance["instance_id"].as_str().unwrap().to_owned();
    let opened = dispatch(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": protocol_session,
            "instance": instance_id,
            "name": "conversation"
        }),
    );
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();

    // A freshly submitted run is advancing; it is never reported as an
    // input wait, and the unsupported distinctions carry explicit markers.
    let submitted = dispatch(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "task": "research tides",
            "run_id": "vocab-run"
        }),
    );
    let run_id = submitted["run_id"].as_str().unwrap().to_owned();
    let reason = dispatch(
        &mut manager,
        "agent.task.wait_reason",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "run_id": run_id
        }),
    );
    assert_eq!(reason["wait_reason"].as_str(), Some("advancing"));
    assert_eq!(
        reason["vocabulary"]["WAITING_FOR_INPUT"].as_str(),
        Some("BLOCKED_USE_FOLLOWUP_RUN")
    );
    assert_eq!(
        reason["vocabulary"]["PAUSED"].as_str(),
        Some("UNSUPPORTED_USE_COOPERATIVE_CANCEL")
    );
    assert_eq!(
        reason["vocabulary"]["WAITING_FOR_RESULT"].as_str(),
        Some("scheduler_scheduled_state_waiting")
    );

    let state = dispatch(
        &mut manager,
        "agent.session.wait_state",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session
        }),
    );
    assert_eq!(state["wait_state"].as_str(), Some("task_advancing"));
    assert_eq!(state["run_id"].as_str(), Some(run_id.as_str()));

    // Cancellation is the honest terminal of a running task.
    dispatch(
        &mut manager,
        "agent.task.cancel",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "run_id": run_id
        }),
    );
    let after_cancel = dispatch(
        &mut manager,
        "agent.task.wait_reason",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "run_id": run_id
        }),
    );
    assert_eq!(after_cancel["wait_reason"].as_str(), Some("terminal"));
    assert_eq!(after_cancel["terminal_outcome"].as_str(), Some("cancelled"));
    let terminal_state = dispatch(
        &mut manager,
        "agent.session.wait_state",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session
        }),
    );
    assert_eq!(
        terminal_state["wait_state"].as_str(),
        Some("all_tasks_terminal")
    );

    // A foreign run id is rejected rather than answered with a fake reason.
    let response = manager.dispatch(&json!({
        "request_id": "req-foreign",
        "op": "agent.task.wait_reason",
        "params": {
            "session_id": protocol_session,
            "agent_session": agent_session,
            "run_id": "not-my-run"
        }
    }));
    assert_eq!(response["ok"].as_bool(), Some(false));
    assert_eq!(
        response["error"]["code"].as_str(),
        Some("agent_task_unknown")
    );
}

#[test]
fn task_observation_joins_repository_facts_with_session_ownership() {
    let mut manager = SessionManager::load().expect("manager");
    let created = dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "observe-session"}),
    );
    let protocol_session = created["session_id"].as_str().unwrap().to_owned();
    let base = json!({"session_id": protocol_session});
    dispatch(&mut manager, "agent.registry.bootstrap", base.clone());
    dispatch(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": protocol_session,
            "id": "observe-agent",
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": react_document(),
            "bindings": [
                {"component": "h-model", "adapter_id": "react-model", "role": "agent"},
                {"component": "h-tool", "adapter_id": "search", "role": "tool"}
            ]
        }),
    );
    let instance = dispatch(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": protocol_session,
            "definition": "observe-agent",
            "version": "1.0.0",
            "name": "primary"
        }),
    );
    let instance_id = instance["instance_id"].as_str().unwrap().to_owned();
    let agent_session = dispatch(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": protocol_session,
            "instance": instance_id,
            "name": "conversation"
        }),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let submitted = dispatch(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "task": "research tides",
            "run_id": "observe-run"
        }),
    );
    let run_id = submitted["run_id"].as_str().unwrap().to_owned();

    // A live non-terminal task projects the running token with its full
    // seven-state support matrix and session ownership binding.
    let observation = dispatch(
        &mut manager,
        "agent.task.observation",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "run_id": run_id
        }),
    );
    assert_eq!(observation["run_id"].as_str(), Some(run_id.as_str()));
    assert_eq!(observation["lifecycle"].as_str(), Some("running"));
    assert_eq!(
        observation["agent_session_id"].as_str(),
        Some(agent_session.as_str())
    );
    assert_eq!(
        observation["instance_id"].as_str(),
        Some(instance_id.as_str())
    );
    assert!(observation["vocabulary"]["budget_blocked"].is_string());
    assert_eq!(
        observation["vocabulary"]["waiting_for_input"].as_str(),
        Some("BLOCKED_USE_FOLLOWUP_RUN")
    );

    // Cancellation moves the same row to the fact-derived cancelled token.
    dispatch(
        &mut manager,
        "agent.task.cancel",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "run_id": run_id
        }),
    );
    let after_cancel = dispatch(
        &mut manager,
        "agent.task.observation",
        json!({
            "session_id": protocol_session,
            "agent_session": agent_session,
            "run_id": run_id
        }),
    );
    assert_eq!(after_cancel["lifecycle"].as_str(), Some("cancelled"));
    assert_eq!(
        after_cancel["cancel"]["terminal_cancelled"].as_bool(),
        Some(true)
    );

    // A run the agent session does not own fails closed.
    let response = manager.dispatch(&json!({
        "request_id": "req-foreign-obs",
        "op": "agent.task.observation",
        "params": {
            "session_id": protocol_session,
            "agent_session": agent_session,
            "run_id": "not-my-run"
        }
    }));
    assert_eq!(response["ok"].as_bool(), Some(false));
    assert_eq!(
        response["error"]["code"].as_str(),
        Some("agent_task_unknown")
    );

    manager.shutdown();
}
