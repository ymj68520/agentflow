//! Round 11 §5 failure cleanup and resource lifecycle.
//!
//! Covers the compatibility facade's three safe exit paths (complete and
//! report; cancel/drain/settle and close; explicit handoff of a still-active
//! instance), the rule that an original failure reason is never overwritten by
//! a later successful cancellation drain, bounded handoff repository
//! mechanics including take-back-and-resume, repeated close behavior and the
//! shutdown ownership summary.

use af_composition::harness_template::{HarnessConfig, react};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CollaborationPhase, CompileWorld,
    OrchestrationBinding, OrchestrationDocument, OrchestrationEngine, OrchestrationHandoffStore,
    OrchestrationInstance, SessionManager, WorkflowDocument,
};
use serde_json::{Value, json};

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

fn react_workflow_rounds(name: &str, rounds: u32) -> WorkflowDocument {
    let assembly = react(&HarnessConfig::bounded(name, rounds)).expect("harness");
    WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
}

fn register_agent(runtime: &mut AgentRuntime, id: &str) {
    register_agent_rounds(runtime, id, 2);
}

fn register_agent_rounds(runtime: &mut AgentRuntime, id: &str, rounds: u32) {
    let definition = AgentDefinition::new(
        id,
        "1.0.0",
        react_workflow_rounds(&format!("cu-{id}"), rounds),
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

fn stall_workflow() -> WorkflowDocument {
    let text = r#"{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "two-tool-stall",
  "root": "chain",
  "nodes": [
    {"id": "topic", "kind": "input", "name": "topic"},
    {"id": "chain", "kind": "sequence", "children": ["alpha", "beta"]},
    {"id": "alpha", "kind": "tool", "component": "alpha-tool"},
    {"id": "beta", "kind": "tool", "component": "beta-tool"}
  ],
  "edges": [
    {"from": "topic", "from_port": "out", "to": "alpha", "to_port": "in"},
    {"from": "alpha", "from_port": "out", "to": "beta", "to_port": "in"}
  ],
  "components": [
    {"name": "alpha-tool", "version": "sim-1", "role": "tool",
     "behavior": "prefix", "prefix": "alpha",
     "assembly_pin": "experimental-sim/alpha-tool@sim-1", "support": "simulated"},
    {"name": "beta-tool", "version": "sim-1", "role": "tool",
     "behavior": "prefix", "prefix": "beta",
     "assembly_pin": "experimental-sim/beta-tool@sim-1", "support": "simulated"}
  ],
  "budgets": {"advance_turns": 3, "model_calls": 0, "tool_calls": 8}
}"#;
    WorkflowDocument::parse(text).expect("stall workflow")
}

fn stall_runtime() -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    let definition = AgentDefinition::new(
        "writer",
        "1.0.0",
        stall_workflow(),
        "topic",
        "summary",
        Vec::new(),
        vec!["writer".to_owned()],
    )
    .expect("tool-only definition");
    runtime.register_definition(definition).expect("register");
    runtime
        .instantiate("writer", "1.0.0", "writer-inst")
        .expect("instantiate");
    runtime
}

fn parse_doc(doc: &Value) -> OrchestrationDocument {
    OrchestrationDocument::parse(&doc.to_string()).expect("document parse")
}

fn single_task_doc(max_turns_per_run: u64, budget_overrides: &Value) -> Value {
    let mut budget = json!({"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
          "max_turns_per_run": max_turns_per_run, "model_calls": 64, "tool_calls": 64});
    if let Some(object) = budget_overrides.as_object()
        && let Some(target) = budget.as_object_mut()
    {
        for (key, value) in object {
            target.insert(key.clone(), value.clone());
        }
    }
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "cu-single",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides",
             "max_turns": max_turns_per_run}
        ],
        "edges": [],
        "budget": budget
    })
}

fn fanout_doc(model_calls: u64) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "cu-fan",
        "version": "1.0.0",
        "entry_task": "entry",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []},
            {"node": "researcher", "definition": "researcher", "version": "1.0.0",
             "instance_name": "researcher-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "one"},
            {"id": "t2", "kind": "task", "agent": "researcher", "input": "two"},
            {"id": "fan1", "kind": "fan_out", "assignments": [
                {"target": "t1", "task": "task one"},
                {"target": "t2", "task": "task two"}
            ]}
        ],
        "edges": [],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": model_calls, "tool_calls": 64}
    })
}

// ---------------------------------------------------------------------------
// §5 / §10 E: facade stall cancels, drains and closes instead of dropping the
// local instance and leaving orphan child runs.
// ---------------------------------------------------------------------------

#[test]
fn facade_stall_drains_and_closes_without_orphan_runs() {
    let mut runtime = stall_runtime();
    let doc_value = single_task_doc(1, &json!({}));
    let document = parse_doc(&doc_value);
    let binding: OrchestrationBinding = document.bind(&runtime).expect("binding");

    let error = OrchestrationEngine::execute(&mut runtime, &document, &binding, "stall-exec")
        .expect_err("a turn-cap park cannot finish inside the bounded facade");
    assert_eq!(error.code(), "orchestration_advance_stalled");

    // Path B: the instance drained and closed, so nothing is retained and the
    // child run it owned reached a real terminal rather than vanishing.
    assert!(
        runtime.orchestration_handoffs().is_empty(),
        "a fully drained instance must not be handed off"
    );
    let run = runtime
        .repository()
        .list_runs()
        .into_iter()
        .next()
        .expect("the child run exists in the repository");
    let observation =
        af_composition::observe_run(runtime.repository(), &run.run_id).expect("run observation");
    assert_eq!(observation.terminal.as_deref(), Some("cancelled"));
}

// ---------------------------------------------------------------------------
// §5: a mid-flight budget failure keeps the original error after draining.
// ---------------------------------------------------------------------------

#[test]
fn facade_budget_failure_returns_original_error_after_cleanup() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let document = parse_doc(&fanout_doc(1));
    let binding: OrchestrationBinding = document.bind(&runtime).expect("binding");

    let error = OrchestrationEngine::execute(&mut runtime, &document, &binding, "fan-fail")
        .expect_err("the second fan child is refused by the one-call model envelope");
    assert_eq!(error.code(), "orchestration_budget_exhausted");

    // Cleanup left no retained instance and no non-terminal owned run.
    assert!(runtime.orchestration_handoffs().is_empty());
    for summary in runtime.repository().list_runs() {
        let observation =
            af_composition::observe_run(runtime.repository(), &summary.run_id).expect("obs");
        assert!(
            observation.terminal.is_some(),
            "run {} must be terminal after facade cleanup",
            summary.run_id
        );
    }
}

// ---------------------------------------------------------------------------
// §5 path C: a still-active instance is explicitly retained and can be taken
// back and driven to a terminal, so no child run is ever orphaned.
// ---------------------------------------------------------------------------

#[test]
fn handoff_store_retains_active_instance_and_supports_take_back_resume() {
    let mut runtime = healthy_runtime(&["writer"]);
    let doc_value = single_task_doc(1, &json!({}));
    let document = parse_doc(&doc_value);
    let binding: OrchestrationBinding = document.bind(&runtime).expect("binding");
    let mut instance =
        OrchestrationInstance::prepare(&runtime, document, binding, "handoff-exec", "handoff-inst")
            .expect("prepare");
    instance.start().expect("start");
    instance
        .advance(&mut runtime, 1)
        .expect("submits one child");
    assert!(instance.has_active_children());
    instance.mark_handed_off();
    assert_eq!(instance.cleanup_state().as_str(), "handed_off");

    let mut store = OrchestrationHandoffStore::new();
    let id = store
        .retain(
            instance,
            "orchestration_advance_stalled",
            "simulated facade stall".to_owned(),
        )
        .expect("retain");
    assert_eq!(id, "handoff-inst");
    assert!(store.contains("handoff-inst"));
    assert_eq!(store.list().len(), 1);

    // Duplicate retention is rejected rather than overwriting the owner.
    let second = parse_doc(&single_task_doc(1, &json!({})));
    let second_binding = second.bind(&runtime).expect("binding");
    let duplicate = OrchestrationInstance::prepare(
        &runtime,
        second,
        second_binding,
        "dup-exec",
        "handoff-inst",
    )
    .expect("prepare");
    let error = store
        .retain(duplicate, "x", "x".to_owned())
        .expect_err("duplicate handoff id rejected");
    assert_eq!(error.code(), "orchestration_handoff_duplicate");

    // Take the instance back and finish it through the normal protocol.
    let record = store.take("handoff-inst").expect("taken back");
    let mut resumed = record.instance;
    assert_eq!(record.reason, "orchestration_advance_stalled");
    assert!(resumed.has_active_children());
    resumed.cancel().expect("cancel after take-back");
    let mut guard = 0;
    while !resumed.phase().is_terminal() {
        resumed.advance(&mut runtime, 4).expect("drain");
        guard += 1;
        assert!(guard < 50);
    }
    assert_eq!(resumed.phase(), CollaborationPhase::Cancelled);
    resumed.close(&mut runtime).expect("close");
    assert!(store.is_empty());
}

#[test]
fn handoff_store_is_bounded_fail_closed() {
    let runtime = healthy_runtime(&["writer"]);
    let mut store = OrchestrationHandoffStore::new();
    for ordinal in 0..af_composition::MAX_ORCH_HANDOFFS {
        let doc_value = single_task_doc(1, &json!({}));
        let document = parse_doc(&doc_value);
        let binding = document.bind(&runtime).expect("binding");
        let instance = OrchestrationInstance::prepare(
            &runtime,
            document,
            binding,
            &format!("cap-exec-{ordinal}"),
            &format!("cap-inst-{ordinal}"),
        )
        .expect("prepare");
        store
            .retain(instance, "test", "capacity".to_owned())
            .expect("within capacity");
    }
    let overflow_doc = parse_doc(&single_task_doc(1, &json!({})));
    let overflow_binding = overflow_doc.bind(&runtime).expect("binding");
    let overflow = OrchestrationInstance::prepare(
        &runtime,
        overflow_doc,
        overflow_binding,
        "cap-exec-over",
        "cap-inst-over",
    )
    .expect("prepare");
    let error = store
        .retain(overflow, "test", "overflow".to_owned())
        .expect_err("full store rejects retention");
    assert_eq!(error.code(), "orchestration_handoff_capacity");
}

// ---------------------------------------------------------------------------
// §5: the original failure survives a later successful cancellation drain.
// ---------------------------------------------------------------------------

#[test]
fn original_failure_reason_is_not_overwritten_by_cancel_cleanup() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let document = parse_doc(&fanout_doc(1));
    let binding: OrchestrationBinding = document.bind(&runtime).expect("binding");
    let mut instance = OrchestrationInstance::prepare(
        &runtime,
        document,
        binding,
        "fail-clean-exec",
        "fail-clean-inst",
    )
    .expect("prepare");
    instance.start().expect("start");

    // Drive until the budget refusal fails the collaboration.
    let error = loop {
        match instance.advance(&mut runtime, 4) {
            Ok(_) if instance.phase().is_terminal() => {
                panic!("expected a budget refusal error")
            }
            Ok(_) => {}
            Err(error) => break error,
        }
    };
    assert_eq!(error.code(), "orchestration_budget_exhausted");
    let original = instance
        .terminal_error()
        .expect("latched failure")
        .code()
        .to_owned();

    // Cancel and drain the outstanding child: cleanup succeeds but the
    // independent failure reason remains the original root cause.
    instance.cancel().expect("cancel request");
    let mut guard = 0;
    while !instance.phase().is_terminal() {
        instance.advance(&mut runtime, 4).expect("drain");
        guard += 1;
        assert!(guard < 50);
    }
    assert_eq!(instance.phase(), CollaborationPhase::Cancelled);
    assert_eq!(
        instance
            .terminal_error()
            .map(af_composition::CompositionError::code),
        Some(original.as_str())
    );
    assert_eq!(instance.cleanup_state().as_str(), "cleaned");
    assert!(!instance.has_active_children());
    assert!(!instance.has_open_reservations());
    instance.close(&mut runtime).expect("close after cleanup");
}

#[test]
fn close_is_idempotent_only_once_and_rejects_repeat() {
    let mut runtime = healthy_runtime(&["writer"]);
    let document = parse_doc(&single_task_doc(8, &json!({})));
    let binding: OrchestrationBinding = document.bind(&runtime).expect("binding");
    let mut instance =
        OrchestrationInstance::prepare(&runtime, document, binding, "close-exec", "close-inst")
            .expect("prepare");
    instance.start().expect("start");
    let mut guard = 0;
    while !instance.phase().is_terminal() {
        instance.advance(&mut runtime, 4).expect("advance");
        guard += 1;
        assert!(guard < 100);
    }
    instance.close(&mut runtime).expect("first close");
    let error = instance
        .close(&mut runtime)
        .expect_err("second close rejected");
    assert_eq!(error.code(), "orchestration_instance_closed");
}

// ---------------------------------------------------------------------------
// §5: shutdown records honest ownership handling for active collaborations.
// ---------------------------------------------------------------------------

#[test]
fn shutdown_reports_active_collaborations_without_claiming_a_clean_drain() {
    let mut manager = SessionManager::load().expect("manager");
    let dispatch = |manager: &mut SessionManager, op: &str, params: Value| {
        manager.dispatch(&json!({"request_id": "r", "op": op, "params": params}))
    };
    dispatch(
        &mut manager,
        "session.create",
        json!({"session_id": "down"}),
    );
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "down"}),
    );
    let assembly = react(&HarnessConfig::bounded("down-writer", 2)).expect("harness");
    let document = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document");
    let doc_json: Value = serde_json::from_str(&document.export()).expect("json");
    dispatch(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": "down",
            "id": "writer",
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
        json!({"session_id": "down", "definition": "writer", "version": "1.0.0", "name": "writer-inst"}),
    );
    dispatch(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": "down",
            "instance_id": "collab-down",
            "execution_id": "exec-down",
            "document": single_task_doc(8, &json!({}))
        }),
    );
    dispatch(
        &mut manager,
        "agent.orchestration.instance.start",
        json!({"session_id": "down", "instance_id": "collab-down"}),
    );
    dispatch(
        &mut manager,
        "agent.orchestration.instance.advance",
        json!({"session_id": "down", "instance_id": "collab-down", "max_actions": 1}),
    );
    manager.shutdown();
    let summary = manager
        .last_shutdown_summary()
        .expect("shutdown summary recorded");
    let row = &summary["sessions"][0];
    assert_eq!(row["active_instances_at_shutdown"].as_u64(), Some(1));
    assert_eq!(row["cancel_requested"].as_u64(), Some(1));
    assert!(
        row["note"]
            .as_str()
            .is_some_and(|text| text.contains("cooperative cancellation"))
    );
}
