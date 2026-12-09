//! Round 11 §9 reusable collaboration assets: immutable definition vs run
//! parameters, independent instances from one definition, and honest
//! rejection of run-parameter budget overruns. Driven through the same
//! SessionManager dispatch the workbench and bridge use.

use af_composition::harness_template::{HarnessConfig, react};
use af_composition::{SessionManager, WorkflowDocument};
use serde_json::{Value, json};

fn dispatch(manager: &mut SessionManager, op: &str, params: &Value) -> Value {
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

fn dispatch_err(manager: &mut SessionManager, op: &str, params: &Value) -> String {
    let response = manager.dispatch(&json!({
        "request_id": format!("req-{op}"),
        "op": op,
        "params": params,
    }));
    assert_eq!(
        response["ok"].as_bool(),
        Some(false),
        "expected error: {response}"
    );
    response["error"]["code"].as_str().unwrap().to_owned()
}

fn react_document() -> Value {
    let assembly = react(&HarnessConfig::bounded("run-assets-react", 2)).expect("harness");
    let document = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document");
    serde_json::from_str(&document.export()).expect("document json")
}

fn handoff_document(entry: &str, budget: &Value) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "assets-team",
        "version": "1.0.0",
        "entry_task": entry,
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": entry, "max_turns": 8}
        ],
        "edges": [],
        "budget": budget
    })
}

fn baseline_budget() -> Value {
    json!({"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
          "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64})
}

fn manager_with_agent() -> SessionManager {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        &json!({"session_id": "assets"}),
    );
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        &json!({"session_id": "assets"}),
    );
    dispatch(
        &mut manager,
        "agent.definition.register",
        &json!({
            "session_id": "assets",
            "id": "writer",
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": react_document(),
            "bindings": [
                {"component": "h-model", "adapter_id": "react-model", "role": "agent"},
                {"component": "h-tool", "adapter_id": "search", "role": "tool"}
            ],
            "capabilities": []
        }),
    );
    dispatch(
        &mut manager,
        "agent.instantiate",
        &json!({"session_id": "assets", "definition": "writer",
               "version": "1.0.0", "name": "writer-inst"}),
    );
    manager
}

#[test]
fn one_definition_creates_independent_runs_with_distinct_params() {
    let mut manager = manager_with_agent();

    // Two supervised runs from the same definition but different run
    // parameters: entry input and a tightened budget.
    let doc_a = handoff_document("research tides", &baseline_budget());
    let prepared_a = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.prepare",
        &json!({
            "session_id": "assets",
            "instance_id": "run-a",
            "execution_id": "exec-a",
            "document": doc_a,
            "entry_input": "custom entry for run A",
            "budget": {"model_calls": 8, "tool_calls": 8, "max_turns_per_run": 4},
        }),
    );
    assert_eq!(prepared_a["phase"].as_str(), Some("prepared"));
    // The run parameter overrode the immutable document's entry task.
    assert!(prepared_a["document_digest"].as_str().is_some());

    let doc_b = handoff_document("research tides", &baseline_budget());
    let prepared_b = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.prepare",
        &json!({
            "session_id": "assets",
            "instance_id": "run-b",
            "execution_id": "exec-b",
            "document": doc_b,
            "entry_input": "custom entry for run B",
        }),
    );
    // Different entry inputs pin different document digests, so the two
    // instances are independently admitted even though they share a
    // definition.
    assert_ne!(
        prepared_a["document_digest"], prepared_b["document_digest"],
        "run parameters must participate in the digest binding"
    );

    let list = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.list",
        &json!({"session_id": "assets"}),
    );
    assert_eq!(list["instances"].as_array().expect("rows").len(), 2);

    // The tightened run-A budget is visible in its own ledger only.
    let snapshot_a = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.snapshot",
        &json!({"session_id": "assets", "instance_id": "run-a"}),
    );
    assert_eq!(snapshot_a["ledger"]["model_calls_cap"].as_u64(), Some(8));
    let snapshot_b = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.snapshot",
        &json!({"session_id": "assets", "instance_id": "run-b"}),
    );
    assert_eq!(snapshot_b["ledger"]["model_calls_cap"].as_u64(), Some(64));
}

#[test]
fn existing_instances_are_unaffected_when_the_definition_is_reused() {
    let mut manager = manager_with_agent();
    let doc = handoff_document("first input", &baseline_budget());
    let first = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.prepare",
        &json!({
            "session_id": "assets",
            "instance_id": "stable-run",
            "execution_id": "stable-exec",
            "document": doc,
        }),
    );
    let first_digest = first["document_digest"].as_str().unwrap().to_owned();

    // A second, different document reuse does not touch the first instance:
    // the instance owns a private clone bound at prepare time.
    let other_doc = handoff_document("completely different input", &baseline_budget());
    dispatch(
        &mut manager,
        "agent.orchestration.supervisor.prepare",
        &json!({
            "session_id": "assets",
            "instance_id": "other-run",
            "execution_id": "other-exec",
            "document": other_doc,
        }),
    );
    let inspect_first = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.snapshot",
        &json!({"session_id": "assets", "instance_id": "stable-run"}),
    );
    assert_eq!(
        inspect_first["document_digest"].as_str(),
        Some(first_digest.as_str())
    );
    assert_eq!(inspect_first["phase"].as_str(), Some("prepared"));
}

#[test]
fn run_budget_override_may_only_tighten_the_definition() {
    let mut manager = manager_with_agent();
    let doc = handoff_document("research tides", &baseline_budget());

    // Raising a cap above the definition is rejected, never silently admitted.
    let code = dispatch_err(
        &mut manager,
        "agent.orchestration.supervisor.prepare",
        &json!({
            "session_id": "assets",
            "instance_id": "greedy-run",
            "execution_id": "greedy-exec",
            "document": doc,
            "budget": {"model_calls": 512},
        }),
    );
    assert_eq!(code, "orchestration_budget_override_rejected");

    // Tightening succeeds and binds the smaller envelope.
    let prepared = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.prepare",
        &json!({
            "session_id": "assets",
            "instance_id": "tight-run",
            "execution_id": "tight-exec",
            "document": handoff_document("research tides", &baseline_budget()),
            "budget": {"tool_calls": 4},
        }),
    );
    assert_eq!(prepared["ledger"]["tool_calls_cap"].as_u64(), Some(4));
}

#[test]
fn completed_instance_history_is_retained_read_only() {
    let mut manager = manager_with_agent();
    dispatch(
        &mut manager,
        "agent.orchestration.supervisor.prepare",
        &json!({
            "session_id": "assets",
            "instance_id": "history-run",
            "execution_id": "history-exec",
            "document": handoff_document("research tides", &baseline_budget()),
        }),
    );
    dispatch(
        &mut manager,
        "agent.orchestration.supervisor.start",
        &json!({"session_id": "assets", "instance_id": "history-run"}),
    );
    let mut guard = 0;
    loop {
        let round = dispatch(
            &mut manager,
            "agent.orchestration.supervisor.run_round",
            &json!({"session_id": "assets", "max_total_actions": 8}),
        );
        let listed = round["instances"]
            .as_array()
            .expect("instances")
            .iter()
            .find(|row| row["instance_id"] == "history-run")
            .expect("row");
        if listed["phase"].as_str() == Some("succeeded") {
            break;
        }
        guard += 1;
        assert!(guard < 50, "supervised run did not converge");
    }
    dispatch(
        &mut manager,
        "agent.orchestration.supervisor.close",
        &json!({"session_id": "assets", "instance_id": "history-run"}),
    );
    let history = dispatch(
        &mut manager,
        "agent.orchestration.supervisor.history",
        &json!({"session_id": "assets"}),
    );
    let rows = history["history"].as_array().expect("history rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["instance_id"].as_str(), Some("history-run"));
    assert_eq!(rows[0]["terminal"].as_str(), Some("succeeded"));
}
