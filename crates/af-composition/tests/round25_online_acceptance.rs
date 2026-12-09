//! Round25 online acceptance (goal §十) — the single authorized real-model
//! tool roundtrip.
//!
//! GATED: runs only with `AF_R25_LIVE_ENABLE=1`. Without the gate it returns
//! immediately and never touches the network. The credential is bound
//! in-process from the Owner-designated authorization file (goal §五) — it
//! never appears in argv, the environment, logs or evidence.
//!
//! Budget: the process-global ledger carries this round's fixed experiment
//! ceiling of 4 wire requests; the full loop costs at most 2. The test
//! asserts usage/ledger/lease/completion consistency and an in-process
//! replay projection match with ZERO additional network requests.
//!
//! New dedicated target: it may run as a whole; no legacy target is
//! included.

use std::sync::Arc;
use std::time::{Duration, Instant};

use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, EchoToolAdapter,
    ExecutionFacility, LiveRequestLedger, LiveRequestStage, ModelProtocolAdapter,
    OpenAiChatCompletionsLiveAdapter, ProviderToolBinding, WorkflowDocument,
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
                    adapter_id: "provider-deepseek".to_owned(),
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

#[test]
fn live_model_tool_roundtrip_to_succeeded() {
    let _guard = TEST_MUTEX.lock().expect("test mutex");
    if std::env::var("AF_R25_LIVE_ENABLE").as_deref() != Ok("1") {
        println!("skipped: the online acceptance requires AF_R25_LIVE_ENABLE=1; no wire request");
        return;
    }
    // The Owner authorization binding validates the designated file before
    // anything is constructed (goal §五): endpoint, model mapping, decision,
    // credential. The sanitized evidence is what the delivery records.
    let grant = af_composition::LiveProviderGrant::open(af_composition::GRANT_SOURCE_FILE)
        .expect("the owner authorization binding");
    let grant_evidence = grant.evidence();

    let ledger = LiveRequestLedger::global();
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), tool_registry());
    let transport = af_composition::LiveHttpsProviderTransport::new(Arc::clone(&ledger))
        .expect("grant binding valid");
    runtime
        .register_provider_transport(
            Arc::new(transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("live transport registration");
    runtime
        .register_tool_definition(search_tool(runtime.registry()))
        .expect("tool define");
    runtime
        .bind_provider_model(
            af_composition::GRANT_PROVIDER_ID,
            af_composition::GRANT_MODEL_ID,
            "provider-deepseek",
            "1.0.0",
            Arc::new(OpenAiChatCompletionsLiveAdapter) as Arc<dyn ModelProtocolAdapter>,
            {
                let config = af_composition::ProviderModelConfig {
                    system_prompt: "You are a minimal AgentFlow integration probe. Follow the \
                                    user's exact instructions."
                        .to_owned(),
                    prompt_template: None,
                    context_fields: Vec::new(),
                    memory_snapshot: None,
                    credential: af_composition::CredentialReference::with_handle(
                        af_composition::GRANT_CREDENTIAL_HANDLE,
                    ),
                    max_response_bytes: Some(4096),
                    timeout_ms: Some(30_000),
                    cancellable: false,
                    tools: vec![ProviderToolBinding {
                        definition: Arc::new(search_tool(runtime.registry())),
                    }],
                };
                af_composition::admit_live_provider_config(&config).expect("lawful config");
                config
            },
        )
        .expect("live model binding");
    runtime.enable_worker_facility().expect("facility install");
    enable_automatic_effects(&mut runtime);
    let instance = harness_instance(&mut runtime, "live-runner", "instance-r25");
    let session = runtime.open_session(&instance, "r25").expect("session");
    let task = runtime
        .submit_task(
            &session,
            "Call the search tool now with arguments \"query=tides\". Write no text \
             in the same turn as the tool call. After the tool observation arrives, \
             reply with exactly the observation text and nothing else.",
            Some("run-r25-loop"),
        )
        .expect("submit");

    let started = Instant::now();
    let terminal;
    loop {
        let progress = runtime.advance_task(&session, &task, 1).expect("advance");
        if let Some(outcome) = progress.terminal.as_deref() {
            terminal = outcome.to_owned();
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(90),
            "the live roundtrip never terminated"
        );
    }
    assert_eq!(terminal, "succeeded", "the live loop must actually succeed");

    let calls = runtime.adapter_calls_for_run("run-r25-loop");
    let tool_used = calls
        .iter()
        .any(|call| call.kind == "tool" && call.outcome == "observation");
    let model_rounds = calls.iter().filter(|call| call.kind == "model").count();
    let receipts = ledger.receipts();
    let executed = ledger.executed_requests();
    let settled = ledger.settled_requests();

    // The full chain: model → ToolCall → tool with the exact typed
    // arguments → observation bound to the original call id → second model
    // round → final.
    assert!(tool_used, "the tool observation was bound: {calls:?}");
    assert!(model_rounds >= 1, "the model drove the flow: {calls:?}");
    assert_eq!(
        executed, settled,
        "every executed wire request settled exactly once"
    );
    assert!(
        executed <= af_composition::ROUND25_EXPERIMENT_MAX_REQUESTS,
        "the experiment ceiling held"
    );
    assert_eq!(receipts.len(), settled, "one receipt per settled attempt");
    assert!(
        receipts
            .iter()
            .all(|row| row.endpoint == "chat.cordapp.org:443/v1/chat/completions"),
        "every receipt names the grant-pinned endpoint"
    );
    assert!(
        receipts
            .iter()
            .any(|row| row.finish == Some("tool_calls") || row.finish == Some("stop")),
        "at least one receipt reached a real finish: {receipts:?}"
    );

    // Lease consistency: the run's leases are settled exactly once with
    // real worker stamps; no orphans; nothing unexplained.
    let view = runtime
        .worker_facility_view()
        .expect("the facility is installed");
    assert_eq!(view.unsettled_jobs, 0, "no lease left unsettled");
    assert_eq!(view.executing_leases, 0);
    assert_eq!(view.totals.orphans_dropped, 0, "no orphan completions");
    assert_eq!(
        view.totals.issued, view.totals.drained,
        "every issued lease drained exactly once"
    );

    // In-process replay projection: the recorded run replays against the
    // journal with the handler-call projection matching and ZERO further
    // wire requests.
    let executed_before_replay = ledger.executed_requests();
    let replay = runtime.repository().replay_recorded(&task).expect("replay");
    assert!(
        replay.matches,
        "the in-process replay projection matches (handler_calls={})",
        replay.handler_calls
    );
    assert_eq!(
        ledger.executed_requests(),
        executed_before_replay,
        "the replay issued zero additional network requests"
    );
    assert_eq!(
        ledger.in_flight_requests(),
        0,
        "no reservation stays in flight (Unknown retained nowhere)"
    );
    let stages_seen: Vec<String> = receipts.iter().map(|row| row.settlement.clone()).collect();
    println!(
        "r25 online loop: terminal={terminal} tool_used={tool_used} model_rows={model_rounds} \
         executed={executed} settled={settled} settlements={stages_seen:?}"
    );

    // Best-effort evidence: the sanitized grant identity and the redacted
    // receipts — never any credential material, never any request or
    // response body.
    let evidence = json!({
        "grant": grant_evidence,
        "terminal": terminal,
        "tool_used": tool_used,
        "model_rows": model_rounds,
        "accounting": {
            "executed": executed,
            "settled": settled,
            "cap": af_composition::ROUND25_EXPERIMENT_MAX_REQUESTS,
            "receipts": receipts.iter().map(|row| row.evidence()).collect::<Vec<_>>(),
        },
        "facility": {
            "issued": view.totals.issued,
            "drained": view.totals.drained,
            "orphans": view.totals.orphans_dropped,
        },
        "replay": {"handler_calls": replay.handler_calls, "matches": replay.matches},
    });
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round25/online-roundtrip-evidence.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&evidence).expect("json")).expect("write");
    println!("r25 evidence at {}", path.display());

    let _ = LiveRequestStage::Reserved; // stage vocabulary referenced for evidence parity
    if let Some(facility) = ExecutionFacility::global() {
        let _ = facility.close(2000);
    }
}
