//! Stateful steppable orchestration: bounded advances, explicit terminal
//! adjudication, dependency binding, shared-budget settlement and
//! cooperative cancellation (goal §3–§7, §10 A–G).
//!
//! Every test drives the real path: OrchestrationInstance → AgentRuntime
//! legal ops → compiler → sealed admission → reducer → RunRepository. No run
//! state is fabricated and no test calls a run-to-terminal loop; the
//! instance itself is the only execution owner.

use std::sync::Arc;

use af_composition::harness_template::{HarnessConfig, react};
use af_composition::{
    AdapterFault, AdapterIdentity, AgentAdapterBinding, AgentDefinition, AgentRuntime,
    CollaborationPhase, CompileWorld, OrchestrationBinding, OrchestrationDocument,
    OrchestrationInstance, ReservationPhase, ToolAdapter, ToolRequest, ToolResult,
    WorkflowDocument,
};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Fixtures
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

fn bindings_with_tool(tool: &str) -> Vec<AgentAdapterBinding> {
    vec![
        AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        },
        AgentAdapterBinding {
            component: "h-tool".to_owned(),
            adapter_id: tool.to_owned(),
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

fn healthy_runtime(ids: &[&str]) -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    for id in ids {
        register_agent(
            &mut runtime,
            id,
            react_workflow(&format!("step-{id}")),
            healthy_bindings(),
        );
    }
    runtime
}

/// Tool that faults on every invocation.
struct AlwaysFault {
    identity: AdapterIdentity,
}

impl AlwaysFault {
    fn new() -> Self {
        Self {
            identity: AdapterIdentity {
                id: "always-fault".to_owned(),
                version: "1.0.0".to_owned(),
                contract_pin: af_composition::AdapterIdentity::pin_for("always-fault", "1.0.0"),
                kind: af_composition::AdapterKind::Tool,
                implementation_digest: af_composition::adapter_digest(&json!({
                    "adapter": "always_fault"
                })),
                capabilities: vec!["tool_invocation".to_owned()],
            },
        }
    }
}

impl ToolAdapter for AlwaysFault {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }
    fn invoke(&self, _request: &ToolRequest) -> ToolResult {
        ToolResult::Fault(AdapterFault::Unknown)
    }
}

/// Faults until the task text carries a recovery marker.
struct RecoveryTool {
    identity: AdapterIdentity,
}

impl RecoveryTool {
    fn new() -> Self {
        Self {
            identity: AdapterIdentity {
                id: "recovery-search".to_owned(),
                version: "1.0.0".to_owned(),
                contract_pin: af_composition::AdapterIdentity::pin_for("recovery-search", "1.0.0"),
                kind: af_composition::AdapterKind::Tool,
                implementation_digest: af_composition::adapter_digest(&json!({
                    "adapter": "recovery_search"
                })),
                capabilities: vec!["tool_invocation".to_owned()],
            },
        }
    }
}

impl ToolAdapter for RecoveryTool {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }
    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        if request.args.to_lowercase().contains("recovery") {
            ToolResult::Observation {
                observation: format!("recovered:{}", request.args),
            }
        } else {
            ToolResult::Fault(AdapterFault::Timeout)
        }
    }
}

fn fault_runtime() -> AgentRuntime {
    let mut registry = af_composition::example_adapter_registry().expect("registry");
    registry
        .register_tool(Arc::new(AlwaysFault::new()))
        .expect("fault tool");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    register_agent(
        &mut runtime,
        "bad",
        react_workflow("step-bad"),
        bindings_with_tool("always-fault"),
    );
    register_agent(
        &mut runtime,
        "good",
        react_workflow("step-good"),
        healthy_bindings(),
    );
    runtime
}

fn recovery_runtime() -> AgentRuntime {
    let mut registry = af_composition::example_adapter_registry().expect("registry");
    registry
        .register_tool(Arc::new(RecoveryTool::new()))
        .expect("recovery tool");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    register_agent(
        &mut runtime,
        "flaky",
        react_workflow("step-flaky"),
        bindings_with_tool("recovery-search"),
    );
    register_agent(
        &mut runtime,
        "reviewer",
        react_workflow("step-reviewer"),
        healthy_bindings(),
    );
    runtime
}

fn tool_only_workflow() -> WorkflowDocument {
    let text = r#"{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "tool-only",
  "root": "echo",
  "nodes": [
    {"id": "topic", "kind": "input", "name": "topic"},
    {"id": "echo", "kind": "tool", "component": "echo-tool"},
    {"id": "summary", "kind": "output", "name": "summary"}
  ],
  "edges": [
    {"from": "topic", "from_port": "out", "to": "echo", "to_port": "in"},
    {"from": "echo", "from_port": "out", "to": "summary", "to_port": "in"}
  ],
  "components": [
    {"name": "echo-tool", "version": "sim-1", "role": "tool",
     "behavior": "echo", "assembly_pin": "experimental-sim/echo-tool@sim-1",
     "support": "simulated"}
  ],
  "budgets": {"model_calls": 0, "tool_calls": 8}
}"#;
    WorkflowDocument::parse(text).expect("tool-only document")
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
            "instance stalled at {}",
            instance.phase().as_str()
        );
        guard += 1;
        assert!(guard < 200, "advance guard exhausted");
    }
    instance.phase()
}

#[allow(clippy::needless_pass_by_value)]
fn two_agent_sequence_doc(budget: Value) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "team-seq",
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

fn default_budget() -> Value {
    json!({"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
          "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64})
}

fn total_invocations(runtime: &AgentRuntime) -> usize {
    let mut total = 0usize;
    for summary in runtime.repository().list_runs() {
        if let Ok(report) = runtime.repository().report(&summary.run_id) {
            total += report.invocations.len();
        }
    }
    total
}

// ---------------------------------------------------------------------------
// §10 A / §3: bounded multi-advance sequence with mid-state inspection
// ---------------------------------------------------------------------------

#[test]
fn sequence_completes_across_many_bounded_advances_with_midstate_and_zero_extra_calls() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let mut instance = prepare(
        &runtime,
        &two_agent_sequence_doc(default_budget()),
        "exec-a",
        "inst-a",
    );
    assert_eq!(instance.phase(), CollaborationPhase::Prepared);
    instance.start().expect("start");
    assert_eq!(instance.phase(), CollaborationPhase::Running);

    let runs_before = runtime.repository().len();
    let mut saw_intermediate = false;
    let mut advances = 0usize;
    while !instance.phase().is_terminal() {
        let view = instance
            .advance(&mut runtime, 1)
            .expect("one-action advance");
        advances += 1;
        assert!(view.actions <= 1);
        if !instance.phase().is_terminal() && !instance.history().is_empty() {
            saw_intermediate = true;
            // Repeated inspection is pure read: it starts no run and no call.
            let runs = runtime.repository().len();
            let calls = total_invocations(&runtime);
            for _ in 0..3 {
                let _ = instance.inspect();
            }
            assert_eq!(runtime.repository().len(), runs);
            assert_eq!(total_invocations(&runtime), calls);
            let inspect = instance.inspect();
            assert_eq!(inspect["phase"].as_str(), Some(instance.phase().as_str()));
            assert!(
                inspect["history"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty())
            );
        }
    }
    assert!(
        saw_intermediate,
        "an intermediate non-terminal state was observed"
    );
    assert!(
        advances >= 3,
        "the collaboration needed multiple advances: {advances}"
    );
    assert_eq!(instance.phase(), CollaborationPhase::Succeeded);
    assert_eq!(runtime.repository().len(), runs_before + 2);

    // Distinct retained child run identities, results for both tasks.
    let run_ids = instance
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(run_ids.len(), 2);
    let inspect = instance.inspect();
    assert!(inspect["results"]["t1"].is_string());
    assert!(inspect["results"]["t2"].is_string());
    assert!(instance.ledger_view().model_calls_observed > 0);
    assert_eq!(instance.ledger_view().model_calls_reserved, 0);

    // A terminal instance rejects further advances; completed steps never rerun.
    let error = instance.advance(&mut runtime, 1).unwrap_err();
    assert_eq!(error.code(), "orchestration_instance_terminal");
    assert_eq!(runtime.repository().len(), runs_before + 2);
}

// ---------------------------------------------------------------------------
// §10 B / §5.1: router terminal mirrors the real selected branch
// ---------------------------------------------------------------------------

#[test]
fn router_failing_branch_fails_parent_and_unselected_branch_never_runs() {
    let mut runtime = fault_runtime();
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "router-fail", "version": "1.0.0",
        "entry_task": "ordinary work without keyword",
        "agents": [
            {"node": "good", "definition": "good", "version": "1.0.0",
             "instance_name": "good-inst", "capabilities": []},
            {"node": "bad", "definition": "bad", "version": "1.0.0",
             "instance_name": "bad-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t-good", "kind": "task", "agent": "good", "input": "special"},
            {"id": "t-bad", "kind": "task", "agent": "bad", "input": "ordinary"},
            {"id": "r1", "kind": "router",
             "routes": [{"keyword": "special", "target": "t-good"}],
             "default": "t-bad"}
        ],
        "edges": [],
        "budget": default_budget()
    });
    let mut instance = prepare(&runtime, &doc, "exec-r", "inst-r");
    instance.start().expect("start");
    let phase = drive_to_terminal(&mut instance, &mut runtime, 4);
    assert_eq!(phase, CollaborationPhase::Failed);

    let router_report = instance
        .reports()
        .iter()
        .find(|report| report.kind == "router")
        .expect("router report");
    // Defect #1 counter-example: the router must not hardcode success.
    assert_eq!(router_report.terminal, "failed");

    // The unselected branch received zero child runs.
    let ran_good = instance
        .history()
        .iter()
        .any(|attempt| attempt.task_id == "t-good");
    let ran_bad = instance
        .history()
        .iter()
        .any(|attempt| attempt.task_id == "t-bad");
    assert!(!ran_good, "unselected branch must never start a run");
    assert!(ran_bad);
    // §6-F metering: the faulting tool handler was entered, so its failed
    // invocation is charged exactly like a successful one; the failed run's
    // reservation still settles and leaves no allowance open.
    assert!(instance.ledger_view().tool_calls_observed >= 1);
    assert_eq!(instance.ledger_view().tool_calls_reserved, 0);
    assert!(
        instance
            .history()
            .iter()
            .any(|attempt| attempt.terminal.as_deref() == Some("failed") && attempt.tool_used >= 1)
    );
    let inspect = instance.inspect();
    assert_eq!(inspect["drivers"][0]["selected"].as_str(), Some("t-bad"));
}

// ---------------------------------------------------------------------------
// §10 C / §5.2: fan-out cannot succeed while any child is non-terminal
// ---------------------------------------------------------------------------

#[test]
fn fanout_parent_stays_non_terminal_until_every_child_terminates() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "fan-wait", "version": "1.0.0",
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
        "budget": default_budget()
    });
    let mut instance = prepare(&runtime, &doc, "exec-fan", "inst-fan");
    instance.start().expect("start");

    // One action only submits the first child; the parent must not infer
    // success from "no error yet".
    let view = instance.advance(&mut runtime, 1).expect("first action");
    assert_eq!(view.actions, 1);
    assert!(!instance.phase().is_terminal());
    assert!(
        instance
            .reports()
            .iter()
            .all(|report| report.kind != "fan_out"),
        "no fan-out terminal report while children are active"
    );

    let phase = drive_to_terminal(&mut instance, &mut runtime, 4);
    assert_eq!(phase, CollaborationPhase::Succeeded);
    let fan_report = instance
        .reports()
        .iter()
        .find(|report| report.kind == "fan_out")
        .expect("fan report");
    assert_eq!(fan_report.terminal, "succeeded");
    assert_eq!(fan_report.run_ids.len(), 2);
}

// ---------------------------------------------------------------------------
// §10 D / §5.5: supervision retains every attempt identity across recovery
// ---------------------------------------------------------------------------

#[test]
fn supervision_recovers_and_retains_failed_worker_then_recovery_identities() {
    let mut runtime = recovery_runtime();
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "sup-recover", "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "flaky", "definition": "flaky", "version": "1.0.0",
             "instance_name": "flaky-inst", "capabilities": []},
            {"node": "reviewer", "definition": "reviewer", "version": "1.0.0",
             "instance_name": "reviewer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t-worker", "kind": "task", "agent": "flaky", "input": "research tides"},
            {"id": "t-review", "kind": "task", "agent": "reviewer", "input": "review"},
            {"id": "sup1", "kind": "supervise",
             "worker": "t-worker", "reviewer": "t-review", "max_recoveries": 1}
        ],
        "edges": [
            {"from_step": "t-worker", "from_port": "result", "to_step": "t-review",
             "to_port": "task", "output_type": "string", "input_type": "string",
             "on_failure": "abort"}
        ],
        "budget": default_budget()
    });
    let mut instance = prepare(&runtime, &doc, "exec-sup", "inst-sup");
    instance.start().expect("start");
    let phase = drive_to_terminal(&mut instance, &mut runtime, 4);
    assert_eq!(phase, CollaborationPhase::Succeeded);

    // The failed first worker attempt is retained alongside the recovery.
    let worker_attempts = instance
        .history()
        .iter()
        .filter(|attempt| attempt.task_id == "t-worker")
        .collect::<Vec<_>>();
    assert!(worker_attempts.len() >= 2, "worker ran at least twice");
    let distinct_runs = worker_attempts
        .iter()
        .map(|attempt| attempt.run_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(distinct_runs.len(), worker_attempts.len());
    assert!(
        worker_attempts
            .iter()
            .any(|attempt| attempt.terminal.as_deref() == Some("failed"))
    );
    assert!(
        worker_attempts
            .iter()
            .any(|attempt| attempt.terminal.as_deref() == Some("succeeded"))
    );
    // The failure history never erased the consumed budget.
    assert!(instance.ledger_view().delegations_used >= 3);
}

// ---------------------------------------------------------------------------
// §10 E / §5.4: missing upstream output fails explicitly, no entry fallback
// ---------------------------------------------------------------------------

#[test]
fn missing_upstream_output_blocks_downstream_without_silent_entry_fallback() {
    let mut runtime = fault_runtime();
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "dep-missing", "version": "1.0.0",
        "entry_task": "entry text that must never be substituted",
        "agents": [
            {"node": "bad", "definition": "bad", "version": "1.0.0",
             "instance_name": "bad-inst", "capabilities": []},
            {"node": "good", "definition": "good", "version": "1.0.0",
             "instance_name": "good-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "bad", "input": "fail please"},
            {"id": "t2", "kind": "task", "agent": "good",
             "input": {"from": "t1", "port": "result"}}
        ],
        "edges": [],
        "budget": default_budget()
    });
    let mut instance = prepare(&runtime, &doc, "exec-dep", "inst-dep");
    instance.start().expect("start");
    let phase = drive_to_terminal(&mut instance, &mut runtime, 4);
    assert_eq!(phase, CollaborationPhase::Failed);

    // t2 never started: its dependency output was unavailable.
    assert!(
        instance
            .history()
            .iter()
            .all(|attempt| attempt.task_id != "t2"),
        "downstream must not start without the upstream output"
    );
    let t2_report = instance
        .reports()
        .iter()
        .find(|report| report.step_id == "t2")
        .expect("explicit t2 failure report");
    assert_eq!(t2_report.terminal, "failed");
    let error = t2_report.error.as_deref().unwrap_or_default();
    assert!(
        error.contains("unavailable"),
        "honest dependency error: {error}"
    );
}

// ---------------------------------------------------------------------------
// §10 F / §7: interleaved instances; cancelling one leaves the other intact
// ---------------------------------------------------------------------------

#[test]
fn two_instances_interleave_and_cancel_is_scoped_to_one_collaboration() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let doc = two_agent_sequence_doc(default_budget());
    let mut a = prepare(&runtime, &doc, "exec-a", "inst-a");
    let mut b = prepare(&runtime, &doc, "exec-b", "inst-b");
    a.start().expect("start a");
    b.start().expect("start b");

    // One action on A, then B makes progress independently.
    a.advance(&mut runtime, 1).expect("a advance");
    let b_runs_before = runtime.repository().len();
    b.advance(&mut runtime, 1).expect("b advance");
    assert!(runtime.repository().len() > b_runs_before);

    let a_runs: std::collections::BTreeSet<String> = a
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect();
    let cancel_snapshot = a.cancel().expect("cancel");
    assert_eq!(cancel_snapshot["cancel_requested"], json!(true));

    let mut guard = 0;
    while !a.phase().is_terminal() {
        a.advance(&mut runtime, 4).expect("cancel drain");
        guard += 1;
        assert!(guard < 50);
    }
    assert_eq!(a.phase(), CollaborationPhase::Cancelled);
    // Repeated cancellation is idempotent and starts nothing new.
    let runs_after_cancel = runtime.repository().len();
    a.cancel().expect("cancel");
    assert_eq!(runtime.repository().len(), runs_after_cancel);
    assert_eq!(a.ledger_view().model_calls_reserved, 0);

    // B is untouched and still completes.
    let phase = drive_to_terminal(&mut b, &mut runtime, 4);
    assert_eq!(phase, CollaborationPhase::Succeeded);
    let b_runs: std::collections::BTreeSet<String> = b
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect();
    assert!(
        a_runs.is_disjoint(&b_runs),
        "instance run identities are disjoint"
    );
}

// ---------------------------------------------------------------------------
// §7: fan-out cancellation drains active children without new submissions
// ---------------------------------------------------------------------------

#[test]
fn fanout_cancel_drains_active_children_and_releases_reservations() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "fan-cancel", "version": "1.0.0",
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
        "budget": default_budget()
    });
    let mut instance = prepare(&runtime, &doc, "exec-fc", "inst-fc");
    instance.start().expect("start");
    instance
        .advance(&mut runtime, 1)
        .expect("one child submitted");
    let runs_at_cancel = runtime.repository().len();
    instance.cancel().expect("cancel");

    let mut guard = 0;
    while !instance.phase().is_terminal() {
        instance.advance(&mut runtime, 4).expect("cancel drain");
        guard += 1;
        assert!(guard < 50);
    }
    assert_eq!(instance.phase(), CollaborationPhase::Cancelled);
    // No new run was prepared after the cancellation request.
    assert_eq!(runtime.repository().len(), runs_at_cancel);
    assert_eq!(instance.ledger_view().model_calls_reserved, 0);
    // Every retained child run reached a terminal observation.
    for attempt in instance.history() {
        assert!(
            attempt.terminal.is_some(),
            "attempt {} terminated",
            attempt.run_id
        );
    }

    // Close is allowed only after the terminal; sessions release cleanly.
    instance
        .close(&mut runtime)
        .expect("close terminal instance");
    assert!(instance.is_closed());
    let error = instance.advance(&mut runtime, 1).unwrap_err();
    assert_eq!(error.code(), "orchestration_instance_closed");
}

#[test]
fn close_is_rejected_while_work_remains_active() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let mut instance = prepare(
        &runtime,
        &two_agent_sequence_doc(default_budget()),
        "exec-close",
        "inst-close",
    );
    instance.start().expect("start");
    instance.advance(&mut runtime, 1).expect("one action");
    let error = instance.close(&mut runtime).unwrap_err();
    assert_eq!(error.code(), "orchestration_not_terminal");
}

// ---------------------------------------------------------------------------
// §6 A end-to-end: a failed model call consumes the last allowance and the
// recovery attempt is refused before any handler starts.
// ---------------------------------------------------------------------------

#[test]
fn failed_model_envelope_refuses_recovery_before_a_new_run_starts() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let tight = two_agent_sequence_doc(json!({
        "max_delegations": 16, "max_depth": 4, "max_tasks": 32,
        "max_turns_per_run": 8, "model_calls": 1, "tool_calls": 64
    }));
    let runs_before = runtime.repository().len();
    let mut instance = prepare(&runtime, &tight, "exec-tight", "inst-tight");
    instance.start().expect("start");
    let error = loop {
        match instance.advance(&mut runtime, 4) {
            Ok(view) if instance.phase().is_terminal() => {
                panic!("expected refusal, got terminal {:?}", view.phase)
            }
            Ok(_) => {}
            Err(error) => break error,
        }
    };
    assert_eq!(error.code(), "orchestration_budget_exhausted");
    // Exactly one run prepared; the second delegation never entered admission.
    assert_eq!(runtime.repository().len(), runs_before + 1);
    assert_eq!(instance.ledger_view().model_calls_observed, 1);
    assert_eq!(instance.ledger_view().model_calls_reserved, 0);
}

// ---------------------------------------------------------------------------
// §6 G end-to-end: a model-free task runs under a zero shared model budget
// ---------------------------------------------------------------------------

#[test]
fn tool_only_agent_runs_with_zero_shared_model_budget() {
    // The simulated tool-only workflow needs no adapter binding; its ports
    // are named topic/summary rather than the default task/answer pair.
    let registry = af_composition::example_adapter_registry().expect("registry");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let definition = AgentDefinition::new(
        "toolist",
        "1.0.0",
        tool_only_workflow(),
        "topic",
        "summary",
        Vec::new(),
        vec!["toolist".to_owned()],
    )
    .expect("tool-only definition");
    runtime.register_definition(definition).expect("register");
    runtime
        .instantiate("toolist", "1.0.0", "toolist-inst")
        .expect("instantiate");
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "no-model", "version": "1.0.0",
        "entry_task": "echo this",
        "agents": [
            {"node": "toolist", "definition": "toolist", "version": "1.0.0",
             "instance_name": "toolist-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "toolist", "input": "echo this"}
        ],
        "edges": [],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8,
                   "max_turns_per_run": 8, "model_calls": 0, "tool_calls": 8}
    });
    let mut instance = prepare(&runtime, &doc, "exec-tool", "inst-tool");
    instance.start().expect("start");
    let phase = drive_to_terminal(&mut instance, &mut runtime, 4);
    assert_eq!(phase, CollaborationPhase::Succeeded);
    assert_eq!(instance.ledger_view().model_calls_observed, 0);
    assert!(instance.ledger_view().tool_calls_observed >= 1);
}

// ---------------------------------------------------------------------------
// §6 E end-to-end: partial fan-out preparation fails safely and leaves no
// open reservation after cancellation drains the admitted child.
// ---------------------------------------------------------------------------

#[test]
fn fanout_partial_prepare_failure_releases_the_envelope_after_drain() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "fan-partial", "version": "1.0.0",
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
                   "max_turns_per_run": 8, "model_calls": 1, "tool_calls": 64}
    });
    let runs_before = runtime.repository().len();
    let mut instance = prepare(&runtime, &doc, "exec-fp", "inst-fp");
    instance.start().expect("start");
    let error = loop {
        match instance.advance(&mut runtime, 4) {
            Ok(_) if instance.phase().is_terminal() => {
                panic!("expected budget refusal")
            }
            Ok(_) => {}
            Err(error) => break error,
        }
    };
    assert_eq!(error.code(), "orchestration_budget_exhausted");
    assert!(runtime.repository().len() <= runs_before + 1);

    // Drain the admitted child through cooperative cancellation.
    instance.cancel().expect("cancel");
    let mut guard = 0;
    while !instance.phase().is_terminal() {
        instance.advance(&mut runtime, 4).expect("drain");
        guard += 1;
        assert!(guard < 50);
    }
    assert_eq!(instance.phase(), CollaborationPhase::Cancelled);
    assert_eq!(instance.ledger_view().model_calls_reserved, 0);
}

// ---------------------------------------------------------------------------
// §10 G: repeated terminal operations stay idempotent
// ---------------------------------------------------------------------------

#[test]
fn repeated_cancel_inspect_and_settle_never_double_charge_or_restart() {
    let mut runtime = healthy_runtime(&["writer", "researcher"]);
    let mut instance = prepare(
        &runtime,
        &two_agent_sequence_doc(default_budget()),
        "exec-idem",
        "inst-idem",
    );
    instance.start().expect("start");
    drive_to_terminal(&mut instance, &mut runtime, 4);
    let observed_model = instance.ledger_view().model_calls_observed;
    let runs = runtime.repository().len();

    // Cancelling an already terminal collaboration changes nothing.
    for _ in 0..3 {
        instance.cancel().expect("cancel");
    }
    assert_eq!(instance.phase(), CollaborationPhase::Succeeded);
    assert_eq!(runtime.repository().len(), runs);
    assert_eq!(instance.ledger_view().model_calls_observed, observed_model);

    // Inspections remain pure reads after the terminal.
    let _ = instance.inspect();
    let _ = instance.inspect();
    assert_eq!(runtime.repository().len(), runs);
}

// ---------------------------------------------------------------------------
// §4/§7: supervision recovery exhaustion and recovery-phase cancellation
// ---------------------------------------------------------------------------

/// A worker that always faults, supervised with `max_recoveries = 1`.
/// After the bounded recovery budget is spent the collaboration must
/// adjudicate `failed`; every worker/reviewer/recovery run identity stays in
/// the history and no delegation beyond the four expected ones is created.
#[test]
fn supervision_recovery_exhaustion_fails_and_retains_every_identity() {
    let mut runtime = fault_runtime();
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "sup-exhaust", "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "bad", "definition": "bad", "version": "1.0.0",
             "instance_name": "bad-inst", "capabilities": []},
            {"node": "good", "definition": "good", "version": "1.0.0",
             "instance_name": "good-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t-worker", "kind": "task", "agent": "bad", "input": "research tides"},
            {"id": "t-review", "kind": "task", "agent": "good", "input": "review"},
            {"id": "sup1", "kind": "supervise",
             "worker": "t-worker", "reviewer": "t-review", "max_recoveries": 1}
        ],
        "edges": [
            {"from_step": "t-worker", "from_port": "result", "to_step": "t-review",
             "to_port": "task", "output_type": "string", "input_type": "string",
             "on_failure": "abort"}
        ],
        "budget": default_budget()
    });
    let runs_before = runtime.repository().len();
    let delegations_before = runtime.delegations().len();
    let mut instance = prepare(&runtime, &doc, "exec-exhaust", "inst-exhaust");
    instance.start().expect("start");
    let phase = drive_to_terminal(&mut instance, &mut runtime, 4);

    // The recovery budget is exhausted: two failed worker attempts and two
    // reviewer decisions cannot produce an accept.
    assert_eq!(phase, CollaborationPhase::Failed);
    let supervise = instance
        .reports()
        .iter()
        .find(|report| report.kind == "supervise")
        .expect("supervise report");
    assert_eq!(supervise.terminal, "failed");

    // Four distinct retained child runs: worker #1, reviewer #1, recovery
    // worker #2, reviewer #2. The failed first attempt is not erased.
    assert_eq!(runtime.repository().len(), runs_before + 4);
    let run_ids = instance
        .history()
        .iter()
        .map(|attempt| attempt.run_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(run_ids.len(), 4, "every attempt keeps a distinct run id");

    let worker_attempts = instance
        .history()
        .iter()
        .filter(|attempt| attempt.task_id == "t-worker")
        .collect::<Vec<_>>();
    assert_eq!(worker_attempts.len(), 2, "initial worker plus one recovery");
    assert!(
        worker_attempts
            .iter()
            .any(|attempt| attempt.role == "worker")
    );
    assert!(
        worker_attempts
            .iter()
            .any(|attempt| attempt.role == "recovery")
    );
    assert!(
        worker_attempts
            .iter()
            .all(|attempt| attempt.terminal.as_deref() == Some("failed"))
    );
    let reviewer_attempts = instance
        .history()
        .iter()
        .filter(|attempt| attempt.task_id == "t-review")
        .count();
    assert_eq!(
        reviewer_attempts, 2,
        "a reviewer decision per worker attempt"
    );

    // Exactly four delegations: the exhausted collaboration never opens a
    // fifth run, and every reservation settled without an open allowance.
    assert_eq!(runtime.delegations().len(), delegations_before + 4);
    assert_eq!(instance.ledger_view().delegations_used, 4);
    assert_eq!(instance.ledger_view().model_calls_reserved, 0);
    assert_eq!(instance.ledger_view().tool_calls_reserved, 0);
    assert!(instance.ledger_view().reservations.iter().all(|row| {
        row.phase == ReservationPhase::Settled || row.phase == ReservationPhase::Released
    }));
}

/// Cancellation requested inside a worker→reviewer→recovery cycle: no new run
/// is admitted after the request, the in-flight child run is cancelled
/// through the legal runtime path and every reservation settles or releases.
#[test]
fn cancel_during_supervision_recovery_admits_no_new_run_and_drains_cleanly() {
    let mut runtime = recovery_runtime();
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "sup-cancel", "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "flaky", "definition": "flaky", "version": "1.0.0",
             "instance_name": "flaky-inst", "capabilities": []},
            {"node": "reviewer", "definition": "reviewer", "version": "1.0.0",
             "instance_name": "reviewer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t-worker", "kind": "task", "agent": "flaky", "input": "research tides"},
            {"id": "t-review", "kind": "task", "agent": "reviewer", "input": "review"},
            {"id": "sup1", "kind": "supervise",
             "worker": "t-worker", "reviewer": "t-review", "max_recoveries": 2}
        ],
        "edges": [
            {"from_step": "t-worker", "from_port": "result", "to_step": "t-review",
             "to_port": "task", "output_type": "string", "input_type": "string",
             "on_failure": "abort"}
        ],
        "budget": default_budget()
    });
    let mut instance = prepare(&runtime, &doc, "exec-supcancel", "inst-supcancel");
    instance.start().expect("start");

    // Single-action advances until the supervision cycle has submitted at
    // least two child runs (the first worker and the first reviewer), i.e.
    // the collaboration is mid-cycle rather than before any work.
    let mut guard = 0;
    while instance.history().len() < 2 && !instance.phase().is_terminal() {
        instance.advance(&mut runtime, 1).expect("bounded advance");
        guard += 1;
        assert!(guard < 100, "supervision never reached a mid-cycle state");
    }
    assert!(
        !instance.phase().is_terminal(),
        "cancel lands inside the cycle"
    );
    assert!(instance.history().len() >= 2);

    let runs_at_cancel = runtime.repository().len();
    let snapshot = instance.cancel().expect("cancel");
    assert_eq!(snapshot["cancel_requested"].as_bool(), Some(true));

    // Drain the outstanding active child runs through bounded advances.
    let mut drain = 0;
    while !instance.phase().is_terminal() {
        instance.advance(&mut runtime, 4).expect("cancel drain");
        drain += 1;
        assert!(drain < 50, "cancellation did not drain");
    }
    assert_eq!(instance.phase(), CollaborationPhase::Cancelled);

    // No run entered the repository after the cancellation request.
    assert_eq!(
        runtime.repository().len(),
        runs_at_cancel,
        "a post-cancel child run was admitted"
    );

    // The in-flight child run reached a real cancelled terminal and every
    // retained attempt has a terminal observation.
    assert!(
        instance
            .history()
            .iter()
            .any(|attempt| attempt.terminal.as_deref() == Some("cancelled")),
        "an active child run was legally cancelled"
    );
    assert!(
        instance
            .history()
            .iter()
            .all(|attempt| attempt.terminal.is_some())
    );

    // No allowance stays open: every reservation settled or was released.
    assert_eq!(instance.ledger_view().model_calls_reserved, 0);
    assert_eq!(instance.ledger_view().tool_calls_reserved, 0);
    assert!(instance.ledger_view().reservations.iter().all(|row| {
        row.phase == ReservationPhase::Settled || row.phase == ReservationPhase::Released
    }));

    // Repeated cancellation changes nothing and starts no further run.
    instance.cancel().expect("cancel");
    assert_eq!(runtime.repository().len(), runs_at_cancel);
    assert_eq!(instance.phase(), CollaborationPhase::Cancelled);
}
