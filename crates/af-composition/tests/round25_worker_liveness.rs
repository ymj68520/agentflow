//! Round25 worker-dispatch liveness (goal §四).
//!
//! Finding-1 of Round24 was a run frozen mid-dispatch: the driver's
//! lifetime step ceiling consumed one step per pure WAIT turn, so after 64
//! advance calls a run waiting on its facility worker could no longer
//! execute `execute_due` — the lease completed-undrained
//! (`unsettled_jobs=1`, `executing_leases=0`), the duplicate-identity
//! refusal counter froze, and the run sat pending forever.
//!
//! The counterexamples here are deterministic offline: a real runtime, the
//! real Round23-B facility, and a real worker executing a genuinely blocked
//! LOCAL transport behind a bounded latch. No network, no provider, no
//! fabricated completion.
//!
//! New dedicated target: it may run as a whole; no legacy target is
//! included.

use std::sync::Arc;
use std::time::{Duration, Instant};

use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, EchoToolAdapter,
    ExecutionFacility, LatchedScriptedTransport, LiveLatchGate, ModelProtocolAdapter,
    OpenAiStyleProtocolAdapter, ProviderCompletionDraft, ProviderFinish, ProviderIdentity,
    ProviderToolCall, ScriptedProtocolTransport, WireTurn, WorkflowDocument,
};
use serde_json::json;

static TEST_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn tool_registry() -> af_composition::AdapterRegistry {
    let mut registry = af_composition::AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool"),
        ))
        .expect("tool adapter");
    registry
}

fn search_tool(registry: &af_composition::AdapterRegistry) -> af_composition::ToolDefinition {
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
            "returns": {"value_type": "string", "max_bytes": 256},
            "side_effect": "pure",
            "max_request_bytes": 4096
        }),
        registry,
    )
    .expect("tool definition")
}

fn turn_stop(content: &str) -> WireTurn {
    WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::Stop,
        content: Some(content.to_owned()),
        tool_calls: Vec::new(),
    })
}

fn turn_tool_call(call_id: &str) -> WireTurn {
    WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::ToolUse,
        content: None,
        tool_calls: vec![ProviderToolCall {
            call_id: call_id.to_owned(),
            tool: "search".to_owned(),
            arguments: "query=latch".to_owned(),
        }],
    })
}

fn harness_instance(runtime: &mut AgentRuntime, name: &str, instance: &str) -> String {
    let workflow =
        af_composition::react(&af_composition::HarnessConfig::bounded(name, 2)).expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let bindings = document
        .components
        .iter()
        .filter_map(
            |(component, spec)| match (component.as_str(), spec.role.as_str()) {
                ("h-model", "agent") => Some(AgentAdapterBinding {
                    component: component.clone(),
                    adapter_id: "provider-plan".to_owned(),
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
        document,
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
}

fn enable_automatic_effects(runtime: &mut AgentRuntime) {
    let queue = Arc::new(std::sync::Mutex::new(
        af_composition::DeferredEffectQueue::with_mode(
            af_composition::EffectExecutionMode::Automatic,
        ),
    ));
    {
        let clock = runtime.clock();
        if let Ok(mut queue) = queue.lock() {
            queue.set_clock(clock);
        }
    }
    runtime.enable_deferred_effects(Arc::clone(&queue), None);
}

/// The Finding-1 counterexample: a run whose FIRST model execution is
/// genuinely in flight on a facility worker for far more than 64 driver
/// iterations still completes the moment the worker finishes. The driver
/// polls hundreds of times (one advance per iteration, exactly the Round24
/// test loop shape); under the old wait-step charging the run froze with
/// its lease completed-undrained before the latch released.
#[test]
fn a_run_waiting_on_a_worker_dispatch_survives_beyond_the_step_ceiling() {
    let _guard = TEST_MUTEX.lock().expect("test mutex");
    let gate = Arc::new(LiveLatchGate::new());
    let blocked = Arc::new(LatchedScriptedTransport::new(
        ScriptedProtocolTransport::new(
            ProviderIdentity {
                provider_id: "fixture-provider".to_owned(),
                model_id: "plan-model".to_owned(),
                model_version: "1.0.0".to_owned(),
                transport: "scripted".to_owned(),
            },
            Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
            vec![
                turn_tool_call("call-latch-1"),
                turn_stop("the latched answer"),
            ],
        ),
        Arc::clone(&gate),
    ));
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), tool_registry());
    runtime
        .register_provider_transport(
            Arc::clone(&blocked) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("latched transport registration");
    runtime
        .register_tool_definition(search_tool(runtime.registry()))
        .expect("tool define");
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
            af_composition::ProviderModelConfig {
                system_prompt: "be deterministic".to_owned(),
                prompt_template: None,
                context_fields: Vec::new(),
                memory_snapshot: None,
                credential: af_composition::CredentialReference::none(),
                max_response_bytes: None,
                timeout_ms: None,
                cancellable: false,
                tools: vec![af_composition::ProviderToolBinding {
                    definition: Arc::new(search_tool(runtime.registry())),
                }],
            },
        )
        .expect("model binding");
    runtime.enable_worker_facility().expect("facility install");
    enable_automatic_effects(&mut runtime);
    let instance = harness_instance(&mut runtime, "liveness-runner", "instance-liveness");
    let session = runtime
        .open_session(&instance, "liveness")
        .expect("session");
    let task = runtime
        .submit_task(&session, "research latch", Some("run-liveness"))
        .expect("submit");

    // Drive exactly like the Round24 loop: one advance per iteration, well
    // past the 64-step ceiling, while the worker is blocked inside the real
    // transport call.
    let started = Instant::now();
    let mut iterations = 0usize;
    let mut saw_executing = false;
    let progress = loop {
        let progress = runtime.advance_task(&session, &task, 1).expect("advance");
        iterations += 1;
        if let Some(view) = runtime.worker_facility_view() {
            if view
                .leases
                .iter()
                .any(|lease| lease.state == af_composition::LeaseState::Executing)
            {
                saw_executing = true;
            }
        }
        if progress.terminal.is_some() {
            break progress;
        }
        if iterations == 90 {
            // The run is genuinely mid-flight and has already waited past
            // the whole old step ceiling; release the worker now so the
            // remaining iterations observe the lawful completion path.
            gate.release();
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the run never terminated; the wait-step budget froze the drain again"
        );
    };
    gate.release();
    assert!(
        saw_executing,
        "the dispatch really executed on a facility worker"
    );
    assert!(
        iterations > 64,
        "the counterexample premise: more waiting iterations than the old \
         step ceiling ({iterations})"
    );
    assert_eq!(
        progress.terminal.as_deref(),
        Some("succeeded"),
        "the run completed through the lawful completion channel"
    );
    // The tool really executed and the second model round really consumed
    // its observation: the full two-round flow through the worker.
    let calls = runtime.adapter_calls_for_run("run-liveness");
    assert!(
        calls
            .iter()
            .any(|call| call.kind == "tool" && call.outcome == "observation"),
        "the tool observation was bound: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .filter(|call| call.kind == "model" && call.outcome == "action")
            .count()
            >= 2,
        "two model rounds drove the flow: {calls:?}"
    );
    if let Some(facility) = ExecutionFacility::global() {
        let _ = facility.close(2000);
    }
}

/// The duplicate-identity storm counterexample at the handler level: while
/// a run's lease is live, every execute_due turn re-dispatches the same
/// identity — and the handler answers with the existing real state instead
/// of stacking refusal evidence. The refusal counter stays empty and the
/// run still completes when the worker finishes.
#[test]
fn duplicate_dispatch_while_live_never_becomes_a_refusal_storm() {
    let _guard = TEST_MUTEX.lock().expect("test mutex");
    let gate = Arc::new(LiveLatchGate::new());
    let blocked = Arc::new(LatchedScriptedTransport::new(
        ScriptedProtocolTransport::new(
            ProviderIdentity {
                provider_id: "fixture-provider".to_owned(),
                model_id: "plan-model".to_owned(),
                model_version: "1.0.0".to_owned(),
                transport: "scripted".to_owned(),
            },
            Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
            vec![turn_stop("direct answer")],
        ),
        Arc::clone(&gate),
    ));
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), tool_registry());
    runtime
        .register_provider_transport(
            Arc::clone(&blocked) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("latched transport registration");
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
            af_composition::ProviderModelConfig {
                system_prompt: "be deterministic".to_owned(),
                prompt_template: None,
                context_fields: Vec::new(),
                memory_snapshot: None,
                credential: af_composition::CredentialReference::none(),
                max_response_bytes: None,
                timeout_ms: None,
                cancellable: false,
                tools: Vec::new(),
            },
        )
        .expect("model binding");
    runtime.enable_worker_facility().expect("facility install");
    enable_automatic_effects(&mut runtime);
    let instance = harness_instance(&mut runtime, "storm-runner", "instance-storm");
    let session = runtime.open_session(&instance, "storm").expect("session");
    let task = runtime
        .submit_task(&session, "answer directly", Some("run-storm"))
        .expect("submit");

    let started = Instant::now();
    let mut refused_before_release = 0u64;
    let mut iterations = 0usize;
    let progress = loop {
        let progress = runtime.advance_task(&session, &task, 1).expect("advance");
        iterations += 1;
        if let Some(view) = runtime.worker_facility_view() {
            let refused = view
                .totals
                .refused
                .get("worker_lease_refused_duplicate")
                .copied()
                .unwrap_or(0);
            if refused > refused_before_release {
                refused_before_release = refused;
            }
        }
        if iterations == 80 {
            // The dispatch stayed live across the whole old step ceiling
            // before the worker could finish.
            gate.release();
        }
        if progress.terminal.is_some() {
            break progress;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the run never terminated"
        );
    };
    assert!(
        iterations > 64,
        "the premise: many waiting iterations while the lease was live"
    );
    // The identity was dispatched once; the re-dispatch loop answered with
    // the existing real state — no duplicate refusal was ever counted.
    let view = runtime.worker_facility_view().expect("facility");
    assert!(
        view.totals.refused.is_empty(),
        "no refusal storm: {:?}",
        view.totals.refused
    );
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    if let Some(facility) = ExecutionFacility::global() {
        let _ = facility.close(2000);
    }
}
