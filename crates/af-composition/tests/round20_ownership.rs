//! Round20 unified execution ownership: collaboration-owned child runs can
//! only be advanced, cancelled and settled by their owning OrchestrationInstance
//! coordinator. Ordinary Automatic entries refuse them by name before any
//! reducer turn, and identity is checked before execution, not after. New
//! dedicated target: it may run as a whole; no legacy target is included.

use std::sync::{Arc, Mutex};

use af_composition::adapter::DeferredEffectQueue;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CollaborationPhase, CompileWorld,
    EffectExecutionMode, OrchestrationBinding, OrchestrationDocument, OrchestrationInstance,
    WorkflowDocument, example_adapter_registry,
};
use serde_json::{Value, json};

fn react_workflow(name: &str) -> WorkflowDocument {
    let text = json!({
        "format": "agentflow.user-harness.experimental",
        "id": name,
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "h-model", "behavior": "react_model",
             "prefix": "search", "version": "1.0.0", "implementation": "react-model"},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}],
        "budgets": {"model_calls": 8, "tool_calls": 8, "invocations": 16, "advance_turns": 128}
    })
    .to_string();
    let assembled = af_composition::user_harness::assemble_user_harness(&text).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("document")
}

fn register_agent(runtime: &mut AgentRuntime, id: &str) {
    let definition = AgentDefinition::new(
        id,
        "1.0.0",
        react_workflow(&format!("own-{id}")),
        "task",
        "answer",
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
        ],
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
        example_adapter_registry().expect("registry"),
    );
    for id in ids {
        register_agent(&mut runtime, id);
    }
    runtime
}

#[allow(clippy::needless_pass_by_value)]
fn sequence_doc(budget: Value) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "round20-team",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []},
            {"node": "researcher", "definition": "researcher", "version": "1.0.0",
             "instance_name": "researcher-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides", "max_turns": 8},
            {"id": "seq1", "kind": "sequence", "chain": ["t1"]}
        ],
        "edges": [],
        "budget": budget
    })
}

fn default_budget() -> Value {
    json!({"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
          "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64})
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

/// Drives the collaboration to terminal through its unique coordinator entry.
fn drive_to_terminal(instance: &mut OrchestrationInstance, runtime: &mut AgentRuntime) {
    let mut guard = 0usize;
    while !instance.phase().is_terminal() {
        let view = instance.advance(runtime, 4).expect("bounded advance");
        assert!(
            view.progressed || instance.phase().is_terminal(),
            "instance stalled at {}",
            instance.phase().as_str()
        );
        guard += 1;
        assert!(guard < 100, "advance guard exhausted");
    }
}

#[test]
fn collaboration_owned_run_refuses_ordinary_entries_and_answers_only_to_its_owner() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    runtime.enable_deferred_effects(Arc::clone(&queue), None);
    let mut instance = prepare(
        &runtime,
        &sequence_doc(default_budget()),
        "exec-own-a",
        "inst-own-a",
    );
    instance.start().expect("start");
    // One coordinator action submits the child run.
    instance.advance(&mut runtime, 1).expect("first advance");
    let child = instance
        .active_children()
        .into_iter()
        .next()
        .expect("an active child run");
    assert!(
        runtime.supervisor_of(&child.run_id).is_some(),
        "the submitted child run is registered as collaboration-owned"
    );

    // The ordinary Automatic scheduler refuses the supervised id by name.
    let refused = runtime.drive_runs_automatic(std::slice::from_ref(&child.run_id), 4, 2);
    let error = refused.expect_err("collaboration-owned run refuses the automatic scheduler");
    assert_eq!(error.code().to_owned(), "collaboration_owned_run");

    // The plain session advance refuses it too.
    let refused = runtime.advance_task(&child.session_id, &child.run_id, 2);
    let error = refused.expect_err("collaboration-owned run refuses the plain advance");
    assert_eq!(error.code().to_owned(), "collaboration_owned_run");

    // The supervised entry checks identity before any reducer turn: a foreign
    // instance id and a wrong session are refused by name.
    let foreign =
        runtime.advance_supervised_task(&child.session_id, &child.run_id, "inst-other", 2);
    let error = foreign.expect_err("a foreign instance cannot claim the run");
    assert_eq!(error.code().to_owned(), "supervised_run_owner_mismatch");
    let owner_id = instance.instance_id().to_owned();
    let wrong_session =
        runtime.advance_supervised_task("session-elsewhere", &child.run_id, &owner_id, 2);
    let error = wrong_session.expect_err("a wrong session cannot claim the run");
    assert_eq!(error.code().to_owned(), "supervised_session_mismatch");
    // A run that is not collaboration-owned has no supervised entry either.
    let solo_instance = runtime
        .instantiate("researcher", "1.0.0", "solo-check")
        .expect("solo instance");
    let solo_session = runtime
        .open_session(&solo_instance, "solo-check")
        .expect("solo session");
    runtime
        .submit_task(&solo_session, "independent work", Some("solo-check-run"))
        .expect("solo submit");
    let refused = runtime.advance_supervised_task(&solo_session, "solo-check-run", &owner_id, 2);
    let error = refused.expect_err("an independent run has no supervised owner");
    assert_eq!(error.code().to_owned(), "supervised_run_unknown");
}

#[test]
fn plain_runs_keep_their_own_scheduler_and_owner_coordinator_completes_the_collaboration() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    runtime.enable_deferred_effects(Arc::clone(&queue), None);

    // An independent run keeps its own legal scheduling interface.
    let instance_id = runtime
        .instantiate("writer", "1.0.0", "solo-inst")
        .expect("solo instance");
    let solo_session = runtime.open_session(&instance_id, "solo").expect("session");
    runtime
        .submit_task(&solo_session, "solo research", Some("solo-run"))
        .expect("solo submit");
    let report = runtime
        .drive_runs_automatic(&["solo-run".to_owned()], 16, 2)
        .expect("solo run is not collaboration-owned");
    assert!(report.finished, "the independent run finished: {report:?}");

    // The collaboration completes only through its coordinator.
    let mut instance = prepare(
        &runtime,
        &sequence_doc(default_budget()),
        "exec-own-b",
        "inst-own-b",
    );
    instance.start().expect("start");
    drive_to_terminal(&mut instance, &mut runtime);
    assert_eq!(instance.phase(), CollaborationPhase::Succeeded);
}
