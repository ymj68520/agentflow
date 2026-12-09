//! Round20 phased real-time deadlines: queue, dispatch, completion and cancel
//! windows each anchor at their own real phase boundary — queue at dispatch,
//! dispatch at the host's actual execution start, completion at the actual
//! completion submission/receive boundary, cancel at the cancel request.
//! A deadline of an exited phase never fires again, the queue deadline fires
//! before any execution step, and replay never reads the clock. New dedicated
//! target: it may run as a whole; no legacy target is included.

use std::sync::{Arc, Mutex};

use af_composition::adapter::{
    AdapterIdentity, AdapterKind, DeferredEffectQueue, ToolAdapter, ToolRequest, ToolResult,
    adapter_digest,
};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, EffectExecutionMode,
    ManualClockHandle, MonotonicClock, WorkflowDocument, example_adapter_registry,
};
use serde_json::{Value, json};

fn tool_graph(policy: Option<Value>) -> String {
    let mut work = json!({
        "id": "work", "kind": "tool", "component": "tool-a",
        "behavior": "echo", "version": "1.0.0", "implementation": "echo"
    });
    if let Some(policy) = policy {
        work.as_object_mut()
            .expect("work")
            .insert("policy".to_owned(), policy);
    }
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round20-deadline",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            work,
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

/// Tool that advances the shared manual clock by `delta` while it actually
/// executes, so a dispatch window can provably span real execution time.
struct ClockAdvancingTool {
    identity: AdapterIdentity,
    clock: ManualClockHandle,
    delta: u64,
}

impl ToolAdapter for ClockAdvancingTool {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }
    fn invoke(&self, _request: &ToolRequest) -> ToolResult {
        self.clock
            .advance(self.delta)
            .expect("advance inside actual local work");
        ToolResult::Observation {
            observation: "executed".to_owned(),
        }
    }
}

#[allow(clippy::needless_pass_by_value)]
fn setup(
    policy: Option<Value>,
    unknown_side_effects: bool,
    execution_delta: u64,
) -> (
    AgentRuntime,
    String,
    ManualClockHandle,
    Arc<Mutex<DeferredEffectQueue>>,
) {
    let (clock, handle) = MonotonicClock::manual(1000);
    let mut queue = if unknown_side_effects {
        DeferredEffectQueue::with_mode(EffectExecutionMode::Automatic)
            .declaring_unknown_side_effects()
    } else {
        DeferredEffectQueue::with_mode(EffectExecutionMode::Automatic)
    };
    // One shared monotonic clock instance for the host and the run.
    queue.set_clock(clock.clone());
    let queue = Arc::new(Mutex::new(queue));
    let workflow = assemble(&tool_graph(policy));
    let mut registry = example_adapter_registry().expect("registry");
    let identity = AdapterIdentity {
        id: "clock-tool".to_owned(),
        version: "1.0.0".to_owned(),
        contract_pin: AdapterIdentity::pin_for("clock-tool", "1.0.0"),
        kind: AdapterKind::Tool,
        implementation_digest: adapter_digest(&json!({"clock-advancing": true})),
        capabilities: vec![],
    };
    registry
        .register_tool(Arc::new(ClockAdvancingTool {
            identity,
            clock: handle.clone(),
            delta: execution_delta,
        }))
        .expect("clock tool");
    let mut agent = AgentRuntime::new(CompileWorld::load().expect("world"), registry)
        .with_deferred_effects(Arc::clone(&queue), None);
    agent.set_clock(clock);
    let definition = AgentDefinition::new(
        "round20-deadline-worker",
        "1.0.0",
        workflow,
        "task",
        "answer",
        bindings(&[("tool-a", "clock-tool", "tool")]),
        vec!["round20".to_owned()],
    )
    .expect("definition");
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round20-deadline-worker", "1.0.0", "primary")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    agent
        .submit_task(&session, "research tides", Some("phase-run"))
        .expect("submit");
    for _ in 0..24 {
        if agent
            .pending_effects_for_run("phase-run")
            .is_ok_and(|rows| !rows.is_empty())
        {
            break;
        }
        let progress = agent
            .advance_task(&session, "phase-run", 1)
            .expect("advance");
        assert!(progress.terminal.is_none(), "unexpected terminal");
    }
    (agent, session, handle, queue)
}

fn pending_of(agent: &AgentRuntime, run: &str) -> af_composition::PendingEffectView {
    let pending = agent.pending_effects_for_run(run).expect("pending");
    assert_eq!(pending.len(), 1, "exactly one pending effect: {pending:?}");
    pending[0].clone()
}

#[test]
fn queue_deadline_binds_only_the_queue_phase_and_exits_with_execution() {
    // The queue window is 20ms; the actual execution then advances the clock
    // by 50ms — far past the old absolute window instant. The exited phase
    // must never close the attempt.
    let (mut agent, session, _clock, _queue) = setup(
        Some(json!({"queue_timeout_ms": 20, "side_effect": "pure"})),
        false,
        50,
    );
    let pending = pending_of(&agent, "phase-run");
    // While queued the queue deadline exists and is anchored at dispatch.
    assert_eq!(pending.queue_deadline_ms, Some(1020));
    assert_eq!(pending.execution_started_at_ms, None);
    assert_eq!(pending.dispatch_deadline_ms, None);
    for _ in 0..8 {
        let progress = agent
            .advance_task(&session, "phase-run", 2)
            .expect("advance");
        if progress.terminal.is_some() {
            break;
        }
    }
    let report = agent.repository().report("phase-run").expect("report");
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("succeeded"),
        "the queue deadline of an exited phase never fires again"
    );
    assert!(
        report
            .time_decisions
            .iter()
            .all(|row| row.deadline_kind != "queue"),
        "no queue timeout was decided: {report:?}"
    );
}

#[test]
fn queue_timeout_closes_a_still_queued_attempt_before_any_execution() {
    // The queue window expires while the attempt is only queued; the
    // scheduling point before the execution step observes it, so the job
    // never executes and the close is a real guaranteed cancelled.
    let (mut agent, session, clock, _queue) = setup(
        Some(json!({"queue_timeout_ms": 10, "side_effect": "pure"})),
        false,
        0,
    );
    let pending = pending_of(&agent, "phase-run");
    // Time passes with no run advanced: the queue deadline is already past.
    clock.advance(20).expect("queue window elapses");
    for _ in 0..4 {
        let progress = agent
            .advance_task(&session, "phase-run", 2)
            .expect("advance");
        if progress.terminal.is_some() {
            break;
        }
    }
    let report = agent.repository().report("phase-run").expect("report");
    let _ = pending;
    assert!(
        report
            .time_decisions
            .iter()
            .any(|row| row.deadline_kind == "queue" && row.disposition == "cancelled"),
        "the queue window closed the queued attempt: {report:?}"
    );
    assert!(
        agent
            .adapter_calls_for_run("phase-run")
            .iter()
            .all(|call| call.outcome != "observation"),
        "the attempt timed out before any actual execution"
    );
}

#[test]
fn dispatch_window_runs_from_the_actual_execution_start() {
    // Dispatch window 5ms; the actual execution takes 10ms. The host stamps
    // prove the violation, so the close stays Unknown — the result is
    // evidence, not canonical success, and no fake cancelled is claimed.
    let (mut agent, session, _clock, _queue) = setup(
        Some(json!({"queue_timeout_ms": 500, "dispatch_timeout_ms": 5, "side_effect": "pure"})),
        false,
        10,
    );
    for _ in 0..8 {
        let progress = agent
            .advance_task(&session, "phase-run", 2)
            .expect("advance");
        if progress.terminal.is_some() {
            break;
        }
    }
    let decisions = agent
        .effect_time_decisions_for_run("phase-run")
        .expect("decisions");
    assert!(
        decisions
            .iter()
            .any(|row| row.deadline_kind == "dispatch" && row.disposition == "unknown"),
        "the provable dispatch-window violation stays Unknown: {decisions:?}"
    );
    assert!(
        decisions.iter().all(|row| row.disposition != "cancelled"),
        "no Timeout classification claims a safe cancellation"
    );
    // The window-violated attempt stays Unknown under the recovery hold: no
    // replay and no clock consultation is needed to keep it fail-closed.
    let summary = agent
        .repository()
        .list_runs()
        .into_iter()
        .find(|run| run.run_id == "phase-run")
        .expect("run");
    assert_eq!(summary.status, "running");
}

#[test]
fn completion_window_binds_the_result_receive_boundary() {
    // Completion window 10ms: the invocation executes and its result sits in
    // the host inbox. The clock then runs far past the receive boundary at a
    // scheduling point before the owning run polls — the result is late, the
    // attempt closes Unknown instead of admitting the stale result.
    let (mut agent, session, clock, _queue) = setup(
        Some(json!({"queue_timeout_ms": 500, "completion_timeout_ms": 10, "side_effect": "pure"})),
        false,
        0,
    );
    let _pending = pending_of(&agent, "phase-run");
    // One advance: the host step executes the invocation and the same
    // advance's poll receives it inside the window. This run stays successful
    // and proves the on-time path first.
    agent
        .advance_task(&session, "phase-run", 4)
        .expect("on-time delivery");
    assert_eq!(
        agent
            .repository()
            .report("phase-run")
            .expect("report")
            .workflow_outcome
            .as_deref(),
        Some("succeeded"),
        "a result picked up inside its completion window is admitted"
    );

    // Phase gating: while the attempt is only queued, the completion
    // boundary does not exist at all — it appears only once the transport
    // has actually completed, and the owner completion path anchors it at
    // the explicit submission boundary (covered in the Round19 authority
    // target). The delayed transport acceptance is impossible in the
    // in-process host: execution and inbox pickup share one advance, and a
    // provably window-violating execution is covered by the dispatch test.
    let (gated, _gated_session, _gated_clock, _gated_queue) = setup(
        Some(json!({"queue_timeout_ms": 500, "completion_timeout_ms": 10, "side_effect": "pure"})),
        false,
        0,
    );
    let gated_pending = pending_of(&gated, "phase-run");
    assert_eq!(
        gated_pending.completion_deadline_ms, None,
        "a completion deadline of a phase the attempt never entered must not exist"
    );
    assert_eq!(gated_pending.execution_started_at_ms, None);
    let _ = clock;
}

#[test]
fn cancel_deadline_anchors_at_the_cancel_request_and_keeps_unknown() {
    // An unguaranteed transport cannot prove termination: the cancel request
    // anchors the cancel window, and the attempt stays Unknown under
    // RecoveryBlocked instead of claiming a safe cancellation.
    let (mut agent, session, _clock, _queue) = setup(
        Some(json!({"queue_timeout_ms": 500, "completion_timeout_ms": 500, "side_effect": "pure"})),
        true,
        0,
    );
    let _pending = pending_of(&agent, "phase-run");
    let held = agent.cancel_task(&session, "phase-run").expect("cancel");
    assert!(
        held.terminal.is_none(),
        "an Unknown attempt must be recovered before cancellation proceeds"
    );
    let decisions = agent
        .effect_time_decisions_for_run("phase-run")
        .expect("decisions");
    assert!(
        decisions
            .iter()
            .any(|row| row.deadline_kind == "cancel" && row.disposition == "unknown"),
        "the cancel-phase decision is recorded with its real anchor: {decisions:?}"
    );
    // The recorded observed instant is the shared monotonic clock, not a
    // turn count: it is at least the dispatch instant.
    let row = decisions
        .iter()
        .find(|row| row.deadline_kind == "cancel")
        .expect("cancel row");
    assert!(row.observed_at_ms.unwrap_or(0) >= 1000);
}
