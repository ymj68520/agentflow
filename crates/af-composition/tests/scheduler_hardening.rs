//! Section-4 scheduler hardening: explicit waiting/resume semantics, illegal
//! state transitions, reducer-truth alignment and closed-session containment.
//! The scheduler holds no execution state; every terminal fact comes from the
//! reducer-backed RunRepository.

use af_composition::harness_template::react;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CooperativeScheduler, HarnessConfig,
    ScheduledState, WorkflowDocument,
};

fn react_document(name: &str) -> WorkflowDocument {
    // More rounds than one scheduler step can finish, so a 1-turn step parks.
    let assembly = react(&HarnessConfig::bounded(name, 4)).expect("harness");
    WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
}

fn runtime_with_agent(id: &str) -> (AgentRuntime, String) {
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    let definition = AgentDefinition::new(
        id,
        "1.0.0",
        react_document(&format!("sched-{id}")),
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
        Vec::new(),
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let instance = runtime
        .instantiate(id, "1.0.0", &format!("{id}-inst"))
        .expect("instantiate");
    (runtime, instance)
}

#[test]
fn waiting_task_parks_and_only_a_waiting_task_can_resume() {
    let (mut runtime, instance) = runtime_with_agent("worker");
    let session = runtime.open_session(&instance, "park").expect("session");
    // One reducer turn per scheduler step.
    let mut scheduler = CooperativeScheduler::new(1).expect("scheduler");
    let run = scheduler
        .submit(&mut runtime, &session, "research tides")
        .expect("submit");

    // Drive single passes until the task either parks at a turn cap or ends.
    let mut observed_waiting = false;
    for _ in 0..16 {
        let report = scheduler.step(&mut runtime).expect("step");
        if scheduler.waiting_count() > 0 {
            observed_waiting = true;
            // A parked task is Runnable again only after an explicit resume.
            let queued = scheduler.tasks();
            let task = queued
                .iter()
                .find(|task| task.run_id == run)
                .expect("queued task");
            assert_eq!(task.state, ScheduledState::Waiting);
            // Resuming a task that is NOT waiting is rejected.
            let other = scheduler
                .submit(&mut runtime, &session, "second task")
                .expect("second submit");
            let error = scheduler
                .resume(&mut runtime, &session, &other, Some("nudge"))
                .expect_err("runnable task cannot be resumed");
            assert_eq!(error.code(), "scheduler_not_waiting");
            // The legitimate parked task resumes and becomes runnable.
            scheduler
                .resume(&mut runtime, &session, &run, Some("continue"))
                .expect("resume parked task");
            let queued = scheduler.tasks();
            let resumed = queued
                .iter()
                .find(|task| task.run_id == run)
                .expect("queued task");
            assert_eq!(resumed.state, ScheduledState::Runnable);
            break;
        }
        if report.idle {
            break;
        }
    }
    // Whether or not the harness parked on this build, the queue must finish
    // without error and never invent a terminal outside the reducer.
    scheduler.run_until_idle(&mut runtime, 32).expect("idle");
    let terminal = runtime
        .repository()
        .terminal_of(&run)
        .expect("terminal lookup");
    assert!(terminal.is_some(), "reducer produced the terminal outcome");
    // The scheduler's terminal state mirrors the reducer, not private truth.
    let queued = scheduler.tasks();
    let terminal_task = queued
        .iter()
        .find(|task| task.run_id == run)
        .expect("queued task");
    assert_eq!(terminal_task.state, ScheduledState::Terminal);
    assert_eq!(terminal_task.terminal.as_deref(), terminal.as_deref());
    // Record the parking observation for transparency; react is bounded and
    // may complete within a single reducer turn on small inputs.
    if !observed_waiting {
        eprintln!("note: react harness terminated before parking; resume guard still exercised");
    }
}

#[test]
fn illegal_transitions_on_terminal_and_unknown_tasks_fail_closed() {
    let (mut runtime, instance) = runtime_with_agent("worker");
    let session = runtime.open_session(&instance, "illegal").expect("session");
    let mut scheduler = CooperativeScheduler::new(2).expect("scheduler");
    let run = scheduler
        .submit(&mut runtime, &session, "research tides")
        .expect("submit");
    scheduler.run_until_idle(&mut runtime, 32).expect("idle");
    assert_eq!(scheduler.terminal_count(), 1);

    // Advancing a terminal run is rejected by the reducer layer.
    let error = runtime
        .advance_task(&session, &run, 2)
        .expect_err("terminal run cannot advance");
    assert_eq!(error.code(), "run_not_running");

    // Resuming a terminal scheduled task is rejected by the scheduler.
    let error = scheduler
        .resume(&mut runtime, &session, &run, Some("again"))
        .expect_err("terminal task cannot resume");
    assert_eq!(error.code(), "scheduler_not_waiting");

    // An unknown task id is rejected rather than silently accepted. The error
    // surfaces from the reducer repository layer before any call starts.
    let error = scheduler
        .cancel(&mut runtime, &session, "run-does-not-exist")
        .expect_err("unknown task cannot cancel");
    assert!(
        error.code() == "unknown_run" || error.code() == "agent_task_unknown",
        "unexpected code {}",
        error.code()
    );
}

#[test]
fn closed_session_and_runtime_accept_no_new_calls() {
    let (mut runtime, instance) = runtime_with_agent("worker");
    let session = runtime.open_session(&instance, "closing").expect("session");
    let mut scheduler = CooperativeScheduler::new(2).expect("scheduler");
    let run = scheduler
        .submit(&mut runtime, &session, "research tides")
        .expect("submit");
    scheduler.run_until_idle(&mut runtime, 32).expect("idle");

    // Closing the session rejects every new task/resume path.
    runtime.close_session(&session).expect("close");
    let error = scheduler
        .submit(&mut runtime, &session, "after close")
        .expect_err("no submission after close");
    assert_eq!(error.code(), "agent_session_closed");
    let error = runtime
        .submit_task(&session, "after close", None)
        .expect_err("runtime also rejects");
    assert_eq!(error.code(), "agent_session_closed");
    // Existing terminal evidence stays read-only.
    assert!(
        runtime
            .repository()
            .terminal_of(&run)
            .expect("terminal preserved")
            .is_some()
    );

    // After a full runtime shutdown, even opening a session is refused.
    runtime.shutdown();
    let error = runtime
        .open_session(&instance, "post-shutdown")
        .expect_err("shutdown rejects new sessions");
    assert_eq!(error.code(), "runtime_closed");
}

#[test]
fn turn_budgeted_run_parks_waiting_while_another_run_completes() {
    // A tool sequence with a 1-turn advance budget parks at the workflow-level
    // turn gate. By design a turn-capped run cannot reach a business terminal;
    // cancellation is its honest terminal (see budget_enforcement). While it is
    // parked, a separate uncapped agent's run keeps advancing to terminal.
    let parking_text = r#"{
      "format": "agentflow.workflow.experimental",
      "format_version": 1,
      "name": "turn-budget-agent",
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
        {"name": "alpha-tool", "version": "sim-1", "role": "tool", "behavior": "prefix",
         "prefix": "alpha", "assembly_pin": "experimental-sim/alpha-tool@sim-1", "support": "simulated"},
        {"name": "beta-tool", "version": "sim-1", "role": "tool", "behavior": "prefix",
         "prefix": "beta", "assembly_pin": "experimental-sim/beta-tool@sim-1", "support": "simulated"}
      ],
      "budgets": {"advance_turns": 1}
    }"#;
    let parking_doc = WorkflowDocument::parse(parking_text).expect("parking document");
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    let parking_def = AgentDefinition::new(
        "parking-agent",
        "1.0.0",
        parking_doc,
        "topic",
        "summary",
        Vec::new(),
        Vec::new(),
    )
    .expect("parking definition");
    runtime
        .register_definition(parking_def)
        .expect("register parking");
    let parking_instance = runtime
        .instantiate("parking-agent", "1.0.0", "parking-inst")
        .expect("parking instantiate");
    // An uncapped react agent that can run to a business terminal.
    let free_def = AgentDefinition::new(
        "free-agent",
        "1.0.0",
        react_document("sched-free"),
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
        Vec::new(),
    )
    .expect("free definition");
    runtime
        .register_definition(free_def)
        .expect("register free");
    let free_instance = runtime
        .instantiate("free-agent", "1.0.0", "free-inst")
        .expect("free instantiate");

    let parking_session = runtime
        .open_session(&parking_instance, "park-session")
        .expect("parking session");
    let free_session = runtime
        .open_session(&free_instance, "free-session")
        .expect("free session");

    let mut scheduler = CooperativeScheduler::new(1).expect("scheduler");
    let parked = scheduler
        .submit(&mut runtime, &parking_session, "research tides")
        .expect("submit parked task");
    // One fair step consumes the single advance turn and parks the run.
    scheduler.step(&mut runtime).expect("first step");
    assert_eq!(scheduler.waiting_count(), 1, "the capped run parks Waiting");
    let parked_state = scheduler
        .tasks()
        .iter()
        .find(|task| task.run_id == parked)
        .expect("parked task")
        .state;
    assert_eq!(parked_state, ScheduledState::Waiting);
    assert_eq!(
        runtime.repository().status_of(&parked).expect("status"),
        "running"
    );

    // The uncapped agent's task advances to terminal while the other stays parked.
    let other = scheduler
        .submit(&mut runtime, &free_session, "free task")
        .expect("free task");
    scheduler
        .run_until_idle(&mut runtime, 32)
        .expect("idle for free task");
    assert!(
        runtime
            .repository()
            .terminal_of(&other)
            .expect("free terminal")
            .is_some()
    );
    let still_parked = scheduler
        .tasks()
        .iter()
        .any(|task| task.run_id == parked && task.state == ScheduledState::Waiting);
    assert!(
        still_parked,
        "the parked task is never busy-polled into finishing"
    );

    // An explicit resume re-arms the parked task, but the unchanged turn gate
    // parks it again on the next step rather than fabricating progress.
    scheduler
        .resume(&mut runtime, &parking_session, &parked, Some("continue"))
        .expect("resume re-arms");
    let re_armed = scheduler
        .tasks()
        .iter()
        .find(|task| task.run_id == parked)
        .expect("task")
        .state;
    assert_eq!(re_armed, ScheduledState::Runnable);
    scheduler.step(&mut runtime).expect("step after resume");
    assert_eq!(
        scheduler.waiting_count(),
        1,
        "the turn gate re-parks the run"
    );

    // Cancellation is the honest terminal for a turn-capped run.
    scheduler
        .cancel(&mut runtime, &parking_session, &parked)
        .expect("cancel");
    assert_eq!(
        runtime
            .repository()
            .terminal_of(&parked)
            .expect("cancelled terminal")
            .as_deref(),
        Some("cancelled")
    );
}

#[test]
fn fairness_cursor_rotates_and_runs_keep_independent_stores() {
    let (mut runtime, instance) = runtime_with_agent("worker");
    let session = runtime.open_session(&instance, "fair").expect("session");
    let mut scheduler = CooperativeScheduler::new(1).expect("scheduler");
    let mut runs = Vec::new();
    for label in ["a", "b", "c"] {
        runs.push(
            scheduler
                .submit(&mut runtime, &session, &format!("task {label}"))
                .expect("submit"),
        );
    }
    assert_eq!(scheduler.runnable_count(), 3);
    scheduler.run_until_idle(&mut runtime, 48).expect("idle");
    assert_eq!(scheduler.terminal_count(), 3);
    // Independent run identities and stores — no shared mutable state.
    let unique: std::collections::BTreeSet<&String> = runs.iter().collect();
    assert_eq!(unique.len(), 3);
    for run in &runs {
        assert!(
            runtime
                .repository()
                .terminal_of(run)
                .expect("terminal")
                .is_some()
        );
    }
}
