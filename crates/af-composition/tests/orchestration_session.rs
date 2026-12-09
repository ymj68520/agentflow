//! Session-envelope coverage for the declarative orchestration, same-run
//! resume, follow-up snapshots and the unified management view. Every request
//! travels through the same SessionManager dispatch used by the stdio binary
//! and the loopback bridge, so no test bypasses compiler, admission or reducer.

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

#[allow(clippy::needless_pass_by_value)]
fn dispatch_err(manager: &mut SessionManager, op: &str, params: Value) -> String {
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
    let assembly = react(&HarnessConfig::bounded("orch-session-react", 2)).expect("harness");
    let document = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document");
    serde_json::from_str(&document.export()).expect("document json")
}

fn register_agent(manager: &mut SessionManager, session: &str, id: &str, instance: &str) -> String {
    dispatch(
        manager,
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": id,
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
    let created = dispatch(
        manager,
        "agent.instantiate",
        json!({
            "session_id": session,
            "definition": id,
            "version": "1.0.0",
            "name": instance
        }),
    );
    created["instance_id"].as_str().unwrap().to_owned()
}

fn two_agent_document() -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "team-session",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []},
            {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides", "max_turns": 8},
            {"id": "t2", "kind": "task", "agent": "researcher", "input": {"from": "t1", "port": "result"}, "max_turns": 8},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    })
}

#[test]
fn orchestration_validates_binds_and_executes_over_session_envelopes() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "orch"}),
    );
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "orch"}),
    );
    register_agent(&mut manager, "orch", "writer", "writer-inst");
    register_agent(&mut manager, "orch", "researcher", "researcher-inst");

    // validate → bind → execute, each a distinct envelope.
    let validated = dispatch(
        &mut manager,
        "agent.orchestration.validate",
        json!({"session_id": "orch", "document": two_agent_document()}),
    );
    assert!(validated["document_digest"].is_string());
    assert_eq!(validated["steps"].as_u64(), Some(3));

    let bound = dispatch(
        &mut manager,
        "agent.orchestration.bind",
        json!({"session_id": "orch", "document": two_agent_document()}),
    );
    assert!(bound["binding_digest"].is_string());
    assert_eq!(bound["agents"].as_array().unwrap().len(), 2);

    let report = dispatch(
        &mut manager,
        "agent.orchestration.execute",
        json!({
            "session_id": "orch",
            "execution_id": "headless-exec-1",
            "document": two_agent_document()
        }),
    );
    assert_eq!(report["terminal"].as_str(), Some("succeeded"));
    assert_eq!(report["ledger"]["delegations_used"].as_u64(), Some(2));
    // The two task steps ran distinct admitted runs.
    let task_runs: Vec<&Value> = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["kind"] == "task")
        .collect();
    assert_eq!(task_runs.len(), 2);
    assert_ne!(task_runs[0]["run_ids"][0], task_runs[1]["run_ids"][0]);
}

#[test]
fn orchestration_validation_and_budget_refusals_fail_closed() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(&mut manager, "session.create", json!({"session_id": "neg"}));
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "neg"}),
    );
    register_agent(&mut manager, "neg", "writer", "writer-inst");
    register_agent(&mut manager, "neg", "researcher", "researcher-inst");

    // A recursive document is rejected at validate.
    let cyclic = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "cyc",
        "version": "1.0.0",
        "entry_task": "x",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []},
            {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "x"},
            {"id": "t2", "kind": "task", "agent": "researcher", "input": "x"},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "string"},
            {"from_step": "t2", "from_port": "result", "to_step": "t1", "to_port": "task",
             "output_type": "string", "input_type": "string"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    let code = dispatch_err(
        &mut manager,
        "agent.orchestration.validate",
        json!({"session_id": "neg", "document": cyclic}),
    );
    assert_eq!(code, "orchestration_recursive");

    // A one-delegation budget refuses the second hop before it starts.
    let tight = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "team-tight",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []},
            {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides", "max_turns": 8},
            {"id": "t2", "kind": "task", "agent": "researcher", "input": {"from": "t1", "port": "result"}, "max_turns": 8},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 1, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    let code = dispatch_err(
        &mut manager,
        "agent.orchestration.execute",
        json!({
            "session_id": "neg",
            "execution_id": "tight-exec",
            "document": tight
        }),
    );
    assert_eq!(code, "orchestration_budget_exhausted");
}

#[test]
fn resume_keeps_one_run_while_followup_creates_a_snapshot_bound_run() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "cont"}),
    );
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "cont"}),
    );
    let instance_id = register_agent(&mut manager, "cont", "continuity", "primary-inst");
    let opened = dispatch(
        &mut manager,
        "agent.session.open",
        json!({"session_id": "cont", "instance": instance_id, "name": "conv"}),
    );
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();

    // Advance the SAME run without changing its admitted input. New user input
    // is not a resume operation: it must use the Followup path below.
    let submitted = dispatch(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": "cont",
            "agent_session": agent_session,
            "task": "research tides"
        }),
    );
    let run_id = submitted["run_id"].as_str().unwrap().to_owned();
    let advanced = dispatch(
        &mut manager,
        "agent.task.advance",
        json!({
            "session_id": "cont",
            "agent_session": agent_session,
            "run_id": run_id,
            "max_turns": 8
        }),
    );
    assert_eq!(advanced["run_id"].as_str(), Some(run_id.as_str()));
    let blocked = dispatch_err(
        &mut manager,
        "agent.task.resume",
        json!({
            "session_id": "cont",
            "agent_session": agent_session,
            "run_id": run_id,
            "input": "extra guidance",
            "max_turns": 8
        }),
    );
    assert_eq!(blocked, "agent_task_not_resumable");

    // Drive to terminal, then start a follow-up which must be a NEW run with a
    // digest-bound input snapshot.
    let mut guard = 0;
    loop {
        let view = dispatch(
            &mut manager,
            "agent.task.advance",
            json!({
                "session_id": "cont",
                "agent_session": agent_session,
                "run_id": run_id,
                "max_turns": 8
            }),
        );
        if view["terminal"].is_string() || guard > 8 {
            break;
        }
        guard += 1;
    }
    let followup = dispatch(
        &mut manager,
        "agent.task.followup",
        json!({
            "session_id": "cont",
            "agent_session": agent_session,
            "task": "refine the prior answer",
            "prior_run_id": run_id,
            "transcript_window": 8
        }),
    );
    let new_run = followup["run_id"].as_str().unwrap().to_owned();
    assert_ne!(new_run, run_id);
    assert_eq!(followup["continuation"].as_str(), Some("new_run_snapshot"));
    assert!(followup["snapshot"]["snapshot_digest"].is_string());
    assert_eq!(
        followup["snapshot"]["prior_run_id"].as_str(),
        Some(run_id.as_str())
    );

    // Resuming a now-terminal run is rejected.
    let code = dispatch_err(
        &mut manager,
        "agent.task.resume",
        json!({
            "session_id": "cont",
            "agent_session": agent_session,
            "run_id": run_id,
            "input": "again"
        }),
    );
    assert_eq!(code, "agent_task_not_resumable");
}

#[test]
fn management_view_lists_instances_sessions_and_runs() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "mgmt"}),
    );
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "mgmt"}),
    );
    let instance_id = register_agent(&mut manager, "mgmt", "managed", "managed-inst");
    dispatch(
        &mut manager,
        "agent.session.open",
        json!({"session_id": "mgmt", "instance": instance_id, "name": "s1"}),
    );
    let view = dispatch(
        &mut manager,
        "agent.management.view",
        json!({"session_id": "mgmt"}),
    );
    assert_eq!(view["instances"].as_array().unwrap().len(), 1);
    assert_eq!(view["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(view["sessions"][0]["state"].as_str(), Some("open"));
    assert!(view["runs_in_repository"].as_u64().is_some());
    assert_eq!(view["runtime_closed"].as_bool(), Some(false));
}

#[test]
fn orchestration_instance_lifecycle_prepare_start_advance_inspect_cancel_close() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "inst"}),
    );
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "inst"}),
    );
    register_agent(&mut manager, "inst", "writer", "writer-inst");
    register_agent(&mut manager, "inst", "researcher", "researcher-inst");

    // prepare: no run exists yet and the instance is retained.
    let prepared = dispatch(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": "inst",
            "instance_id": "collab-1",
            "execution_id": "exec-1",
            "document": two_agent_document()
        }),
    );
    assert_eq!(prepared["phase"].as_str(), Some("prepared"));
    assert_eq!(prepared["history"].as_array().unwrap().len(), 0);

    // Duplicate instance ids are rejected.
    let code = dispatch_err(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": "inst",
            "instance_id": "collab-1",
            "execution_id": "exec-dup",
            "document": two_agent_document()
        }),
    );
    assert_eq!(code, "duplicate_orchestration_instance");

    let listed = dispatch(
        &mut manager,
        "agent.orchestration.instance.list",
        json!({"session_id": "inst"}),
    );
    assert_eq!(listed["instances"].as_array().unwrap().len(), 1);
    assert_eq!(listed["instances"][0]["phase"].as_str(), Some("prepared"));

    let started = dispatch(
        &mut manager,
        "agent.orchestration.instance.start",
        json!({"session_id": "inst", "instance_id": "collab-1"}),
    );
    assert_eq!(started["phase"].as_str(), Some("running"));

    // One action per request: the workbench drives finite HTTP requests.
    let mut saw_midstate = false;
    let mut guard = 0;
    loop {
        let view = dispatch(
            &mut manager,
            "agent.orchestration.instance.advance",
            json!({
                "session_id": "inst",
                "instance_id": "collab-1",
                "max_actions": 1
            }),
        );
        let inspect = dispatch(
            &mut manager,
            "agent.orchestration.instance.inspect",
            json!({"session_id": "inst", "instance_id": "collab-1"}),
        );
        // Inspection is a pure read: the second inspect is identical evidence.
        let inspect_again = dispatch(
            &mut manager,
            "agent.orchestration.instance.inspect",
            json!({"session_id": "inst", "instance_id": "collab-1"}),
        );
        assert_eq!(inspect, inspect_again);
        let phase = view["phase"].as_str().unwrap();
        if phase != "succeeded" && phase != "failed" && phase != "cancelled" {
            saw_midstate = true;
            assert!(inspect["history"].as_array().is_some());
        }
        if view["phase"].as_str() == Some("succeeded") {
            break;
        }
        guard += 1;
        assert!(guard < 100, "instance did not terminate");
    }
    assert!(saw_midstate, "observed a non-terminal intermediate state");

    // Advancing a terminal instance is rejected, and the ledger settled fully.
    let code = dispatch_err(
        &mut manager,
        "agent.orchestration.instance.advance",
        json!({
            "session_id": "inst",
            "instance_id": "collab-1",
            "max_actions": 1
        }),
    );
    assert_eq!(code, "orchestration_instance_terminal");
    let final_inspect = dispatch(
        &mut manager,
        "agent.orchestration.instance.inspect",
        json!({"session_id": "inst", "instance_id": "collab-1"}),
    );
    assert_eq!(final_inspect["phase"].as_str(), Some("succeeded"));
    assert_eq!(
        final_inspect["ledger"]["model_calls_reserved"].as_u64(),
        Some(0)
    );
    assert!(
        final_inspect["ledger"]["model_calls_remaining"]
            .as_u64()
            .is_some()
    );

    // An unknown instance is rejected on every instance op.
    let code = dispatch_err(
        &mut manager,
        "agent.orchestration.instance.inspect",
        json!({"session_id": "inst", "instance_id": "missing"}),
    );
    assert_eq!(code, "unknown_orchestration_instance");

    // Close releases the owned sessions.
    let closed = dispatch(
        &mut manager,
        "agent.orchestration.instance.close",
        json!({"session_id": "inst", "instance_id": "collab-1"}),
    );
    assert_eq!(closed["closed"].as_bool(), Some(true));
}

#[test]
fn orchestration_instance_cancel_drains_through_bounded_advances() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "cancel"}),
    );
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "cancel"}),
    );
    register_agent(&mut manager, "cancel", "writer", "writer-inst");
    register_agent(&mut manager, "cancel", "researcher", "researcher-inst");

    dispatch(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": "cancel",
            "instance_id": "collab-c",
            "execution_id": "exec-c",
            "document": two_agent_document()
        }),
    );
    dispatch(
        &mut manager,
        "agent.orchestration.instance.start",
        json!({"session_id": "cancel", "instance_id": "collab-c"}),
    );
    dispatch(
        &mut manager,
        "agent.orchestration.instance.advance",
        json!({
            "session_id": "cancel",
            "instance_id": "collab-c",
            "max_actions": 1
        }),
    );
    let cancelled = dispatch(
        &mut manager,
        "agent.orchestration.instance.cancel",
        json!({"session_id": "cancel", "instance_id": "collab-c"}),
    );
    assert_eq!(cancelled["cancel_requested"].as_bool(), Some(true));

    let mut guard = 0;
    loop {
        let view = dispatch(
            &mut manager,
            "agent.orchestration.instance.advance",
            json!({
                "session_id": "cancel",
                "instance_id": "collab-c",
                "max_actions": 4
            }),
        );
        if view["phase"].as_str() == Some("cancelled") {
            break;
        }
        guard += 1;
        assert!(guard < 50, "cancel did not drain");
    }
    // Repeated cancellation stays idempotent.
    let again = dispatch(
        &mut manager,
        "agent.orchestration.instance.cancel",
        json!({"session_id": "cancel", "instance_id": "collab-c"}),
    );
    assert_eq!(again["phase"].as_str(), Some("cancelled"));
    dispatch(
        &mut manager,
        "agent.orchestration.instance.close",
        json!({"session_id": "cancel", "instance_id": "collab-c"}),
    );
}
