//! Round18 deferred (non-blocking) effect boundary — new dedicated target;
//! may run as a whole.
//!
//! The boundary reuses only existing contracts: a dispatched attempt keeps its
//! reducer attempt in `Started` while a deferred transport holds the job, the
//! completion closes the attempt through the canonical `TaskAttemptOutcome`
//! fact, a real deadline (an expired declared in-flight window judged against
//! committed turns) closes a guaranteed transport as cooperative cancellation
//! and an unguaranteed one through the existing lost-attempt recovery path.
//! No new opcode, journal event or runtime command is involved.
//!
//! Cases:
//! * A — a deferred dispatch returns without the result and stays pending.
//! * B — an owner-delivered completion closes the pending attempt and the run
//!   continues to its terminal through the reducer.
//! * C — duplicate, late and foreign-identity deliveries are refused as
//!   evidence and never reach the journal.
//! * D — an expired declared window with a guaranteed non-delivery closes the
//!   attempt as a cooperative cancellation (real deadline judgment, not a
//!   preset fault).
//! * E — an unknown side effect closes through the lost-attempt recovery
//!   contract; the retry happens only after the owner explicitly resolves the
//!   recovery, under the reducer's attempt budget.
//! * F — the cooperative scheduler interleaves a pending run and a settled
//!   run; the pending run is polled once per pass, never busy-polled.
//! * G — a deferred tool effect completes from an explicit settle request.
//! * H — a sealed model dispatch reserves its profile's call allowance; the
//!   reservation blocks over-admission and is released on cancellation before
//!   execution.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use af_composition::adapter::{AdapterBindingRequest, AdapterHandler, DeferredEffectQueue};
use af_composition::adapter_profile::{ProfileStore, profile_from_value, seal_profiles};
use af_composition::execute::{
    CancelDisposition, DeferredOutcome, InvocationHandler, InvocationReply, PollOutcome,
};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, CooperativeScheduler,
    PendingEffectView, WorkflowDocument, example_adapter_registry,
};
use serde_json::json;

fn model_tool_graph() -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round18-deferred-model-tool",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"}
        ]
    })
    .to_string()
}

fn tool_only_graph() -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round18-deferred-tool-only",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "work", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["work"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "work", "to_port": "in"}]
    })
    .to_string()
}

fn model_only_graph() -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round18-deferred-model-only",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}]
    })
    .to_string()
}

fn profile_document(model_budget: u64) -> serde_json::Value {
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "pa",
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {
            "default_tool": "search",
            "final_on_observation": "false",
        },
        "tool_catalog": ["search"],
        "tool_call_limit": 4,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": model_budget,
        "tool_budget": 8,
    })
}

fn assemble(text: &str) -> WorkflowDocument {
    let assembled = af_composition::user_harness::assemble_user_harness(text).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse")
}

fn bindings(rows: &[(&str, &str, &str)]) -> Vec<AgentAdapterBinding> {
    rows.iter()
        .map(|(component, adapter_id, role)| AgentAdapterBinding {
            component: (*component).to_owned(),
            adapter_id: (*adapter_id).to_owned(),
            role: (*role).to_owned(),
        })
        .collect()
}

fn deferred_session(
    queue: Arc<Mutex<DeferredEffectQueue>>,
    deadline_turns: Option<u64>,
    workflow: &WorkflowDocument,
) -> (AgentRuntime, String, String) {
    let mut agent = AgentRuntime::new(CompileWorld::load().expect("world"), {
        let mut registry = example_adapter_registry().expect("registry");
        // The graph references the builtin implementations only.
        let _ = &mut registry;
        registry
    })
    .with_deferred_effects(queue, deadline_turns);
    let definition = AgentDefinition::new(
        "round18-worker",
        "1.0.0",
        workflow.clone(),
        "task",
        "answer",
        bindings(&[
            ("model-a", "react-model", "agent"),
            ("tool-a", "echo", "tool"),
        ]),
        vec!["work".to_owned()],
    )
    .expect("definition");
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round18-worker", "1.0.0", "primary")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    (agent, instance, session)
}

fn submit(agent: &mut AgentRuntime, session: &str, task: &str, run_id: &str) {
    agent
        .submit_task(session, task, Some(run_id))
        .expect("submit task");
}

/// Advances one turn at a time until the run holds a pending deferred effect.
/// Every step is one bounded reducer advance; the loop itself is bounded.
fn advance_until_pending(
    agent: &mut AgentRuntime,
    session: &str,
    run: &str,
    max_steps: usize,
) -> Vec<PendingEffectView> {
    for _ in 0..max_steps {
        let pending = agent
            .pending_effects(session, run)
            .expect("pending effects");
        if !pending.is_empty() {
            return pending;
        }
        let progress = agent.advance_task(session, run, 1).expect("advance");
        if let Some(terminal) = progress.terminal {
            panic!("run reached {terminal:?} before any effect was dispatched");
        }
    }
    agent
        .pending_effects(session, run)
        .expect("pending effects")
}

/// Advances one turn at a time until the run reaches a terminal outcome.
fn advance_until_terminal(
    agent: &mut AgentRuntime,
    session: &str,
    run: &str,
    max_steps: usize,
) -> String {
    for _ in 0..max_steps {
        let progress = agent.advance_task(session, run, 1).expect("advance");
        if let Some(terminal) = progress.terminal {
            return terminal;
        }
    }
    panic!("run did not terminate within {max_steps} bounded advances");
}

/// Settles every pending deferred job of the run through the shared queue.
/// Returns the number of settle requests issued.
fn settle_all(agent: &AgentRuntime, session: &str, run: &str) -> usize {
    let pending = agent
        .pending_effects(session, run)
        .expect("pending effects");
    let mut settled = 0usize;
    if let Some(queue) = agent.deferred_queue() {
        let mut q = queue.lock().expect("queue");
        for view in &pending {
            if q.request_settle(Some(run), &view.invocation_id).is_ok() {
                settled += 1;
            }
        }
    }
    settled
}

/// Advances until terminal, settling pending deferred jobs as they appear.
/// This is the bounded driver loop a workbench uses: settle requests are
/// explicit, every advance is one bounded reducer turn, nothing busy-polls.
fn drive_to_terminal(
    agent: &mut AgentRuntime,
    session: &str,
    run: &str,
    max_steps: usize,
) -> String {
    for _ in 0..max_steps {
        if !agent
            .pending_effects(session, run)
            .expect("pending")
            .is_empty()
        {
            settle_all(agent, session, run);
        }
        let progress = agent.advance_task(session, run, 1).expect("advance");
        if let Some(terminal) = progress.terminal {
            return terminal;
        }
    }
    panic!("run did not terminate within {max_steps} bounded advances");
}

// ---------------------------------------------------------------------------
// Case A: a deferred dispatch returns without the result and stays pending.
// ---------------------------------------------------------------------------

#[test]
fn case_a_deferred_dispatch_stays_pending_without_blocking() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let workflow = assemble(&model_tool_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), None, &workflow);
    submit(&mut agent, &session, "research tides", "run-a");

    // The dispatch itself returns non-blockingly: no result, no terminal.
    let pending = advance_until_pending(&mut agent, &session, "run-a", 12);
    assert_eq!(pending.len(), 1, "one pending model effect");
    let view = &pending[0];
    assert_eq!(view.component, "model-a");
    assert_eq!(view.node_id, "m1");
    assert_eq!(view.attempt, 1);
    assert!(!view.invocation_id.is_empty());

    // The dispatch is visible as adapter evidence and the run is not terminal.
    let rows = agent.adapter_calls_for_run("run-a");
    assert!(
        rows.iter().any(|row| row.outcome == "deferred_dispatch"),
        "the dispatch is recorded as deferred evidence"
    );

    // A second advance neither completes nor busy-polls: the run stays parked
    // on the same pending effect with no new fact.
    let progress = agent.advance_task(&session, "run-a", 1).expect("advance");
    assert!(progress.terminal.is_none());
    assert_eq!(progress.turns_driven, 1, "one bounded turn while pending");
    assert_eq!(
        agent
            .pending_effects(&session, "run-a")
            .expect("pending")
            .len(),
        1,
        "the effect stays pending"
    );
}

// ---------------------------------------------------------------------------
// Case B: an owner-delivered completion closes the pending attempt and the
// run continues through the reducer to its terminal.
// ---------------------------------------------------------------------------

#[test]
fn case_b_owner_delivery_completes_pending_run() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let workflow = assemble(&model_tool_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), None, &workflow);
    submit(&mut agent, &session, "research tides", "run-b");

    let pending = advance_until_pending(&mut agent, &session, "run-b", 12);
    let invocation_id = pending[0].invocation_id.clone();

    // The model's legal completion is the search action envelope the tool
    // node consumes; the run continues through the real reducer afterwards.
    let receipt = agent
        .deliver_effect(
            &session,
            "run-b",
            &invocation_id,
            Some("action=tool&tool=search&args=tides".to_owned()),
            None,
        )
        .expect("deliver");
    assert!(matches!(receipt, af_composition::CompletionReceipt::Queued));

    let terminal = drive_to_terminal(&mut agent, &session, "run-b", 24);
    assert_eq!(terminal, "succeeded");

    // The completion ran through the real tool: the echo observation exists.
    let rows = agent.adapter_calls_for_run("run-b");
    assert!(
        rows.iter()
            .any(|row| row.kind == "tool" && row.outcome == "observation"),
        "the downstream tool executed after the model completed"
    );
}

// ---------------------------------------------------------------------------
// Case C: duplicate, late and foreign-identity deliveries are refused as
// evidence and never reach the journal.
// ---------------------------------------------------------------------------

#[test]
fn case_c_duplicate_late_and_foreign_deliveries_are_refused() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let workflow = assemble(&model_tool_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), None, &workflow);
    submit(&mut agent, &session, "research tides", "run-c");

    let pending = advance_until_pending(&mut agent, &session, "run-c", 12);
    let invocation_id = pending[0].invocation_id.clone();

    // A second delivery for the same pending invocation is refused: a
    // different payload is a conflicting completion, an identical payload a
    // duplicate. Neither ever reaches the journal.
    let first = agent
        .deliver_effect(
            &session,
            "run-c",
            &invocation_id,
            Some("one".to_owned()),
            None,
        )
        .expect("deliver first");
    assert!(matches!(first, af_composition::CompletionReceipt::Queued));
    let second = agent
        .deliver_effect(
            &session,
            "run-c",
            &invocation_id,
            Some("two".to_owned()),
            None,
        )
        .expect("deliver second");
    match second {
        af_composition::CompletionReceipt::Refused { disposition } => {
            assert_eq!(
                disposition, "conflicting_completion",
                "a different payload is a conflict, not a duplicate"
            );
        }
        af_composition::CompletionReceipt::Queued => {
            panic!("a conflicting delivery must be refused");
        }
    }
    let identical = agent
        .deliver_effect(
            &session,
            "run-c",
            &invocation_id,
            Some("one".to_owned()),
            None,
        )
        .expect("deliver identical duplicate");
    match identical {
        af_composition::CompletionReceipt::Refused { disposition } => {
            assert_eq!(disposition, "duplicate_inbox");
        }
        af_composition::CompletionReceipt::Queued => {
            panic!("a duplicate delivery must be refused");
        }
    }

    // A delivery naming a foreign invocation id is refused before ingress.
    let foreign = agent
        .deliver_effect(
            &session,
            "run-c",
            "bogus/invocation/id",
            Some("x".to_owned()),
            None,
        )
        .expect("deliver foreign");
    match foreign {
        af_composition::CompletionReceipt::Refused { disposition } => {
            assert_eq!(disposition, "unknown_invocation");
        }
        af_composition::CompletionReceipt::Queued => {
            panic!("a foreign identity must be refused");
        }
    }

    // The queued completion closes the model attempt; the downstream tool
    // effect keeps the run running. A further delivery for the already
    // completed invocation id is refused as evidence.
    for _ in 0..12 {
        let dispatched = agent
            .pending_effects(&session, "run-c")
            .expect("pending")
            .iter()
            .any(|view| view.node_id == "t1");
        if dispatched {
            break;
        }
        let progress = agent.advance_task(&session, "run-c", 1).expect("advance");
        assert!(
            progress.terminal.is_none(),
            "the run must still be running when the tool effect dispatches"
        );
    }
    assert!(
        agent
            .pending_effects(&session, "run-c")
            .expect("pending")
            .iter()
            .any(|view| view.node_id == "t1"),
        "the downstream tool effect dispatches after the model completed"
    );
    let late = agent
        .deliver_effect(
            &session,
            "run-c",
            &invocation_id,
            Some("late".to_owned()),
            None,
        )
        .expect("deliver late while running");
    match late {
        af_composition::CompletionReceipt::Refused { disposition } => {
            assert_eq!(disposition, "already_completed");
        }
        af_composition::CompletionReceipt::Queued => {
            panic!("a late delivery must be refused");
        }
    }
    // The refusals exist as delivery evidence while the run is running.
    let log = agent
        .effect_delivery_log(&session, "run-c")
        .expect("delivery log");
    let dispositions: Vec<&str> = log.iter().map(|row| row.disposition).collect();
    assert!(dispositions.contains(&"queued"));
    assert!(dispositions.contains(&"duplicate_inbox"));
    assert!(dispositions.contains(&"unknown_invocation"));
    assert!(dispositions.contains(&"already_completed"));

    let terminal = drive_to_terminal(&mut agent, &session, "run-c", 24);
    assert_eq!(terminal, "succeeded");
}

// ---------------------------------------------------------------------------
// Case D: an expired declared window with a guaranteed non-delivery closes
// the attempt as a cooperative cancellation. The timeout is a real deadline
// judgment against committed turns, not a preset fault.
// ---------------------------------------------------------------------------

#[test]
fn case_d_real_deadline_timeout_cancels_guaranteed_transport() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let workflow = assemble(&model_only_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), Some(2), &workflow);
    submit(&mut agent, &session, "research tides", "run-d");

    let pending = advance_until_pending(&mut agent, &session, "run-d", 12);
    let invocation_id = pending[0].invocation_id.clone();
    let dispatched_turn = pending[0].dispatched_turn;
    assert_eq!(
        pending[0].deadline_turn,
        Some(dispatched_turn + 2),
        "the declared window is recorded on the pending view"
    );

    // No result ever arrives; the deadline expires and the attempt closes as
    // cooperatively cancelled.
    let terminal = advance_until_terminal(&mut agent, &session, "run-d", 24);
    assert_eq!(terminal, "cancelled");

    // A result delivered after the close cannot reach the closed run at all:
    // the delivery is rejected and nothing is journaled.
    let late = agent.deliver_effect(
        &session,
        "run-d",
        &invocation_id,
        Some("late".to_owned()),
        None,
    );
    assert!(
        late.is_err(),
        "a delivery to a closed run must be rejected, got {late:?}"
    );
}

// ---------------------------------------------------------------------------
// Case E: an unknown side effect closes through the lost-attempt recovery
// contract. The retry happens only after the owner explicitly resolves the
// recovery, under the reducer's attempt budget.
// ---------------------------------------------------------------------------

#[test]
fn case_e_timeout_unknown_gates_recovery_and_retry() {
    let queue = Arc::new(Mutex::new(
        DeferredEffectQueue::new().declaring_unknown_side_effects(),
    ));
    let workflow = assemble(&model_only_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), Some(1), &workflow);
    submit(&mut agent, &session, "research tides", "run-e");

    let pending = advance_until_pending(&mut agent, &session, "run-e", 12);
    let occurrence = pending[0].occurrence.clone();

    // The deadline expires with an unguaranteed transport: the attempt is
    // Unknown and the run enters mandatory recovery, never a blind retry.
    for _ in 0..8 {
        if agent
            .pending_effects(&session, "run-e")
            .expect("pending")
            .is_empty()
        {
            break;
        }
        agent.advance_task(&session, "run-e", 1).expect("advance");
    }
    assert!(
        agent
            .repository()
            .terminal_of("run-e")
            .expect("terminal")
            .is_none(),
        "a lost attempt never terminalizes the run on its own"
    );
    let attempts = agent.repository().attempts("run-e").expect("attempts");
    assert_eq!(attempts.len(), 1, "exactly one attempt was started");
    assert!(
        agent
            .pending_effects(&session, "run-e")
            .expect("pending")
            .is_empty(),
        "no retry is scheduled while the recovery is open"
    );

    // A result delivered for the lost attempt is late: refused as evidence
    // while the run is still running, never journaled.
    let lost_invocation = pending[0].invocation_id.clone();
    let late = agent
        .deliver_effect(
            &session,
            "run-e",
            &lost_invocation,
            Some("recovered".to_owned()),
            None,
        )
        .expect("deliver to running run");
    match late {
        af_composition::CompletionReceipt::Refused { disposition } => {
            assert_eq!(disposition, "late_after_close");
        }
        af_composition::CompletionReceipt::Queued => {
            panic!("a result for a lost attempt must be refused");
        }
    }

    // The run stalls in recovery; the owner explicitly closes it.
    let resolved = agent
        .resolve_effect_recovery(&session, "run-e", &occurrence, 1)
        .expect("resolve");
    assert!(resolved, "the recovery of the lost attempt closes");

    // The reducer's own retry decision schedules attempt 2, which dispatches
    // again and completes from a settle request.
    let pending2 = advance_until_pending(&mut agent, &session, "run-e", 12);
    assert_eq!(pending2.len(), 1, "attempt 2 dispatches as a new effect");
    assert_eq!(pending2[0].attempt, 2, "the retry is reducer attempt 2");
    let invocation2 = pending2[0].invocation_id.clone();
    {
        let mut q = queue.lock().expect("queue");
        q.request_settle(Some("run-e"), &invocation2)
            .expect("settle attempt 2");
    }
    let terminal = advance_until_terminal(&mut agent, &session, "run-e", 24);
    assert_eq!(terminal, "succeeded");

    let attempts = agent.repository().attempts("run-e").expect("attempts");
    assert_eq!(attempts.len(), 2, "the retry is a distinct reducer attempt");
}

// ---------------------------------------------------------------------------
// Case F: the cooperative scheduler interleaves a pending run and a settled
// run. The pending run is polled once per pass, never busy-polled.
// ---------------------------------------------------------------------------

#[test]
fn case_f_scheduler_interleaves_pending_and_settled_runs() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let workflow = assemble(&model_tool_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), None, &workflow);
    let mut scheduler = CooperativeScheduler::new(2).expect("scheduler");
    scheduler
        .submit(&mut agent, &session, "task alpha")
        .expect("submit alpha");
    let run_b = scheduler
        .submit(&mut agent, &session, "task beta")
        .expect("submit beta");

    // Both runs dispatch their model effect and stay pending.
    let mut pending_a = Vec::new();
    let mut pending_b = Vec::new();
    for _ in 0..12 {
        if pending_a.is_empty() || pending_b.is_empty() {
            scheduler.step(&mut agent).expect("step");
            pending_a = agent
                .pending_effects(&session, &scheduler.tasks()[0].run_id)
                .unwrap_or_default();
            pending_b = agent.pending_effects(&session, &run_b).unwrap_or_default();
        } else {
            break;
        }
    }
    assert!(!pending_a.is_empty(), "run alpha holds a pending effect");
    assert!(!pending_b.is_empty(), "run beta holds a pending effect");

    // Only beta is settled. Its run completes while alpha keeps waiting.
    {
        let mut q = queue.lock().expect("queue");
        q.request_settle(Some(&run_b), &pending_b[0].invocation_id)
            .expect("settle beta");
    }
    for _ in 0..16 {
        let terminal = agent.repository().terminal_of(&run_b).expect("terminal b");
        if terminal.is_some() {
            break;
        }
        let pending_b = agent.pending_effects(&session, &run_b).expect("pending b");
        if !pending_b.is_empty() {
            let mut q = queue.lock().expect("queue");
            for view in &pending_b {
                q.request_settle(Some(&run_b), &view.invocation_id)
                    .expect("settle beta job");
            }
        }
        scheduler.step(&mut agent).expect("step");
    }
    let terminal_b = agent
        .repository()
        .terminal_of(&run_b)
        .expect("terminal b")
        .expect("beta reached a terminal outcome");
    assert_eq!(terminal_b, "succeeded");
    let run_a = scheduler.tasks()[0].run_id.clone();
    assert!(
        agent
            .repository()
            .terminal_of(&run_a)
            .expect("terminal a")
            .is_none(),
        "alpha is still waiting for its effect"
    );
    // The scheduler reports the pending run distinctly: one bounded advance
    // per pass, never busy-polled, state derived from the run's dispatch
    // records.
    {
        let task_a = scheduler
            .tasks()
            .into_iter()
            .find(|task| task.run_id == run_a)
            .expect("alpha task");
        assert_eq!(
            task_a.state.as_str(),
            "waiting_for_effect",
            "alpha is reported as waiting_for_effect"
        );
    }
    assert!(
        !agent
            .pending_effects(&session, &run_a)
            .expect("pending a")
            .is_empty(),
        "alpha's effect stays pending"
    );

    // Settling alpha lets it complete too — the wake-up touches only its own
    // run, occurrence and attempt.
    for _ in 0..24 {
        let terminal = agent.repository().terminal_of(&run_a).expect("terminal a");
        if terminal.is_some() {
            break;
        }
        let pending_a = agent.pending_effects(&session, &run_a).expect("pending a");
        if !pending_a.is_empty() {
            let mut q = queue.lock().expect("queue");
            for view in &pending_a {
                q.request_settle(Some(&run_a), &view.invocation_id)
                    .expect("settle alpha job");
            }
        }
        scheduler.step(&mut agent).expect("step");
    }
    let terminal_a = agent
        .repository()
        .terminal_of(&run_a)
        .expect("terminal a")
        .expect("alpha reached a terminal outcome");
    assert_eq!(terminal_a, "succeeded");
}

// ---------------------------------------------------------------------------
// Case G: a deferred tool effect completes from an explicit settle request.
// ---------------------------------------------------------------------------

#[test]
fn case_g_deferred_tool_effect_completes_from_settle() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let workflow = assemble(&tool_only_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), None, &workflow);
    submit(&mut agent, &session, "echo me", "run-g");

    let pending = advance_until_pending(&mut agent, &session, "run-g", 12);
    assert_eq!(pending[0].component, "tool-a", "the tool effect defers");
    let invocation_id = pending[0].invocation_id.clone();

    // The explicit settle request executes the queued tool invocation at the
    // handler's next bounded poll.
    {
        let mut q = queue.lock().expect("queue");
        q.request_settle(Some("run-g"), &invocation_id)
            .expect("settle tool job");
    }
    let terminal = advance_until_terminal(&mut agent, &session, "run-g", 24);
    assert_eq!(terminal, "succeeded");
    let rows = agent.adapter_calls_for_run("run-g");
    assert!(
        rows.iter()
            .any(|row| row.kind == "tool" && row.outcome == "observation"),
        "the tool executed at the poll"
    );
}

// ---------------------------------------------------------------------------
// Case H: a sealed model dispatch reserves its profile's call allowance; the
// reservation blocks over-admission and is released on cancellation before
// execution. An executed dispatch converts the reservation into a consumed
// call exactly once.
// ---------------------------------------------------------------------------

#[test]
fn case_h_profile_reservation_blocks_release_and_converts_once() {
    let build = |budget: u64| -> (AdapterHandler, String, Arc<Mutex<DeferredEffectQueue>>) {
        let registry = example_adapter_registry().expect("registry");
        let snapshot = registry
            .bind(&[AdapterBindingRequest {
                component: "model-a",
                adapter_id: "react-model",
                role: "agent",
            }])
            .expect("bind");
        let profile = profile_from_value(&profile_document(budget), &registry).expect("profile");
        let mut store = ProfileStore::new();
        store.register(profile).expect("register profile");
        let mut component_adapters = BTreeMap::new();
        component_adapters.insert("model-a".to_owned(), "react-model".to_owned());
        let admission = seal_profiles(
            &store,
            &registry,
            &[("model-a", "pa", "1.0.0")],
            &component_adapters,
        )
        .expect("seal");
        let digest = admission
            .seals
            .get("model-a")
            .expect("seal present")
            .profile_digest
            .clone();
        let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
        let decision_log = Arc::new(Mutex::new(Vec::new()));
        let handler = AdapterHandler::with_fallback_and_profiles(
            &registry,
            snapshot,
            Arc::new(BTreeMap::new()),
            Some(admission),
            decision_log,
        )
        .expect("handler")
        .with_deferred_effects(queue.clone(), None);
        (handler, digest, queue)
    };

    let request = |occurrence: &str| af_composition::execute::InvocationRequest {
        occurrence: occurrence.to_owned(),
        node_id: "m1".to_owned(),
        component: "model-a".to_owned(),
        role: "agent",
        attempt: 1,
        inputs: BTreeMap::from([("in".to_owned(), format!("task {occurrence}"))]),
    };

    // Phase 1 — the reservation blocks over-admission and a dispatch refusal
    // consumes its call slot like the synchronous fault branch.
    {
        let (mut handler, digest, _queue) = build(2);
        let a = request("occ-1");
        let b = request("occ-2");
        assert!(matches!(
            handler.submit(&a),
            DeferredOutcome::Pending {
                deadline_turns: None
            }
        ));
        assert!(matches!(
            handler.submit(&b),
            DeferredOutcome::Pending {
                deadline_turns: None
            }
        ));
        assert_eq!(handler.profile_model_pending().get(&digest), Some(&2));
        assert!(!handler.profile_model_calls().contains_key(&digest));
        match handler.submit(&request("occ-3")) {
            DeferredOutcome::Ready(InvocationReply::Failed {
                failure: Some(ref failure),
            }) => {
                assert!(
                    failure.ends_with("AdapterCapability"),
                    "the over-admission refusal maps to the capability fault, got {failure}"
                );
            }
            other => panic!("the third dispatch must be refused, got {other:?}"),
        }
        assert_eq!(
            handler.profile_model_calls().get(&digest),
            None,
            "the refusal stays a separate evidence row, not a second actual-call charge"
        );
        assert_eq!(
            handler.profile_model_pending().get(&digest),
            Some(&2),
            "the refusal does not release the reservations"
        );
    }

    // Phase 2 — cancelling a pending dispatch before execution releases its
    // reserved allowance, which admits a new dispatch again.
    {
        let (mut handler, digest, queue) = build(2);
        let a = request("occ-1");
        assert!(matches!(
            handler.submit(&a),
            DeferredOutcome::Pending { .. }
        ));
        let disposition = handler.cancel_pending(&a);
        assert_eq!(
            disposition,
            CancelDisposition::Cancelled,
            "an in-process undelivered job can guarantee non-delivery"
        );
        assert_eq!(
            handler.profile_model_pending().get(&digest),
            Some(&0),
            "the cancelled dispatch released its allowance"
        );
        assert!(!handler.profile_model_calls().contains_key(&digest));
        assert!(matches!(
            handler.submit(&request("occ-2")),
            DeferredOutcome::Pending { .. }
        ));
        assert_eq!(handler.profile_model_pending().get(&digest), Some(&1));

        // Phase 3 — the host's explicit execution step (never the poll)
        // converts its reservation into exactly one consumed call, and the
        // released slot admits work again.
        {
            let mut q = queue.lock().expect("queue");
            q.request_settle(
                None,
                &af_composition::adapter::invocation_key(&["occ-2", "m1", "1"]),
            )
            .expect("settle occ-2");
        }
        assert_eq!(
            handler.execute_due(8),
            1,
            "the settle request executes through the host execution step"
        );
        assert!(matches!(
            handler.poll(&request("occ-2")),
            PollOutcome::Delivered(_)
        ));
        assert_eq!(
            handler.profile_model_pending().get(&digest),
            Some(&0),
            "the executed dispatch released its reservation"
        );
        assert_eq!(
            handler.profile_model_calls().get(&digest),
            Some(&1),
            "the executed dispatch consumed exactly one call"
        );
        assert!(matches!(
            handler.submit(&request("occ-3")),
            DeferredOutcome::Pending { .. }
        ));
        assert_eq!(handler.profile_model_pending().get(&digest), Some(&1));
    }
}

// ---------------------------------------------------------------------------
// Case I: cancelling a run with a pending deferred effect. A guaranteed
// transport closes the attempt as cooperatively cancelled; a late delivery
// can never reach the closed run.
// ---------------------------------------------------------------------------

#[test]
fn case_i_run_cancel_closes_pending_effect_honestly() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let workflow = assemble(&model_only_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), None, &workflow);
    submit(&mut agent, &session, "research tides", "run-i");

    let pending = advance_until_pending(&mut agent, &session, "run-i", 12);
    let invocation_id = pending[0].invocation_id.clone();

    let cancelled = agent.cancel_task(&session, "run-i").expect("cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));

    // A result delivered afterwards cannot reach the closed run.
    let late = agent.deliver_effect(
        &session,
        "run-i",
        &invocation_id,
        Some("late".to_owned()),
        None,
    );
    assert!(late.is_err(), "a delivery to a closed run must be rejected");
}

// ---------------------------------------------------------------------------
// Case J: cancelling a run whose transport cannot guarantee termination
// keeps the attempt Unknown: the run enters the lost-attempt recovery instead
// of claiming a safe cancellation, and only an explicit owner resolution
// lets the reducer retry.
// ---------------------------------------------------------------------------

#[test]
fn case_j_cancel_with_unguaranteed_transport_keeps_budget_consumed() {
    let queue = Arc::new(Mutex::new(
        DeferredEffectQueue::new().declaring_unknown_side_effects(),
    ));
    let workflow = assemble(&model_tool_graph());
    let (mut agent, _instance, session) = deferred_session(queue.clone(), None, &workflow);
    submit(&mut agent, &session, "research tides", "run-j");

    let pending = advance_until_pending(&mut agent, &session, "run-j", 12);
    assert_eq!(pending.len(), 1);

    // The unguaranteed transport cannot prove termination, so the Started
    // attempt enters the frozen lost-attempt recovery: the run holds in
    // RecoveryBlocked instead of claiming a safe cancellation, and no result
    // is fabricated. Exactly one attempt was started; the cancel never
    // dispatched more work.
    let held = agent.cancel_task(&session, "run-j").expect("cancel");
    assert!(
        held.terminal.is_none(),
        "an Unknown attempt must be explicitly recovered before cancellation may proceed"
    );
    let attempts_after_cancel = agent.repository().attempts("run-j").expect("attempts");
    assert_eq!(attempts_after_cancel.len(), 1);

    // The explicit owner resolution closes the Unknown; the reducer's own
    // retry decision schedules the follow-up attempt under its attempt
    // budget, and the first attempt's allowance stays conservatively
    // consumed.
    let resolved = agent
        .resolve_effect_recovery_for_run("run-j", &pending[0].occurrence, 1)
        .expect("resolve recovery");
    assert!(
        resolved,
        "the lost attempt requires exactly this resolution"
    );
    let attempts_after_recovery = agent.repository().attempts("run-j").expect("attempts");
    assert_eq!(
        attempts_after_recovery.len(),
        2,
        "the retry is the reducer's own new attempt, not a replay of the first"
    );

    // With no Unknown attempt left, the cancellation proceeds to the
    // canonical cancelled terminal.
    let cancelled = agent.cancel_task(&session, "run-j").expect("cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));

    // A delivery afterwards cannot reach the closed run.
    let late = agent.deliver_effect(
        &session,
        "run-j",
        &pending[0].invocation_id,
        Some("late".to_owned()),
        None,
    );
    assert!(late.is_err(), "a delivery to a closed run must be rejected");
}
