//! Round23 lifecycle closure: conversation resource lifecycle completion on
//! every run-terminal path (close, shutdown, cancel, failed terminal), the
//! capacity-256 terminal recycling proof, and the exact ToolResult provenance
//! counterexample — two independent reasoning chains of one run and component
//! emitting the exact same action and observation must never alias each
//! other's completion facts.
//!
//! Round23 authorization note: no worker facility exists, none is started,
//! and none of these tests constructs a thread. The in-process scripted
//! transports stay offline fixtures; no provider, network or credential is
//! contacted.
//!
//! New dedicated target: it may run as a whole; no legacy target is included.

use std::sync::Arc;

use af_composition::{
    AdapterFault, AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime,
    CredentialReference, EchoToolAdapter, ModelAdapter, ModelRequest, ModelResponse,
    ObservationProvenance, OpenAiStyleProtocolAdapter, ProviderCompletionDraft, ProviderFinish,
    ProviderIdentity, ProviderModelConfig, ProviderToolCall, ScriptedProtocolTransport, WireTurn,
    WorkflowDocument,
};
use serde_json::json;

// ---------------------------------------------------------------------------
// Adapter-level fixtures (mirroring the round22 provenance fixtures)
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
        occurrence: format!("{node}-occurrence"),
        capabilities: vec!["provider-model".to_owned()],
        conversation: run.to_owned(),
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

/// A scripted transport that repeats the last turn (for open-ended scripts).
fn plain_transport(turns: Vec<WireTurn>) -> Arc<ScriptedProtocolTransport> {
    Arc::new(
        ScriptedProtocolTransport::new(
            model_id("plan-model"),
            Arc::new(OpenAiStyleProtocolAdapter),
            turns,
        )
        .with_repeat_last(),
    )
}

/// A scripted transport with an exact, finite script: exhausting it is an
/// honest availability refusal, which is how a run reaches a failed terminal.
fn finite_transport(turns: Vec<WireTurn>) -> Arc<ScriptedProtocolTransport> {
    Arc::new(ScriptedProtocolTransport::new(
        model_id("plan-model"),
        Arc::new(OpenAiStyleProtocolAdapter),
        turns,
    ))
}

fn log() -> af_composition::ObservationProvenanceLog {
    Arc::new(std::sync::Mutex::new(Vec::new()))
}

#[allow(clippy::too_many_arguments)]
fn proof_row(
    run: &str,
    component: &str,
    node: &str,
    action_envelope: &str,
    observation_payload: &str,
    tool_attempt: u32,
) -> ObservationProvenance {
    ObservationProvenance {
        run_id: run.to_owned(),
        model_component: component.to_owned(),
        model_occurrence: format!("{node}-occurrence"),
        model_attempt: 1,
        model_node_id: node.to_owned(),
        action_digest: af_composition::adapter::adapter_digest(&json!(action_envelope)),
        tool_occurrence: format!("{node}-tool-{tool_attempt}"),
        tool_node_id: format!("{node}-tool"),
        tool_attempt,
        observation_digest: af_composition::adapter::adapter_digest(&json!(observation_payload)),
    }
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

fn standalone_adapter(
    registry: &AdapterRegistry,
    transport: &Arc<ScriptedProtocolTransport>,
    evidence: &af_composition::ObservationProvenanceLog,
) -> af_composition::ProviderTransportModelAdapter {
    let mut transports = af_composition::ProviderExecutionRegistry::new();
    transports
        .register(Arc::clone(transport) as Arc<dyn af_composition::ProviderTransport>)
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
    .with_observation_evidence(Arc::clone(evidence))
}

// ---------------------------------------------------------------------------
// Agent-level fixture: one runtime, one provider adapter, real runs
// ---------------------------------------------------------------------------

/// Drives a run one turn at a time (each turn commits one fact; the first
/// turns are preparation) until the runtime's total live provider
/// conversations reach `target_total`. Bounded and deterministic: no sleeps,
/// no worker threads; a premature terminal or an exhausted guard fails the
/// test instead of spinning.
fn drive_until_conversations(
    runtime: &mut AgentRuntime,
    session: &str,
    task: &str,
    target_total: usize,
) {
    for _ in 0..8 {
        let progress = runtime.advance_task(session, task, 1).expect("advance");
        assert!(
            progress.terminal.is_none(),
            "the run reached terminal before its model conversation: {progress:?}"
        );
        if runtime.registry().live_resource_scopes() >= target_total {
            return;
        }
    }
    panic!("the run never committed a live model conversation within 8 turns");
}

fn runtime_with_bound_adapter(transport: &Arc<ScriptedProtocolTransport>) -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        tool_registry(),
    );
    runtime
        .register_provider_transport(
            Arc::clone(transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("transport registration");
    let definition_doc = search_tool(runtime.registry());
    runtime
        .register_tool_definition(definition_doc)
        .expect("tool define");
    let config = provider_config(runtime.registry(), &["search"]);
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan-model",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            config,
        )
        .expect("provider model binding");
    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
        .expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let bindings = document
        .components
        .iter()
        .filter_map(
            |(name, component)| match (name.as_str(), component.role.as_str()) {
                ("h-model", "agent") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "provider-plan-model".to_owned(),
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
    let agent = AgentDefinition::new(
        "researcher",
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
        .instantiate("researcher", "1.0.0", "primary")
        .expect("instance");
    runtime
        .instantiate("researcher", "1.0.0", "secondary")
        .expect("second instance");
    runtime
}

// ---------------------------------------------------------------------------
// 1. close_session releases a mid-flight run's conversation
// ---------------------------------------------------------------------------

#[test]
fn close_session_releases_a_midflight_provider_run_conversation() {
    // A finite script: round one acts, round two would answer. The run stays
    // mid-flight after one turn with a live provider conversation.
    let transport = finite_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("the tides answer"),
    ]);
    let mut runtime = runtime_with_bound_adapter(&transport);
    let instance = runtime.instance_ids().next().expect("instance").to_owned();
    let session = runtime
        .open_session(&instance, "close-conv")
        .expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("close-run"))
        .expect("submit");
    drive_until_conversations(&mut runtime, &session, &task, 1);
    let progress = runtime.advance_task(&session, &task, 1).expect("one turn");
    assert_eq!(progress.status, "running", "the run is mid-flight");
    assert_eq!(
        runtime.registry().live_resource_scopes(),
        1,
        "the mid-flight run holds exactly one live conversation"
    );
    runtime.close_session(&session).expect("close");
    assert_eq!(
        runtime.registry().live_resource_scopes(),
        0,
        "the session close released the cancelled run's conversation"
    );
    // Multiple closes are idempotent: nothing is left to release, no error.
    runtime.close_session(&session).expect("second close");
    assert_eq!(runtime.registry().live_resource_scopes(), 0);
}

// ---------------------------------------------------------------------------
// 2. runtime shutdown releases every running run's conversation
// ---------------------------------------------------------------------------

#[test]
fn runtime_shutdown_releases_conversations_of_every_running_run() {
    // Two independent runs of the same adapter, both mid-flight.
    let transport = finite_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_tool_use("call-2", "search", "query=tides"),
    ]);
    let mut runtime = runtime_with_bound_adapter(&transport);
    let instances: Vec<String> = runtime.instance_ids().map(str::to_owned).collect();
    assert!(instances.len() >= 2, "two instances exist");
    let session_a = runtime
        .open_session(&instances[0], "shutdown-a")
        .expect("session a");
    let session_b = runtime
        .open_session(&instances[1], "shutdown-b")
        .expect("session b");
    let task_a = runtime
        .submit_task(&session_a, "research tides", Some("shutdown-run-a"))
        .expect("submit a");
    let task_b = runtime
        .submit_task(&session_b, "research tides", Some("shutdown-run-b"))
        .expect("submit b");
    drive_until_conversations(&mut runtime, &session_a, &task_a, 1);
    drive_until_conversations(&mut runtime, &session_b, &task_b, 2);
    assert_eq!(
        runtime.registry().live_resource_scopes(),
        2,
        "two mid-flight runs of one adapter hold two conversations"
    );
    runtime.shutdown();
    assert_eq!(
        runtime.registry().live_resource_scopes(),
        0,
        "the runtime shutdown released every cancelled run's conversation"
    );
    // A second shutdown is an idempotent early return.
    runtime.shutdown();
    assert_eq!(runtime.registry().live_resource_scopes(), 0);
}

// ---------------------------------------------------------------------------
// 3. success and cancel terminals release exactly their own run's state
// ---------------------------------------------------------------------------

#[test]
fn success_and_cancel_terminals_release_exactly_their_own_conversations() {
    // Two turns exactly: run A consumes the tool-call turn (mid-flight), run
    // B consumes the stop turn and succeeds in a single model round.
    let transport = finite_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("the tides answer"),
    ]);
    let mut runtime = runtime_with_bound_adapter(&transport);
    let instances: Vec<String> = runtime.instance_ids().map(str::to_owned).collect();
    let session_a = runtime
        .open_session(&instances[0], "mixed-a")
        .expect("session a");
    let session_b = runtime
        .open_session(&instances[1], "mixed-b")
        .expect("session b");
    let task_a = runtime
        .submit_task(&session_a, "research tides", Some("mixed-run-a"))
        .expect("submit a");
    let task_b = runtime
        .submit_task(&session_b, "research tides", Some("mixed-run-b"))
        .expect("submit b");
    // Run A goes mid-flight (conversation one).
    drive_until_conversations(&mut runtime, &session_a, &task_a, 1);
    // Run B drives to a successful terminal (its own conversation is
    // released by that terminal).
    let done = runtime
        .run_task_to_terminal(&session_b, &task_b, 8)
        .expect("run b");
    assert_eq!(done.terminal.as_deref(), Some("succeeded"));
    assert_eq!(
        runtime.registry().live_resource_scopes(),
        1,
        "the successful terminal released run B's conversation; \
         run A's mid-flight conversation is untouched"
    );
    // Cancelling run A releases exactly its own conversation.
    let cancelled = runtime.cancel_task(&session_a, &task_a).expect("cancel a");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));
    assert_eq!(
        runtime.registry().live_resource_scopes(),
        0,
        "the cancelled run released its conversation"
    );
    // A repeated release over the same scope is idempotent.
    runtime.registry().release_run_resources("mixed-run-a");
    assert_eq!(runtime.registry().live_resource_scopes(), 0);
}

// ---------------------------------------------------------------------------
// 4. a failed terminal releases the run's conversation
// ---------------------------------------------------------------------------

#[test]
fn a_failed_terminal_releases_the_runs_conversation() {
    // The script is exhausted after the first action: the observation round
    // hits an honest availability refusal and the run fails terminal.
    let transport = finite_transport(vec![turn_tool_use("call-1", "search", "query=tides")]);
    let mut runtime = runtime_with_bound_adapter(&transport);
    let instance = runtime.instance_ids().next().expect("instance").to_owned();
    let session = runtime
        .open_session(&instance, "fail-conv")
        .expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("fail-run"))
        .expect("submit");
    drive_until_conversations(&mut runtime, &session, &task, 1);
    assert_eq!(runtime.registry().live_resource_scopes(), 1);
    let done = runtime
        .run_task_to_terminal(&session, &task, 8)
        .expect("run to terminal");
    assert_eq!(
        done.terminal.as_deref(),
        Some("failed"),
        "the exhausted transport fails the run: {done:?}"
    );
    assert_eq!(
        runtime.registry().live_resource_scopes(),
        0,
        "the failed terminal released the run's conversation"
    );
}

// ---------------------------------------------------------------------------
// 5. capacity-256 recycling releases exactly the released scopes
// ---------------------------------------------------------------------------

#[test]
fn capacity_256_terminal_release_recycles_exactly_the_released_scopes() {
    let transport = plain_transport(vec![turn_stop("done")]);
    let registry = tool_registry();
    let evidence = log();
    let adapter = standalone_adapter(&registry, &transport, &evidence);
    // Fill the adapter to its conversation capacity: one stop round per
    // distinct run scope, each committed as a live conversation.
    for index in 0..af_composition::ProviderTransportModelAdapter::MAX_CONVERSATIONS {
        let response = adapter.invoke(&scoped_request(
            &format!("run-{index}"),
            "model-a",
            "node-a",
            "task",
            "",
        ));
        assert!(
            !matches!(response, ModelResponse::Fault(_)),
            "scope {index} must bind: {response:?}"
        );
    }
    assert_eq!(
        adapter.live_conversations(),
        af_composition::ProviderTransportModelAdapter::MAX_CONVERSATIONS,
    );
    // Capacity is full: the next distinct scope is refused.
    let refused = adapter.invoke(&scoped_request(
        "run-overflow",
        "model-a",
        "node-a",
        "task",
        "",
    ));
    assert_eq!(
        refused,
        ModelResponse::Fault(AdapterFault::Capability),
        "the 257th scope is refused without evicting a live chain"
    );
    // Terminal release of exactly two scopes frees exactly two slots.
    adapter.release_run("run-0");
    adapter.release_run("run-1");
    assert_eq!(adapter.live_conversations(), 254);
    adapter.invoke(&scoped_request(
        "run-new-1",
        "model-a",
        "node-a",
        "task",
        "",
    ));
    adapter.invoke(&scoped_request(
        "run-new-2",
        "model-a",
        "node-a",
        "task",
        "",
    ));
    assert_eq!(adapter.live_conversations(), 256);
    let refused_again = adapter.invoke(&scoped_request(
        "run-new-3",
        "model-a",
        "node-a",
        "task",
        "",
    ));
    assert_eq!(
        refused_again,
        ModelResponse::Fault(AdapterFault::Capability),
        "exactly the released slots were recycled, nothing more"
    );
    // A non-released scope is still alive: run-5 binds a second round.
    let second_round = adapter.invoke(&scoped_request("run-5", "model-a", "node-a", "task", ""));
    assert!(
        !matches!(second_round, ModelResponse::Fault(AdapterFault::Capability)),
        "an unreleased scope stays bound: {second_round:?}"
    );
    // Double release is idempotent and frees nothing extra.
    adapter.release_run("run-0");
    assert_eq!(adapter.live_conversations(), 256);
}

// ---------------------------------------------------------------------------
// 6. exact provenance: two identical chains never alias completions
// ---------------------------------------------------------------------------

#[test]
fn two_identical_chains_bind_distinct_completions_and_reject_the_stale_alias() {
    let evidence = log();
    // Six exact turns: chain one (act, answer), chain two (act, answer),
    // chain three (act, answer) — all three chains emit the exact same
    // action envelope and observe the exact same observation text.
    let transport = finite_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("chain-1 done"),
        turn_tool_use("call-2", "search", "query=tides"),
        turn_stop("chain-2 done"),
        turn_tool_use("call-3", "search", "query=tides"),
        turn_stop("chain-3 done"),
    ]);
    let registry = tool_registry();
    let adapter = standalone_adapter(&registry, &transport, &evidence);
    let observation = "tide-table:query=tides";

    // Chain one: the model acts; the tool completes; the proven completion
    // is consumed by the observation round.
    let chain1_act = adapter.invoke(&scoped_request("run-x", "model-a", "node-a", "task", ""));
    let ModelResponse::Action(action1) = chain1_act else {
        panic!("chain one must act: {chain1_act:?}");
    };
    let envelope = action1.to_envelope();
    evidence.lock().expect("evidence").push(proof_row(
        "run-x",
        "model-a",
        "node-a",
        &envelope,
        observation,
        1,
    ));
    let chain1_done = adapter.invoke(&scoped_request(
        "run-x",
        "model-a",
        "node-a",
        "task",
        &format!("obs={observation}"),
    ));
    let ModelResponse::Action(af_composition::ModelAction::Final { .. }) = chain1_done else {
        panic!("chain one must finalize on its own completion: {chain1_done:?}");
    };

    // Chain two: the same component starts a fresh chain and emits the EXACT
    // same action envelope. Its own tool attempt has NOT completed — no new
    // provenance row exists. The stale completion of chain one must NOT be
    // revived as "unconsumed" by the fresh chain: identical digests alone
    // never select a fact.
    let chain2_act = adapter.invoke(&scoped_request("run-x", "model-a", "node-a", "task", ""));
    let ModelResponse::Action(action2) = chain2_act else {
        panic!("chain two must act: {chain2_act:?}");
    };
    let envelope2 = action2.to_envelope();
    assert_eq!(
        envelope2, envelope,
        "the counterexample premise: two chains emit the identical action envelope"
    );
    let stale_alias = adapter.invoke(&scoped_request(
        "run-x",
        "model-a",
        "node-a",
        "task",
        &format!("obs={observation}"),
    ));
    assert_eq!(
        stale_alias,
        ModelResponse::Fault(AdapterFault::IllegalResponse),
        "a chain whose own tool attempt never completed cannot consume \
         an earlier chain's stale completion merely because every digest \
         matches and the row looks unconsumed"
    );

    // The chain's own completion arrives (a genuinely completed second tool
    // attempt): the retry consumes exactly that row, not the stale one.
    evidence.lock().expect("evidence").push(proof_row(
        "run-x",
        "model-a",
        "node-a",
        &envelope,
        observation,
        2,
    ));
    let chain2_done = adapter.invoke(&scoped_request(
        "run-x",
        "model-a",
        "node-a",
        "task",
        &format!("obs={observation}"),
    ));
    let ModelResponse::Action(af_composition::ModelAction::Final { .. }) = chain2_done else {
        panic!("chain two must finalize on its own completion: {chain2_done:?}");
    };

    // Chain three repeats the identical shape: rows one and two are both
    // consumed, so only the third completion can join.
    let chain3_act = adapter.invoke(&scoped_request("run-x", "model-a", "node-a", "task", ""));
    let ModelResponse::Action(_) = chain3_act else {
        panic!("chain three must act: {chain3_act:?}");
    };
    evidence.lock().expect("evidence").push(proof_row(
        "run-x",
        "model-a",
        "node-a",
        &envelope,
        observation,
        3,
    ));
    let chain3_done = adapter.invoke(&scoped_request(
        "run-x",
        "model-a",
        "node-a",
        "task",
        &format!("obs={observation}"),
    ));
    let ModelResponse::Action(af_composition::ModelAction::Final { .. }) = chain3_done else {
        panic!("chain three must finalize on its own completion: {chain3_done:?}");
    };

    // Re-delivering the same observation once more has nothing open to
    // answer and no unconsumed row: refused, never double-consumed.
    let replay = adapter.invoke(&scoped_request(
        "run-x",
        "model-a",
        "node-a",
        "task",
        &format!("obs={observation}"),
    ));
    assert_eq!(
        replay,
        ModelResponse::Fault(AdapterFault::IllegalResponse),
        "a consumed completion is never consumed twice"
    );
    // All three completions were served by the finite script, exactly once.
    assert_eq!(
        transport.exchanges().len(),
        6,
        "{:?}",
        transport.exchanges()
    );
}
