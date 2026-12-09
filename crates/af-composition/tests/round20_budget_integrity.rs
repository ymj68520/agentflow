//! Round20 effect budget transaction integrity: the per-invocation resource
//! lifecycle (reserved → queued → started → consumed → settled / released /
//! unknown) settles exactly once per real execution identity. A late cancel
//! after settlement neither releases nor consumes again, a shared profile's
//! last allowance never over-admits, and a node's pending allowance is scoped
//! by the run identity so same-named nodes of different harnesses never
//! consume each other's allowance. New dedicated target: it may run as a
//! whole; no legacy target is included.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use af_composition::adapter::{
    AdapterBindingRequest, AdapterHandler, DeferredEffectQueue, adapter_digest,
};
use af_composition::adapter_profile::{ProfileStore, profile_from_value, seal_profiles};
use af_composition::execute::InvocationHandler;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, EffectExecutionMode,
    ExecutionFacility, WorkflowDocument, example_adapter_registry, invocation::MonotonicClock,
};
use serde_json::{Value, json};

fn model_graph(policy: Option<Value>) -> String {
    let mut model = json!({
        "id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model",
        "prefix": "search", "version": "1.0.0", "implementation": "react-model"
    });
    if let Some(policy) = policy {
        model
            .as_object_mut()
            .expect("model")
            .insert("policy".to_owned(), policy);
    }
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round20-budget",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            model,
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

fn profile_document(budget: u64) -> Value {
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "pa",
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "search", "final_on_observation": "false"},
        "tool_catalog": ["search"],
        "tool_call_limit": 4,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability", "timeout"],
        "model_budget": budget,
        "tool_budget": budget
    })
}

fn setup(
    policy: Option<Value>,
    mode: EffectExecutionMode,
    unknown_side_effects: bool,
) -> (AgentRuntime, String, Arc<Mutex<DeferredEffectQueue>>) {
    let queue = if unknown_side_effects {
        DeferredEffectQueue::with_mode(mode).declaring_unknown_side_effects()
    } else {
        DeferredEffectQueue::with_mode(mode)
    };
    let queue = Arc::new(Mutex::new(queue));
    let workflow = assemble(&model_graph(policy));
    let mut agent = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        example_adapter_registry().expect("registry"),
    )
    .with_deferred_effects(Arc::clone(&queue), None);
    let definition = AgentDefinition::new(
        "round20-budget-worker",
        "1.0.0",
        workflow,
        "task",
        "answer",
        bindings(&[("model-a", "react-model", "agent")]),
        vec!["round20".to_owned()],
    )
    .expect("definition");
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round20-budget-worker", "1.0.0", "primary")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    (agent, session, queue)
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
// F. A settled invocation is never re-settled, re-released or re-consumed by
// a late completion or a repeated cancel.
// ---------------------------------------------------------------------------

#[test]
fn late_cancel_after_settlement_neither_releases_nor_consumes_again() {
    let (mut agent, session, queue) = setup(None, EffectExecutionMode::Manual, false);
    agent
        .submit_task(&session, "research tides", Some("budget-run"))
        .expect("submit");
    advance_until_pending(&mut agent, &session, "budget-run");
    let pending = pending_of(&agent, "budget-run");

    // Settle executes through the host step: reserved → consumed exactly once.
    {
        let mut q = queue.lock().expect("queue");
        q.request_settle(Some("budget-run"), &pending.invocation_id)
            .expect("settle");
    }
    agent
        .advance_task(&session, "budget-run", 8)
        .expect("execute and consume");
    assert_eq!(
        agent
            .repository()
            .report("budget-run")
            .expect("report")
            .workflow_outcome
            .as_deref(),
        Some("succeeded")
    );

    // A late cancel after settlement reports nothing pending. The run is
    // terminal, so no further cancel can even reach the attempt: the run
    // cannot be cancelled again from its lifecycle state.
    let second = agent.cancel_task(&session, "budget-run");
    assert!(second.is_err(), "a terminal run cannot be cancelled again");

    // The execution settled exactly once: one canonical outcome fact for the
    // attempt, and the host holds one job that reached result_received. The
    // late cancel could not re-open, re-settle or re-consume any of it.
    let journal = agent
        .repository()
        .journal_all("budget-run")
        .expect("journal");
    let outcomes = journal
        .iter()
        .filter(|event| event.event_type == "TaskAttemptOutcome")
        .count();
    assert_eq!(outcomes, 1, "exactly one canonical outcome fact");
    {
        let host = queue.lock().expect("queue");
        let view = host.host_view();
        assert_eq!(view.len(), 1);
        assert_eq!(view[0].phase.as_str(), "result_received");
        assert!(view[0].transport_completed_at_ms.is_some());
    }
}

#[test]
fn cancelling_a_still_queued_job_releases_exactly_once_and_unknown_consumes() {
    // Guaranteed transport: cancelling a queued job releases the reserved
    // allowance exactly once; a repeated cancel finds nothing pending.
    let build = |unknown: bool| -> (AdapterHandler, String, Arc<Mutex<DeferredEffectQueue>>) {
        let registry = example_adapter_registry().expect("registry");
        let snapshot = registry
            .bind(&[AdapterBindingRequest {
                component: "model-a",
                adapter_id: "react-model",
                role: "agent",
            }])
            .expect("bind");
        let profile = profile_from_value(&profile_document(2), &registry).expect("profile");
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
            .expect("seal")
            .profile_digest
            .clone();
        let decision_log = Arc::new(Mutex::new(Vec::new()));
        let mut queue = DeferredEffectQueue::with_mode(EffectExecutionMode::Manual);
        if unknown {
            queue = queue.declaring_unknown_side_effects();
        }
        let queue = Arc::new(Mutex::new(queue));
        let handler = AdapterHandler::with_fallback_and_profiles(
            &registry,
            snapshot,
            Arc::new(BTreeMap::new()),
            Some(admission),
            decision_log,
        )
        .expect("handler")
        .with_deferred_effects(Arc::clone(&queue), None);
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

    // Guaranteed non-delivery: release once; the second release finds nothing.
    {
        let (mut handler, digest, _queue) = build(false);
        let a = request("occ-1");
        assert!(matches!(
            handler.submit(&a),
            af_composition::execute::DeferredOutcome::Pending { .. }
        ));
        assert_eq!(handler.profile_model_pending().get(&digest), Some(&1));
        assert_eq!(
            handler.cancel_pending(&a),
            af_composition::execute::CancelDisposition::Cancelled
        );
        assert_eq!(
            handler.profile_model_pending().get(&digest),
            Some(&0),
            "the released slot is free"
        );
        // The repeated cancel reports NotPending and does not underflow.
        assert_eq!(
            handler.cancel_pending(&a),
            af_composition::execute::CancelDisposition::NotPending
        );
        assert_eq!(
            handler.profile_model_pending().get(&digest),
            Some(&0),
            "no second release, no underflow"
        );
        assert!(handler.profile_model_calls().get(&digest).is_none());
    }

    // Unguaranteed transport: the allowance is conservatively consumed once.
    {
        let (mut handler, digest, _queue) = build(true);
        let a = request("occ-1");
        assert!(matches!(
            handler.submit(&a),
            af_composition::execute::DeferredOutcome::Pending { .. }
        ));
        assert_eq!(
            handler.cancel_pending(&a),
            af_composition::execute::CancelDisposition::Unknown
        );
        assert_eq!(handler.profile_model_pending().get(&digest), Some(&0));
        assert_eq!(
            handler.profile_model_calls().get(&digest),
            Some(&1),
            "the Unknown cancel converts the reservation into one consumed call"
        );
        // A repeated cancel neither consumes nor releases again.
        assert_eq!(
            handler.cancel_pending(&a),
            af_composition::execute::CancelDisposition::NotPending
        );
        assert_eq!(handler.profile_model_calls().get(&digest), Some(&1));
    }
}

// ---------------------------------------------------------------------------
// H. Two same-named nodes of different harnesses scope their pending
// allowances by run identity, not by node id alone.
// ---------------------------------------------------------------------------

#[test]
fn same_named_nodes_of_different_harnesses_have_independent_pending_scopes() {
    let policy = json!({"max_pending": 1, "side_effect": "exclusive"});
    let (mut first, first_session, queue) =
        setup(Some(policy.clone()), EffectExecutionMode::Manual, false);
    let workflow = assemble(&model_graph(Some(policy)));
    // A second harness (its own definition/instance/run space) reusing the
    // same authoring node id and the same shared queue.
    let mut second = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        example_adapter_registry().expect("registry"),
    )
    .with_deferred_effects(Arc::clone(&queue), None);
    let definition = AgentDefinition::new(
        "round20-budget-second",
        "1.0.0",
        workflow,
        "task",
        "answer",
        bindings(&[("model-a", "react-model", "agent")]),
        vec!["round20-second".to_owned()],
    )
    .expect("definition");
    second.register_definition(definition).expect("register");
    let instance = second
        .instantiate("round20-budget-second", "1.0.0", "primary")
        .expect("instance");
    let second_session = second.open_session(&instance, "conv").expect("session");

    // Harness one fills its pending scope: max_pending = 1.
    first
        .submit_task(&first_session, "first task", Some("run-one"))
        .expect("submit one");
    advance_until_pending(&mut first, &first_session, "run-one");
    let first_pending = pending_of(&first, "run-one");
    // The same node id in harness two is unaffected: it dispatches its own
    // pending job under its own run scope.
    second
        .submit_task(&second_session, "second task", Some("run-two"))
        .expect("submit two");
    advance_until_pending(&mut second, &second_session, "run-two");
    let second_pending = pending_of(&second, "run-two");
    assert_ne!(
        first_pending.completion_token, second_pending.completion_token,
        "the two harnesses bind distinct dispatch identities"
    );
    // The host tracks both jobs independently, scoped by run.
    let host = queue.lock().expect("queue");
    let keys: BTreeSet<String> = host.host_view().into_iter().map(|job| job.key).collect();
    assert!(keys.iter().any(|key| key.starts_with("run-one/")));
    assert!(keys.iter().any(|key| key.starts_with("run-two/")));
    assert_eq!(keys.len(), 2, "no cross-harness collision on the node id");
}

#[test]
fn shared_last_allowance_never_over_admits_and_settles_exactly_once() {
    // Model budget 1 on the shared profile: the first dispatch reserves the
    // last allowance; the second refuses while the reservation is held; the
    // executed dispatch converts it into one consumed call.
    let build = |budget: u64, deferred: bool| -> (AdapterHandler, String) {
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
            .expect("seal")
            .profile_digest
            .clone();
        let decision_log = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
            EffectExecutionMode::Manual,
        )));
        let handler = AdapterHandler::with_fallback_and_profiles(
            &registry,
            snapshot,
            Arc::new(BTreeMap::new()),
            Some(admission),
            decision_log,
        )
        .expect("handler");
        let handler = if deferred {
            handler.with_deferred_effects(queue, None)
        } else {
            handler
        };
        (handler, digest)
    };
    let request = |occurrence: &str| af_composition::execute::InvocationRequest {
        occurrence: occurrence.to_owned(),
        node_id: "m1".to_owned(),
        component: "model-a".to_owned(),
        role: "agent",
        attempt: 1,
        inputs: BTreeMap::from([("in".to_owned(), format!("task {occurrence}"))]),
    };
    let (mut handler, digest) = build(1, true);
    assert!(matches!(
        handler.submit(&request("occ-1")),
        af_composition::execute::DeferredOutcome::Pending { .. }
    ));
    let second = handler.submit(&request("occ-2"));
    assert!(
        matches!(
            second,
            af_composition::execute::DeferredOutcome::Ready(
                af_composition::execute::InvocationReply::Failed { .. }
            )
        ),
        "the reserved last allowance blocks over-admission"
    );
    assert!(handler.profile_model_calls().get(&digest).is_none());
    // Execute through the host step: exactly one conversion, and a repeated
    // execute step cannot double-bill.
    {
        let mut q = handler
            .deferred_queue()
            .expect("queue")
            .lock()
            .expect("queue");
        q.request_settle(
            None,
            &af_composition::adapter::invocation_key(&["occ-1", "m1", "1"]),
        )
        .expect("settle");
    }
    assert_eq!(handler.execute_due(8), 1);
    let delivered = handler.poll(&request("occ-1"));
    assert!(
        matches!(
            delivered,
            af_composition::execute::PollOutcome::Delivered(
                af_composition::execute::InvocationReply::Succeeded { .. }
            )
        ),
        "the last legal allowance must execute real model business, not a NoCall refusal: {delivered:?}"
    );
    assert_eq!(handler.profile_model_pending().get(&digest), Some(&0));
    assert_eq!(handler.profile_model_calls().get(&digest), Some(&1));
    assert_eq!(
        handler
            .calls()
            .iter()
            .filter(|call| call.outcome == "action")
            .count(),
        1,
        "exactly one actual model action must be evidenced"
    );
    let after_consumption = handler.submit(&request("occ-3"));
    assert!(matches!(
        after_consumption,
        af_composition::execute::DeferredOutcome::Ready(
            af_composition::execute::InvocationReply::Failed { .. }
        )
    ));
    assert_eq!(
        handler
            .calls()
            .iter()
            .filter(|call| call.outcome == "action")
            .count(),
        1,
        "a post-consumption refusal performs zero additional business calls"
    );
    assert_eq!(handler.execute_due(8), 0, "no job left to execute");
    assert_eq!(
        handler.profile_model_calls().get(&digest),
        Some(&1),
        "settlement is idempotent per execution identity"
    );
    // The synchronous path owns no AdapterHandler pending reservation: its
    // first call succeeds, and only the subsequent call is refused.
    let (mut sync_handler, _sync_digest) = build(1, false);
    let sync_first = sync_handler.complete(&request("sync-1"));
    assert!(
        matches!(
            sync_first,
            af_composition::execute::InvocationReply::Succeeded { .. }
        ),
        "synchronous first call must use the final legal allowance: {sync_first:?}"
    );
    let sync_second = sync_handler.complete(&request("sync-2"));
    assert!(matches!(
        sync_second,
        af_composition::execute::InvocationReply::Failed { .. }
    ));
    assert_eq!(
        sync_handler
            .calls()
            .iter()
            .filter(|call| call.outcome == "action")
            .count(),
        1,
        "synchronous refusal performs zero additional business calls"
    );
    let _ = adapter_digest(&json!("anchor"));
}

#[test]
fn worker_last_allowance_executes_once_then_refuses_without_duplicate_business() {
    if let Some(existing) = ExecutionFacility::global() {
        let cleanup = existing.close(2000);
        assert!(
            cleanup.is_none(),
            "previous Worker facility must be closed: {cleanup:?}"
        );
    }
    let clock = MonotonicClock::system();
    let facility =
        ExecutionFacility::install_global(clock.clone()).expect("install Worker facility");
    let registry = example_adapter_registry().expect("registry");
    let snapshot = registry
        .bind(&[AdapterBindingRequest {
            component: "model-a",
            adapter_id: "react-model",
            role: "agent",
        }])
        .expect("bind");
    let profile = profile_from_value(&profile_document(1), &registry).expect("profile");
    let mut store = ProfileStore::new();
    store.register(profile).expect("register profile");
    let admission = seal_profiles(
        &store,
        &registry,
        &[("model-a", "pa", "1.0.0")],
        &BTreeMap::from([("model-a".to_owned(), "react-model".to_owned())]),
    )
    .expect("seal");
    let digest = admission
        .seals
        .get("model-a")
        .expect("seal")
        .profile_digest
        .clone();
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Manual,
    )));
    let mut handler = AdapterHandler::with_fallback_and_profiles(
        &registry,
        snapshot,
        Arc::new(BTreeMap::new()),
        Some(admission),
        Arc::new(Mutex::new(Vec::new())),
    )
    .expect("handler")
    .with_host_clock(clock)
    .with_deferred_effects(Arc::clone(&queue), None)
    .with_execution_facility(Arc::clone(&facility));
    let request = |occurrence: &str| af_composition::execute::InvocationRequest {
        occurrence: occurrence.to_owned(),
        node_id: "m1".to_owned(),
        component: "model-a".to_owned(),
        role: "agent",
        attempt: 1,
        inputs: BTreeMap::from([("in".to_owned(), format!("task {occurrence}"))]),
    };
    assert!(matches!(
        handler.submit(&request("worker-1")),
        af_composition::execute::DeferredOutcome::Pending { .. }
    ));
    assert!(matches!(
        handler.submit(&request("worker-2")),
        af_composition::execute::DeferredOutcome::Ready(
            af_composition::execute::InvocationReply::Failed { .. }
        )
    ));
    queue
        .lock()
        .expect("queue")
        .request_settle(
            None,
            &af_composition::adapter::invocation_key(&["worker-1", "m1", "1"]),
        )
        .expect("settle");
    let mut delivered = None;
    for _ in 0..80 {
        handler.execute_due(8);
        if let af_composition::execute::PollOutcome::Delivered(reply) =
            handler.poll(&request("worker-1"))
        {
            delivered = Some(reply);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        matches!(
            delivered,
            Some(af_composition::execute::InvocationReply::Succeeded { .. })
        ),
        "Worker must execute the last legal model allowance: {delivered:?}"
    );
    assert_eq!(handler.profile_model_pending().get(&digest), Some(&0));
    assert_eq!(handler.profile_model_calls().get(&digest), Some(&1));
    assert_eq!(
        handler
            .calls()
            .iter()
            .filter(|call| call.outcome == "action")
            .count(),
        1
    );
    assert!(matches!(
        handler.submit(&request("worker-3")),
        af_composition::execute::DeferredOutcome::Ready(
            af_composition::execute::InvocationReply::Failed { .. }
        )
    ));
    assert_eq!(
        handler
            .calls()
            .iter()
            .filter(|call| call.outcome == "action")
            .count(),
        1,
        "Worker refusal after consumption performs zero additional business calls"
    );
    let cleanup = facility.close(2000);
    assert!(
        cleanup.is_none(),
        "Worker facility must close cleanly: {cleanup:?}"
    );
    assert!(facility.is_fully_shutdown());
}
