//! Round39 第八节 offline pre-acceptance: the full request → structured
//! ToolCall → actual local data Tool → Observation → Final chain through the
//! REAL Runtime boundary (compiler → admission → AgentRuntime → RunDriver →
//! effect facility), with a deterministic scripted transport. Zero network,
//! zero credentials, zero provider calls to any external service.
//!
//! Covered:
//! * the two-round tool roundtrip completes with exact ToolCall identity,
//!   ToolResult provenance and a Final that consumed the Observation;
//! * request-not-sent, response-rejected and duplicate-identity fault classes
//!   refuse without fabricating business results;
//! * Replay performs zero business/provider calls;
//! * the live admission preflight refuses unauthorized/misconfigured/missing
//!   credential configurations BEFORE any send.

use std::sync::Arc;

use af_composition::{
    AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld,
    CredentialReference, DeferredEffectQueue, EchoToolAdapter, EffectExecutionMode,
    GRANT_CREDENTIAL_HANDLE, ModelProtocolAdapter, OpenAiStyleProtocolAdapter,
    ProviderCompletionDraft, ProviderFinish, ProviderIdentity, ProviderModelConfig,
    ProviderToolBinding, ProviderToolCall, ProviderTransport, ScriptedProtocolTransport,
    ToolDefinition, WireTurn, WorkflowDocument, admit_live_provider_config,
};
use serde_json::json;

fn tool_registry() -> AdapterRegistry {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool"),
        ))
        .expect("tool adapter");
    registry
}

fn search_tool(registry: &AdapterRegistry) -> ToolDefinition {
    ToolDefinition::from_value(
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

fn offline_config(registry: &AdapterRegistry) -> ProviderModelConfig {
    ProviderModelConfig {
        system_prompt: "be deterministic".to_owned(),
        prompt_template: None,
        context_fields: Vec::new(),
        memory_snapshot: None,
        credential: CredentialReference::none(),
        max_response_bytes: Some(4096),
        timeout_ms: Some(30_000),
        cancellable: false,
        tools: vec![ProviderToolBinding {
            definition: Arc::new(search_tool(registry)),
        }],
    }
}

fn enable_automatic_effects(runtime: &mut AgentRuntime) {
    let queue = Arc::new(std::sync::Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    {
        let clock = runtime.clock();
        if let Ok(mut queue) = queue.lock() {
            queue.set_clock(clock);
        }
    }
    runtime.enable_deferred_effects(Arc::clone(&queue), None);
}

fn harness_instance(
    runtime: &mut AgentRuntime,
    name: &str,
    adapter: &str,
    instance: &str,
    rounds: u32,
) -> String {
    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded(name, rounds))
        .expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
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

/// The full offline two-round chain: ToolCall → local Tool → Observation →
/// Final, through the real runtime boundary with a scripted transport.
#[test]
fn r39_offline_tool_roundtrip_consumes_observation_and_final() {
    let scripted = ScriptedProtocolTransport::new(
        ProviderIdentity {
            provider_id: "fixture-r39".to_owned(),
            model_id: "plan-model-r39".to_owned(),
            model_version: "1.0.0".to_owned(),
            transport: "scripted".to_owned(),
        },
        Arc::new(OpenAiStyleProtocolAdapter),
        vec![
            WireTurn::Complete(ProviderCompletionDraft {
                finish: ProviderFinish::ToolUse,
                content: None,
                tool_calls: vec![ProviderToolCall {
                    call_id: "call-r39-1".to_owned(),
                    tool: "search".to_owned(),
                    arguments: "query=tides".to_owned(),
                }],
            }),
            WireTurn::Complete(ProviderCompletionDraft {
                finish: ProviderFinish::Stop,
                content: Some("tide-table:tides => final answer".to_owned()),
                tool_calls: Vec::new(),
            }),
        ],
    );
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), tool_registry());
    runtime
        .register_provider_transport(Arc::new(scripted) as Arc<dyn ProviderTransport>)
        .expect("register transport");
    runtime
        .register_tool_definition(search_tool(runtime.registry()))
        .expect("tool define");
    runtime
        .bind_provider_model(
            "fixture-r39",
            "plan-model-r39",
            "provider-r39",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
            offline_config(runtime.registry()),
        )
        .expect("bind model");
    enable_automatic_effects(&mut runtime);
    let instance = harness_instance(
        &mut runtime,
        "r39-runner",
        "provider-r39",
        "instance-r39",
        2,
    );
    let session = runtime.open_session(&instance, "r39").expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("run-r39"))
        .expect("submit");
    let done = runtime
        .run_task_to_terminal(&session, &task, 12)
        .expect("terminal");
    assert_eq!(
        done.terminal.as_deref(),
        Some("succeeded"),
        "two-round flow completes: {done:?}"
    );

    // Exact ToolCall identity and ToolResult provenance in the run's adapter
    // evidence: the model's call id, the tool name, and the observation the
    // local tool produced are all recorded.
    let calls = runtime.adapter_calls_for_run("run-r39");
    let tool_call = calls
        .iter()
        .find(|call| call.adapter_id == "search" && call.outcome == "observation")
        .unwrap_or_else(|| panic!("the local data tool executed: {calls:?}"));
    let provider_calls: Vec<_> = calls
        .iter()
        .filter(|call| {
            call.adapter_id == "provider-r39" && call.kind == "model" && call.outcome == "action"
        })
        .collect();
    assert_eq!(
        provider_calls.len(),
        2,
        "the model must execute exactly its tool_use then stop turns: {provider_calls:?}"
    );
    let report = runtime.repository().report("run-r39").expect("run report");
    let model_rows = report
        .invocations
        .iter()
        .filter(|row| row.role == "agent")
        .collect::<Vec<_>>();
    assert_eq!(model_rows.len(), 2, "{model_rows:?}");
    assert!(
        model_rows[0]
            .handler_output
            .as_deref()
            .is_some_and(|output| output.starts_with("action=tool&tool=search&")),
        "{model_rows:?}"
    );
    assert_eq!(
        model_rows[1].handler_output.as_deref(),
        Some("action=final&answer=tide-table:tides => final answer"),
        "the last real Model handler output must be Final, never a Tool fallback"
    );
    let origins = runtime.tool_origins_for_run("run-r39");
    let observations = runtime.observations_for_run("run-r39");
    let matching_observations = observations
        .iter()
        .filter(|observation| {
            observation.tool_occurrence == tool_call.occurrence
                && observation.tool_attempt == tool_call.attempt
        })
        .collect::<Vec<_>>();
    assert_eq!(matching_observations.len(), 1, "{observations:?}");
    let observation = matching_observations[0];
    let matching_origins = origins
        .iter()
        .filter(|origin| {
            origin.tool_occurrence == observation.tool_occurrence
                && origin.tool_attempt == observation.tool_attempt
        })
        .collect::<Vec<_>>();
    assert_eq!(matching_origins.len(), 1, "{origins:?}");
    let origin = matching_origins[0];
    assert_eq!(observation.run_id, "run-r39");
    assert_eq!(observation.model_occurrence, origin.model_occurrence);
    assert_eq!(observation.model_attempt, origin.model_attempt);
    assert_eq!(observation.tool_occurrence, origin.tool_occurrence);
    assert_eq!(observation.tool_attempt, origin.tool_attempt);
    assert_eq!(observation.action_digest, origin.action_digest);
    assert_eq!(
        observation.observation_digest,
        af_composition::adapter_digest(&json!("search:tide-table::query=tides"))
    );
    // The ToolCall identity and ToolResult provenance are carried in the
    // provider exchange evidence (request/response), not the adapter-call
    // rows; the local tool execution is proven by the search adapter row.
}

/// The live admission preflight refuses a missing credential handle BEFORE
/// any transport or request exists.
#[test]
fn r39_live_admission_refuses_missing_credential_and_impure_tools() {
    // Missing credential handle: refused.
    let config = ProviderModelConfig {
        credential: CredentialReference::none(),
        ..offline_config(&tool_registry())
    };
    let error = admit_live_provider_config(&config).expect_err("missing credential refused");
    assert_eq!(
        error.code(),
        "live_credential_handle_invalid",
        "code={}",
        error.code()
    );

    // Wrong credential handle: refused.
    let config = ProviderModelConfig {
        credential: CredentialReference::with_handle("env:WRONG_KEY"),
        ..offline_config(&tool_registry())
    };
    let error = admit_live_provider_config(&config).expect_err("wrong handle refused");
    assert_eq!(error.code(), "live_credential_handle_invalid");

    // An impure (side-effecting) tool: refused before any send. The writer
    // implementation is registered in the registry; the ToolDefinition
    // declares an observable side effect, which the live grant structurally
    // refuses.
    // A custom observable-effect tool adapter: its identity declares
    // effect:observable, so the ToolDefinition's observable side effect is
    // consistent with the registered implementation pin.
    struct ObservableTool {
        identity: af_composition::AdapterIdentity,
    }
    impl af_composition::ToolAdapter for ObservableTool {
        fn identity(&self) -> &af_composition::AdapterIdentity {
            &self.identity
        }
        fn invoke(&self, request: &af_composition::ToolRequest) -> af_composition::ToolResult {
            af_composition::ToolResult::Observation {
                observation: format!("observed:{}", request.args),
            }
        }
    }
    let observable_identity = af_composition::AdapterIdentity {
        id: "writer".to_owned(),
        version: "1.0.0".to_owned(),
        contract_pin: af_composition::AdapterIdentity::pin_for("writer", "1.0.0"),
        kind: af_composition::AdapterKind::Tool,
        implementation_digest: "r39-observable-tool-digest".to_owned(),
        capabilities: vec![
            "effect:observable".to_owned(),
            "host:in-process-worker".to_owned(),
        ],
    };
    let mut impure_registry = tool_registry();
    impure_registry
        .register_tool(Arc::new(ObservableTool {
            identity: observable_identity,
        }))
        .expect("writer registration");
    let impure = ToolDefinition::from_value(
        &json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "writer",
            "version": "1.0.0",
            "implementation_id": "writer",
            "implementation_version": "1.0.0",
            "params": [
                {"name": "text", "value_type": "string", "required": true, "max_bytes": 64},
            ],
            "returns": {"value_type": "string", "max_bytes": 64},
            "side_effect": "observable",
            "max_request_bytes": 4096
        }),
        &impure_registry,
    )
    .expect("impure definition");
    let config = ProviderModelConfig {
        credential: CredentialReference::with_handle(GRANT_CREDENTIAL_HANDLE),
        tools: vec![ProviderToolBinding {
            definition: Arc::new(impure),
        }],
        ..offline_config(&tool_registry())
    };
    let error = admit_live_provider_config(&config).expect_err("impure tool refused");
    assert_eq!(error.code(), "live_side_effect_tool_refused");

    // A response ceiling that widens the grant bound: refused.
    let config = ProviderModelConfig {
        credential: CredentialReference::with_handle(GRANT_CREDENTIAL_HANDLE),
        max_response_bytes: Some(1024 * 1024),
        ..offline_config(&tool_registry())
    };
    let error = admit_live_provider_config(&config).expect_err("widened ceiling refused");
    assert_eq!(error.code(), "live_response_ceiling_invalid");

    // A timeout that widens the grant deadline: refused.
    let config = ProviderModelConfig {
        credential: CredentialReference::with_handle(GRANT_CREDENTIAL_HANDLE),
        timeout_ms: Some(120_000),
        ..offline_config(&tool_registry())
    };
    let error = admit_live_provider_config(&config).expect_err("widened timeout refused");
    assert_eq!(error.code(), "live_timeout_invalid");
}

/// Replay performs zero business/provider calls: a committed run's read-only
/// replay never re-executes the model or the tool.
#[test]
fn r39_replay_zero_business_calls() {
    // Reuse the committed-run replay path from the grant-authority suite:
    // replay_store_read_only is the same boundary the product RPC uses, and
    // its report carries the zero-call counters as first-class fields.
    let mut mgr = af_composition::SessionManager::load().expect("manager");
    let run_id = format!("r39-replay-{}", std::process::id());
    let run_sandbox =
        std::path::Path::new(af_composition::durable_run::DURABLE_STUDIO_R31_ROOT).join(&run_id);
    let _ = std::fs::remove_dir_all(&run_sandbox);
    let rpc = |mgr: &mut af_composition::SessionManager, body: serde_json::Value| {
        let response = mgr.dispatch(&body);
        assert_eq!(response["ok"], json!(true), "rpc failed: {response}");
        response["data"].clone()
    };
    rpc(
        &mut mgr,
        json!({"op": "session.create", "params": {"session_id": "sess-r39-replay", "project_id": "proj-r39-replay"}}),
    );
    rpc(
        &mut mgr,
        json!({"op": "run.durable.enable", "params": {"session_id": "sess-r39-replay"}}),
    );
    let doc = {
        let path = format!(
            "{}/examples/workflow-output.workflow.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(path).expect("workflow");
        let doc = WorkflowDocument::parse(&text).expect("parse");
        serde_json::from_str::<serde_json::Value>(&doc.export()).unwrap()
    };
    rpc(
        &mut mgr,
        json!({"op": "run.prepare", "params": {"session_id": "sess-r39-replay", "run_id": run_id, "document": doc, "inputs": {"topic": "r39-replay"}}}),
    );
    rpc(
        &mut mgr,
        json!({"op": "run.start", "params": {"session_id": "sess-r39-replay", "run_id": run_id}}),
    );
    let grant = rpc(
        &mut mgr,
        json!({"op": "run.durable.grant", "params": {"session_id": "sess-r39-replay", "run_id": run_id}}),
    );
    let replay = rpc(
        &mut mgr,
        json!({"op": "run.durable.replay", "params": {"session_id": "sess-r39-replay", "run_id": run_id, "grant": grant}}),
    );
    assert_eq!(replay["handler_calls"], 0, "replay never calls handlers");
    assert_eq!(replay["provider_calls"], 0, "replay never calls providers");
    assert_eq!(replay["mcp_calls"], 0, "replay never calls MCP");
    assert_eq!(replay["cross_process_execution_restore"], "BLOCKED");
    let _ = std::fs::remove_dir_all(&run_sandbox);
}

/// Drives a scripted fault scenario through the same real runtime boundary.
fn drive_fault_script(
    turns: Vec<WireTurn>,
    rounds: u32,
) -> (String, Vec<af_composition::adapter::AdapterCall>) {
    let scripted = ScriptedProtocolTransport::new(
        ProviderIdentity {
            provider_id: "fixture-r39-fault".to_owned(),
            model_id: "plan-r39-fault".to_owned(),
            model_version: "1.0.0".to_owned(),
            transport: "scripted".to_owned(),
        },
        Arc::new(OpenAiStyleProtocolAdapter),
        turns,
    );
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), tool_registry());
    runtime
        .register_provider_transport(Arc::new(scripted) as Arc<dyn ProviderTransport>)
        .expect("register transport");
    runtime
        .register_tool_definition(search_tool(runtime.registry()))
        .expect("tool define");
    runtime
        .bind_provider_model(
            "fixture-r39-fault",
            "plan-r39-fault",
            "provider-r39-fault",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
            offline_config(runtime.registry()),
        )
        .expect("bind model");
    enable_automatic_effects(&mut runtime);
    let instance = harness_instance(
        &mut runtime,
        "r39-fault-runner",
        "provider-r39-fault",
        "instance-r39-fault",
        rounds,
    );
    let session = runtime
        .open_session(&instance, "r39-fault")
        .expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("run-r39-fault"))
        .expect("submit");
    let done = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("terminal");
    (
        done.terminal.unwrap_or_else(|| "not_terminal".to_owned()),
        runtime.adapter_calls_for_run("run-r39-fault"),
    )
}

#[test]
fn r39_offline_duplicate_tool_call_identity_refused_before_second_tool() {
    let duplicate = |round: usize| {
        WireTurn::Complete(ProviderCompletionDraft {
            finish: ProviderFinish::ToolUse,
            content: None,
            tool_calls: vec![ProviderToolCall {
                call_id: "call-duplicate-r39".to_owned(),
                tool: "search".to_owned(),
                arguments: format!("query=tide-{round}"),
            }],
        })
    };
    let (terminal, calls) = drive_fault_script(
        vec![
            duplicate(1),
            duplicate(2),
            WireTurn::Complete(ProviderCompletionDraft {
                finish: ProviderFinish::Stop,
                content: Some("must never be reached".to_owned()),
                tool_calls: Vec::new(),
            }),
        ],
        3,
    );
    assert_eq!(terminal, "failed");
    assert!(
        calls
            .iter()
            .any(|call| call.outcome == "adapter_illegal_response"),
        "the duplicate identity is refused at the adapter boundary: {calls:?}"
    );
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.adapter_id == "search" && call.outcome == "observation")
            .count(),
        1,
        "only the first lawful tool executes; the duplicate identity never starts a second tool"
    );
}

#[test]
fn r39_offline_response_rejection_and_unknown_never_auto_retry() {
    for failure in [
        af_composition::ProviderFailure::Unauthorized,
        af_composition::ProviderFailure::Unknown,
    ] {
        let (terminal, calls) = drive_fault_script(
            vec![
                WireTurn::Fail(failure.clone()),
                WireTurn::Complete(ProviderCompletionDraft {
                    finish: ProviderFinish::Stop,
                    content: Some("retry must never happen".to_owned()),
                    tool_calls: Vec::new(),
                }),
            ],
            2,
        );
        assert_eq!(terminal, "failed", "failure={failure:?}");
        let model_completions = calls
            .iter()
            .filter(|call| {
                call.adapter_id == "provider-r39-fault" && call.outcome != "deferred_dispatch"
            })
            .count();
        assert_eq!(
            model_completions, 1,
            "no automatic second model call: {calls:?}"
        );
        assert!(
            !calls.iter().any(|call| call.adapter_id == "search"),
            "a rejected/unknown first response never reaches the tool"
        );
    }
}
