//! End-to-end scenarios A–H for the agent collaboration epoch. Every run goes
//! through the real parse → compile → sealed admission → reducer path driven by
//! typed adapters; no demo interpreter is used.

use af_composition::adapter::{
    AdapterBindingRequest, AdapterFault, AdapterHandler, AdapterIdentity, AdapterRegistry,
    EchoToolAdapter, FaultToolAdapter, ReactiveModelAdapter, ToolAdapter, ToolRequest, ToolResult,
    ValidatorToolAdapter,
};
use af_composition::harness_template::react;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, BudgetLimits, Collaboration,
    ConversationRole, CooperativeScheduler, FanOutAssignment, HarnessConfig, InvocationHandler,
    InvocationReply, InvocationRequest, ModelAdapter, RoutingRule, WorkflowDocument,
};
use std::collections::BTreeMap;
use std::sync::Arc;

fn react_workflow() -> WorkflowDocument {
    let assembly = react(&HarnessConfig::bounded("e2e-react", 2)).expect("harness");
    WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
}

fn model_tool_bindings() -> Vec<AgentAdapterBinding> {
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

fn runtime_with_agents(names: &[&str]) -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    for name in names {
        let definition = AgentDefinition::new(
            name,
            "1.0.0",
            react_workflow(),
            "task",
            "answer",
            model_tool_bindings(),
            vec![(*name).to_owned()],
        )
        .expect("definition");
        runtime.register_definition(definition).expect("register");
        runtime
            .instantiate(name, "1.0.0", &format!("{name}-inst"))
            .expect("instantiate");
    }
    runtime
}

fn instance_of(runtime: &AgentRuntime, definition: &str) -> String {
    runtime
        .instances_of_definition(definition)
        .next()
        .expect("instance")
        .instance_id
        .clone()
}

/// A: a user-defined agent bound to a custom harness processes two consecutive
/// tasks in one session, both through the adapter-driven runtime.
#[test]
fn scenario_a_agent_handles_two_consecutive_tasks() {
    let mut runtime = runtime_with_agents(&["writer"]);
    let instance = instance_of(&runtime, "writer");
    let session = runtime.open_session(&instance, "conv").expect("session");

    for (text, run_id) in [("research tides", "a-1"), ("research currents", "a-2")] {
        let run = runtime
            .submit_task(&session, text, Some(run_id))
            .expect("submit");
        let progress = runtime
            .run_task_to_terminal(&session, &run, 8)
            .expect("terminal");
        assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    }
    let record = runtime.session(&session).expect("session");
    assert_eq!(record.tasks.len(), 2);
    assert!(
        record
            .conversation
            .by_role(ConversationRole::User)
            .any(|message| message.content == "research tides")
    );
    assert!(
        record
            .conversation
            .by_role(ConversationRole::Model)
            .next()
            .is_some()
    );
}

/// B: the model's real decision selects the tool, the tool observation enters
/// the next model turn, and the model then finalizes and stops. The test never
/// pre-scripts the branch; the context drives it.
#[test]
fn scenario_b_model_driven_tool_then_final_stops() {
    let mut runtime = runtime_with_agents(&["writer"]);
    let instance = instance_of(&runtime, "writer");
    let session = runtime.open_session(&instance, "b").expect("session");
    let run = runtime
        .submit_task(&session, "research tides", Some("b-run"))
        .expect("submit");
    runtime
        .run_task_to_terminal(&session, &run, 8)
        .expect("terminal");
    let report = runtime.repository().report(&run).expect("report");
    // One model-driven tool selection and a later final branch.
    let select_events = report
        .journal_events
        .iter()
        .filter(|event| *event == "SelectCaseChosen")
        .count();
    assert!(select_events >= 2, "tool branch then final branch");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
}

/// C: a structural router dispatches by structured input to a specialist.
#[test]
fn scenario_c_router_routes_by_structured_input() {
    let mut runtime = runtime_with_agents(&["generalist", "researcher"]);
    let generalist = instance_of(&runtime, "generalist");
    let researcher = instance_of(&runtime, "researcher");
    let source = runtime
        .open_session(&generalist, "coordinator")
        .expect("source");
    let rules = vec![RoutingRule {
        keyword: "research".to_owned(),
        specialist_instance: researcher.clone(),
    }];
    let routed = Collaboration::route(
        &mut runtime,
        &source,
        &rules,
        &generalist,
        "please research tides",
        8,
    )
    .expect("route");
    assert_eq!(routed.selected_instance, researcher);
    assert_eq!(routed.matched_on, "research");
    assert!(routed.result.is_some());
}

/// D: a supervisor→worker→reviewer cycle records bounded recovery provenance.
#[test]
fn scenario_d_supervisor_worker_reviewer_bounded_cycle() {
    let mut runtime = runtime_with_agents(&["worker", "reviewer"]);
    let worker = instance_of(&runtime, "worker");
    let reviewer = instance_of(&runtime, "reviewer");
    let source = runtime.open_session(&worker, "sup").expect("source");
    let result = Collaboration::supervise(
        &mut runtime,
        &source,
        &worker,
        &reviewer,
        "research tides",
        1,
        8,
    )
    .expect("supervision");
    assert!(!result.worker_delegations.is_empty());
    assert!(result.attempts >= 1);
    // Every delegation carries explicit source/target/run provenance.
    for delegation in &result.worker_delegations {
        assert!(delegation.target_run.contains("run-") || !delegation.target_run.is_empty());
        assert_eq!(delegation.target_instance, worker);
    }
}

/// A deterministic tool that fails with a timeout for the original task and
/// succeeds once the supervisor hands back a recovery input. This makes the
/// supervisor recovery branch observable without real async or timers.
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
            implementation_digest: af_composition::adapter_digest(&serde_json::json!({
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

/// D (recovery): an injected worker timeout makes the first worker delegation
/// fail; the bounded supervisor loop retries with a recovery input and the
/// second worker delegation succeeds, exercising the real recovery branch.
#[test]
fn scenario_d_worker_failure_drives_bounded_recovery() {
    let mut registry = af_composition::example_adapter_registry().expect("registry");
    registry
        .register_tool(Arc::new(RecoveryTool::new()))
        .expect("recovery tool");
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    // The flaky worker binds its business tool to the recovery adapter; the
    // reviewer keeps the healthy search tool.
    let worker_bindings = vec![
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
    let healthy_bindings = model_tool_bindings();
    let worker_def = AgentDefinition::new(
        "flaky-worker",
        "1.0.0",
        react_workflow(),
        "task",
        "answer",
        worker_bindings,
        vec![],
    )
    .expect("worker definition");
    let reviewer_def = AgentDefinition::new(
        "reviewer",
        "1.0.0",
        react_workflow(),
        "task",
        "answer",
        healthy_bindings,
        vec![],
    )
    .expect("reviewer definition");
    runtime
        .register_definition(worker_def)
        .expect("register worker");
    runtime
        .register_definition(reviewer_def)
        .expect("register reviewer");
    let worker = runtime
        .instantiate("flaky-worker", "1.0.0", "w")
        .expect("worker instance");
    let reviewer = runtime
        .instantiate("reviewer", "1.0.0", "r")
        .expect("reviewer instance");
    let source = runtime.open_session(&worker, "sup").expect("source");

    let result = Collaboration::supervise(
        &mut runtime,
        &source,
        &worker,
        &reviewer,
        "research tides",
        2,
        8,
    )
    .expect("supervision");

    // A second worker delegation proves the recovery branch actually ran.
    assert!(
        result.attempts >= 2,
        "expected a recovered retry, got {} attempts",
        result.attempts
    );
    assert!(result.worker_delegations.len() >= 2);
    // The first worker attempt failed; a later attempt carried recovery context.
    let recovery_hop = result
        .worker_delegations
        .iter()
        .find(|delegation| delegation.input.contains("recovery attempt"));
    assert!(recovery_hop.is_some(), "no recovery input was delegated");
    assert!(result.worker_delegations[0].error.is_some());
}

/// E: multiple agents run independently and rendezvous with independent outputs;
/// no value join is fabricated.
#[test]
fn scenario_e_multi_agent_independent_outputs() {
    let mut runtime = runtime_with_agents(&["writer", "generalist"]);
    let writer = instance_of(&runtime, "writer");
    let generalist = instance_of(&runtime, "generalist");
    let source = runtime.open_session(&writer, "fan").expect("source");
    let assignments = vec![
        FanOutAssignment {
            instance: writer,
            task: "task one".to_owned(),
        },
        FanOutAssignment {
            instance: generalist,
            task: "task two".to_owned(),
        },
    ];
    let result = Collaboration::fan_out(&mut runtime, &source, &assignments, 4).expect("fan out");
    assert_eq!(result.items.len(), 2);
    assert_eq!(result.succeeded, 2);
    assert_ne!(result.items[0].run, result.items[1].run);
    assert!(result.items[0].result.is_some());
    assert!(result.items[1].result.is_some());
}

/// F: multi-run interleaving where cancelling one run leaves the other running
/// to its terminal outcome.
#[test]
fn scenario_f_interleaving_cancel_does_not_affect_others() {
    let mut runtime = runtime_with_agents(&["worker"]);
    let instance = instance_of(&runtime, "worker");
    let session = runtime.open_session(&instance, "sched").expect("session");
    let mut scheduler = CooperativeScheduler::new(4).expect("scheduler");
    let run_a = scheduler
        .submit(&mut runtime, &session, "task a")
        .expect("a");
    let run_b = scheduler
        .submit(&mut runtime, &session, "task b")
        .expect("b");
    scheduler
        .cancel(&mut runtime, &session, &run_a)
        .expect("cancel a");
    scheduler.run_until_idle(&mut runtime, 16).expect("idle");
    assert_eq!(scheduler.terminal_count(), 1);
    // Run A cancelled with no handler attempts; run B succeeds independently.
    assert!(
        runtime
            .repository()
            .attempts(&run_a)
            .expect("attempts a")
            .is_empty()
    );
    assert_eq!(
        runtime
            .repository()
            .terminal_of(&run_b)
            .expect("terminal b"),
        Some("succeeded".to_owned())
    );
}

/// G: deterministic fault surfaces — timeout, illegal response, unknown action,
/// budget exhaustion and duplicate completion — all fail closed.
#[test]
fn scenario_g_faults_budget_and_duplicate_fail_closed() {
    // Timeout via a fault-injecting tool adapter.
    let mut registry = AdapterRegistry::new();
    registry
        .register_model(Arc::new(
            ReactiveModelAdapter::new("m", "1.0.0", "flaky").expect("model"),
        ))
        .expect("model");
    registry
        .register_tool(Arc::new(
            FaultToolAdapter::new("flaky", "1.0.0", AdapterFault::Timeout, 1).expect("fault"),
        ))
        .expect("tool");
    let snapshot = registry
        .bind(&[AdapterBindingRequest {
            component: "flaky-c",
            adapter_id: "flaky",
            role: "tool",
        }])
        .expect("snapshot");
    let mut strict = AdapterHandler::new(&registry, snapshot).expect("handler");
    let reply = strict.complete(&InvocationRequest {
        occurrence: "occ".into(),
        node_id: "n".into(),
        component: "flaky-c".into(),
        role: "tool",
        attempt: 1,
        inputs: BTreeMap::from([(
            "in".to_owned(),
            "action=tool&tool=flaky&args=work".to_owned(),
        )]),
    });
    match reply {
        InvocationReply::Failed { failure } => {
            assert_eq!(
                failure.as_deref(),
                Some(af_composition::ADAPTER_TIMEOUT_FAILURE)
            );
        }
        InvocationReply::Succeeded { output } => {
            panic!("expected timeout failure, got success {output}")
        }
    }

    // Illegal response from the validator adapter.
    let mut registry2 = AdapterRegistry::new();
    registry2
        .register_tool(Arc::new(
            ValidatorToolAdapter::new("validate", "1.0.0", "token").expect("validator"),
        ))
        .expect("tool");
    let snapshot2 = registry2
        .bind(&[AdapterBindingRequest {
            component: "v-c",
            adapter_id: "validate",
            role: "tool",
        }])
        .expect("snapshot");
    let mut validator_handler = AdapterHandler::new(&registry2, snapshot2).expect("handler");
    let illegal = validator_handler.complete(&InvocationRequest {
        occurrence: "occ".into(),
        node_id: "v".into(),
        component: "v-c".into(),
        role: "tool",
        attempt: 1,
        inputs: BTreeMap::from([("in".to_owned(), "garbage".to_owned())]),
    });
    assert!(matches!(illegal, InvocationReply::Failed { .. }));

    // Unknown model action on an empty task.
    let model = ReactiveModelAdapter::new("m2", "1.0.0", "search").expect("model");
    let unknown = model.invoke(&af_composition::ModelRequest {
        invocation_id: "x#1".into(),
        component: "c".into(),
        agent_id: "a".into(),
        task: "   ".into(),
        context: String::new(),
        current_observation: None,
        historical_result: None,
        attempt: 1,
        occurrence: "occ-test".to_owned(),
        capabilities: vec![],
        conversation: String::new(),
    });
    assert!(matches!(
        unknown,
        af_composition::ModelResponse::Action(af_composition::ModelAction::Unknown { .. })
    ));

    // Budget exhaustion: a workflow that admits zero model calls fails closed.
    let mut over_budget = react_workflow();
    over_budget.budgets = BudgetLimits {
        model_calls: Some(0),
        ..BudgetLimits::default()
    };
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    let definition = AgentDefinition::new(
        "capped",
        "1.0.0",
        over_budget,
        "task",
        "answer",
        model_tool_bindings(),
        vec![],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let instance = runtime
        .instantiate("capped", "1.0.0", "capped-inst")
        .expect("instantiate");
    let session = runtime.open_session(&instance, "g").expect("session");
    let run = runtime
        .submit_task(&session, "research tides", Some("g-budget"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &run, 8)
        .expect("terminal");
    assert_eq!(progress.terminal.as_deref(), Some("failed"));
    let report = runtime.repository().report(&run).expect("report");
    assert!(!report.budget_refusals.is_empty());

    // Duplicate completion: an identical re-delivery is rejected.
    let mut registry3 = AdapterRegistry::new();
    registry3
        .register_tool(Arc::new(
            EchoToolAdapter::new("echo", "1.0.0", "p").expect("echo"),
        ))
        .expect("tool");
    let snapshot3 = registry3
        .bind(&[AdapterBindingRequest {
            component: "e-c",
            adapter_id: "echo",
            role: "tool",
        }])
        .expect("snapshot");
    let mut duplicate_handler = AdapterHandler::new(&registry3, snapshot3).expect("handler");
    let request = InvocationRequest {
        occurrence: "occ".into(),
        node_id: "dup".into(),
        component: "e-c".into(),
        role: "tool",
        attempt: 1,
        inputs: BTreeMap::from([(
            "in".to_owned(),
            "action=tool&tool=echo&args=alpha".to_owned(),
        )]),
    };
    assert!(matches!(
        duplicate_handler.complete(&request),
        InvocationReply::Succeeded { .. }
    ));
    assert!(matches!(
        duplicate_handler.complete(&request),
        InvocationReply::Failed { .. }
    ));
}

/// Replay: an agent run is re-interpretable from its committed journal with zero
/// handler calls and a matching projection. Cross-process restore stays blocked.
#[test]
fn scenario_replay_is_handler_free_and_matches_projection() {
    let mut runtime = runtime_with_agents(&["writer"]);
    let instance = instance_of(&runtime, "writer");
    let session = runtime.open_session(&instance, "replay").expect("session");
    let run = runtime
        .submit_task(&session, "research tides", Some("replay-run"))
        .expect("submit");
    runtime
        .run_task_to_terminal(&session, &run, 8)
        .expect("terminal");
    let recorded = runtime
        .repository()
        .replay_recorded(&run)
        .expect("recorded replay");
    assert_eq!(recorded.handler_calls, 0, "replay never invokes a handler");
    assert_eq!(recorded.source, "recorded_journal");
    assert!(
        recorded.matches,
        "full replay reproduces the committed projection"
    );
    // The run remains explicitly an in-process store, never a cross-process
    // restore (cross-process semantic replay stays BLOCKED by contract).
    let report = runtime.repository().report(&run).expect("report");
    assert_eq!(report.tail_scope, "in_process_store_model");
}
