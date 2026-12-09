//! Round20 managed effect host: real execution and result polling are
//! separate control planes. A result poll never executes an invocation; only
//! the host's explicit execution step does. A waiting invocation does not
//! block other legal tasks or read-only observation. New dedicated target: it
//! may run as a whole; no legacy target is included.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use af_composition::adapter::{AdapterHandler, DeferredEffectQueue};
use af_composition::execute::{DeferredOutcome, InvocationHandler, InvocationRequest, PollOutcome};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, EffectExecutionMode,
    WorkflowDocument, example_adapter_registry,
};
use serde_json::json;

fn tool_graph() -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round20-host",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "work", "kind": "tool", "component": "tool-a",
             "behavior": "echo", "version": "1.0.0", "implementation": "echo"},
            {"id": "main", "kind": "sequence", "children": ["work"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "work", "to_port": "in"}],
        "budgets": {"model_calls": 8, "tool_calls": 16, "invocations": 32, "advance_turns": 128}
    })
    .to_string()
}

fn assemble(text: &str) -> WorkflowDocument {
    let assembled = af_composition::user_harness::assemble_user_harness(text).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn bindings(rows: &[(&str, &str, &str)]) -> Vec<AgentAdapterBinding> {
    rows.iter()
        .map(|(component, adapter, role)| AgentAdapterBinding {
            component: (*component).to_owned(),
            adapter_id: (*adapter).to_owned(),
            role: (*role).to_owned(),
        })
        .collect()
}

fn runtime_with_queue(queue: Arc<Mutex<DeferredEffectQueue>>) -> (AgentRuntime, String, String) {
    let workflow = assemble(&tool_graph());
    let mut agent = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        example_adapter_registry().expect("registry"),
    )
    .with_deferred_effects(queue, None);
    let definition = AgentDefinition::new(
        "round20-worker",
        "1.0.0",
        workflow,
        "task",
        "answer",
        bindings(&[("tool-a", "echo", "tool")]),
        vec!["round20".to_owned()],
    )
    .expect("definition");
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round20-worker", "1.0.0", "primary")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    (agent, session, instance)
}

fn pending_of(agent: &AgentRuntime, run: &str) -> af_composition::PendingEffectView {
    let pending = agent.pending_effects_for_run(run).expect("pending");
    assert_eq!(pending.len(), 1, "exactly one pending effect: {pending:?}");
    pending[0].clone()
}

fn advance_until_pending(agent: &mut AgentRuntime, session: &str, run: &str) {
    for _ in 0..24 {
        if agent
            .pending_effects_for_run(run)
            .is_ok_and(|rows| !rows.is_empty())
        {
            let _ = pending_of(agent, run);
            return;
        }
        let progress = agent.advance_task(session, run, 1).expect("advance");
        assert!(
            progress.terminal.is_none(),
            "unexpected terminal: {progress:?}"
        );
    }
    panic!("no pending effect within 24 bounded advances");
}

// ---------------------------------------------------------------------------
// A. Execution and result polling are separate: a poll never executes.
// ---------------------------------------------------------------------------

#[test]
fn poll_never_executes_and_only_the_host_step_does() {
    let registry = example_adapter_registry().expect("registry");
    let snapshot = registry
        .bind(&[af_composition::adapter::AdapterBindingRequest {
            component: "tool-a",
            adapter_id: "echo",
            role: "tool",
        }])
        .expect("bind");
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let mut handler = AdapterHandler::new(&registry, snapshot)
        .expect("handler")
        .with_deferred_effects(Arc::clone(&queue), None);
    let request = |occurrence: &str| InvocationRequest {
        occurrence: occurrence.to_owned(),
        node_id: "work".to_owned(),
        component: "tool-a".to_owned(),
        role: "tool",
        attempt: 1,
        inputs: BTreeMap::from([("in".to_owned(), format!("task {occurrence}"))]),
    };
    let first = request("occ-a");
    let second = request("occ-b");
    assert!(matches!(
        handler.submit(&first),
        DeferredOutcome::Pending { .. }
    ));
    assert!(matches!(
        handler.submit(&second),
        DeferredOutcome::Pending { .. }
    ));
    // Explicit settle requests mark readiness. Even a settled job is not
    // executed by a poll — not by one poll, and not by many.
    {
        let mut q = queue.lock().expect("queue");
        q.request_settle(
            None,
            &af_composition::adapter::invocation_key(&["occ-a", "work", "1"]),
        )
        .expect("settle first");
    }
    for _ in 0..4 {
        assert!(
            matches!(handler.poll(&first), PollOutcome::StillPending),
            "a result poll never executes, not even a settled job"
        );
    }
    assert!(
        matches!(handler.poll(&second), PollOutcome::StillPending),
        "an unsettled job stays pending under polls"
    );
    // The host's explicit bounded execution step runs exactly the settled
    // job; the other stays queued.
    assert_eq!(handler.execute_due(8), 1, "only the settled job executed");
    assert!(
        matches!(handler.poll(&first), PollOutcome::Delivered(_)),
        "after the host step the poll reads the delivered result"
    );
    assert!(
        matches!(handler.poll(&second), PollOutcome::StillPending),
        "the untouched job was never executed"
    );
    // The second job executes only through another explicit host step.
    assert_eq!(handler.execute_due(8), 0, "unsettled Manual jobs wait");
    {
        let mut q = queue.lock().expect("queue");
        q.request_settle(
            None,
            &af_composition::adapter::invocation_key(&["occ-b", "work", "1"]),
        )
        .expect("settle second");
    }
    assert_eq!(handler.execute_due(8), 1);
    assert!(matches!(handler.poll(&second), PollOutcome::Delivered(_)));
    // The stored result is consumed exactly once.
    assert!(matches!(handler.poll(&second), PollOutcome::StillPending));
}

#[test]
fn manual_settle_executes_only_through_the_host_step_and_poll_reads() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let (mut agent, session, _) = runtime_with_queue(Arc::clone(&queue));
    agent
        .submit_task(&session, "research tides", Some("host-a"))
        .expect("submit");
    advance_until_pending(&mut agent, &session, "host-a");
    let pending = pending_of(&agent, "host-a");

    // The job is queued and the host has not executed anything.
    {
        let host = queue.lock().expect("queue");
        assert_eq!(host.mode(), EffectExecutionMode::Manual);
        assert_eq!(host.host_view().len(), 1);
        assert_eq!(host.host_view()[0].phase.as_str(), "queued");
        assert!(host.host_view()[0].execution_started_at_ms.is_none());
        assert!(host.host_view()[0].transport_completed_at_ms.is_none());
    }
    assert!(
        agent
            .adapter_calls_for_run("host-a")
            .iter()
            .all(|call| call.outcome != "observation"),
        "no adapter execution happened while only queued"
    );

    // Settle marks readiness; the run owner's next advance carries the
    // explicit execution step. Reading pending effects alone executes nothing.
    {
        let mut host = queue.lock().expect("queue");
        host.request_settle(Some("host-a"), &pending.invocation_id)
            .expect("settle");
    }
    let _ = agent.pending_effects_for_run("host-a").expect("read-only");
    assert!(
        agent
            .adapter_calls_for_run("host-a")
            .iter()
            .all(|call| call.outcome != "observation"),
        "a read-only observation never executes the queued job"
    );

    agent
        .advance_task(&session, "host-a", 8)
        .expect("advance with host step");
    let report = agent.repository().report("host-a").expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        agent
            .adapter_calls_for_run("host-a")
            .iter()
            .any(|call| call.kind == "tool" && call.outcome == "observation"),
        "the host execution step ran the actual invocation"
    );
    assert!(
        report
            .effect_deliveries
            .iter()
            .any(|row| row.source == "transport" && row.disposition == "transport_delivered"),
        "the owning run received the result from the host inbox"
    );
    {
        let host = queue.lock().expect("queue");
        let view = &host.host_view()[0];
        assert_eq!(view.phase.as_str(), "result_received");
        let started = view.execution_started_at_ms.expect("started stamp");
        let completed = view.transport_completed_at_ms.expect("completed stamp");
        let received = view.result_received_at_ms.expect("received stamp");
        assert!(started <= completed && completed <= received);
    }
}

#[test]
fn automatic_execution_step_completes_without_settle_and_poll_only_reads() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let (mut agent, session, _) = runtime_with_queue(Arc::clone(&queue));
    agent
        .submit_task(&session, "research tides", Some("host-b"))
        .expect("submit");
    advance_until_pending(&mut agent, &session, "host-b");
    // The job is queued: Automatic readiness does not execute inside submit.
    {
        let host = queue.lock().expect("queue");
        assert_eq!(host.host_view()[0].phase.as_str(), "queued");
    }
    agent
        .advance_task(&session, "host-b", 8)
        .expect("automatic advance");
    let report = agent.repository().report("host-b").expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        agent
            .adapter_calls_for_run("host-b")
            .iter()
            .any(|call| call.kind == "tool" && call.outcome == "observation"),
        "the automatic host step ran the actual invocation"
    );
}

// ---------------------------------------------------------------------------
// B. One waiting invocation does not block other legal tasks or observation.
// ---------------------------------------------------------------------------

#[test]
fn a_waiting_invocation_does_not_block_other_tasks_or_queries() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let (mut agent, session, _) = runtime_with_queue(Arc::clone(&queue));
    agent
        .submit_task(&session, "slow task", Some("waiter"))
        .expect("submit waiter");
    agent
        .submit_task(&session, "quick task", Some("mover"))
        .expect("submit mover");
    advance_until_pending(&mut agent, &session, "waiter");
    advance_until_pending(&mut agent, &session, "mover");
    let waiter = pending_of(&agent, "waiter");
    // The waiter gets a long deterministic readiness horizon; the mover stays
    // at the default one-step readiness.
    {
        let mut host = queue.lock().expect("queue");
        host.set_ready_after(Some("waiter"), &waiter.invocation_id, 64)
            .expect("slow waiter");
    }

    // The mover completes through ordinary automatic drives while the waiter
    // is still waiting; read-only observation keeps working throughout.
    let report = agent
        .drive_runs_automatic(&["mover".to_owned()], 32, 2)
        .expect("drive mover");
    assert!(report.finished, "the mover finished: {report:?}");
    assert_eq!(
        agent
            .repository()
            .report("mover")
            .expect("mover report")
            .workflow_outcome
            .as_deref(),
        Some("succeeded")
    );
    assert!(
        agent
            .adapter_calls_for_run("mover")
            .iter()
            .any(|call| call.outcome == "observation"),
        "the mover actually executed"
    );
    // The waiter is untouched by the mover's execution steps.
    {
        let host = queue.lock().expect("queue");
        let view = host
            .host_view()
            .into_iter()
            .find(|job| job.node_id == "work" && job.key.starts_with("waiter/"))
            .expect("waiter job");
        assert_eq!(view.phase.as_str(), "queued");
        assert!(view.transport_completed_at_ms.is_none());
    }
    let still_pending = agent.pending_effects_for_run("waiter").expect("pending");
    assert_eq!(still_pending.len(), 1);

    // The run owner cooperatively cancels the waiting job; the in-process
    // host guarantees non-delivery, so the close is a real cancelled.
    let cancelled = agent.cancel_task(&session, "waiter").expect("cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));
    assert!(
        agent
            .adapter_calls_for_run("waiter")
            .iter()
            .all(|call| call.outcome != "observation"),
        "a cancelled waiting invocation never executed"
    );
}
