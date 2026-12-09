//! Round 11 §6 managed multi-collaboration scheduling.
//!
//! Covers fair round-robin across instances under a per-round action cap,
//! turn-cap parking (out of the runnable queue within a round, re-admitted on
//! the next explicit tick), cancellation-drain priority, bounded active
//! capacity and history, duplicate identities, command-id/content idempotency,
//! and the distinction between a spent action budget and an idle round.

use af_composition::harness_template::{HarnessConfig, react};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CollaborationPhase,
    CollaborationSupervisor, CompileWorld, OrchestrationBinding, OrchestrationDocument,
    OrchestrationInstance, WorkflowDocument,
};
use serde_json::{Value, json};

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

fn register_agent(
    runtime: &mut AgentRuntime,
    id: &str,
    workflow: WorkflowDocument,
    bindings: Vec<AgentAdapterBinding>,
) {
    let definition = AgentDefinition::new(
        id,
        "1.0.0",
        workflow,
        "task",
        "answer",
        bindings,
        vec![id.to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    runtime
        .instantiate(id, "1.0.0", &format!("{id}-inst"))
        .expect("instantiate");
}

fn healthy_runtime() -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    register_agent(
        &mut runtime,
        "writer",
        react_workflow("sched-writer"),
        healthy_bindings(),
    );
    register_agent(
        &mut runtime,
        "researcher",
        react_workflow("sched-researcher"),
        healthy_bindings(),
    );
    runtime
}

fn stall_workflow(advance_turns: u32) -> WorkflowDocument {
    let text = format!(
        r#"{{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "two-tool-stall",
  "root": "chain",
  "nodes": [
    {{"id": "topic", "kind": "input", "name": "topic"}},
    {{"id": "chain", "kind": "sequence", "children": ["alpha", "beta"]}},
    {{"id": "alpha", "kind": "tool", "component": "alpha-tool"}},
    {{"id": "beta", "kind": "tool", "component": "beta-tool"}}
  ],
  "edges": [
    {{"from": "topic", "from_port": "out", "to": "alpha", "to_port": "in"}},
    {{"from": "alpha", "from_port": "out", "to": "beta", "to_port": "in"}}
  ],
  "components": [
    {{"name": "alpha-tool", "version": "sim-1", "role": "tool",
     "behavior": "prefix", "prefix": "alpha",
     "assembly_pin": "experimental-sim/alpha-tool@sim-1", "support": "simulated"}},
    {{"name": "beta-tool", "version": "sim-1", "role": "tool",
     "behavior": "prefix", "prefix": "beta",
     "assembly_pin": "experimental-sim/beta-tool@sim-1", "support": "simulated"}}
  ],
  "budgets": {{"advance_turns": {advance_turns}, "model_calls": 0, "tool_calls": 8}}
}}"#
    );
    WorkflowDocument::parse(&text).expect("stall workflow")
}

fn sequence_doc(max_turns_per_run: u64) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "sched-seq",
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
             "max_turns": max_turns_per_run},
            {"id": "t2", "kind": "task", "agent": "researcher",
             "input": {"from": "t1", "port": "result"}, "max_turns": max_turns_per_run},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "string",
             "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": max_turns_per_run, "model_calls": 64, "tool_calls": 64}
    })
}

fn single_doc(max_turns_per_run: u64) -> Value {
    single_doc_for("writer", max_turns_per_run)
}

fn single_doc_for(node: &str, max_turns_per_run: u64) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "sched-single",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": node, "definition": node, "version": "1.0.0",
             "instance_name": format!("{node}-inst"), "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": node, "input": "research tides",
             "max_turns": max_turns_per_run}
        ],
        "edges": [],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": max_turns_per_run, "model_calls": 64, "tool_calls": 64}
    })
}

fn prepared(
    runtime: &AgentRuntime,
    doc: &Value,
    execution: &str,
    instance: &str,
) -> OrchestrationInstance {
    let document = OrchestrationDocument::parse(&doc.to_string()).expect("document");
    let binding: OrchestrationBinding = document.bind(runtime).expect("binding");
    OrchestrationInstance::prepare(runtime, document, binding, execution, instance)
        .expect("prepare")
}

fn admit_started(
    supervisor: &mut CollaborationSupervisor,
    runtime: &AgentRuntime,
    doc: &Value,
    execution: &str,
    instance: &str,
) {
    let mut inst = prepared(runtime, doc, execution, instance);
    inst.start().expect("start");
    supervisor.admit(inst).expect("admit");
}

// ---------------------------------------------------------------------------
// §6 / §10 F: two long collaborations interleave fairly and both finish
// ---------------------------------------------------------------------------

#[test]
fn two_collaborations_interleave_fairly_under_round_caps() {
    let mut runtime = healthy_runtime();
    let mut supervisor = CollaborationSupervisor::new();
    admit_started(
        &mut supervisor,
        &runtime,
        &sequence_doc(8),
        "exec-a",
        "inst-a",
    );
    admit_started(
        &mut supervisor,
        &runtime,
        &sequence_doc(8),
        "exec-b",
        "inst-b",
    );

    let mut advanced_order: Vec<String> = Vec::new();
    let mut last_sole_visitor: Option<String> = None;
    let mut rounds = 0;
    loop {
        let both_active = ["inst-a", "inst-b"].iter().all(|id| {
            !supervisor
                .instance(id)
                .expect("entry")
                .phase()
                .is_terminal()
        });
        let report = supervisor
            .run_round(&mut runtime, 2)
            .expect("bounded round");
        rounds += 1;
        advanced_order.extend(report.advanced.clone());
        // While both instances still have work, single-instance rounds must
        // alternate: the fair cursor cannot starve one collaboration.
        if both_active && report.advanced.len() == 1 {
            let visitor = report.advanced[0].clone();
            if let Some(previous) = &last_sole_visitor {
                assert_ne!(
                    previous, &visitor,
                    "fair cursor must rotate between instances"
                );
            }
            last_sole_visitor = Some(visitor);
        }
        let phases: Vec<CollaborationPhase> = supervisor
            .instance_ids()
            .iter()
            .map(|id| supervisor.instance(id).expect("entry").phase())
            .collect();
        if phases.iter().all(|phase| phase.is_terminal()) {
            break;
        }
        assert!(rounds < 100, "supervisor did not converge");
    }
    // Both instances were scheduled at least once.
    let visited: std::collections::BTreeSet<&str> =
        advanced_order.iter().map(String::as_str).collect();
    assert!(visited.contains("inst-a") && visited.contains("inst-b"));
    assert_eq!(
        supervisor.instance("inst-a").expect("a").phase(),
        CollaborationPhase::Succeeded
    );
    assert_eq!(
        supervisor.instance("inst-b").expect("b").phase(),
        CollaborationPhase::Succeeded
    );
    // Disjoint child run ownership.
    let a_runs: std::collections::BTreeSet<String> = supervisor
        .instance("inst-a")
        .expect("a")
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect();
    let b_runs: std::collections::BTreeSet<String> = supervisor
        .instance("inst-b")
        .expect("b")
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect();
    assert!(a_runs.is_disjoint(&b_runs));
}

// ---------------------------------------------------------------------------
// §6: a permanently parked instance leaves the runnable queue (no busy poll)
// while a sibling keeps progressing; explicit ticks bound the re-check cost.
// ---------------------------------------------------------------------------

#[test]
fn parked_instance_does_not_busy_poll_while_sibling_progresses() {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    // "writer" is a tool-only workflow whose total advance_turns cap is one,
    // so its run parks permanently after the first committed turn. Its input
    // port is "topic" rather than the generic "task" port.
    let tool_only = AgentDefinition::new(
        "writer",
        "1.0.0",
        stall_workflow(1),
        "topic",
        "summary",
        Vec::new(),
        vec!["writer".to_owned()],
    )
    .expect("tool-only definition");
    runtime.register_definition(tool_only).expect("register");
    runtime
        .instantiate("writer", "1.0.0", "writer-inst")
        .expect("instantiate");
    register_agent(
        &mut runtime,
        "good",
        react_workflow("sched-good"),
        healthy_bindings(),
    );
    let mut supervisor = CollaborationSupervisor::new();
    admit_started(
        &mut supervisor,
        &runtime,
        &single_doc(1),
        "exec-p",
        "inst-p",
    );
    admit_started(
        &mut supervisor,
        &runtime,
        &single_doc_for("good", 8),
        "exec-g",
        "inst-g",
    );

    let mut parked_rounds = 0;
    let mut rounds = 0;
    loop {
        let report = supervisor.run_round(&mut runtime, 4).expect("round");
        rounds += 1;
        // A parked instance is visited at most once per round: never busy
        // polled inside the same scheduling request.
        assert!(
            report.parked.iter().filter(|id| *id == "inst-p").count() <= 1,
            "parked instance must not be re-polled within a round"
        );
        if report.parked.contains(&"inst-p".to_owned()) {
            parked_rounds += 1;
        }
        if supervisor
            .instance("inst-g")
            .expect("g")
            .phase()
            .is_terminal()
        {
            break;
        }
        assert!(rounds < 100, "sibling never converged");
    }
    assert!(
        parked_rounds >= 1,
        "the turn-cap park was scheduled honestly"
    );
    assert_eq!(
        supervisor.instance("inst-g").expect("g").phase(),
        CollaborationPhase::Succeeded,
        "a parked sibling does not block another collaboration"
    );
    // The parked instance is still non-terminal and its run set is stable:
    // repeated ticks create no new runs.
    let parked = supervisor.instance("inst-p").expect("p");
    assert!(!parked.phase().is_terminal());
    let runs_before = parked.history().len();
    supervisor.run_round(&mut runtime, 4).expect("idle tick");
    supervisor.run_round(&mut runtime, 4).expect("idle tick");
    let parked = supervisor.instance("inst-p").expect("p");
    assert_eq!(
        parked.history().len(),
        runs_before,
        "park ticks admit no new run"
    );

    // An exhausted round is idle, not budget-spent.
    let idle = supervisor.run_round(&mut runtime, 4).expect("idle round");
    assert_eq!(idle.actions, 0);
    assert!(!idle.budget_spent);

    // The parked collaboration remains fully owned and can be cancelled and
    // drained through the normal protocol.
    supervisor.cancel("inst-p").expect("cancel");
    let mut guard = 0;
    while !supervisor
        .instance("inst-p")
        .expect("p")
        .phase()
        .is_terminal()
    {
        supervisor.run_round(&mut runtime, 4).expect("drain round");
        guard += 1;
        assert!(guard < 50);
    }
    assert_eq!(
        supervisor.instance("inst-p").expect("p").phase(),
        CollaborationPhase::Cancelled
    );
}

// ---------------------------------------------------------------------------
// §6: cancellation drains are prioritized and isolated from siblings
// ---------------------------------------------------------------------------

#[test]
fn cancel_drain_has_priority_and_one_cancel_never_touches_the_sibling() {
    let mut runtime = healthy_runtime();
    let mut supervisor = CollaborationSupervisor::new();
    admit_started(
        &mut supervisor,
        &runtime,
        &sequence_doc(8),
        "exec-ca",
        "inst-ca",
    );
    admit_started(
        &mut supervisor,
        &runtime,
        &sequence_doc(8),
        "exec-cb",
        "inst-cb",
    );
    supervisor
        .run_round(&mut runtime, 2)
        .expect("initial round");

    let cancel_snapshot = supervisor.cancel("inst-ca").expect("cancel request");
    assert_eq!(cancel_snapshot["cancel_requested"].as_bool(), Some(true));
    let report = supervisor.run_round(&mut runtime, 8).expect("drain round");
    // The cancelling instance is visited first in the round.
    assert_eq!(
        report.cancelled.first().map(String::as_str),
        Some("inst-ca")
    );
    assert!(
        report
            .cancelled
            .iter()
            .position(|id| id == "inst-ca")
            .unwrap_or(usize::MAX)
            <= report
                .advanced
                .iter()
                .position(|id| id == "inst-cb")
                .unwrap_or(usize::MAX)
    );

    let mut guard = 0;
    while supervisor.instance("inst-ca").expect("a").phase() != CollaborationPhase::Cancelled {
        supervisor.run_round(&mut runtime, 8).expect("drain");
        guard += 1;
        assert!(guard < 50);
    }
    // B continues independently and succeeds under its own budget.
    loop {
        let phase = supervisor.instance("inst-cb").expect("b").phase();
        if phase.is_terminal() {
            assert_eq!(phase, CollaborationPhase::Succeeded);
            break;
        }
        supervisor
            .run_round(&mut runtime, 8)
            .expect("sibling round");
    }
}

// ---------------------------------------------------------------------------
// §6: bounded capacity and duplicate identities
// ---------------------------------------------------------------------------

#[test]
fn admit_rejects_duplicate_ids_and_enforces_active_capacity() {
    let runtime = healthy_runtime();
    let mut supervisor = CollaborationSupervisor::new();
    let doc = single_doc(8);
    admit_started(&mut supervisor, &runtime, &doc, "exec-dup", "inst-dup");
    let duplicate = prepared(&runtime, &doc, "exec-other", "inst-dup");
    let error = supervisor
        .admit(duplicate)
        .expect_err("duplicate instance id rejected");
    assert_eq!(error.code(), "duplicate_orchestration_instance");

    for ordinal in 1..af_composition::SUPERVISED_INSTANCE_CAP {
        let inst = prepared(
            &runtime,
            &doc,
            &format!("exec-cap-{ordinal}"),
            &format!("inst-cap-{ordinal}"),
        );
        supervisor.admit(inst).expect("within capacity");
    }
    assert_eq!(supervisor.len(), af_composition::SUPERVISED_INSTANCE_CAP);
    let overflow = prepared(&runtime, &doc, "exec-over", "inst-over");
    let error = supervisor
        .admit(overflow)
        .expect_err("capacity fail-closed");
    assert_eq!(error.code(), "orchestration_supervisor_capacity");
}

// ---------------------------------------------------------------------------
// §6: terminal close moves a bounded summary into history
// ---------------------------------------------------------------------------

#[test]
fn close_terminals_into_bounded_history() {
    let mut runtime = healthy_runtime();
    let mut supervisor = CollaborationSupervisor::new();
    admit_started(
        &mut supervisor,
        &runtime,
        &single_doc(8),
        "exec-h",
        "inst-h",
    );
    loop {
        let report = supervisor.run_round(&mut runtime, 8).expect("round");
        if supervisor
            .instance("inst-h")
            .expect("entry")
            .phase()
            .is_terminal()
        {
            assert_eq!(report.budget_spent, report.actions >= 8);
            break;
        }
    }
    supervisor.close(&mut runtime, "inst-h").expect("close");
    assert_eq!(supervisor.len(), 0);
    let history = supervisor.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["instance_id"].as_str(), Some("inst-h"));
    assert_eq!(history[0]["terminal"].as_str(), Some("succeeded"));
}

// ---------------------------------------------------------------------------
// §6: command idempotency needs an explicit command id plus content binding
// ---------------------------------------------------------------------------

#[test]
fn command_idempotency_binds_command_identity_to_content() {
    let mut supervisor = CollaborationSupervisor::new();
    supervisor
        .note_command("cmd-1", "hash-abc")
        .expect("first command recorded");
    // The same command id with identical content is an idempotent replay.
    supervisor
        .note_command("cmd-1", "hash-abc")
        .expect("identical replay accepted");
    // The same command id with different content is a conflict, not a replay.
    let error = supervisor
        .note_command("cmd-1", "hash-xyz")
        .expect_err("content conflict rejected");
    assert_eq!(error.code(), "orchestration_command_conflict");
}

// ---------------------------------------------------------------------------
// §6: invalid round budgets fail closed; idle rounds are distinct from spent
// ---------------------------------------------------------------------------

#[test]
fn run_round_validates_budget_and_distinguishes_idle_from_spent() {
    let mut runtime = healthy_runtime();
    let mut supervisor = CollaborationSupervisor::new();
    let zero = supervisor.run_round(&mut runtime, 0).unwrap_err();
    assert_eq!(zero.code(), "orchestration_invalid_work_amount");
    let over = supervisor
        .run_round(
            &mut runtime,
            af_composition::SUPERVISOR_MAX_ROUND_ACTIONS + 1,
        )
        .unwrap_err();
    assert_eq!(over.code(), "orchestration_invalid_work_amount");

    // No managed instance: an idle round spends nothing.
    let idle = supervisor.run_round(&mut runtime, 8).expect("idle round");
    assert_eq!(idle.actions, 0);
    assert!(!idle.budget_spent);

    // One small instance under a one-action round spends the full round cap.
    admit_started(
        &mut supervisor,
        &runtime,
        &single_doc(8),
        "exec-i",
        "inst-i",
    );
    let spent = supervisor
        .run_round(&mut runtime, 1)
        .expect("one-action round");
    assert_eq!(spent.actions, 1);
    assert!(spent.budget_spent);
}

// ---------------------------------------------------------------------------
// §6: the scheduler only orders instances; it does not invent business state
// ---------------------------------------------------------------------------

#[test]
fn supervisor_list_mirrors_instance_facts_without_a_second_state_machine() {
    let mut runtime = healthy_runtime();
    let mut supervisor = CollaborationSupervisor::new();
    admit_started(
        &mut supervisor,
        &runtime,
        &single_doc(8),
        "exec-m",
        "inst-m",
    );
    supervisor.run_round(&mut runtime, 2).expect("round");
    let listed = supervisor
        .list()
        .into_iter()
        .find(|row| row["instance_id"] == "inst-m")
        .expect("listed instance");
    let actual = supervisor.instance("inst-m").expect("entry");
    assert_eq!(
        listed["phase"].as_str(),
        Some(actual.phase().as_str()),
        "scheduler phase must mirror the instance phase machine"
    );
    assert_eq!(
        listed["active_children"].as_u64(),
        Some(actual.active_children().len() as u64)
    );
}
