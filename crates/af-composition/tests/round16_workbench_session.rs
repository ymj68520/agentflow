//! Round16 Session-envelope coverage for the Studio Interaction buttons.

use af_composition::user_harness::assemble_user_harness;
use af_composition::{SessionManager, WorkflowDocument};
use serde_json::{Value, json};

fn call(manager: &mut SessionManager, op: &str, params: Value) -> Value {
    manager.dispatch(&json!({"request_id": format!("r16-{op}"), "op": op, "params": params}))
}

fn dispatch(manager: &mut SessionManager, op: &str, params: Value) -> Value {
    let response = call(manager, op, params);
    assert_eq!(response["ok"].as_bool(), Some(true), "{op}: {response}");
    response["data"].clone()
}

fn interaction_document() -> Value {
    let harness = json!({
        "format": "agentflow.user-harness.experimental", "id": "session-interaction", "version": "1.0.0", "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "ask", "kind": "context", "component": "interaction-request", "behavior": "interaction_request",
             "prefix": "kind=approval_request;input=decision", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["ask"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "ask", "to_port": "in"}]
    });
    let assembly = assemble_user_harness(&harness.to_string()).expect("assemble");
    let document =
        WorkflowDocument::parse(&assembly.assembly.to_workflow_json()).expect("document");
    serde_json::from_str(&document.export()).expect("JSON")
}

#[test]
fn interaction_session_ops_register_approve_consume_and_refuse_duplicate() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "workbench"}),
    );
    dispatch(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": "workbench", "id": "interaction-agent", "version": "1.0.0",
            "task_input": "task", "result_output": "answer", "document": interaction_document(),
            "bindings": [], "capabilities": []
        }),
    );
    let instance = dispatch(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": "workbench", "definition": "interaction-agent", "version": "1.0.0", "name": "primary"
        }),
    );
    let opened = dispatch(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": "workbench", "instance": instance["instance_id"], "name": "conversation"
        }),
    );
    let agent_session = opened["agent_session_id"]
        .as_str()
        .expect("agent session")
        .to_owned();
    let run = dispatch(
        &mut manager,
        "agent.task.run",
        json!({
            "session_id": "workbench", "agent_session": agent_session, "task": "Approve?", "max_turns": 8
        }),
    );
    let run_id = run["run_id"].as_str().expect("run id").to_owned();
    assert_eq!(run["terminal"].as_str(), Some("succeeded"));
    let report = dispatch(
        &mut manager,
        "agent.run.report",
        json!({"session_id": "workbench", "run_id": run_id}),
    );
    let invocation = report["invocation_rows"]
        .as_array()
        .expect("invocation rows")
        .iter()
        .find(|row| row["node_id"] == "ask")
        .expect("ask")
        .clone();
    let occurrence = invocation["occurrence"]
        .as_str()
        .expect("occurrence")
        .to_owned();

    let request = dispatch(
        &mut manager,
        "interaction.register",
        json!({
            "session_id": "workbench", "agent_session_id": agent_session, "run_id": run_id,
            "node_id": "ask", "occurrence": occurrence
        }),
    );
    let interaction_id = request["interaction_id"]
        .as_str()
        .expect("interaction id")
        .to_owned();
    assert_eq!(request["state"].as_str(), Some("pending"));
    let wrong_type = call(
        &mut manager,
        "interaction.resolve",
        json!({
            "session_id": "workbench", "agent_session_id": agent_session, "interaction_id": interaction_id,
            "input": {"type": "bool", "value": true}
        }),
    );
    assert_eq!(wrong_type["ok"].as_bool(), Some(false));
    assert_eq!(
        wrong_type["error"]["code"].as_str(),
        Some("interaction_type_rejected")
    );

    let resolved = dispatch(
        &mut manager,
        "interaction.resolve",
        json!({
            "session_id": "workbench", "agent_session_id": agent_session, "interaction_id": interaction_id,
            "input": {"type": "decision", "value": "approve"}
        }),
    );
    assert_eq!(resolved["approved"].as_bool(), Some(true));
    let consumed = dispatch(
        &mut manager,
        "interaction.consume",
        json!({
            "session_id": "workbench", "agent_session_id": agent_session, "interaction_id": interaction_id,
            "transcript_window": 4, "new_run_id": "session-interaction-followup"
        }),
    );
    assert_eq!(
        consumed["run_id"].as_str(),
        Some("session-interaction-followup")
    );
    assert_eq!(consumed["continuation"].as_str(), Some("new_run_snapshot"));
    assert_eq!(
        consumed["snapshot"]["prior_run_id"].as_str(),
        Some(run_id.as_str())
    );
    assert!(consumed["snapshot"]["snapshot_digest"].is_string());
    let duplicate = call(
        &mut manager,
        "interaction.consume",
        json!({
            "session_id": "workbench", "agent_session_id": agent_session, "interaction_id": interaction_id,
            "transcript_window": 4, "new_run_id": "session-interaction-duplicate"
        }),
    );
    assert_eq!(duplicate["ok"].as_bool(), Some(false));
    assert_eq!(
        duplicate["error"]["code"].as_str(),
        Some("interaction_request_closed")
    );
}
