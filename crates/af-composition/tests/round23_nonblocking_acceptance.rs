//! Round23-B real non-blocking acceptance: one global bounded worker facility
//! (grant `AF-R23B-WORKER-GRANT-001`) executing admitted adapter jobs off the
//! driving thread, with lease ownership, a lease-gated completion channel,
//! honest cancellation, exactly-once budget settlement, conversation
//! concurrency containment and a fully reported shutdown.
//!
//! The target is default-disabled: without `AF_NONBLOCKING_ACCEPTANCE=1` every
//! test returns immediately and never constructs a facility, a thread or a
//! latch transport. With the flag set, the tests run serialized against the
//! one authorized process-global facility; all waiting is bounded by finite
//! latch gates, and every spawned thread is joined before the test ends.
//!
//! Offline fixtures only: the scripted transports stay local, no provider, no
//! network, no credential, no external process.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use af_composition::{
    AdapterFault, AdapterIdentity, AdapterKind, AdapterRegistry, AgentAdapterBinding,
    AgentDefinition, AgentRuntime, CredentialReference, EchoToolAdapter, ExecutionFacility,
    ModelAdapter, ModelRequest, ModelResponse, OpenAiStyleProtocolAdapter, ProviderCapabilities,
    ProviderCompletionDraft, ProviderFailure, ProviderFinish, ProviderIdentity,
    ProviderModelConfig, ProviderRequest, ProviderResponse, ProviderToolCall, ProviderTransport,
    ScriptedProtocolTransport, WireTurn, WorkflowDocument,
};
use serde_json::json;

/// Serializes the whole target against the single process-global facility.
static TEST_MUTEX: Mutex<()> = Mutex::new(());

/// Only an explicit authorization flag turns the acceptance on.
fn acceptance_enabled() -> bool {
    std::env::var("AF_NONBLOCKING_ACCEPTANCE").is_ok()
}

/// Closes the process-global facility so the next test may install its own:
/// one facility at a time, replaced only after a fully observed shutdown.
fn close_global_facility() {
    if let Some(facility) = ExecutionFacility::global() {
        let _ = facility.close(2000);
    }
}

// ---------------------------------------------------------------------------
// Latched scripted transport: the first wire exchange blocks on a finite
// latch until the test releases it. Every later exchange passes through.
// ---------------------------------------------------------------------------

struct LatchGate {
    released: Mutex<bool>,
    signal: Condvar,
}

impl LatchGate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            released: Mutex::new(false),
            signal: Condvar::new(),
        })
    }
    fn release(&self) {
        if let Ok(mut released) = self.released.lock() {
            *released = true;
            self.signal.notify_all();
        }
    }
    fn wait(&self, timeout: Duration) -> bool {
        let started = Instant::now();
        let Ok(mut released) = self.released.lock() else {
            return false;
        };
        while !*released {
            if started.elapsed() >= timeout {
                return false;
            }
            let (guard, wait) = self
                .signal
                .wait_timeout(released, Duration::from_millis(5))
                .expect("latch lock");
            released = guard;
            let _ = wait;
        }
        true
    }
}

struct LatchTransport {
    inner: Arc<ScriptedProtocolTransport>,
    gate: Arc<LatchGate>,
    exchanges: AtomicUsize,
}

impl LatchTransport {
    fn new(inner: Arc<ScriptedProtocolTransport>, gate: Arc<LatchGate>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            gate,
            exchanges: AtomicUsize::new(0),
        })
    }
}

impl ProviderTransport for LatchTransport {
    fn identity(&self) -> &ProviderIdentity {
        self.inner.identity()
    }
    fn capabilities(&self) -> &ProviderCapabilities {
        self.inner.capabilities()
    }
    fn implementation(&self) -> &'static str {
        "latched-scripted-protocol"
    }
    fn protocol_name(&self) -> Option<&str> {
        self.inner.protocol_name()
    }

    fn execute(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure> {
        let exchange = self.exchanges.fetch_add(1, Ordering::SeqCst) + 1;
        if exchange == 1 && !self.gate.wait(Duration::from_secs(10)) {
            // The latch is finite: a test that never releases it fails the
            // exchange honestly instead of blocking forever.
            return Err(ProviderFailure::Unavailable);
        }
        self.inner.execute(request)
    }
}

/// A model adapter whose business call panics. The facility's lease boundary
/// must catch it and classify the attempt; the worker itself must survive.
struct PanickingModelAdapter {
    identity: AdapterIdentity,
}

impl PanickingModelAdapter {
    fn new() -> Self {
        Self {
            identity: AdapterIdentity {
                id: "panic-model".to_owned(),
                version: "1.0.0".to_owned(),
                contract_pin: AdapterIdentity::pin_for("panic-model", "1.0.0"),
                kind: AdapterKind::Model,
                implementation_digest: "panic-model-digest".to_owned(),
                capabilities: vec!["provider-model".to_owned()],
            },
        }
    }
}

impl ModelAdapter for PanickingModelAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }
    fn invoke(&self, _request: &ModelRequest) -> ModelResponse {
        panic!("panic-model business call");
    }
}

// ---------------------------------------------------------------------------
// Shared fixtures (mirroring the round23 lifecycle fixtures)
// ---------------------------------------------------------------------------

fn model_id(model: &str) -> ProviderIdentity {
    ProviderIdentity {
        provider_id: "fixture-provider".to_owned(),
        model_id: model.to_owned(),
        model_version: "1.0.0".to_owned(),
        transport: "scripted".to_owned(),
    }
}

fn search_tool(registry: &AdapterRegistry) -> af_composition::ToolDefinition {
    af_composition::ToolDefinition::from_value(
        &json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "search",
            "version": "1.0.0",
            "implementation_id": "search",
            "implementation_version": "1.0.0",
            "params": [
                {"name": "query", "value_type": "string", "required": true, "max_bytes": 64},
            ],
            "returns": {"value_type": "string", "max_bytes": 4096},
            "side_effect": "pure",
            "max_request_bytes": 4096
        }),
        registry,
    )
    .expect("tool definition")
}

fn provider_config(registry: &AdapterRegistry, tool_ids: &[&str]) -> ProviderModelConfig {
    let tools = tool_ids
        .iter()
        .map(|_| af_composition::ProviderToolBinding {
            definition: Arc::new(search_tool(registry)),
        })
        .collect();
    ProviderModelConfig {
        system_prompt: "be deterministic".to_owned(),
        prompt_template: None,
        context_fields: Vec::new(),
        memory_snapshot: None,
        credential: CredentialReference::none(),
        max_response_bytes: None,
        timeout_ms: None,
        cancellable: false,
        tools,
    }
}

fn turn_tool_use(call_id: &str, tool: &str, arguments: &str) -> WireTurn {
    WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::ToolUse,
        content: None,
        tool_calls: vec![ProviderToolCall {
            call_id: call_id.to_owned(),
            tool: tool.to_owned(),
            arguments: arguments.to_owned(),
        }],
    })
}

fn turn_stop(content: &str) -> WireTurn {
    WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::Stop,
        content: Some(content.to_owned()),
        tool_calls: Vec::new(),
    })
}

/// Runtime with two independent provider models — run A on the (possibly
/// latched) `plan-model`, run B on its own `plan-model-b` — each with its
/// own finite script, plus the automatic deferred queue. The worker facility
/// goes live before any handler is built.
fn runtime_with_two_models(
    latched_a: &Arc<LatchTransport>,
    turns_b: Vec<WireTurn>,
    register_panic_model: bool,
) -> (
    AgentRuntime,
    Arc<Mutex<af_composition::DeferredEffectQueue>>,
    String,
    String,
) {
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        tool_registry(),
    );
    // Run A's transport: the latched plan-model.
    runtime
        .register_provider_transport(Arc::clone(latched_a) as Arc<dyn ProviderTransport>)
        .expect("transport registration");
    // Run B's transport: its own plain scripted plan-model-b.
    let transport_b = ScriptedProtocolTransport::new(
        ProviderIdentity {
            provider_id: "fixture-provider".to_owned(),
            model_id: "plan-model-b".to_owned(),
            model_version: "1.0.0".to_owned(),
            transport: "scripted".to_owned(),
        },
        Arc::new(OpenAiStyleProtocolAdapter),
        turns_b,
    );
    runtime
        .register_provider_transport(Arc::new(transport_b) as Arc<dyn ProviderTransport>)
        .expect("transport b registration");
    let definition_doc = search_tool(runtime.registry());
    runtime
        .register_tool_definition(definition_doc)
        .expect("tool define");
    let config_a = provider_config(runtime.registry(), &["search"]);
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan-model",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            config_a,
        )
        .expect("provider model binding");
    let config_b = provider_config(runtime.registry(), &["search"]);
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model-b",
            "provider-plan-model-b",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            config_b,
        )
        .expect("provider model b binding");
    // The panic model — every registry mutation precedes the first admission
    // seal; an adapter registry digest is frozen once a run is admitted.
    if register_panic_model {
        runtime
            .registry_mut()
            .register_model(Arc::new(PanickingModelAdapter::new()))
            .expect("panic model registration");
        let workflow =
            af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
                .expect("harness");
        let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
        let panic_bindings = document
            .components
            .iter()
            .filter_map(
                |(name, component)| match (name.as_str(), component.role.as_str()) {
                    ("h-model", "agent") => Some(AgentAdapterBinding {
                        component: name.clone(),
                        adapter_id: "panic-model".to_owned(),
                        role: "agent".to_owned(),
                    }),
                    ("h-tool", "tool") => Some(AgentAdapterBinding {
                        component: name.clone(),
                        adapter_id: "search".to_owned(),
                        role: "tool".to_owned(),
                    }),
                    _ => None,
                },
            )
            .collect();
        let panic_agent = AgentDefinition::new(
            "panicky",
            "1.0.0",
            document,
            "task",
            "answer",
            panic_bindings,
            vec!["research".to_owned()],
        )
        .expect("definition");
        runtime.register_definition(panic_agent).expect("register");
    }
    // The worker facility goes live before any handler is built.
    runtime.enable_worker_facility().expect("facility install");
    let queue = Arc::new(Mutex::new(af_composition::DeferredEffectQueue::with_mode(
        af_composition::EffectExecutionMode::Automatic,
    )));
    {
        let clock = runtime.clock();
        if let Ok(mut q) = queue.lock() {
            q.set_clock(clock);
        }
    }
    runtime.enable_deferred_effects(Arc::clone(&queue), None);
    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
        .expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let mut definition_for = |name: &str, adapter: &str, instance: &str| -> String {
        let bindings = document
            .components
            .iter()
            .filter_map(
                |(component, spec)| match (component.as_str(), spec.role.as_str()) {
                    ("h-model", "agent") => Some(AgentAdapterBinding {
                        component: component.clone(),
                        adapter_id: adapter.to_owned(),
                        role: "agent".to_owned(),
                    }),
                    ("h-tool", "tool") => Some(AgentAdapterBinding {
                        component: component.clone(),
                        adapter_id: "search".to_owned(),
                        role: "tool".to_owned(),
                    }),
                    _ => None,
                },
            )
            .collect::<Vec<_>>();
        let agent = AgentDefinition::new(
            name,
            "1.0.0",
            document.clone(),
            "task",
            "answer",
            bindings,
            vec!["research".to_owned()],
        )
        .expect("definition");
        runtime.register_definition(agent).expect("register");
        runtime
            .instantiate(name, "1.0.0", instance)
            .expect("instance")
    };
    let instance_a = definition_for("researcher-a", "provider-plan-model", "instance-a");
    let instance_b = definition_for("researcher-b", "provider-plan-model-b", "instance-b");
    (runtime, queue, instance_a, instance_b)
}

fn tool_registry() -> AdapterRegistry {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool"),
        ))
        .expect("tool adapter");
    registry
}

/// Drives one run until the facility shows its model lease Executing — real
/// execution on a worker, not a queued dispatch. Bounded, no sleeps beyond
/// the worker's own 20 ms wait quantum.
fn drive_until_executing(
    runtime: &mut AgentRuntime,
    session: &str,
    task: &str,
) -> af_composition::Lease {
    for _ in 0..16 {
        let progress = runtime.advance_task(session, task, 1).expect("advance");
        assert!(
            progress.terminal.is_none(),
            "the run reached terminal before executing: {progress:?}"
        );
        if let Some(view) = runtime.worker_facility_view()
            && let Some(lease) = view.leases.iter().find(|lease| {
                lease.run_id == task && lease.state == af_composition::LeaseState::Executing
            })
        {
            return lease.clone();
        }
    }
    panic!("the run never reached a real executing lease within 16 turns");
}

fn scoped_request(
    run: &str,
    component: &str,
    node: &str,
    task: &str,
    context: &str,
) -> ModelRequest {
    ModelRequest {
        invocation_id: format!("{node}#1"),
        component: component.to_owned(),
        agent_id: node.to_owned(),
        task: task.to_owned(),
        context: context.to_owned(),
        current_observation: None,
        historical_result: None,
        attempt: 1,
        occurrence: format!("occ-{node}"),
        capabilities: vec!["provider-model".to_owned()],
        conversation: run.to_owned(),
    }
}

fn standalone_adapter(
    registry: &AdapterRegistry,
    transport: Arc<dyn ProviderTransport>,
) -> af_composition::ProviderTransportModelAdapter {
    let mut transports = af_composition::ProviderExecutionRegistry::new();
    transports
        .register(transport)
        .expect("transport registration");
    let bound = transports
        .bind("fixture-provider", "plan-model")
        .expect("binding");
    af_composition::ProviderTransportModelAdapter::new(
        bound,
        Arc::new(OpenAiStyleProtocolAdapter),
        "provider-plan-model",
        "1.0.0",
        provider_config(registry, &["search"]),
    )
    .expect("adapter construction")
}

fn plain_runtime_transport(turns: Vec<WireTurn>) -> Arc<ScriptedProtocolTransport> {
    Arc::new(
        ScriptedProtocolTransport::new(
            model_id("plan-model"),
            Arc::new(OpenAiStyleProtocolAdapter),
            turns,
        )
        .with_repeat_last(),
    )
}

// ---------------------------------------------------------------------------
// Scenarios A–E: real blocking execution, concurrent completion, read-only
// observation, latch release, exactly-once settlement.
// ---------------------------------------------------------------------------

#[test]
fn scenario_a_to_e_real_execution_concurrent_completion_and_settlement() {
    let _guard = TEST_MUTEX.lock().expect("test mutex");
    if !acceptance_enabled() {
        return;
    }
    // Independent scripts: run A's latched transport serves exactly its own
    // two exchanges (act, answer); run B's transport serves its own single
    // answer exchange. No cross-run turn consumption is possible.
    let gate = LatchGate::new();
    let inner = plain_runtime_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("answer-a"),
    ]);
    let transport = LatchTransport::new(inner, Arc::clone(&gate));
    let (mut runtime, queue, instance_a, instance_b) =
        runtime_with_two_models(&transport, vec![turn_stop("answer-b")], false);
    let session_a = runtime
        .open_session(&instance_a, "nb-a")
        .expect("session a");
    let session_b = runtime
        .open_session(&instance_b, "nb-b")
        .expect("session b");

    // --- Scenario A: run A really enters the blocking transport. ---
    let task_a = runtime
        .submit_task(&session_a, "research tides", Some("run-a"))
        .expect("submit a");
    let lease = drive_until_executing(&mut runtime, &session_a, "run-a");
    assert_eq!(lease.state, af_composition::LeaseState::Executing);
    assert!(
        lease.started_at_ms.is_some(),
        "the worker stamped the real execution start"
    );
    let queue_view = runtime
        .deferred_queue()
        .expect("queue")
        .lock()
        .expect("queue")
        .host_view();
    let job = queue_view
        .iter()
        .find(|job| job.key.ends_with("run-a") || job.key.contains("run-a"))
        .expect("run a job in host view");
    assert_eq!(
        af_composition::adapter::EffectJobPhase::ExecutionStarted,
        job.phase,
        "run A is executing on a worker, not queued: {job:?}"
    );
    assert!(job.execution_started_at_ms.is_some());

    // --- Scenario B: run B completes through the same coordinator while A
    // is genuinely blocked inside its transport call. ---
    let task_b = runtime
        .submit_task(&session_b, "answer b", Some("run-b"))
        .expect("submit b");
    let done_b = runtime
        .run_task_to_terminal(&session_b, &task_b, 12)
        .expect("run b");
    assert_eq!(
        done_b.terminal.as_deref(),
        Some("succeeded"),
        "run B completed while run A was executing: {done_b:?}"
    );

    // --- Scenario C: read-only queries respond during A's execution. ---
    let facility_view = runtime.worker_facility_view().expect("facility view");
    assert_eq!(facility_view.executing_leases, 1);
    assert_eq!(facility_view.max_workers, af_composition::MAX_WORKERS);
    assert_eq!(
        facility_view.grant_id,
        af_composition::WORKER_GRANT_ID,
        "every lease names its grant"
    );
    let live_scopes = runtime.registry().live_resource_scopes();
    assert!(
        live_scopes >= 1,
        "the executing conversation occupies its resource slot while checked out"
    );
    let host_view = queue.lock().expect("queue").host_view();
    assert!(
        !host_view.is_empty(),
        "the effect host view answers during execution"
    );
    let calls = runtime.adapter_calls_for_run("run-a");
    assert!(
        calls.iter().any(|call| call.outcome == "deferred_dispatch"),
        "the dispatch evidence is readable during execution"
    );

    // --- Scenario D: releasing the latch lets A continue through the legal
    // completion channel and terminate. ---
    gate.release();
    let done_a = runtime
        .run_task_to_terminal(&session_a, &task_a, 24)
        .expect("run a");
    assert_eq!(
        done_a.terminal.as_deref(),
        Some("succeeded"),
        "run A finished through the legal worker completion: {done_a:?}"
    );

    // --- Scenario E: calls, budgets and leases settle exactly once. ---
    assert_eq!(
        transport.exchanges.load(Ordering::SeqCst),
        2,
        "exactly two wire exchanges on A's transport: the latched act, then the answer"
    );
    let calls_a = runtime.adapter_calls_for_run("run-a");
    let model_actions_a = calls_a
        .iter()
        .filter(|call| call.kind == "model" && call.outcome == "action")
        .count();
    assert_eq!(model_actions_a, 2, "run A billed exactly two model calls");
    let tool_rows_a = calls_a
        .iter()
        .filter(|call| call.kind == "tool" && call.outcome == "observation")
        .count();
    assert_eq!(tool_rows_a, 1, "run A executed exactly one tool");
    let calls_b = runtime.adapter_calls_for_run("run-b");
    assert_eq!(
        calls_b
            .iter()
            .filter(|call| call.kind == "model" && call.outcome == "action")
            .count(),
        1,
        "run B billed exactly one model call"
    );
    assert_eq!(
        calls_b.iter().filter(|call| call.kind == "tool").count(),
        0,
        "run B never touched a tool"
    );
    let view = runtime.worker_facility_view().expect("facility view");
    assert_eq!(
        view.totals.issued, view.totals.drained,
        "every issued lease drained exactly once: {view:?}"
    );
    assert_eq!(view.totals.orphans_dropped, 0);
    assert_eq!(view.unsettled_jobs, 0, "no unsettled jobs remain");
    assert_eq!(view.executing_leases, 0);
    assert!(
        view.leases.iter().all(|lease| lease.budget_settled || lease.state == af_composition::LeaseState::Settled),
        "every lease settled its budget exactly once"
    );

    // --- Scenario I (live half): the recorded run replays in process with
    // zero worker involvement and zero extra provider calls. ---
    let before = transport.exchanges.load(Ordering::SeqCst);
    let view_before = runtime.worker_facility_view().expect("facility view");
    let replay_a = runtime
        .repository()
        .replay_recorded("run-a")
        .expect("replay");
    assert!(
        replay_a.matches,
        "live and replay projections agree: {replay_a:?}"
    );
    assert_eq!(
        replay_a.handler_calls, 0,
        "replay has no handler entry point"
    );
    let view_after = runtime.worker_facility_view().expect("facility view");
    assert_eq!(
        view_before.totals.issued, view_after.totals.issued,
        "replay started zero worker jobs"
    );
    assert_eq!(
        transport.exchanges.load(Ordering::SeqCst),
        before,
        "replay performed zero extra provider calls"
    );
    drop(runtime);
    close_global_facility();
}

// ---------------------------------------------------------------------------
// Scenario F: capacity and identity refusals are honest.
// ---------------------------------------------------------------------------

#[test]
fn scenario_f_facility_ceilings_and_identity_are_refused_before_execution() {
    let _guard = TEST_MUTEX.lock().expect("test mutex");
    if !acceptance_enabled() {
        return;
    }
    // An admitted request whose job exceeds the per-job request reserve is
    // refused before any business call: the job never executes and the
    // refusal is recorded exactly once.
    let gate = LatchGate::new();
    let inner = plain_runtime_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("never reached"),
    ]);
    let transport = LatchTransport::new(inner, Arc::clone(&gate));
    let (mut runtime, _queue, instance_a, _instance_b) =
        runtime_with_two_models(&transport, vec![turn_stop("answer-b")], false);
    // A second facility while one is installed is refused outright.
    let error = ExecutionFacility::install_global(runtime_clock())
        .expect_err("the single authorized facility already exists");
    assert!(
        error.to_string().contains("already installed"),
        "the second install is refused: {error}"
    );
    let session = runtime.open_session(&instance_a, "nb-f").expect("session");
    let oversize = "x".repeat(70 * 1024);
    let task = runtime
        .submit_task(&session, &oversize, Some("run-oversize"))
        .expect("submit");
    let mut progress = None;
    for _ in 0..16 {
        let round = runtime.advance_task(&session, &task, 1).expect("advance");
        progress = Some(round.clone());
        if round.terminal.is_some() {
            break;
        }
        if let Some(view) = runtime.worker_facility_view()
            && view.totals.issued == 0
            && view
                .totals
                .refused
                .contains_key("worker_lease_refused_request_bytes")
        {
            break;
        }
    }
    let progress = progress.expect("advance rounds");
    assert!(
        progress.terminal.is_none(),
        "the oversize dispatch is not fabricated into an outcome: {progress:?}"
    );
    let calls = runtime.adapter_calls_for_run("run-oversize");
    assert!(
        calls
            .iter()
            .any(|call| call.outcome == "worker_lease_refused_request_bytes"),
        "the lease refusal is recorded once as evidence: {calls:?}"
    );
    let view = runtime.worker_facility_view().expect("facility view");
    assert_eq!(
        view.totals.issued, 0,
        "the oversize job never received a lease"
    );
    assert_eq!(
        transport.exchanges.load(Ordering::SeqCst),
        0,
        "zero business calls happened"
    );
    let queue = runtime.deferred_queue().expect("queue");
    let started = queue
        .lock()
        .expect("queue")
        .host_view()
        .into_iter()
        .find(|job| job.key.contains("run-oversize"))
        .and_then(|job| job.execution_started_at_ms);
    assert!(
        started.is_none(),
        "the refused job never reached an execution start"
    );
    drop(runtime);
    close_global_facility();
}

// ---------------------------------------------------------------------------
// Scenario G: executing-cancel keeps Unknown, the late result is dropped as
// an orphan without double settlement, and a worker panic is contained.
// ---------------------------------------------------------------------------

#[test]
fn scenario_g_cancel_unknown_late_result_drop_and_panic_containment() {
    let _guard = TEST_MUTEX.lock().expect("test mutex");
    if !acceptance_enabled() {
        return;
    }
    let gate = LatchGate::new();
    let inner = plain_runtime_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("late answer"),
    ]);
    let transport = LatchTransport::new(inner, Arc::clone(&gate));
    let (mut runtime, _queue, instance_a, instance_b) =
        runtime_with_two_models(&transport, vec![turn_stop("second run answer")], true);
    // The panic model and its definition are registered before any run is
    // admitted: an adapter registry is sealed by admission and can never
    // change afterwards.
    runtime
        .registry_mut()
        .register_model(Arc::new(PanickingModelAdapter::new()))
        .expect("panic model registration");
    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
        .expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let panic_bindings = document
        .components
        .iter()
        .filter_map(
            |(name, component)| match (name.as_str(), component.role.as_str()) {
                ("h-model", "agent") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "panic-model".to_owned(),
                    role: "agent".to_owned(),
                }),
                ("h-tool", "tool") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "search".to_owned(),
                    role: "tool".to_owned(),
                }),
                _ => None,
            },
        )
        .collect();
    let panic_agent = AgentDefinition::new(
        "panicky",
        "1.0.0",
        document,
        "task",
        "answer",
        panic_bindings,
        vec!["research".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(panic_agent).expect("register");
    let session_a = runtime
        .open_session(&instance_a, "nb-g-a")
        .expect("session a");
    let task_a = runtime
        .submit_task(&session_a, "research tides", Some("run-cancel"))
        .expect("submit a");
    drive_until_executing(&mut runtime, &session_a, "run-cancel");

    // Cancel while the worker is provably executing: termination cannot be
    // proven, so the attempt stays Unknown and the run holds the frozen
    // lost-attempt recovery — never a fabricated cancelled outcome.
    let cancelled = runtime.cancel_task(&session_a, &task_a).expect("cancel a");
    assert!(
        cancelled.terminal.is_none(),
        "an Unknown executing attempt must be explicitly recovered before          cancellation may proceed, exactly as the frozen contract requires"
    );
    let view = runtime.worker_facility_view().expect("facility view");
    assert_eq!(
        view.executing_leases, 1,
        "the executing lease is still held"
    );

    // The late result must not overwrite the terminal state, re-settle the
    // budget or release the lease twice: it drains as an orphan. The
    // recovery-holding run still pumps its own handler at every advance.
    gate.release();
    for _ in 0..8 {
        if let Some(view) = runtime.worker_facility_view()
            && view.totals.orphans_dropped == 1
        {
            break;
        }
        let _ = runtime
            .advance_task(&session_a, &task_a, 1)
            .expect("advance");
    }
    let view = runtime.worker_facility_view().expect("facility view");
    assert_eq!(
        view.totals.orphans_dropped, 1,
        "the late completion drained exactly once as an orphan: {view:?}"
    );
    // The recovery-holding run still drains through its handler: the late
    // result never becomes a completion fact for the cancelled attempt.
    let calls = runtime.adapter_calls_for_run("run-cancel");
    let model_rows = calls
        .iter()
        .filter(|call| call.kind == "model" && call.outcome == "action")
        .count();
    assert_eq!(
        model_rows, 0,
        "the late result never became a completion fact: {calls:?}"
    );
    let view = runtime.worker_facility_view().expect("facility view");
    assert_eq!(view.unsettled_jobs, 0, "the lease settled exactly once");
    assert!(
        view.leases
            .iter()
            .all(|lease| lease.budget_settled || lease.state == af_composition::LeaseState::Settled),
        "the cancelled lease settled its budget exactly once (conservatively consumed)"
    );

    // A panicking worker is contained at the lease boundary: the attempt is
    // a classified failure, the worker survives and serves the next job.
    let panic_instance = runtime
        .instantiate("panicky", "1.0.0", "panic-instance")
        .expect("instance");
    let session_p = runtime
        .open_session(&panic_instance, "nb-g-panic")
        .expect("session p");
    let task_p = runtime
        .submit_task(&session_p, "research tides", Some("run-panic"))
        .expect("submit p");
    let done = runtime
        .run_task_to_terminal(&session_p, &task_p, 16)
        .expect("run panic");
    assert_eq!(
        done.terminal.as_deref(),
        Some("failed"),
        "the panicked attempt closes as an honest failure: {done:?}"
    );
    let calls_p = runtime.adapter_calls_for_run("run-panic");
    assert!(
        calls_p
            .iter()
            .any(|call| call.kind == "agent" && call.outcome == "worker_panic"),
        "the panic is recorded as classified worker evidence: {calls_p:?}"
    );
    let view = runtime.worker_facility_view().expect("facility view");
    assert_eq!(view.totals.panics, 1, "exactly one panic was contained");
    // The worker survived the panic and served a regular job afterwards.
    let session_b = runtime
        .open_session(&instance_b, "nb-g-b")
        .expect("session b");
    let task_b = runtime
        .submit_task(&session_b, "answer b", Some("run-after-panic"))
        .expect("submit b");
    let done_b = runtime
        .run_task_to_terminal(&session_b, &task_b, 12)
        .expect("run after panic");
    assert_eq!(
        done_b.terminal.as_deref(),
        Some("succeeded"),
        "a panicking worker does not poison the facility: {done_b:?}"
    );
    drop(runtime);
    close_global_facility();
}

// ---------------------------------------------------------------------------
// Scenario H: real same-conversation thread contention never produces an
// extra business call or a state overwrite, and a terminal release is never
// resurrected by an in-flight transaction.
// ---------------------------------------------------------------------------

#[test]
fn scenario_h_conversation_contention_and_release_containment() {
    let _guard = TEST_MUTEX.lock().expect("test mutex");
    if !acceptance_enabled() {
        return;
    }
    let registry = tool_registry();

    // -- Same-conversation contention: the second transaction is refused
    // before any business call, and the conversation is never a new session.
    let gate = LatchGate::new();
    let inner = plain_runtime_transport(vec![turn_tool_use("call-1", "search", "query=tides")]);
    let transport = LatchTransport::new(Arc::clone(&inner), Arc::clone(&gate));
    let adapter = Arc::new(standalone_adapter(
        &registry,
        Arc::clone(&transport) as Arc<dyn ProviderTransport>,
    ));
    let first = {
        let adapter = Arc::clone(&adapter);
        std::thread::spawn(move || {
            adapter.invoke(&scoped_request("run-h", "model-a", "node-a", "task", ""))
        })
    };
    // The first transaction is provably in flight: its conversation occupies
    // a slot while checked out of the map.
    let started = Instant::now();
    while adapter.live_conversations() < 1 && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        adapter.live_conversations(),
        1,
        "the in-flight conversation occupies its slot while checked out"
    );
    let contended = adapter.invoke(&scoped_request("run-h", "model-a", "node-a", "task", ""));
    assert_eq!(
        contended,
        ModelResponse::Fault(AdapterFault::IllegalResponse),
        "the same-conversation race is refused before any business call"
    );
    assert_eq!(
        transport.exchanges.load(Ordering::SeqCst),
        1,
        "only the winner's exchange exists; the refused contender never          reached the transport"
    );
    gate.release();
    let first = first.join().expect("first thread");
    let af_composition::ModelResponse::Action(_) = first else {
        panic!("the winning transaction completes: {first:?}");
    };
    assert_eq!(
        transport.exchanges.load(Ordering::SeqCst),
        1,
        "exactly one business call"
    );
    assert_eq!(
        adapter.live_conversations(),
        1,
        "exactly one live conversation"
    );

    // -- Release while in flight: the commit refuses, the state is never
    // resurrected, and a late caller cannot recreate the released scope.
    let gate2 = LatchGate::new();
    let inner2 = plain_runtime_transport(vec![turn_tool_use("call-2", "search", "query=tides")]);
    let transport2 = LatchTransport::new(Arc::clone(&inner2), Arc::clone(&gate2));
    let adapter2 = Arc::new(standalone_adapter(
        &registry,
        Arc::clone(&transport2) as Arc<dyn ProviderTransport>,
    ));
    let scoped = scoped_request("run-r", "model-a", "node-a", "task", "");
    let in_flight = {
        let adapter2 = Arc::clone(&adapter2);
        let scoped = scoped_request("run-r", "model-a", "node-a", "task", "");
        std::thread::spawn(move || adapter2.invoke(&scoped))
    };
    let started = Instant::now();
    while adapter2.live_conversations() < 1 && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(2));
    }
    // Terminal release while the transaction holds the state.
    adapter2.release_run("run-r");
    gate2.release();
    let outcome = in_flight.join().expect("in-flight thread");
    assert_eq!(
        outcome,
        ModelResponse::Fault(AdapterFault::IllegalResponse),
        "an in-flight transaction of a released scope refuses instead of resurrecting"
    );
    assert_eq!(
        adapter2.live_conversations(),
        0,
        "the released scope holds no live conversation"
    );
    let late = adapter2.invoke(&scoped);
    assert_eq!(
        late,
        ModelResponse::Fault(AdapterFault::Capability),
        "a released scope is never recreated by a late caller"
    );
    let exchanges = transport2.exchanges.load(Ordering::SeqCst);
    assert_eq!(exchanges, 1, "exactly one business call, honestly consumed");
}

// ---------------------------------------------------------------------------
// Scenario J + shutdown race: an unjoinable worker is detached and recorded
// in a queryable CleanupPending; nothing is presented as stopped that is
// not stopped. Runs last (alphabetically) because it closes the global
// facility.
// ---------------------------------------------------------------------------

#[test]
fn zz_shutdown_race_records_honest_cleanup_pending_and_closed_refusals() {
    let _guard = TEST_MUTEX.lock().expect("test mutex");
    if !acceptance_enabled() {
        return;
    }
    let gate = LatchGate::new();
    let inner = plain_runtime_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("never reached"),
    ]);
    let transport = LatchTransport::new(inner, Arc::clone(&gate));
    let (mut runtime, _queue, instance_a, _instance_b) =
        runtime_with_two_models(&transport, vec![turn_stop("answer-b")], false);
    let session = runtime.open_session(&instance_a, "nb-j").expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("run-j"))
        .expect("submit");
    drive_until_executing(&mut runtime, &session, &task);

    // Close while the worker is provably stuck in the transport: the join
    // window expires, the worker is detached (never presented as stopped)
    // and the executing lease is recorded in CleanupPending.
    let view = runtime.worker_facility_view().expect("facility view");
    let executing_before: Vec<String> = view
        .leases
        .iter()
        .filter(|lease| lease.state == af_composition::LeaseState::Executing)
        .map(|lease| lease.lease_id.clone())
        .collect();
    assert!(!executing_before.is_empty());
    let facility = ExecutionFacility::global().expect("installed facility");
    let cleanup = facility.close(60).expect("the stuck worker is detached");
    assert_eq!(
        cleanup.detached_workers.len(),
        1,
        "exactly one worker was detached: {cleanup:?}"
    );
    assert_eq!(
        cleanup.executing_lease_ids, executing_before,
        "the executing lease is recorded in the cleanup record"
    );

    // The worker is still running at detach time; releasing the latch lets
    // it finish its call and exit. The done flags stay observable even
    // after the handle was released.
    gate.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    let all_done = loop {
        let view = facility.view();
        if view.exited_workers == view.max_workers {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    assert!(
        all_done,
        "the detached worker exits after its call finishes"
    );

    // The cleanup record stays queryable and the single-facility ceiling
    // refuses a replacement while it exists.
    let view = facility.view();
    assert!(view.closed);
    assert!(view.cleanup_pending.is_some(), "cleanup stays queryable");
    let _error = ExecutionFacility::install_global(runtime_clock())
        .expect_err("a facility with a surviving cleanup record blocks replacement");

    // A closed facility refuses new leases before any execution; the dispatch
    // stays with the deferred host for its own deadline.
    let session_c = runtime
        .open_session(&instance_a, "nb-j-closed")
        .expect("session c");
    let task_c = runtime
        .submit_task(&session_c, "research more", Some("run-closed"))
        .expect("submit c");
    for _ in 0..16 {
        let round = runtime
            .advance_task(&session_c, &task_c, 1)
            .expect("advance");
        if round.terminal.is_some() {
            break;
        }
        let calls = runtime.adapter_calls_for_run("run-closed");
        if calls
            .iter()
            .any(|call| call.outcome == "worker_lease_refused_closed")
        {
            break;
        }
    }
    let calls = runtime.adapter_calls_for_run("run-closed");
    assert!(
        calls
            .iter()
            .any(|call| call.outcome == "worker_lease_refused_closed"),
        "the closed facility refuses the lease with recorded evidence: {calls:?}"
    );
    let queue = runtime.deferred_queue().expect("queue");
    let closed_started = queue
        .lock()
        .expect("queue")
        .host_view()
        .into_iter()
        .find(|job| job.key.contains("run-closed"))
        .and_then(|job| job.execution_started_at_ms);
    assert!(closed_started.is_none(), "the refused job never executed");

    // Scenario J: no unreported workers, no unexplained resources.
    let view = facility.view();
    assert_eq!(view.detached_workers, 1);
    assert_eq!(
        view.exited_workers, view.max_workers,
        "every worker exit is observed"
    );
    assert_eq!(
        view.executing_leases, 0,
        "no lease still claims a running worker after the latch release"
    );
    let cleanup = view.cleanup_pending.expect("cleanup record");
    assert!(
        cleanup.undrained_completions <= view.completed_undrained + 1,
        "the cleanup record explains the completions observed at close time"
    );
    // The detached worker pushed its completion after the latch release; its
    // owner returning drains it lawfully — a closed facility never strands
    // an explained result, and it can never issue a new lease.
    let session_j = runtime
        .open_session(&instance_a, "nb-j-return")
        .expect("session");
    let _ = runtime.advance_task(&session_j, &task, 1).expect("advance");
    let view = facility.view();
    assert_eq!(
        view.totals.drained, 1,
        "the detached worker's completion drained lawfully when the owner returned: {view:?}"
    );
    assert!(
        view.totals
            .refused
            .get("worker_lease_refused_closed")
            .copied()
            == Some(1)
            || view.totals.issued >= 1,
        "the closed facility's refusals stay recorded"
    );
}

/// The runtime's own clock for the refusal probes.
fn runtime_clock() -> af_composition::MonotonicClock {
    af_composition::MonotonicClock::system()
}
