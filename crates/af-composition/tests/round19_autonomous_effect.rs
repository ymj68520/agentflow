//! Round19 autonomous local effects, authority, monotonic deadlines, node
//! policies, direct-edge tool provenance and resource integrity. New dedicated
//! target: it may run as a whole; no legacy target is included.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use af_composition::adapter::{
    AdapterIdentity, AdapterKind, AdapterRegistry, DeferredEffectQueue, ToolAdapter, ToolRequest,
    ToolResult, adapter_digest,
};
use af_composition::adapter_profile::{ProfileStore, profile_from_value, seal_profiles};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, EffectExecutionMode,
    InvocationPolicy, ManualClockHandle, MonotonicClock, WorkflowDocument,
    example_adapter_registry,
};
use serde_json::{Value, json};

// The explicit ToolAdapter import is used by the clock-advancing implementation.
// Avoid any provider/network adapter in this target.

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
        "id": "round19-tool",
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

fn model_graph() -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round19-model",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model",
             "prefix": "search", "version": "1.0.0", "implementation": "react-model"},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}],
        "budgets": {"model_calls": 8, "tool_calls": 8, "invocations": 16, "advance_turns": 128}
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

fn setup(
    workflow: &WorkflowDocument,
    queue: Arc<Mutex<DeferredEffectQueue>>,
    adapter_bindings: Vec<AgentAdapterBinding>,
    profile_values: &[Value],
    profile_components: &[(&str, &str, &str)],
) -> (AgentRuntime, String, String, BTreeMap<String, String>) {
    let registry = example_adapter_registry().expect("registry");
    setup_with_registry(
        registry,
        workflow,
        queue,
        adapter_bindings,
        profile_values,
        profile_components,
    )
}

fn setup_with_registry(
    registry: AdapterRegistry,
    workflow: &WorkflowDocument,
    queue: Arc<Mutex<DeferredEffectQueue>>,
    adapter_bindings: Vec<AgentAdapterBinding>,
    profile_values: &[Value],
    profile_components: &[(&str, &str, &str)],
) -> (AgentRuntime, String, String, BTreeMap<String, String>) {
    let mut agent = AgentRuntime::new(CompileWorld::load().expect("world"), registry)
        .with_deferred_effects(queue, None);
    let mut digests = BTreeMap::new();
    for value in profile_values {
        let profile = profile_from_value(value, agent.registry()).expect("profile");
        digests.insert(profile.profile_id.clone(), profile.profile_digest.clone());
        agent
            .profiles_mut()
            .register(profile)
            .expect("register profile");
    }
    let definition = AgentDefinition::new(
        "round19-worker",
        "1.0.0",
        workflow.clone(),
        "task",
        "answer",
        adapter_bindings,
        vec!["round19".to_owned()],
    )
    .expect("definition");
    agent
        .register_definition(definition)
        .expect("register definition");
    let instance = agent
        .instantiate("round19-worker", "1.0.0", "primary")
        .expect("instance");
    if !profile_components.is_empty() {
        agent
            .seal_instance_profiles(&instance, profile_components)
            .expect("seal profiles");
    }
    let session = agent.open_session(&instance, "conv").expect("session");
    (agent, session, instance, digests)
}

fn tool_setup(
    workflow: &WorkflowDocument,
    queue: Arc<Mutex<DeferredEffectQueue>>,
) -> (AgentRuntime, String, String) {
    let (agent, session, instance, _) = setup(
        workflow,
        queue,
        bindings(&[("tool-a", "echo", "tool")]),
        &[],
        &[],
    );
    (agent, session, instance)
}

fn pending_one(agent: &AgentRuntime, run: &str) -> af_composition::PendingEffectView {
    let pending = agent.pending_effects_for_run(run).expect("pending");
    assert_eq!(pending.len(), 1, "exactly one pending effect: {pending:?}");
    pending[0].clone()
}

fn advance_until_pending_or_terminal(
    agent: &mut AgentRuntime,
    session: &str,
    run: &str,
) -> af_composition::TaskProgress {
    let mut last = None;
    for _ in 0..24 {
        if agent
            .pending_effects_for_run(run)
            .is_ok_and(|rows| !rows.is_empty())
        {
            return last.expect("an advance created pending");
        }
        let progress = agent.advance_task(session, run, 1).expect("advance");
        if progress.terminal.is_some() {
            return progress;
        }
        last = Some(progress);
    }
    panic!("run did not reach pending/terminal within 24 bounded advances")
}

fn advance_until_pending(agent: &mut AgentRuntime, session: &str, run: &str) {
    let progress = advance_until_pending_or_terminal(agent, session, run);
    assert_eq!(
        progress.terminal,
        None,
        "run must wait, not terminate: {progress:?}; calls={:?}; errors={:?}",
        agent.adapter_calls_for_run(run),
        agent.repository().errors(run)
    );
    let _ = pending_one(agent, run);
}

fn model_profile(id: &str, default_tool: &str, model_budget: u64, tool_budget: u64) -> Value {
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": id,
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": default_tool, "final_on_observation": "false"},
        "tool_catalog": [default_tool],
        "tool_call_limit": 4,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability", "timeout"],
        "model_budget": model_budget,
        "tool_budget": tool_budget
    })
}

#[test]
fn automatic_transport_interleaves_distinct_completion_order_without_settle() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let workflow = assemble(&tool_graph(None));
    let (mut agent, session, _) = tool_setup(&workflow, Arc::clone(&queue));
    agent
        .submit_task(&session, "alpha", Some("alpha"))
        .expect("alpha submit");
    agent
        .submit_task(&session, "beta", Some("beta"))
        .expect("beta submit");
    advance_until_pending(&mut agent, &session, "alpha");
    advance_until_pending(&mut agent, &session, "beta");
    let alpha = pending_one(&agent, "alpha");
    let beta = pending_one(&agent, "beta");
    assert_ne!(
        alpha.completion_token, beta.completion_token,
        "Run binding distinguishes otherwise identical invocation ids"
    );
    {
        let mut queue = queue.lock().expect("queue");
        queue
            .set_ready_after(Some("alpha"), &alpha.invocation_id, 4)
            .expect("slow alpha");
        queue
            .set_ready_after(Some("beta"), &beta.invocation_id, 1)
            .expect("fast beta");
        assert_eq!(
            queue
                .request_settle(Some("beta"), &beta.invocation_id)
                .expect_err("no Settle")
                .code(),
            "deferred_wrong_mode"
        );
    }
    let report = agent
        .drive_runs_automatic(&["alpha".to_owned(), "beta".to_owned()], 48, 2)
        .expect("automatic drive");
    assert!(report.finished, "{report:?}");
    assert!(report.pending.is_empty());
    let calls = agent.adapter_calls_for_run("beta");
    assert!(calls.iter().any(|call| call.outcome == "observation"));
    let mut completed_runs = Vec::new();
    for call in agent.adapter_calls() {
        if call.outcome == "observation" {
            completed_runs.push(call.run_id.expect("run evidence"));
        }
    }
    assert_eq!(completed_runs, vec!["beta".to_owned(), "alpha".to_owned()]);
    for run in ["alpha", "beta"] {
        let report = agent.repository().report(run).expect("terminal report");
        assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
        assert!(report.recovery_matches);
        assert_eq!(report.live_projection_hex, report.replay_projection_hex);
        assert!(
            report.effect_deliveries.iter().any(|row| {
                row.source == "transport" && row.disposition == "transport_delivered"
            })
        );
    }
    assert_eq!(queue.lock().expect("queue").pending_count(), 0);
}

#[test]
fn completion_sources_digests_conflicts_cross_run_and_terminal_stay_fail_closed() {
    let workflow = assemble(&tool_graph(None));
    let manual = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Manual,
    )));
    let (mut agent, session, _) = tool_setup(&workflow, manual);
    agent
        .submit_task(&session, "one", Some("one"))
        .expect("submit one");
    agent
        .submit_task(&session, "two", Some("two"))
        .expect("submit two");
    advance_until_pending(&mut agent, &session, "one");
    advance_until_pending(&mut agent, &session, "two");
    let one = pending_one(&agent, "one");
    let two = pending_one(&agent, "two");
    let wrong_digest = agent
        .deliver_checked_effect_for_run(
            "one",
            &one.invocation_id,
            "wrong",
            &one.completion_token,
            af_composition::OwnerCompletion::manual(Some("bad".to_owned()), None),
        )
        .expect("wrong digest receipt");
    assert!(matches!(
        wrong_digest,
        af_composition::CompletionReceipt::Refused {
            disposition: "request_digest_mismatch"
        }
    ));
    let test_in_manual = agent
        .deliver_checked_effect_for_run(
            "one",
            &one.invocation_id,
            &one.request_digest,
            &one.completion_token,
            af_composition::OwnerCompletion::test(Some("test".to_owned()), None),
        )
        .expect("test receipt");
    assert!(matches!(
        test_in_manual,
        af_composition::CompletionReceipt::Refused {
            disposition: "wrong_completion_source"
        }
    ));
    let cross_run = agent
        .deliver_checked_effect_for_run(
            "one",
            &two.invocation_id,
            &two.request_digest,
            &two.completion_token,
            af_composition::OwnerCompletion::manual(Some("foreign".to_owned()), None),
        )
        .expect("cross-run receipt");
    assert!(matches!(
        cross_run,
        af_composition::CompletionReceipt::Refused {
            disposition: "completion_token_mismatch"
        }
    ));
    let queued = agent
        .deliver_checked_effect_for_run(
            "one",
            &one.invocation_id,
            &one.request_digest,
            &one.completion_token,
            af_composition::OwnerCompletion::manual(Some("original".to_owned()), None),
        )
        .expect("manual completion");
    assert_eq!(queued, af_composition::CompletionReceipt::Queued);
    let duplicate = agent
        .deliver_checked_effect_for_run(
            "one",
            &one.invocation_id,
            &one.request_digest,
            &one.completion_token,
            af_composition::OwnerCompletion::manual(Some("original".to_owned()), None),
        )
        .expect("duplicate");
    assert!(matches!(
        duplicate,
        af_composition::CompletionReceipt::Refused {
            disposition: "duplicate_inbox"
        }
    ));
    let conflict = agent
        .deliver_checked_effect_for_run(
            "one",
            &one.invocation_id,
            &one.request_digest,
            &one.completion_token,
            af_composition::OwnerCompletion::manual(Some("tampered".to_owned()), None),
        )
        .expect("conflict");
    assert!(matches!(
        conflict,
        af_composition::CompletionReceipt::Refused {
            disposition: "conflicting_completion"
        }
    ));
    agent.advance_task(&session, "one", 24).expect("finish one");
    assert_eq!(
        agent
            .repository()
            .report("one")
            .expect("report")
            .workflow_outcome
            .as_deref(),
        Some("succeeded")
    );
    let deliveries = agent
        .effect_delivery_log_for_run("one")
        .expect("deliveries");
    let original = deliveries
        .iter()
        .find(|row| row.disposition == "queued")
        .expect("original");
    let conflict_row = deliveries
        .iter()
        .find(|row| row.disposition == "conflicting_completion")
        .expect("conflict row");
    assert_ne!(original.completion_digest, conflict_row.completion_digest);
    assert!(
        agent
            .deliver_effect_for_run("one", &one.invocation_id, Some("late".to_owned()), None)
            .is_err()
    );

    let automatic = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let (mut auto, auto_session, _) = tool_setup(&workflow, automatic);
    auto.submit_task(&auto_session, "auto", Some("auto"))
        .expect("auto submit");
    advance_until_pending(&mut auto, &auto_session, "auto");
    let pending = pending_one(&auto, "auto");
    let refused = auto
        .deliver_checked_effect_for_run(
            "auto",
            &pending.invocation_id,
            &pending.request_digest,
            &pending.completion_token,
            af_composition::OwnerCompletion::manual(Some("fake provider".to_owned()), None),
        )
        .expect("auto public source");
    assert!(matches!(
        refused,
        af_composition::CompletionReceipt::Refused {
            disposition: "wrong_completion_source"
        }
    ));
    assert!(
        auto.drive_session_automatic(&auto_session, 32, 2)
            .expect("auto finish")
            .finished
    );
    assert!(
        !auto
            .adapter_calls_for_run("auto")
            .iter()
            .any(|call| call.outcome == "observation"
                && call.request_digest != pending.request_digest)
    );

    let test_queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Test,
    )));
    let (mut test, test_session, _) = tool_setup(&workflow, test_queue);
    test.submit_task(&test_session, "test", Some("test"))
        .expect("test submit");
    advance_until_pending(&mut test, &test_session, "test");
    let pending = pending_one(&test, "test");
    assert_eq!(
        test.deliver_checked_effect_for_run(
            "test",
            &pending.invocation_id,
            &pending.request_digest,
            &pending.completion_token,
            af_composition::OwnerCompletion::test(Some("injected".to_owned()), None),
        )
        .expect("injection"),
        af_composition::CompletionReceipt::Queued
    );
    test.advance_task(&test_session, "test", 24)
        .expect("test finish");
    assert!(
        test.effect_delivery_log_for_run("test")
            .expect("test log")
            .iter()
            .any(|row| row.source == "deterministic_test")
    );
    assert!(
        !test
            .adapter_calls_for_run("test")
            .iter()
            .any(|call| call.outcome == "observation")
    );
}

fn monotonic_runtime(
    policy: Value,
    unknown: bool,
) -> (
    AgentRuntime,
    String,
    ManualClockHandle,
    Arc<Mutex<DeferredEffectQueue>>,
) {
    let queue = Arc::new(Mutex::new(if unknown {
        DeferredEffectQueue::with_mode(EffectExecutionMode::Manual).declaring_unknown_side_effects()
    } else {
        DeferredEffectQueue::with_mode(EffectExecutionMode::Manual)
    }));
    let workflow = assemble(&tool_graph(Some(policy)));
    let (mut agent, session, _) = tool_setup(&workflow, Arc::clone(&queue));
    let (clock, handle) = MonotonicClock::manual(100);
    agent.set_clock(clock);
    agent
        .submit_task(&session, "deadline", Some("deadline"))
        .expect("submit");
    advance_until_pending(&mut agent, &session, "deadline");
    (agent, session, handle, queue)
}

#[test]
fn monotonic_deadline_is_independent_of_turns_and_linearizes_completion() {
    // Round20 phased deadlines: a completion deadline anchors at the explicit
    // completion submission boundary and only binds while a completion is
    // actually pending acceptance. While the attempt is still queued, no
    // completion deadline exists, so time passing alone can never close it.
    let policy = json!({"completion_timeout_ms": 10, "side_effect": "pure", "max_pending": 2});
    let (mut agent, session, clock, _) = monotonic_runtime(policy.clone(), false);
    let before = agent
        .repository()
        .list_runs()
        .into_iter()
        .find(|run| run.run_id == "deadline")
        .expect("run")
        .turns;
    clock.advance(10).expect("advance real time");
    let after = agent
        .repository()
        .list_runs()
        .into_iter()
        .find(|run| run.run_id == "deadline")
        .expect("run")
        .turns;
    assert_eq!(before, after, "time passes without a logical Turn");
    let pending = pending_one(&agent, "deadline");
    assert_eq!(
        agent
            .deliver_checked_effect_for_run(
                "deadline",
                &pending.invocation_id,
                &pending.request_digest,
                &pending.completion_token,
                af_composition::OwnerCompletion::manual(Some("late".to_owned()), None),
            )
            .expect("late receipt"),
        af_composition::CompletionReceipt::Queued
    );
    // The completion was submitted on time; letting the receive boundary
    // pass before the run consumes it makes the acceptance late.
    clock
        .advance(11)
        .expect("delayed reception of a finished result");
    agent
        .advance_task(&session, "deadline", 24)
        .expect("timeout close");
    let report = agent
        .repository()
        .report("deadline")
        .expect("cancelled report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("cancelled"));
    assert!(
        report
            .effect_deliveries
            .iter()
            .any(|row| row.disposition == "late_completion")
    );
    assert!(
        report
            .time_decisions
            .iter()
            .any(|row| row.deadline_kind == "completion" && row.disposition == "cancelled")
    );

    // An on-time submission consumed inside its window succeeds.
    let (mut early, early_session, early_clock, _) = monotonic_runtime(policy.clone(), false);
    let pending = pending_one(&early, "deadline");
    early_clock.advance(5).expect("five ms");
    assert_eq!(
        early
            .deliver_checked_effect_for_run(
                "deadline",
                &pending.invocation_id,
                &pending.request_digest,
                &pending.completion_token,
                af_composition::OwnerCompletion::manual(Some("before".to_owned()), None),
            )
            .expect("early receipt"),
        af_composition::CompletionReceipt::Queued
    );
    early
        .advance_task(&early_session, "deadline", 24)
        .expect("consume on-time completion");
    assert_eq!(
        early
            .repository()
            .report("deadline")
            .expect("early report")
            .workflow_outcome
            .as_deref(),
        Some("succeeded")
    );

    // A completion deadline does not bind while the attempt is only queued:
    // time passing past the window leaves the pending attempt untouched.
    let (mut waiting, waiting_session, waiting_clock, _) = monotonic_runtime(policy, false);
    let waiting_pending = pending_one(&waiting, "deadline");
    waiting_clock
        .advance(11)
        .expect("past the completion window");
    waiting
        .advance_task(&waiting_session, "deadline", 24)
        .expect("nothing to decide while queued");
    assert!(
        waiting
            .effect_time_decisions_for_run("deadline")
            .expect("no premature decision")
            .is_empty(),
        "a deadline of a phase the attempt never entered must not fire"
    );
    assert_eq!(
        waiting
            .deliver_checked_effect_for_run(
                "deadline",
                &waiting_pending.invocation_id,
                &waiting_pending.request_digest,
                &waiting_pending.completion_token,
                af_composition::OwnerCompletion::manual(Some("in phase".to_owned()), None),
            )
            .expect("still acceptable"),
        af_composition::CompletionReceipt::Queued
    );
    waiting
        .advance_task(&waiting_session, "deadline", 24)
        .expect("complete inside the window");
    assert_eq!(
        waiting
            .repository()
            .report("deadline")
            .expect("waiting report")
            .workflow_outcome
            .as_deref(),
        Some("succeeded")
    );

    // The queue phase has its own deadline: only it can close a queued
    // attempt whose wait exceeded the declared queue window.
    let queue_policy = json!({"queue_timeout_ms": 10, "side_effect": "pure", "max_pending": 2});
    let (mut timeout, timeout_session, timeout_clock, _) = monotonic_runtime(queue_policy, false);
    let timeout_pending = pending_one(&timeout, "deadline");
    timeout_clock.advance(11).expect("deadline first");
    timeout
        .advance_task(&timeout_session, "deadline", 24)
        .expect("deadline close");
    assert_eq!(
        timeout
            .repository()
            .report("deadline")
            .expect("timeout report")
            .workflow_outcome
            .as_deref(),
        Some("cancelled")
    );
    assert!(
        timeout
            .effect_time_decisions_for_run("deadline")
            .expect("queue decision")
            .iter()
            .any(|row| row.deadline_kind == "queue" && row.disposition == "cancelled")
    );
    assert!(
        timeout
            .deliver_effect_for_run(
                "deadline",
                &timeout_pending.invocation_id,
                Some("late".to_owned()),
                None
            )
            .is_err()
    );
}

#[derive(Clone)]
struct ClockAdvancingTool {
    identity: AdapterIdentity,
    clock: ManualClockHandle,
}

impl ToolAdapter for ClockAdvancingTool {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }
    fn invoke(&self, _request: &ToolRequest) -> ToolResult {
        self.clock
            .advance(10)
            .expect("advance inside actual local work");
        ToolResult::Observation {
            observation: "executed".to_owned(),
        }
    }
}

#[test]
fn dispatch_timeout_and_cancel_keep_unknown_instead_of_fake_cancelled() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let workflow = assemble(&tool_graph(Some(json!({
        "queue_timeout_ms": 100, "dispatch_timeout_ms": 5, "completion_timeout_ms": 100,
        "side_effect": "pure", "max_attempts": 1, "retry_unknown": false
    }))));
    let mut registry = example_adapter_registry().expect("registry");
    let (clock, handle) = MonotonicClock::manual(0);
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
            clock: handle,
        }))
        .expect("clock tool");
    let (mut agent, session, _, _) = setup_with_registry(
        registry,
        &workflow,
        queue,
        bindings(&[("tool-a", "clock-tool", "tool")]),
        &[],
        &[],
    );
    agent.set_clock(clock);
    agent
        .submit_task(&session, "dispatch", Some("dispatch"))
        .expect("submit");
    advance_until_pending(&mut agent, &session, "dispatch");
    let dispatch_pending = pending_one(&agent, "dispatch");
    agent
        .advance_task(&session, "dispatch", 2)
        .expect("dispatch deadline");
    let decisions = agent
        .effect_time_decisions_for_run("dispatch")
        .expect("decisions");
    assert!(
        decisions
            .iter()
            .any(|row| row.deadline_kind == "dispatch" && row.disposition == "unknown")
    );
    assert!(
        !agent
            .resolve_effect_recovery_for_run("dispatch", &dispatch_pending.occurrence, 1)
            .expect("non-idempotent recovery stays blocked")
    );

    let (mut unknown, unknown_session, _, _) = monotonic_runtime(
        json!({"completion_timeout_ms": 5, "side_effect": "exclusive"}),
        true,
    );
    let pending = pending_one(&unknown, "deadline");
    unknown
        .cancel_task(&unknown_session, "deadline")
        .expect("cancel unknown");
    let decisions = unknown
        .effect_time_decisions_for_run("deadline")
        .expect("cancel decisions");
    assert!(
        decisions
            .iter()
            .any(|row| row.deadline_kind == "cancel" && row.disposition == "unknown")
    );
    let journal = unknown
        .repository()
        .journal_all("deadline")
        .expect("journal");
    assert!(
        journal
            .iter()
            .any(|event| event.event_key == format!("loss/{}/1", pending.occurrence)),
        "{journal:?}"
    );
    assert!(
        !journal
            .iter()
            .any(|event| event.event_key == format!("cancel/{}/1", pending.occurrence)),
        "Unknown must not emit a cooperative Cancelled attempt outcome"
    );
    assert!(
        !unknown
            .repository()
            .cancellation("deadline")
            .expect("cancel view")
            .terminal_cancelled
    );
}

#[test]
fn node_policy_seal_tightens_limits_and_survives_loop_and_module_expansion() {
    assert_eq!(
        InvocationPolicy::from_value("x", &json!({"max_attempts": 3}))
            .expect_err("attempt ceiling")
            .code(),
        "invocation_policy_rejected"
    );
    assert_eq!(
        InvocationPolicy::from_value(
            "x",
            &json!({"side_effect": "exclusive", "retry_unknown": true})
        )
        .expect_err("unknown retry")
        .code(),
        "invocation_policy_rejected"
    );
    let workflow = assemble(&tool_graph(Some(json!({
        "completion_timeout_ms": 10, "max_request_bytes": 4, "max_response_bytes": 5,
        "side_effect": "pure"
    }))));
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Manual,
    )));
    let (mut agent, session, _) = tool_setup(&workflow, queue);
    agent
        .submit_task(&session, "too-long", Some("policy"))
        .expect("submit");
    let progress = advance_until_pending_or_terminal(&mut agent, &session, "policy");
    assert_eq!(
        progress.terminal.as_deref(),
        Some("failed"),
        "request limit must fail before adapter execution"
    );
    assert!(
        !agent
            .adapter_calls_for_run("policy")
            .iter()
            .any(|call| call.outcome == "observation")
    );

    let loop_doc = json!({
        "format": "agentflow.user-harness.experimental", "id": "policy-loop", "version": "1.0.0", "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "work", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0",
             "policy": {"completion_timeout_ms": 20, "side_effect": "pure"}},
            {"id": "each", "kind": "loop", "items": ["a", "b"], "body": "work"},
            {"id": "main", "kind": "sequence", "children": ["each"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "work", "to_port": "in"}],
        "budgets": {"tool_calls": 4, "invocations": 8, "loop_iterations": 4, "advance_turns": 128}
    });
    let loop_workflow = assemble(&loop_doc.to_string());
    let loop_queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Manual,
    )));
    let (mut loop_agent, loop_session, _) = tool_setup(&loop_workflow, loop_queue);
    loop_agent
        .submit_task(&loop_session, "loop", Some("loop"))
        .expect("loop submit");
    advance_until_pending(&mut loop_agent, &loop_session, "loop");
    let first = pending_one(&loop_agent, "loop");
    loop_agent
        .deliver_effect_for_run("loop", &first.invocation_id, Some("ok".to_owned()), None)
        .expect("first complete");
    loop_agent
        .advance_task(&loop_session, "loop", 1)
        .expect("consume first");
    advance_until_pending(&mut loop_agent, &loop_session, "loop");
    let second = pending_one(&loop_agent, "loop");
    assert_ne!(first.occurrence, second.occurrence);
    assert_eq!(first.policy_digest, second.policy_digest);

    let mut module = json!({
        "format": "agentflow.module.experimental", "format_version": 1, "id": "policy-mod", "version": "1.0.0",
        "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
        "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}], "params": [],
        "capabilities": ["mod-tool"],
        "body": {"root": "work", "nodes": [
            {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "work", "kind": "tool", "component": "mod-tool", "policy": {"completion_timeout_ms": 30, "side_effect": "pure"}},
            {"id": "out-result", "kind": "output", "name": "result"}
        ], "edges": [
            {"from": "in-task", "from_port": "out", "to": "work", "to_port": "in"},
            {"from": "work", "from_port": "out", "to": "out-result", "to_port": "in"}
        ]}
    });
    let digest = af_composition::parse_module(&module.to_string())
        .expect("module")
        .digest_hex();
    let harness = json!({
        "format": "agentflow.user-harness.experimental", "id": "policy-module", "version": "1.0.0", "root": "main", "modules": [module.clone()],
        "components": [{"name": "mod-tool", "version": "1.0.0", "role": "tool", "behavior": "echo", "prefix": ""}],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "left", "kind": "module", "module": "policy-mod", "version": "1.0.0", "digest": digest},
            {"id": "right", "kind": "module", "module": "policy-mod", "version": "1.0.0", "digest": digest},
            {"id": "main", "kind": "sequence", "children": ["left", "right"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "left", "to_port": "task"},
            {"from": "task", "from_port": "out", "to": "right", "to_port": "task"}
        ]
    });
    let assembled = af_composition::user_harness::assemble_user_harness(&harness.to_string())
        .expect("module harness");
    assert_eq!(assembled.assembly.invocation_policies.len(), 2);
    let nodes = assembled
        .assembly
        .invocation_policies
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert!(
        nodes.iter().any(|node| node.contains("left"))
            && nodes.iter().any(|node| node.contains("right")),
        "{nodes:?}"
    );
    assert_ne!(
        assembled.assembly.invocation_policies[&nodes[0]].policy_digest,
        assembled.assembly.invocation_policies[&nodes[1]].policy_digest
    );
    module["version"] = json!("2.0.0");
}

fn shared_graph(ambiguous: bool) -> WorkflowDocument {
    let second_edge = if ambiguous {
        json!({"from": "task", "from_port": "out", "to": "t2", "to_port": "in"})
    } else {
        json!({"from": "m2", "from_port": "out", "to": "t2", "to_port": "in"})
    };
    assemble(&json!({
        "format": "agentflow.user-harness.experimental", "id": "shared-origin", "version": "1.0.0", "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model", "prefix": "echo", "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"},
            {"id": "m2", "kind": "model", "component": "model-b", "behavior": "react_model", "prefix": "echo", "version": "1.0.0"},
            {"id": "t2", "kind": "tool", "component": "tool-b", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2", "t2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            second_edge
        ],
        "budgets": {"model_calls": 4, "tool_calls": 4, "invocations": 8, "advance_turns": 128}
    }).to_string())
}

#[test]
fn shared_tool_direct_origin_distinguishes_identical_actions_and_budgets() {
    let workflow = shared_graph(false);
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let profiles = [
        model_profile("pa", "echo", 2, 1),
        model_profile("pb", "echo", 2, 1),
    ];
    let (mut agent, session, _, digests) = setup(
        &workflow,
        queue,
        bindings(&[
            ("model-a", "react-model", "agent"),
            ("model-b", "react-model", "agent"),
            ("tool-a", "echo", "tool"),
            ("tool-b", "echo", "tool"),
        ]),
        &profiles,
        &[("model-a", "pa", "1.0.0"), ("model-b", "pb", "1.0.0")],
    );
    agent
        .submit_task(&session, "identical", Some("shared"))
        .expect("submit");
    assert!(
        agent
            .drive_session_automatic(&session, 64, 2)
            .expect("automatic shared run")
            .finished
    );
    let origins = agent.tool_origins_for_run("shared");
    let terminal = agent.repository().report("shared").expect("shared report");
    assert_eq!(
        terminal.workflow_outcome.as_deref(),
        Some("succeeded"),
        "calls={:?}; errors={:?}; report={terminal:?}",
        agent.adapter_calls_for_run("shared"),
        agent.repository().errors("shared")
    );
    assert_eq!(origins.len(), 2, "{origins:?}");
    assert_eq!(
        origins[0].action_digest, origins[1].action_digest,
        "same action text is intentionally exercised"
    );
    assert_ne!(origins[0].model_occurrence, origins[1].model_occurrence);
    assert_ne!(origins[0].model_node_id, origins[1].model_node_id);
    assert_ne!(origins[0].tool_occurrence, origins[1].tool_occurrence);
    assert!(
        origins
            .iter()
            .all(|origin| origin.model_attempt == 1 && origin.input_port == "in")
    );
    let tool_calls = agent
        .adapter_calls_for_run("shared")
        .into_iter()
        .filter(|call| call.kind == "tool" && call.outcome == "observation")
        .collect::<Vec<_>>();
    let scopes = tool_calls
        .iter()
        .filter_map(|call| call.profile_digest.clone())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        scopes,
        BTreeSet::from([digests["pa"].clone(), digests["pb"].clone()]),
        "{tool_calls:?}"
    );
    assert_eq!(
        tool_calls.len(),
        2,
        "each profile is charged exactly one real call"
    );
}

#[test]
fn shared_tool_merge_or_unproven_source_remains_blocked() {
    let workflow = shared_graph(true);
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::new()));
    let profiles = [
        model_profile("pa", "echo", 2, 1),
        model_profile("pb", "echo", 2, 1),
    ];
    let registry = example_adapter_registry().expect("registry");
    let mut store = ProfileStore::new();
    for value in &profiles {
        store
            .register(profile_from_value(value, &registry).expect("profile"))
            .expect("register");
    }
    let adapters = BTreeMap::from([
        ("model-a".to_owned(), "react-model".to_owned()),
        ("model-b".to_owned(), "react-model".to_owned()),
        ("tool-a".to_owned(), "echo".to_owned()),
        ("tool-b".to_owned(), "echo".to_owned()),
    ]);
    let index = af_composition::ToolProvenanceIndex::from_document(&workflow, &adapters);
    assert!(!index.shared_tools.contains("echo"));
    let error = af_composition::adapter_profile::seal_profiles_with_provenance(
        &store,
        &registry,
        &[("model-a", "pa", "1.0.0"), ("model-b", "pb", "1.0.0")],
        &adapters,
        &index,
    )
    .expect_err("unproven shared source");
    assert_eq!(error.code(), "profile_tool_catalog_conflict");
    let legacy = seal_profiles(
        &store,
        &registry,
        &[("model-a", "pa", "1.0.0"), ("model-b", "pb", "1.0.0")],
        &adapters,
    )
    .expect_err("legacy exclusion");
    assert_eq!(legacy.code(), "profile_tool_catalog_conflict");
    let _ = queue;
}

#[test]
fn capacity_backpressure_close_and_profile_pending_competition_do_not_double_execute() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    queue
        .lock()
        .expect("queue")
        .set_capacity(1)
        .expect("capacity");
    let workflow = assemble(&tool_graph(None));
    let (mut agent, session, _) = tool_setup(&workflow, Arc::clone(&queue));
    agent
        .submit_task(&session, "a", Some("a"))
        .expect("a submit");
    agent
        .submit_task(&session, "b", Some("b"))
        .expect("b submit");
    advance_until_pending(&mut agent, &session, "a");
    let b = advance_until_pending_or_terminal(&mut agent, &session, "b");
    assert_eq!(
        b.terminal.as_deref(),
        Some("failed"),
        "progress={b:?}; calls={:?}; errors={:?}",
        agent.adapter_calls_for_run("b"),
        agent.repository().errors("b")
    );
    assert!(
        !agent
            .adapter_calls_for_run("b")
            .iter()
            .any(|call| call.outcome == "observation")
    );
    assert!(
        agent
            .drive_runs_automatic(&["a".to_owned()], 32, 2)
            .expect("drain a")
            .finished
    );
    agent
        .submit_task(&session, "c", Some("c"))
        .expect("c submit");
    assert!(
        agent
            .drive_runs_automatic(&["c".to_owned()], 32, 2)
            .expect("c run")
            .finished
    );
    assert!(queue.lock().expect("queue").close().is_empty());
    agent
        .submit_task(&session, "d", Some("d"))
        .expect("d submit");
    let d = advance_until_pending_or_terminal(&mut agent, &session, "d");
    assert_eq!(d.terminal.as_deref(), Some("failed"));
    assert!(
        !agent
            .adapter_calls_for_run("d")
            .iter()
            .any(|call| call.outcome == "observation")
    );
    let actual = agent
        .adapter_calls()
        .into_iter()
        .filter(|call| call.outcome == "observation")
        .count();
    assert_eq!(actual, 2, "only a and c actually execute");

    let model_workflow = assemble(&model_graph());
    let pending_queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Manual,
    )));
    let profiles = [model_profile("limited", "search", 1, 1)];
    let (mut models, model_session, _, _) = setup(
        &model_workflow,
        pending_queue,
        bindings(&[("model-a", "react-model", "agent")]),
        &profiles,
        &[("model-a", "limited", "1.0.0")],
    );
    models
        .submit_task(&model_session, "first", Some("first"))
        .expect("first submit");
    models
        .submit_task(&model_session, "second", Some("second"))
        .expect("second submit");
    advance_until_pending(&mut models, &model_session, "first");
    let second = advance_until_pending_or_terminal(&mut models, &model_session, "second");
    assert_eq!(second.terminal.as_deref(), Some("failed"));
    let second_calls = models.adapter_calls_for_run("second");
    assert!(
        !second_calls.iter().any(|call| call.outcome == "action"),
        "over-budget pending request never reaches model"
    );
    let ledger = models.profile_budget_ledger().expect("shared ledger");
    assert_eq!(ledger.model_pending.values().copied().sum::<u32>(), 1);
    assert_eq!(
        ledger.model_calls.values().copied().sum::<u32>(),
        0,
        "refusal is not an actual call"
    );
    let first_pending = pending_one(&models, "first");
    models
        .deliver_effect_for_run(
            "first",
            &first_pending.invocation_id,
            Some("final_answer=done".to_owned()),
            None,
        )
        .expect("manual first");
    models
        .advance_task(&model_session, "first", 24)
        .expect("first finish");
    let first_calls = models.adapter_calls_for_run("first");
    assert_eq!(
        first_calls
            .iter()
            .filter(|call| call.outcome == "action")
            .count(),
        0,
        "manual completion is not mislabeled as an adapter action"
    );
    let ledger = models.profile_budget_ledger().expect("settled ledger");
    assert_eq!(ledger.model_pending.values().copied().sum::<u32>(), 0);
    assert_eq!(
        ledger.model_calls.values().copied().sum::<u32>(),
        1,
        "manual recovery settles exactly once"
    );
}

#[test]
fn declared_action_output_is_not_an_executed_tool_business_result() {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let workflow = assemble(&model_graph());
    let (mut agent, session, _, _) = setup(
        &workflow,
        queue,
        bindings(&[("model-a", "react-model", "agent")]),
        &[],
        &[],
    );
    agent
        .submit_task(&session, "declare", Some("declared"))
        .expect("submit");
    assert!(
        agent
            .drive_session_automatic(&session, 32, 2)
            .expect("model run")
            .finished
    );
    let report = agent.repository().report("declared").expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        report
            .outputs
            .iter()
            .any(|output| output.value.starts_with("action=tool&")),
        "explicit declared Action output is allowed"
    );
    let calls = agent.adapter_calls_for_run("declared");
    assert!(
        calls
            .iter()
            .any(|call| call.kind == "model" && call.outcome == "action")
    );
    assert!(
        !calls
            .iter()
            .any(|call| call.kind == "tool" && call.outcome == "observation"),
        "no tool execution may be inferred from the Action text"
    );
}
