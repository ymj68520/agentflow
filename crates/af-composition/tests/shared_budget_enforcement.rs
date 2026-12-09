//! Shared collaboration budget enforcement.
//!
//! The shared orchestration envelope must constrain every child run *before*
//! its next business call, not merely reconcile counts after a run finishes.
//! These tests cover three layers:
//!
//! 1. repository: a runtime budget override can only tighten the document's
//!    own pre-dispatch gate (the sealed admission digest is untouched);
//! 2. agent delegation: the `budget` envelope carried by a delegation is a
//!    real preparation-gate constraint, not decorative evidence;
//! 3. orchestration: the shared `model_calls` / `tool_calls` allowance is
//!    reserved before a run is prepared and reconciled from committed facts,
//!    so sequential tasks, fan-out interleaving, zero budgets and retries
//!    can never jointly overrun the envelope.
//!
//! All tests drive the real prepare → admit → driver → reducer path; no test
//! fabricates a run state or runs a second interpreter.

use std::collections::BTreeMap;

use af_composition::harness_template::{HarnessConfig, react};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, BudgetLimits, CompileWorld,
    OrchestrationDocument, OrchestrationEngine, RunRepository, WorkflowDocument,
    collaboration_budget,
};
use serde_json::{Value, json};

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// Two sequential tool nodes with no document-declared budget, so any
/// enforced limit must come from the runtime override.
fn two_tool_document(budgets: &str) -> WorkflowDocument {
    let text = format!(
        r#"{{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "shared-budget-tools",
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
  "budgets": {budgets}
}}"#
    );
    WorkflowDocument::parse(&text).expect("document")
}

fn single_tool_document() -> WorkflowDocument {
    let text = r#"{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "shared-budget-one",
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
  "budgets": {}
}"#;
    WorkflowDocument::parse(text).expect("document")
}

// ---------------------------------------------------------------------------
// Layer 1: repository runtime override (worker-side tightening only)
// ---------------------------------------------------------------------------

#[test]
fn runtime_override_tightens_an_unbounded_document_gate() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    // The document itself declares no tool budget.
    let document = two_tool_document("{}");
    let prepared = repo
        .prepare_run_with_budget(
            &document,
            &inputs(&[("topic", "tide")]),
            Some("run-tight"),
            Some(BudgetLimits {
                tool_calls: Some(1),
                ..Default::default()
            }),
        )
        .expect("prepare");
    let handle = repo.start_run(&prepared.run_id).expect("run to terminal");
    assert_eq!(handle.status, "terminal");
    let report = repo.report(&prepared.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(report.invocations.len(), 1, "only alpha is admitted");
    assert_eq!(report.invocations[0].component, "alpha-tool");
    assert_eq!(report.budget_refusals.len(), 1);
    assert_eq!(report.budget_refusals[0].budget, "tool_calls");
    assert_eq!(report.budget_refusals[0].component, "beta-tool");
}

#[test]
fn runtime_override_cannot_loosen_the_document_gate() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    // Document allows one tool call; the override asks for nine. The document
    // gate must win because tightening takes the per-dimension minimum.
    let document = two_tool_document(r#"{"tool_calls": 1}"#);
    let prepared = repo
        .prepare_run_with_budget(
            &document,
            &inputs(&[("topic", "tide")]),
            Some("run-loosen"),
            Some(BudgetLimits {
                tool_calls: Some(9),
                ..Default::default()
            }),
        )
        .expect("prepare");
    let handle = repo.start_run(&prepared.run_id).expect("run");
    assert_eq!(handle.status, "terminal");
    let report = repo.report(&prepared.run_id).expect("report");
    assert_eq!(report.invocations.len(), 1);
    assert_eq!(report.budget_refusals.len(), 1);
    assert_eq!(report.budget_refusals[0].component, "beta-tool");
}

#[test]
fn zero_runtime_override_refuses_without_a_handler_call() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = single_tool_document();
    let prepared = repo
        .prepare_run_with_budget(
            &document,
            &inputs(&[("topic", "tide")]),
            Some("run-zero"),
            Some(BudgetLimits {
                tool_calls: Some(0),
                ..Default::default()
            }),
        )
        .expect("prepare");
    let handle = repo.start_run(&prepared.run_id).expect("run");
    assert_eq!(handle.status, "terminal");
    let report = repo.report(&prepared.run_id).expect("report");
    assert!(report.invocations.is_empty(), "no handler call");
    assert!(
        !report
            .journal_events
            .iter()
            .any(|event| event == "TaskAttemptStarted"),
        "no fabricated attempt start"
    );
    assert_eq!(report.budget_refusals.len(), 1);
    assert_eq!(report.budget_refusals[0].budget, "tool_calls");
}

// ---------------------------------------------------------------------------
// Layer 2: delegation envelope is enforced, not merely recorded
// ---------------------------------------------------------------------------

fn react_agent_runtime() -> (AgentRuntime, String) {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    let assembly = react(&HarnessConfig::bounded("shared-react", 2)).expect("react harness");
    let workflow = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document");
    let definition = AgentDefinition::new(
        "worker",
        "1.0.0",
        workflow,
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
        vec!["worker".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let instance_id = runtime
        .instantiate("worker", "1.0.0", "worker-inst")
        .expect("instantiate");
    (runtime, instance_id)
}

#[test]
fn delegation_envelope_blocks_the_second_model_call_at_preparation() {
    let (mut runtime, instance_id) = react_agent_runtime();
    let session_id = runtime
        .open_session(&instance_id, "delegation-session")
        .expect("session");
    // One model call only: the react harness reaches model1, then its second
    // model invocation must be refused by the shared-envelope gate. Before the
    // override was plumbed through, this envelope was decorative evidence and
    // the run simply succeeded.
    let record = runtime
        .delegate(
            &session_id,
            None,
            &instance_id,
            "research tides",
            collaboration_budget(1, 16, 8),
            8,
        )
        .expect("delegation record");
    assert!(record.error.is_some(), "the run must fail its budget gate");
    let report = runtime
        .repository()
        .report(&record.target_run)
        .expect("run report");
    let model_calls = report
        .invocations
        .iter()
        .filter(|invocation| invocation.role == "agent")
        .count();
    assert_eq!(model_calls, 1, "exactly one model call admitted");
    assert!(
        report
            .budget_refusals
            .iter()
            .any(|refusal| refusal.budget == "model_calls"),
        "model_calls refusal must be ledgered: {:?}",
        report.budget_refusals
    );
}

#[test]
fn delegation_envelope_rejects_unknown_dimensions() {
    let (mut runtime, instance_id) = react_agent_runtime();
    let session_id = runtime
        .open_session(&instance_id, "delegation-session")
        .expect("session");
    let bad = json!({"model_calls": 4, "tool_calls": 4, "max_turns": 8, "mystery": 1});
    let error = runtime
        .delegate(&session_id, None, &instance_id, "research tides", bad, 8)
        .unwrap_err();
    assert_eq!(error.code(), "budget_rejected");
}

// ---------------------------------------------------------------------------
// Layer 3: orchestration shared envelope
// ---------------------------------------------------------------------------

fn two_agent_sequence_doc(budget: Value) -> Value {
    let mut doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "shared-seq",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "researcher", "definition": "researcher", "version": "1.0.0",
             "instance_name": "researcher-inst", "capabilities": []},
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "researcher", "input": "research tides", "max_turns": 8},
            {"id": "t2", "kind": "task", "agent": "writer",
             "input": {"from": "t1", "port": "result"}, "max_turns": 8},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "string",
             "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    doc["budget"] = budget;
    doc
}

fn register_worker(runtime: &mut AgentRuntime, node: &str) {
    let assembly = react(&HarnessConfig::bounded(&format!("shared-{node}"), 2)).expect("harness");
    let workflow = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document");
    let definition = AgentDefinition::new(
        node,
        "1.0.0",
        workflow,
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
        vec![node.to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    runtime
        .instantiate(node, "1.0.0", &format!("{node}-inst"))
        .expect("instantiate");
}

fn two_agent_runtime() -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    register_worker(&mut runtime, "researcher");
    register_worker(&mut runtime, "writer");
    runtime
}

#[test]
fn shared_model_cap_blocks_the_second_delegation_before_prepare() {
    let mut runtime = two_agent_runtime();
    let runs_before = runtime.repository().len();
    let doc = two_agent_sequence_doc(json!({
        "max_delegations": 16, "max_depth": 4, "max_tasks": 32,
        "max_turns_per_run": 8, "model_calls": 1, "tool_calls": 64
    }));
    let document = OrchestrationDocument::parse(&doc.to_string()).expect("document");
    let binding = document.bind(&runtime).expect("binding");
    let error = OrchestrationEngine::execute(&mut runtime, &document, &binding, "shared-cap-1")
        .unwrap_err();
    assert_eq!(error.code(), "orchestration_budget_exhausted");
    // Exactly one run was prepared; the second delegation never reached
    // admission, so it could not consume any business call.
    assert_eq!(runtime.repository().len(), runs_before + 1);
    // The first run was itself clamped to one model call.
    let first_run = runtime
        .delegations()
        .first()
        .expect("one delegation")
        .target_run
        .clone();
    let report = runtime.repository().report(&first_run).expect("report");
    let model_calls = report
        .invocations
        .iter()
        .filter(|invocation| invocation.role == "agent")
        .count();
    assert_eq!(model_calls, 1);
    assert!(
        report
            .budget_refusals
            .iter()
            .any(|refusal| refusal.budget == "model_calls"),
        "the child run carries the shared-gate refusal"
    );
}

#[test]
fn zero_shared_budget_prepares_no_run_and_invocates_nothing() {
    let mut runtime = two_agent_runtime();
    let runs_before = runtime.repository().len();
    let doc = two_agent_sequence_doc(json!({
        "max_delegations": 16, "max_depth": 4, "max_tasks": 32,
        "max_turns_per_run": 8, "model_calls": 0, "tool_calls": 64
    }));
    let document = OrchestrationDocument::parse(&doc.to_string()).expect("document");
    let binding = document.bind(&runtime).expect("binding");
    let error =
        OrchestrationEngine::execute(&mut runtime, &document, &binding, "shared-zero").unwrap_err();
    assert_eq!(error.code(), "orchestration_budget_exhausted");
    assert_eq!(runtime.repository().len(), runs_before);
    assert!(runtime.delegations().is_empty());
}

#[test]
fn healthy_envelope_lets_both_delegations_complete_and_reconciles_counts() {
    let mut runtime = two_agent_runtime();
    let doc = two_agent_sequence_doc(json!({
        "max_delegations": 16, "max_depth": 4, "max_tasks": 32,
        "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64
    }));
    let document = OrchestrationDocument::parse(&doc.to_string()).expect("document");
    let binding = document.bind(&runtime).expect("binding");
    let report = OrchestrationEngine::execute(&mut runtime, &document, &binding, "shared-healthy")
        .expect("execution");
    assert_eq!(report.terminal, "succeeded");
    assert_eq!(report.ledger.delegations_used, 2);
    // Every reservation is released after reconciliation.
    assert_eq!(report.ledger.model_calls_reserved, 0);
    assert_eq!(report.ledger.tool_calls_reserved, 0);
    // Observed counts are positive facts and never exceed the envelope.
    assert!(report.ledger.model_calls_observed > 0);
    assert!(report.ledger.model_calls_observed <= report.ledger.model_calls_cap);
    assert!(report.ledger.tool_calls_observed <= report.ledger.tool_calls_cap);
}

#[test]
fn fanout_reservations_constrain_interleaved_runs_to_the_shared_cap() {
    let mut runtime = two_agent_runtime();
    let runs_before = runtime.repository().len();
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "shared-fan",
        "version": "1.0.0",
        "entry_task": "fan out",
        "agents": [
            {"node": "researcher", "definition": "researcher", "version": "1.0.0",
             "instance_name": "researcher-inst", "capabilities": []},
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "fan1", "kind": "fan_out", "assignments": [
                {"target": "t1", "task": "research tides"},
                {"target": "t2", "task": "research winds"}
            ]},
            {"id": "t1", "kind": "task", "agent": "researcher", "input": "research tides", "max_turns": 8},
            {"id": "t2", "kind": "task", "agent": "writer", "input": "research winds", "max_turns": 8}
        ],
        "edges": [],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 1, "tool_calls": 64}
    });
    let document = OrchestrationDocument::parse(&doc.to_string()).expect("document");
    let binding = document.bind(&runtime).expect("binding");
    let error = OrchestrationEngine::execute(&mut runtime, &document, &binding, "shared-fan-1")
        .unwrap_err();
    assert_eq!(error.code(), "orchestration_budget_exhausted");
    // The first assignment reserves the single remaining model allowance; the
    // second is refused before its run is prepared, so the two interleaved
    // children cannot each take the full envelope.
    assert!(
        runtime.repository().len() <= runs_before + 1,
        "at most one interleaved run was prepared"
    );
}
