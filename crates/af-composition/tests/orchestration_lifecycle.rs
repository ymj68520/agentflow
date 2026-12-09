//! Round 11 §3 lifecycle operation matrix and execution ownership.
//!
//! Covers the explicit state machine (`prepared → running → waiting →
//! blocked → terminal → closed`), illegal work-amount rejection, repeated and
//! out-of-order operations, unknown and closed identities, the rule that
//! coordinator-owned child runs cannot be driven through ordinary agent
//! operations, read-only observation remaining allowed, and cross-instance
//! isolation when two collaborations share an agent.

use af_composition::harness_template::{HarnessConfig, react};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CollaborationPhase, CompileWorld,
    OrchestrationBinding, OrchestrationDocument, OrchestrationInstance, SessionManager,
    WorkflowDocument,
};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Fixtures (shared shape with the steppable suite; test crates are separate)
// ---------------------------------------------------------------------------

fn react_workflow(name: &str) -> WorkflowDocument {
    let assembly = react(&HarnessConfig::bounded(name, 2)).expect("harness");
    WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
}

fn healthy_bindings() -> Vec<AgentAdapterBinding> {
    vec![
        AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        },
        AgentAdapterBinding {
            component: "h-tool".to_owned(),
            adapter_id: "search".to_owned(),
            role: "tool".to_owned(),
        },
    ]
}

fn register_agent(runtime: &mut AgentRuntime, id: &str) {
    let definition = AgentDefinition::new(
        id,
        "1.0.0",
        react_workflow(&format!("lc-{id}")),
        "task",
        "answer",
        healthy_bindings(),
        vec![id.to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    runtime
        .instantiate(id, "1.0.0", &format!("{id}-inst"))
        .expect("instantiate");
}

fn healthy_runtime(ids: &[&str]) -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    for id in ids {
        register_agent(&mut runtime, id);
    }
    runtime
}

fn prepare(
    runtime: &AgentRuntime,
    doc: &Value,
    execution: &str,
    instance: &str,
) -> OrchestrationInstance {
    let document = OrchestrationDocument::parse(&doc.to_string()).expect("document parse");
    let binding: OrchestrationBinding = document.bind(runtime).expect("binding");
    OrchestrationInstance::prepare(runtime, document, binding, execution, instance)
        .expect("instance prepare")
}

fn single_task_doc(budget: &Value) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "lc-single",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides",
             "max_turns": 8}
        ],
        "edges": [],
        "budget": budget
    })
}

fn default_budget() -> Value {
    json!({"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
          "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64})
}

fn two_agent_sequence_doc(budget: &Value) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "lc-seq",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []},
            {"node": "researcher", "definition": "researcher", "version": "1.0.0",
             "instance_name": "researcher-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides",
             "max_turns": 8},
            {"id": "t2", "kind": "task", "agent": "researcher",
             "input": {"from": "t1", "port": "result"}, "max_turns": 8},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "string",
             "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": budget
    })
}

fn drive_to_terminal(
    instance: &mut OrchestrationInstance,
    runtime: &mut AgentRuntime,
    max_actions: usize,
) -> CollaborationPhase {
    let mut guard = 0usize;
    while !instance.phase().is_terminal() {
        let view = instance
            .advance(runtime, max_actions)
            .expect("bounded advance");
        assert!(
            view.progressed || instance.phase().is_terminal(),
            "stalled at {}",
            instance.phase().as_str()
        );
        guard += 1;
        assert!(guard < 200, "advance guard exhausted");
    }
    instance.phase()
}

// ---------------------------------------------------------------------------
// §3 / §10 A: prepared instance cannot advance; start is mandatory
// ---------------------------------------------------------------------------

#[test]
fn prepared_instance_rejects_advance_and_requires_start() {
    let mut runtime = healthy_runtime(&["writer"]);
    let mut instance = prepare(&runtime, &single_task_doc(&default_budget()), "e1", "i1");
    assert_eq!(instance.phase(), CollaborationPhase::Prepared);

    let error = instance
        .advance(&mut runtime, 1)
        .expect_err("prepared cannot advance");
    assert_eq!(error.code(), "orchestration_instance_not_started");
    // The rejected advance performed no work and opened no run.
    assert_eq!(runtime.repository().len(), 0);
    assert_eq!(instance.inspect()["advance_count"].as_u64(), Some(0));

    instance.start().expect("start");
    let view = instance.advance(&mut runtime, 1).expect("running advances");
    assert!(view.actions >= 1);
}

#[test]
fn repeated_start_and_start_after_terminal_are_rejected() {
    let mut runtime = healthy_runtime(&["writer"]);
    let mut instance = prepare(&runtime, &single_task_doc(&default_budget()), "e2", "i2");
    instance.start().expect("first start");
    let error = instance.start().expect_err("repeat start rejected");
    assert_eq!(error.code(), "orchestration_instance_phase");
    drive_to_terminal(&mut instance, &mut runtime, 4);
    let error = instance.start().expect_err("start on terminal rejected");
    assert_eq!(error.code(), "orchestration_instance_phase");
}

// ---------------------------------------------------------------------------
// §3: illegal work amounts are explicit errors, never silent clamps
// ---------------------------------------------------------------------------

#[test]
fn advance_rejects_zero_and_over_cap_work_amounts() {
    let mut runtime = healthy_runtime(&["writer"]);
    let mut instance = prepare(&runtime, &single_task_doc(&default_budget()), "e3", "i3");
    instance.start().expect("start");

    let zero = instance
        .advance(&mut runtime, 0)
        .expect_err("zero rejected");
    assert_eq!(zero.code(), "orchestration_invalid_work_amount");
    let over = instance
        .advance(
            &mut runtime,
            af_composition::orchestration_instance::ORCH_MAX_ACTIONS_PER_ADVANCE + 1,
        )
        .expect_err("over-cap rejected");
    assert_eq!(over.code(), "orchestration_invalid_work_amount");
    // No work was performed by the rejected requests.
    assert_eq!(runtime.repository().len(), 0);
}

// ---------------------------------------------------------------------------
// §3: closed instance rejects every mutating operation
// ---------------------------------------------------------------------------

#[test]
fn closed_instance_rejects_start_advance_cancel_and_a_second_close() {
    let mut runtime = healthy_runtime(&["writer"]);
    let mut instance = prepare(&runtime, &single_task_doc(&default_budget()), "e4", "i4");
    instance.start().expect("start");
    drive_to_terminal(&mut instance, &mut runtime, 4);
    instance.close(&mut runtime).expect("close");
    assert!(instance.is_closed());

    assert_eq!(
        instance.start().unwrap_err().code(),
        "orchestration_instance_closed"
    );
    assert_eq!(
        instance.advance(&mut runtime, 1).unwrap_err().code(),
        "orchestration_instance_closed"
    );
    assert_eq!(
        instance.cancel().unwrap_err().code(),
        "orchestration_instance_closed"
    );
    assert_eq!(
        instance.close(&mut runtime).unwrap_err().code(),
        "orchestration_instance_closed"
    );
    // Inspection stays available as a read after close.
    assert_eq!(instance.inspect()["closed"].as_bool(), Some(true));
}

// ---------------------------------------------------------------------------
// §3: close is rejected while real child work or open reservations remain
// ---------------------------------------------------------------------------

#[test]
fn close_checks_active_children_and_open_reservations_not_just_phase() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let mut instance = prepare(
        &runtime,
        &two_agent_sequence_doc(&default_budget()),
        "e5",
        "i5",
    );
    instance.start().expect("start");
    instance
        .advance(&mut runtime, 1)
        .expect("one child submitted");
    let error = instance
        .close(&mut runtime)
        .expect_err("non-terminal close rejected");
    assert_eq!(error.code(), "orchestration_not_terminal");
    // The instance genuinely owns active work.
    assert!(instance.has_active_children());
}

// ---------------------------------------------------------------------------
// §3: coordinator-owned runs reject ordinary agent ops, observation stays open
// ---------------------------------------------------------------------------

#[test]
fn owned_child_run_rejects_external_advancement_but_allows_read_only_observation() {
    let mut manager = SessionManager::load().expect("manager");
    let dispatch = |manager: &mut SessionManager, op: &str, params: Value| {
        manager.dispatch(&json!({"request_id": "r", "op": op, "params": params}))
    };
    dispatch(&mut manager, "session.create", json!({"session_id": "own"}));
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "own"}),
    );
    for id in ["writer", "researcher"] {
        let assembly = react(&HarnessConfig::bounded(&format!("own-{id}"), 2)).expect("harness");
        let document = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document");
        let doc_json: Value = serde_json::from_str(&document.export()).expect("json");
        dispatch(
            &mut manager,
            "agent.definition.register",
            json!({
                "session_id": "own",
                "id": id,
                "version": "1.0.0",
                "task_input": "task",
                "result_output": "answer",
                "document": doc_json,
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
            json!({"session_id": "own", "definition": id, "version": "1.0.0", "name": format!("{id}-inst")}),
        );
    }

    dispatch(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": "own",
            "instance_id": "collab-owned",
            "execution_id": "exec-owned",
            "document": two_agent_sequence_doc(&default_budget())
        }),
    );
    dispatch(
        &mut manager,
        "agent.orchestration.instance.start",
        json!({"session_id": "own", "instance_id": "collab-owned"}),
    );
    // Drive enough bounded work that the owned child run has committed facts.
    for _ in 0..3 {
        let view = dispatch(
            &mut manager,
            "agent.orchestration.instance.advance",
            json!({"session_id": "own", "instance_id": "collab-owned", "max_actions": 1}),
        );
        assert_eq!(view["ok"].as_bool(), Some(true));
    }
    let inspect = dispatch(
        &mut manager,
        "agent.orchestration.instance.inspect",
        json!({"session_id": "own", "instance_id": "collab-owned"}),
    );
    let run_id = inspect["data"]["history"][0]["run_id"]
        .as_str()
        .expect("owned run id")
        .to_owned();
    let agent_session = inspect["data"]["history"][0]["session_id"]
        .as_str()
        .expect("owned session id")
        .to_owned();

    // External advancement/cancellation of the coordinator-owned run is refused.
    let blocked = dispatch(
        &mut manager,
        "agent.task.advance",
        json!({"session_id": "own", "agent_session": agent_session, "run_id": run_id}),
    );
    assert_eq!(blocked["ok"].as_bool(), Some(false));
    assert_eq!(
        blocked["error"]["code"].as_str(),
        Some("orchestration_run_owned")
    );
    let blocked_cancel = dispatch(
        &mut manager,
        "agent.task.cancel",
        json!({"session_id": "own", "agent_session": agent_session, "run_id": run_id}),
    );
    assert_eq!(
        blocked_cancel["error"]["code"].as_str(),
        Some("orchestration_run_owned")
    );
    // An ordinary submission into the orchestration-owned session is refused.
    let blocked_submit = dispatch(
        &mut manager,
        "agent.task.submit",
        json!({"session_id": "own", "agent_session": agent_session, "task": "bypass attempt"}),
    );
    assert_eq!(
        blocked_submit["error"]["code"].as_str(),
        Some("orchestration_session_owned")
    );
    // Read-only factual observation remains legal while the run is active:
    // the agent wait-reason projection and orchestration inspection are both
    // non-mutating and stay available.
    let status = dispatch(
        &mut manager,
        "agent.task.wait_reason",
        json!({"session_id": "own", "agent_session": agent_session, "run_id": run_id}),
    );
    assert_eq!(
        status["ok"].as_bool(),
        Some(true),
        "status response: {status}"
    );
    let observation = dispatch(
        &mut manager,
        "agent.orchestration.instance.inspect",
        json!({"session_id": "own", "instance_id": "collab-owned"}),
    );
    assert_eq!(observation["ok"].as_bool(), Some(true));
}

// ---------------------------------------------------------------------------
// §3 / §10 B: two collaborations sharing an agent keep disjoint identity,
// sessions, runs, context and budget; cancelling one leaves the other intact.
// ---------------------------------------------------------------------------

#[test]
fn two_collaborations_sharing_an_agent_keep_disjoint_identity_context_and_budget() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let doc = two_agent_sequence_doc(&default_budget());
    let mut a = prepare(&runtime, &doc, "exec-iso-a", "inst-iso-a");
    let mut b = prepare(&runtime, &doc, "exec-iso-b", "inst-iso-b");
    a.start().expect("start a");
    b.start().expect("start b");

    // Distinct orchestration-owned agent sessions even on shared agent nodes.
    let a_sessions: std::collections::BTreeSet<String> = a.sessions().values().cloned().collect();
    let b_sessions: std::collections::BTreeSet<String> = b.sessions().values().cloned().collect();
    assert!(
        a_sessions.is_disjoint(&b_sessions),
        "collaboration sessions must be disjoint: {a_sessions:?} vs {b_sessions:?}"
    );

    a.advance(&mut runtime, 1).expect("a advance");
    b.advance(&mut runtime, 1).expect("b advance");

    let a_runs: std::collections::BTreeSet<String> = a
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect();
    let b_runs: std::collections::BTreeSet<String> = b
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect();
    assert!(a_runs.is_disjoint(&b_runs), "run identities are disjoint");
    // Each instance recognizes only its own runs as owned.
    for run in &a_runs {
        assert!(a.owns_run(run));
        assert!(!b.owns_run(run));
    }

    // Independent ledgers: each instance accounts only its own reservations.
    assert!(a.ledger_view().admission_attempts >= 1);
    assert!(b.ledger_view().admission_attempts >= 1);
    assert_eq!(
        a.ledger_view().integrity,
        af_composition::LedgerIntegrity::Healthy
    );
    assert_eq!(
        b.ledger_view().integrity,
        af_composition::LedgerIntegrity::Healthy
    );

    a.cancel().expect("cancel a");
    let mut guard = 0;
    while !a.phase().is_terminal() {
        a.advance(&mut runtime, 4).expect("drain a");
        guard += 1;
        assert!(guard < 50);
    }
    assert_eq!(a.phase(), CollaborationPhase::Cancelled);
    // B keeps running and completes with its own budget intact.
    let phase = drive_to_terminal(&mut b, &mut runtime, 4);
    assert_eq!(phase, CollaborationPhase::Succeeded);
    let b_runs_final: std::collections::BTreeSet<String> = b
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect();
    assert!(a_runs.is_disjoint(&b_runs_final));
}

// ---------------------------------------------------------------------------
// §3: unknown instance identity is rejected by the session protocol
// ---------------------------------------------------------------------------

#[test]
fn unknown_instance_identity_is_rejected_on_every_instance_op() {
    let mut manager = SessionManager::load().expect("manager");
    let _ = manager.dispatch(&json!({
        "request_id": "r",
        "op": "session.create",
        "params": {"session_id": "unk"}
    }));
    for op in [
        "agent.orchestration.instance.start",
        "agent.orchestration.instance.advance",
        "agent.orchestration.instance.cancel",
        "agent.orchestration.instance.close",
        "agent.orchestration.instance.observe",
    ] {
        let response = manager.dispatch(&json!({
            "request_id": "r",
            "op": op,
            "params": {"session_id": "unk", "instance_id": "ghost", "max_actions": 1}
        }));
        assert_eq!(
            response["error"]["code"].as_str(),
            Some("unknown_orchestration_instance"),
            "op {op}"
        );
    }
}
