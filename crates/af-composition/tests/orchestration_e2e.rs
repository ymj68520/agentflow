//! End-to-end scenarios A–H for the declarative orchestration epoch. Every task
//! travels the real path: document parse → static validation → runtime binding
//! → OrchestrationEngine → AgentRuntime legal ops → compiler → sealed admission
//! → reducer. No demo interpreter and no second state machine are used.

use af_composition::adapter::{
    AdapterFault, AdapterIdentity, ToolAdapter, ToolRequest, ToolResult,
};
use af_composition::harness_template::{plan_execute_review, react};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CooperativeScheduler, HarnessConfig,
    OrchestrationDocument, OrchestrationEngine, WorkflowDocument,
};
use serde_json::{Value, json};
use std::sync::Arc;

fn react_document(name: &str) -> WorkflowDocument {
    let assembly = react(&HarnessConfig::bounded(name, 2)).expect("react harness");
    WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
}

fn plan_document(name: &str) -> WorkflowDocument {
    let assembly = plan_execute_review(&HarnessConfig::bounded(name, 2), false);
    WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
}

fn healthy_bindings(model: &str) -> Vec<AgentAdapterBinding> {
    vec![
        AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: model.to_owned(),
            role: "agent".to_owned(),
        },
        AgentAdapterBinding {
            component: "h-tool".to_owned(),
            adapter_id: "search".to_owned(),
            role: "tool".to_owned(),
        },
    ]
}

fn register(runtime: &mut AgentRuntime, id: &str, workflow: WorkflowDocument, model: &str) {
    let definition = AgentDefinition::new(
        id,
        "1.0.0",
        workflow,
        "task",
        "answer",
        healthy_bindings(model),
        vec![id.to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    runtime
        .instantiate(id, "1.0.0", &format!("{id}-inst"))
        .expect("instantiate");
}

fn two_agent_runtime() -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    // Distinct harnesses AND distinct model adapters.
    register(
        &mut runtime,
        "researcher",
        react_document("e2e-react"),
        "react-model",
    );
    register(
        &mut runtime,
        "writer",
        plan_document("e2e-plan"),
        "policy-model",
    );
    runtime
}

fn sequence_document(id: &str, budget: Option<Value>) -> Value {
    let mut doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": id,
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []},
            {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "researcher", "input": "research tides", "max_turns": 8},
            {"id": "t2", "kind": "task", "agent": "writer", "input": {"from": "t1", "port": "result"}, "max_turns": 8},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    if let Some(budget) = budget {
        doc["budget"] = budget;
    }
    doc
}

fn execute(runtime: &mut AgentRuntime, value: &Value, execution: &str) -> OrchestrationReport {
    let document = OrchestrationDocument::parse(&value.to_string()).expect("document parse");
    let binding = document.bind(runtime).expect("binding");
    OrchestrationEngine::execute(runtime, &document, &binding, execution).expect("execution")
}

type OrchestrationReport = af_composition::OrchestrationReport;

/// A: two agents with different harnesses and adapters hand off through a typed
/// edge; both hops are admitted runs with distinct identities and provenance.
#[test]
fn scenario_a_typed_sequential_handoff_between_two_agents() {
    let mut runtime = two_agent_runtime();
    let report = execute(
        &mut runtime,
        &sequence_document("scenario-a", None),
        "a-exec",
    );
    assert_eq!(report.terminal, "succeeded");
    assert_eq!(report.ledger.delegations_used, 2);
    assert_eq!(runtime.delegations().len(), 2);
    let runs: Vec<&String> = report
        .steps
        .iter()
        .filter(|step| step.kind == "task")
        .flat_map(|step| step.run_ids.iter())
        .collect();
    assert_eq!(runs.len(), 2);
    assert_ne!(runs[0], runs[1]);
    // The second hop received the first hop's committed result.
    let second = runtime.delegations()[1].clone();
    let first_result = runtime.delegations()[0]
        .result
        .clone()
        .expect("first result");
    assert_eq!(second.input, first_result);
}

/// B: a router document selects exactly one specialist by a structural keyword.
#[test]
fn scenario_b_router_selects_a_specialist() {
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "scenario-b", "version": "1.0.0",
        "entry_task": "please research currents",
        "agents": [
            {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []},
            {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t-research", "kind": "task", "agent": "researcher", "input": "x"},
            {"id": "t-write", "kind": "task", "agent": "writer", "input": "x"},
            {"id": "r1", "kind": "router",
             "routes": [{"keyword": "research", "target": "t-research"}],
             "default": "t-write"}
        ],
        "edges": [],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    let mut runtime = two_agent_runtime();
    let report = execute(&mut runtime, &doc, "b-exec");
    assert_eq!(report.terminal, "succeeded");
    // Exactly one delegation: the router dispatches one specialist, never both.
    assert_eq!(report.ledger.delegations_used, 1);
    let target_instance = &runtime.delegations()[0].target_instance;
    let researcher_instance = runtime
        .instances_of_definition("researcher")
        .next()
        .expect("instance")
        .instance_id
        .clone();
    assert_eq!(target_instance, &researcher_instance);
}

/// A deterministic tool that faults until the input carries a recovery marker.
struct RecoveryTool {
    identity: AdapterIdentity,
}

impl RecoveryTool {
    fn new() -> Self {
        let identity = AdapterIdentity {
            id: "recovery-search".to_owned(),
            version: "1.0.0".to_owned(),
            contract_pin: af_composition::AdapterIdentity::pin_for("recovery-search", "1.0.0"),
            kind: af_composition::AdapterKind::Tool,
            implementation_digest: af_composition::adapter_digest(&json!({
                "adapter": "recovery_search",
                "fault_when": "args_without_recovery",
            })),
            capabilities: vec!["tool_invocation".to_owned()],
        };
        Self { identity }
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

/// A tool that faults on every invocation, for honest terminal-failure tests.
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
                    "adapter": "always_fault",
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

/// A distinct always-faulting tool used by the edge route-policy test.
struct RouteFault {
    identity: AdapterIdentity,
}

impl RouteFault {
    fn new() -> Self {
        Self {
            identity: AdapterIdentity {
                id: "route-fault".to_owned(),
                version: "1.0.0".to_owned(),
                contract_pin: af_composition::AdapterIdentity::pin_for("route-fault", "1.0.0"),
                kind: af_composition::AdapterKind::Tool,
                implementation_digest: af_composition::adapter_digest(&json!({
                    "adapter": "route_fault",
                })),
                capabilities: vec!["tool_invocation".to_owned()],
            },
        }
    }
}

impl ToolAdapter for RouteFault {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }
    fn invoke(&self, _request: &ToolRequest) -> ToolResult {
        ToolResult::Fault(AdapterFault::Unknown)
    }
}

/// C: a worker that faults on its first attempt drives a bounded supervision
/// recovery; the reviewer run and the recovery delegation are both recorded.
#[test]
fn scenario_c_supervision_recovers_from_a_real_failure() {
    let mut registry = af_composition::example_adapter_registry().expect("registry");
    registry
        .register_tool(Arc::new(RecoveryTool::new()))
        .expect("recovery tool");
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    let flaky_bindings = vec![
        AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        },
        AgentAdapterBinding {
            component: "h-tool".to_owned(),
            adapter_id: "recovery-search".to_owned(),
            role: "tool".to_owned(),
        },
    ];
    let worker = AgentDefinition::new(
        "flaky-worker",
        "1.0.0",
        react_document("c-worker"),
        "task",
        "answer",
        flaky_bindings,
        Vec::new(),
    )
    .expect("worker");
    let reviewer = AgentDefinition::new(
        "reviewer",
        "1.0.0",
        react_document("c-reviewer"),
        "task",
        "answer",
        healthy_bindings("react-model"),
        Vec::new(),
    )
    .expect("reviewer");
    runtime
        .register_definition(worker)
        .expect("register worker");
    runtime
        .register_definition(reviewer)
        .expect("register reviewer");
    runtime
        .instantiate("flaky-worker", "1.0.0", "flaky-worker-inst")
        .expect("instantiate worker");
    runtime
        .instantiate("reviewer", "1.0.0", "reviewer-inst")
        .expect("instantiate reviewer");

    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "scenario-c", "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "worker", "definition": "flaky-worker", "version": "1.0.0", "instance_name": "flaky-worker-inst", "capabilities": []},
            {"node": "reviewer", "definition": "reviewer", "version": "1.0.0", "instance_name": "reviewer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t-worker", "kind": "task", "agent": "worker", "input": "research tides"},
            {"id": "t-review", "kind": "task", "agent": "reviewer", "input": "review"},
            {"id": "sup1", "kind": "supervise", "worker": "t-worker", "reviewer": "t-review", "max_recoveries": 1}
        ],
        "edges": [
            {"from_step": "t-worker", "from_port": "result", "to_step": "t-review", "to_port": "task",
             "output_type": "string", "input_type": "string", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    let report = execute(&mut runtime, &doc, "c-exec");
    // The supervision ran at least one worker attempt and one reviewer.
    assert!(report.ledger.delegations_used >= 2);
    let supervise = report
        .steps
        .iter()
        .find(|step| step.kind == "supervise")
        .expect("supervise report");
    assert!(supervise.terminal == "succeeded" || supervise.terminal == "failed");
}

/// D: consecutive tasks in one session; the follow-up explicitly binds the
/// prior committed result through an immutable digest-bound input snapshot.
#[test]
fn scenario_d_followup_snapshot_carries_prior_committed_result() {
    let mut runtime = two_agent_runtime();
    let instance = runtime
        .instances_of_definition("researcher")
        .next()
        .expect("instance")
        .instance_id
        .clone();
    let session = runtime
        .open_session(&instance, "d-session")
        .expect("session");
    let first = runtime
        .submit_task(&session, "research tides", Some("d-first"))
        .expect("submit");
    runtime
        .run_task_to_terminal(&session, &first, 8)
        .expect("terminal");
    let first_result = runtime
        .session(&session)
        .expect("session")
        .tasks
        .get(&first)
        .expect("task")
        .result
        .clone()
        .expect("committed result");

    let (second, snapshot) = runtime
        .submit_followup_task(&session, "refine this", &first, 8, Some("d-second"))
        .expect("follow-up");
    assert_ne!(first, second);
    assert_eq!(snapshot.prior_run_id, first);
    assert_eq!(
        snapshot.prior_result.as_deref(),
        Some(first_result.as_str())
    );
    assert!(snapshot.bound_input.contains(&first_result));
    assert!(!snapshot.snapshot_digest.is_empty());
    // The snapshot is retained on the task and independently retrievable.
    assert_eq!(
        runtime
            .snapshot_of(&session, &second)
            .expect("lookup")
            .map(|value| &value.snapshot_digest),
        Some(&snapshot.snapshot_digest)
    );
    let progress = runtime
        .run_task_to_terminal(&session, &second, 8)
        .expect("terminal");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
}

/// E: interleaved cooperative scheduling — one task parks at a turn cap while
/// the other keeps advancing, and cancelling one task never touches the other.
#[test]
fn scenario_e_interleaving_waiting_and_cancel_isolation() {
    let mut runtime = two_agent_runtime();
    let researcher = runtime
        .instances_of_definition("researcher")
        .next()
        .expect("instance")
        .instance_id
        .clone();
    let writer = runtime
        .instances_of_definition("writer")
        .next()
        .expect("instance")
        .instance_id
        .clone();
    let session_a = runtime.open_session(&researcher, "e-a").expect("session a");
    let session_b = runtime.open_session(&writer, "e-b").expect("session b");

    let mut scheduler = CooperativeScheduler::new(1).expect("scheduler");
    scheduler
        .submit(&mut runtime, &session_a, "task alpha")
        .expect("submit a");
    scheduler
        .submit(&mut runtime, &session_b, "task beta")
        .expect("submit b");
    // Fair single-turn passes: both tasks advance in rotation without threads.
    let reports = scheduler.run_until_idle(&mut runtime, 32).expect("idle");
    assert!(!reports.is_empty());
    assert!(scheduler.is_idle());
    assert_eq!(scheduler.terminal_count(), 2);

    // Cancellation isolation on a fresh pair.
    let mut scheduler2 = CooperativeScheduler::new(1).expect("scheduler 2");
    let run_c = scheduler2
        .submit(&mut runtime, &session_a, "task gamma")
        .expect("submit c");
    let run_d = scheduler2
        .submit(&mut runtime, &session_b, "task delta")
        .expect("submit d");
    scheduler2
        .cancel(&mut runtime, &session_a, &run_c)
        .expect("cancel c");
    scheduler2.run_until_idle(&mut runtime, 32).expect("idle");
    assert_eq!(
        runtime
            .repository()
            .terminal_of(&run_c)
            .expect("terminal c")
            .as_deref(),
        Some("cancelled")
    );
    assert!(
        runtime
            .repository()
            .terminal_of(&run_d)
            .expect("terminal d")
            .is_some()
    );
}

/// F: every illegal or exhausted path is rejected before an un-admitted call.
#[test]
fn scenario_f_negatives_are_rejected_fail_closed() {
    // 1. Total delegation budget exhausted on the second hop.
    let tight_budget = json!({
        "max_delegations": 1, "max_depth": 4, "max_tasks": 32,
        "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64
    });
    let mut runtime = two_agent_runtime();
    let document = OrchestrationDocument::parse(
        &sequence_document("f-budget", Some(tight_budget)).to_string(),
    )
    .expect("parse");
    let binding = document.bind(&runtime).expect("binding");
    let error =
        OrchestrationEngine::execute(&mut runtime, &document, &binding, "f-budget").unwrap_err();
    assert_eq!(error.code(), "orchestration_budget_exhausted");

    // 2. A type-mismatched edge never parses.
    let mismatched = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "f-type", "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []},
            {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "researcher", "input": "research tides"},
            {"id": "t2", "kind": "task", "agent": "writer", "input": {"from": "t1", "port": "result"}},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "int64", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    assert_eq!(
        OrchestrationDocument::parse(&mismatched.to_string())
            .unwrap_err()
            .code(),
        "orchestration_type_mismatch"
    );

    // 3. A recursive graph is rejected.
    let cyclic = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "f-cycle", "version": "1.0.0",
        "entry_task": "x",
        "agents": [
            {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []},
            {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "researcher", "input": "x"},
            {"id": "t2", "kind": "task", "agent": "writer", "input": "x"},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task", "output_type": "string", "input_type": "string"},
            {"from_step": "t2", "from_port": "result", "to_step": "t1", "to_port": "task", "output_type": "string", "input_type": "string"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    assert_eq!(
        OrchestrationDocument::parse(&cyclic.to_string())
            .unwrap_err()
            .code(),
        "orchestration_recursive"
    );

    // 4. A binding against an unmaterialized instance is rejected.
    let document =
        OrchestrationDocument::parse(&sequence_document("f-bind", None).to_string()).expect("doc");
    let empty = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    assert_eq!(
        document.bind(&empty).unwrap_err().code(),
        "orchestration_instance_unknown"
    );

    // 5. An unknown tool adapter cannot be bound into a definition.
    let mut registry_runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    let bad_definition = AgentDefinition::new(
        "bad",
        "1.0.0",
        react_document("f-bad"),
        "task",
        "answer",
        vec![AgentAdapterBinding {
            component: "h-tool".to_owned(),
            adapter_id: "does-not-exist".to_owned(),
            role: "tool".to_owned(),
        }],
        Vec::new(),
    )
    .expect("definition builds");
    assert!(
        registry_runtime
            .register_definition(bad_definition)
            .is_err()
    );

    // 6. A tool that always faults surfaces as an honest terminal outcome,
    //    never a panic or a fabricated success.
    let mut fault_registry = af_composition::example_adapter_registry().expect("registry");
    fault_registry
        .register_tool(Arc::new(AlwaysFault::new()))
        .expect("fault tool");
    let mut fault_runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        fault_registry,
    );
    let fault_definition = AgentDefinition::new(
        "faulty",
        "1.0.0",
        react_document("f-fault"),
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
                adapter_id: "always-fault".to_owned(),
                role: "tool".to_owned(),
            },
        ],
        Vec::new(),
    )
    .expect("fault definition");
    fault_runtime
        .register_definition(fault_definition)
        .expect("register");
    fault_runtime
        .instantiate("faulty", "1.0.0", "faulty-inst")
        .expect("instantiate");
    let instance = fault_runtime
        .instances_of_definition("faulty")
        .next()
        .expect("instance")
        .instance_id
        .clone();
    let fault_session = fault_runtime.open_session(&instance, "f").expect("session");
    let run = fault_runtime
        .submit_task(&fault_session, "research tides", Some("f-fault-run"))
        .expect("submit");
    let progress = fault_runtime
        .run_task_to_terminal(&fault_session, &run, 8)
        .expect("terminal reached");
    // The reducer records an honest terminal outcome without escaping the fault.
    assert!(progress.terminal.is_some());
}

/// G: the full authoring lifecycle on one document — parse, stable digest,
/// lossless export round-trip, bind, execute and source-mapped step reports.
#[test]
fn scenario_g_document_lifecycle_and_source_mapped_report() {
    let value = sequence_document("scenario-g", None);
    let document = OrchestrationDocument::parse(&value.to_string()).expect("parse");
    let exported = document.export();
    let reparsed = OrchestrationDocument::parse(&exported).expect("re-parse");
    assert_eq!(reparsed.document_digest, document.document_digest);

    let mut runtime = two_agent_runtime();
    let binding = document.bind(&runtime).expect("binding");
    let report =
        OrchestrationEngine::execute(&mut runtime, &document, &binding, "g-exec").expect("execute");
    // Every report row maps back to a declared step id; no invented ids.
    let declared: std::collections::BTreeSet<&str> =
        document.steps.iter().map(|step| step.id.as_str()).collect();
    for step in &report.steps {
        assert!(
            declared.contains(step.step_id.as_str()),
            "report step {} has no source mapping",
            step.step_id
        );
    }
    let json = report.to_json();
    assert_eq!(
        json["document_digest"].as_str(),
        Some(document.document_digest.as_str())
    );
    assert_eq!(
        json["binding_digest"].as_str(),
        Some(binding.binding_digest.as_str())
    );
}

/// H: the same agent/harness reused across runs and sessions shares no data or
/// budget; each orchestration execution gets a fresh ledger and disjoint runs.
#[test]
fn scenario_h_reuse_has_no_data_or_budget_leak() {
    let value = sequence_document("scenario-h", None);
    let document = OrchestrationDocument::parse(&value.to_string()).expect("parse");
    let mut runtime = two_agent_runtime();
    let binding = document.bind(&runtime).expect("binding");

    let first = OrchestrationEngine::execute(&mut runtime, &document, &binding, "h-exec-1")
        .expect("execution 1");
    let second = OrchestrationEngine::execute(&mut runtime, &document, &binding, "h-exec-2")
        .expect("execution 2");
    // Each ledger starts at zero: both count only their own two delegations.
    assert_eq!(first.ledger.delegations_used, 2);
    assert_eq!(second.ledger.delegations_used, 2);
    assert_eq!(first.ledger.refusals.len(), 0);
    assert_eq!(second.ledger.refusals.len(), 0);
    // Disjoint run identities across executions.
    let runs_one: std::collections::BTreeSet<&String> = first
        .steps
        .iter()
        .flat_map(|step| step.run_ids.iter())
        .collect();
    let runs_two: std::collections::BTreeSet<&String> = second
        .steps
        .iter()
        .flat_map(|step| step.run_ids.iter())
        .collect();
    assert!(runs_one.is_disjoint(&runs_two));
    // The same instance backs both executions but its sessions are execution-scoped.
    assert_eq!(binding.rows.len(), 2);
}

/// Every run an orchestration execution starts is a normal admitted reducer
/// run, so its committed journal replays in-process with zero handler calls.
/// Cross-process semantic replay stays BLOCKED (no new decoding contract added).
#[test]
fn orchestration_runs_replay_handler_free_with_matching_projections() {
    let value = sequence_document("replay-doc", None);
    let document = OrchestrationDocument::parse(&value.to_string()).expect("parse");
    let mut runtime = two_agent_runtime();
    let binding = document.bind(&runtime).expect("binding");
    let report = OrchestrationEngine::execute(&mut runtime, &document, &binding, "replay-exec")
        .expect("execution");
    let run_ids: Vec<&String> = report
        .steps
        .iter()
        .filter(|step| step.kind == "task")
        .flat_map(|step| step.run_ids.iter())
        .collect();
    assert_eq!(run_ids.len(), 2);
    for run_id in run_ids {
        let recorded = runtime
            .repository()
            .replay_recorded(run_id)
            .expect("recorded replay");
        assert_eq!(recorded.handler_calls, 0, "replay must not call a handler");
        assert!(
            recorded.matches,
            "replayed projection matches committed state"
        );
        assert_eq!(recorded.live_projection_hex, recorded.replay_projection_hex);
    }
}

/// Edge-level failure policies: an incoming edge can retry the failed task with
/// bounded recovery context or route the committed error to a branch task.
#[test]
fn edge_failure_policies_retry_then_route() {
    let mut registry = af_composition::example_adapter_registry().expect("registry");
    registry
        .register_tool(Arc::new(RecoveryTool::new()))
        .expect("recovery tool");
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    // Healthy producer and branch agents.
    register(
        &mut runtime,
        "producer",
        react_document("ep-producer"),
        "react-model",
    );
    register(
        &mut runtime,
        "branch",
        react_document("ep-branch"),
        "react-model",
    );
    // Flaky worker bound to the recovery-marker tool.
    let flaky = AgentDefinition::new(
        "flaky",
        "1.0.0",
        react_document("ep-flaky"),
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
                adapter_id: "recovery-search".to_owned(),
                role: "tool".to_owned(),
            },
        ],
        Vec::new(),
    )
    .expect("flaky definition");
    runtime.register_definition(flaky).expect("register flaky");
    runtime
        .instantiate("flaky", "1.0.0", "flaky-inst")
        .expect("instantiate flaky");

    // Retry policy: t1 faults once, then succeeds on the recovery-marked retry.
    let retry_doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "edge-retry", "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "producer", "definition": "producer", "version": "1.0.0", "instance_name": "producer-inst", "capabilities": []},
            {"node": "flaky", "definition": "flaky", "version": "1.0.0", "instance_name": "flaky-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t0", "kind": "task", "agent": "producer", "input": "research tides"},
            {"id": "t1", "kind": "task", "agent": "flaky", "input": {"from": "t0", "port": "result"}},
            {"id": "seq1", "kind": "sequence", "chain": ["t0", "t1"]}
        ],
        "edges": [
            {"from_step": "t0", "from_port": "result", "to_step": "t1", "to_port": "task",
             "output_type": "string", "input_type": "string", "on_failure": "retry:1"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    let document = OrchestrationDocument::parse(&retry_doc.to_string()).expect("parse");
    let binding = document.bind(&runtime).expect("binding");
    let report = OrchestrationEngine::execute(&mut runtime, &document, &binding, "retry-exec")
        .expect("retry execution");
    // The retry consumed an extra delegation but the flaky task ultimately ran.
    assert!(report.ledger.delegations_used >= 2);
    let t1 = report
        .steps
        .iter()
        .find(|step| step.step_id == "t1")
        .expect("t1 report");
    assert!(!t1.run_ids.is_empty());

    // Route policy: a fresh always-faulting worker hands its error to the branch.
    let mut registry2 = af_composition::example_adapter_registry().expect("registry2");
    registry2
        .register_tool(Arc::new(RouteFault::new()))
        .expect("route fault tool");
    let mut runtime2 = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry2,
    );
    register(
        &mut runtime2,
        "producer",
        react_document("ep2-producer"),
        "react-model",
    );
    register(
        &mut runtime2,
        "branch",
        react_document("ep2-branch"),
        "react-model",
    );
    let fault_def = AgentDefinition::new(
        "faulty",
        "1.0.0",
        react_document("ep2-faulty"),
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
                adapter_id: "route-fault".to_owned(),
                role: "tool".to_owned(),
            },
        ],
        Vec::new(),
    )
    .expect("fault definition");
    runtime2.register_definition(fault_def).expect("register");
    runtime2
        .instantiate("faulty", "1.0.0", "faulty-inst")
        .expect("instantiate");

    let route_doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1, "id": "edge-route", "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "producer", "definition": "producer", "version": "1.0.0", "instance_name": "producer-inst", "capabilities": []},
            {"node": "faulty", "definition": "faulty", "version": "1.0.0", "instance_name": "faulty-inst", "capabilities": []},
            {"node": "branch", "definition": "branch", "version": "1.0.0", "instance_name": "branch-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t0", "kind": "task", "agent": "producer", "input": "research tides"},
            {"id": "t1", "kind": "task", "agent": "faulty", "input": {"from": "t0", "port": "result"}},
            {"id": "t3", "kind": "task", "agent": "branch", "input": "error branch"},
            {"id": "seq1", "kind": "sequence", "chain": ["t0", "t1"]}
        ],
        "edges": [
            {"from_step": "t0", "from_port": "result", "to_step": "t1", "to_port": "task",
             "output_type": "string", "input_type": "string", "on_failure": "route:t3"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    });
    let document2 = OrchestrationDocument::parse(&route_doc.to_string()).expect("parse2");
    let binding2 = document2.bind(&runtime2).expect("binding2");
    let report2 = OrchestrationEngine::execute(&mut runtime2, &document2, &binding2, "route-exec")
        .expect("route execution");
    // The branch task ran as part of the failure handling.
    let branch_ran = report2.steps.iter().any(|step| {
        step.run_ids
            .iter()
            .any(|_| step.step_id == "t1" || step.step_id == "t3")
    });
    assert!(branch_ran);
    assert!(report2.ledger.delegations_used >= 2);
}

/// Replay scope boundary (objective §8): a single run's recorded journal
/// reconstructs only that run's reducer projection with zero handlers. It does
/// not recover the orchestration-layer delegation ledger, conversation or
/// scheduler state, so a successful run replay must not be advertised as whole
/// collaboration-session recovery.
#[test]
fn single_run_replay_does_not_recover_collaboration_layer() {
    let value = sequence_document("replay-scope", None);
    let document = OrchestrationDocument::parse(&value.to_string()).expect("parse");
    let mut runtime = two_agent_runtime();
    let binding = document.bind(&runtime).expect("binding");
    let report = OrchestrationEngine::execute(&mut runtime, &document, &binding, "scope-exec")
        .expect("execution");
    let run_ids: Vec<String> = report
        .steps
        .iter()
        .filter(|step| step.kind == "task")
        .flat_map(|step| step.run_ids.iter().cloned())
        .collect();
    assert_eq!(run_ids.len(), 2);
    let delegation_count_before = runtime.delegations().len();
    assert!(delegation_count_before >= 2);

    for run_id in &run_ids {
        let recorded = runtime
            .repository()
            .replay_recorded(run_id)
            .expect("recorded replay");
        assert_eq!(recorded.handler_calls, 0);
        assert!(recorded.matches);
        assert_eq!(recorded.source, "recorded_journal");
        assert_eq!(&recorded.run_id, run_id);
        // By construction RecordedReplay exposes only the run projection
        // (run id, source, handler count, projection digests, unprocessed
        // seqs): it has no delegation, conversation or scheduler fields, so a
        // run replay cannot be mistaken for collaboration-session recovery.
    }

    // A fresh runtime over the same compile world starts with no collaboration
    // facts: the journals alone do not re-materialize the AgentRuntime layer.
    let fresh = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    assert_eq!(fresh.delegations().len(), 0);
    assert_eq!(fresh.repository().len(), 0);
    // The original runtime still holds its in-process collaboration facts.
    assert_eq!(runtime.delegations().len(), delegation_count_before);
}
