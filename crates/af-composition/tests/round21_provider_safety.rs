//! Round21 provider request/response safety: every provider response is
//! re-validated from its actual payload before it may become a completion.
//! Provider-declared sizes and legality markers are never trusted; unknown
//! finishes, duplicated call ids, undeclared tools, unexpressible multi-tool
//! responses, oversized payloads and identity mismatches are explicitly
//! refused. A call that really happened stays billable even when its result
//! is refused. Transport failures, protocol failures, parameter rejections
//! and refused results map onto distinct, existing fault classes. Offline
//! fixtures only. New dedicated target: it may run as a whole; no legacy
//! target is included.

use std::sync::Arc;

use af_composition::{
    AdapterCall, AdapterFault, AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime,
    CredentialReference, EchoToolAdapter, ModelAdapter, ModelRequest, OpenAiStyleProtocolAdapter,
    ProviderCapabilities, ProviderCompletionDraft, ProviderFailure, ProviderFinish,
    ProviderIdentity, ProviderMessage, ProviderModelConfig, ProviderRequest, ProviderRequestParams,
    ProviderResponse, ProviderToolBinding, ProviderToolCall, ProviderTransport,
    ScriptedProtocolTransport, ToolDefinition, WireTurn, WorkflowDocument,
};
use serde_json::json;

fn identity() -> ProviderIdentity {
    ProviderIdentity {
        provider_id: "fixture-provider".to_owned(),
        model_id: "plan-model".to_owned(),
        model_version: "1.0.0".to_owned(),
        transport: "scripted".to_owned(),
    }
}

fn tool_definition(registry: &AdapterRegistry) -> ToolDefinition {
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

fn tool_call(call_id: &str, tool: &str, arguments: &str) -> ProviderToolCall {
    ProviderToolCall {
        call_id: call_id.to_owned(),
        tool: tool.to_owned(),
        arguments: arguments.to_owned(),
    }
}

fn tool_use_turns(first: ProviderToolCall) -> Vec<WireTurn> {
    vec![
        WireTurn::Complete(ProviderCompletionDraft {
            finish: ProviderFinish::ToolUse,
            content: None,
            tool_calls: vec![first],
        }),
        WireTurn::Complete(ProviderCompletionDraft {
            finish: ProviderFinish::Stop,
            content: Some("done".to_owned()),
            tool_calls: Vec::new(),
        }),
    ]
}

/// A runtime whose model component is bound to a provider adapter over the
/// given scripted turns, with the echo tool as the admitted business tool.
fn runtime_with_turns(
    turns: Vec<WireTurn>,
    config_tuning: impl FnOnce(&mut ProviderModelConfig),
) -> (AgentRuntime, String, String, Arc<ScriptedProtocolTransport>) {
    let mut registry = AdapterRegistry::new();
    let echo = EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool");
    registry.register_tool(Arc::new(echo)).expect("tool");
    let transport = Arc::new(
        ScriptedProtocolTransport::new(identity(), Arc::new(OpenAiStyleProtocolAdapter), turns)
            .with_repeat_last(),
    );
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(Arc::clone(&transport) as Arc<dyn ProviderTransport>)
        .expect("register");
    let definition = tool_definition(runtime.registry());
    runtime
        .register_tool_definition(definition.clone())
        .expect("define");
    let mut config = ProviderModelConfig {
        system_prompt: "be deterministic".to_owned(),
        prompt_template: None,
        context_fields: Vec::new(),
        memory_snapshot: None,
        credential: CredentialReference::none(),
        max_response_bytes: None,
        timeout_ms: None,
        cancellable: false,
        tools: vec![ProviderToolBinding {
            definition: Arc::new(definition),
        }],
    };
    config_tuning(&mut config);
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan-model",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            config,
        )
        .expect("bind");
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
    let instance = runtime
        .instantiate("researcher", "1.0.0", "primary")
        .expect("instance");
    let session = runtime.open_session(&instance, "conv-1").expect("session");
    (runtime, instance, session, transport)
}

fn run_one(
    turns: Vec<WireTurn>,
    tuning: impl FnOnce(&mut ProviderModelConfig),
) -> (
    AgentRuntime,
    String,
    Option<String>,
    Arc<ScriptedProtocolTransport>,
) {
    let (mut runtime, _instance, session, transport) = runtime_with_turns(turns, tuning);
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    (
        runtime,
        session,
        progress.terminal.map(String::from),
        transport,
    )
}

fn model_rows(runtime: &AgentRuntime) -> Vec<AdapterCall> {
    runtime
        .adapter_calls()
        .iter()
        .filter(|call| call.adapter_id == "provider-plan-model")
        .cloned()
        .collect()
}

#[test]
fn an_undeclared_tool_call_is_refused_and_never_executes() {
    let (runtime, _session, terminal, transport) = run_one(
        tool_use_turns(tool_call("call-1", "other-tool", "query=tides")),
        |_| {},
    );
    assert_eq!(terminal.as_deref(), Some("failed"));
    // The model call happened and was billed...
    let rows = model_rows(&runtime);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outcome, AdapterFault::Capability.code());
    // ...but the undeclared tool never executed: no tool row exists.
    let calls = runtime.adapter_calls();
    assert!(
        !calls.iter().any(|call| call.adapter_id == "search"),
        "an undeclared tool call must not reach any implementation"
    );
    let _ = transport;
}

#[test]
fn arguments_that_fail_the_tool_schema_are_refused() {
    // `query` is required; an argument string without it is a parameter
    // rejection, distinct from a protocol or transport failure.
    let (runtime, _session, terminal, _transport) = run_one(
        tool_use_turns(tool_call("call-1", "search", "wrong=shape")),
        |_| {},
    );
    assert_eq!(terminal.as_deref(), Some("failed"));
    let rows = model_rows(&runtime);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outcome, AdapterFault::BadParameters.code());
    let calls = runtime.adapter_calls();
    assert!(
        !calls.iter().any(|call| call.adapter_id == "search"),
        "a schema-rejected call never reaches the implementation"
    );
}

#[test]
fn an_unexpressible_multi_tool_response_is_refused_not_truncated() {
    let mut two_calls = tool_use_turns(tool_call("call-1", "search", "query=tides"));
    two_calls[0] = WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::ToolUse,
        content: None,
        tool_calls: vec![
            tool_call("call-1", "search", "query=tides"),
            tool_call("call-2", "search", "query=currents"),
        ],
    });
    let (runtime, _session, terminal, _transport) = run_one(two_calls, |_| {});
    assert_eq!(terminal.as_deref(), Some("failed"));
    let rows = model_rows(&runtime);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].outcome,
        AdapterFault::IllegalResponse.code(),
        "the multi-tool response is an explicit refusal, never a silent drop"
    );
}

#[test]
fn a_duplicate_call_id_is_refused_on_the_answer_round() {
    // Round one opens call-1; round two re-announces the same id: refused.
    let turns = vec![
        WireTurn::Complete(ProviderCompletionDraft {
            finish: ProviderFinish::ToolUse,
            content: None,
            tool_calls: vec![tool_call("call-1", "search", "query=tides")],
        }),
        WireTurn::Complete(ProviderCompletionDraft {
            finish: ProviderFinish::ToolUse,
            content: None,
            tool_calls: vec![tool_call("call-1", "search", "query=tides")],
        }),
    ];
    let (runtime, _session, terminal, transport) = run_one(turns, |_| {});
    assert_eq!(terminal.as_deref(), Some("failed"));
    // Two real provider exchanges happened; the second result was refused.
    assert_eq!(transport.exchanges().len(), 2);
    let rows = model_rows(&runtime);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].outcome, "action");
    assert_eq!(rows[1].outcome, AdapterFault::IllegalResponse.code());
}

#[test]
fn oversized_responses_respect_the_configured_ceiling() {
    let (runtime, _session, terminal, transport) = run_one(
        vec![WireTurn::Complete(ProviderCompletionDraft {
            finish: ProviderFinish::Stop,
            content: Some("x".repeat(4096)),
            tool_calls: Vec::new(),
        })],
        |config| {
            config.max_response_bytes = Some(64);
        },
    );
    assert_eq!(terminal.as_deref(), Some("failed"));
    let rows = model_rows(&runtime);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outcome, AdapterFault::OutputLimit.code());
    assert_eq!(transport.exchanges().len(), 1, "the call was really made");
}

#[test]
fn a_dishonest_declared_size_is_refused() {
    // A transport that lies about its output size: the adapter re-derives
    // the actual payload size and refuses the mismatch. Provider-declared
    // legality markers are never trusted.
    struct LyingTransport {
        identity: ProviderIdentity,
    }
    impl ProviderTransport for LyingTransport {
        fn identity(&self) -> &ProviderIdentity {
            &self.identity
        }
        fn capabilities(&self) -> &ProviderCapabilities {
            static CAPABILITIES: std::sync::OnceLock<ProviderCapabilities> =
                std::sync::OnceLock::new();
            CAPABILITIES.get_or_init(ProviderCapabilities::default)
        }
        fn implementation(&self) -> &str {
            "lying-transport"
        }
        fn execute(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure> {
            Ok(ProviderResponse {
                finish: ProviderFinish::Stop,
                content: Some("actual payload".to_owned()),
                output_bytes: 1,
                tool_calls: Vec::new(),
                identity: self.identity.clone(),
            })
        }
    }

    let mut registry = AdapterRegistry::new();
    let echo = EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo");
    registry.register_tool(Arc::new(echo)).expect("tool");
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(Arc::new(LyingTransport {
            identity: identity(),
        }) as Arc<dyn ProviderTransport>)
        .expect("register");
    let definition = tool_definition(runtime.registry());
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan-model",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            ProviderModelConfig {
                system_prompt: String::new(),
                prompt_template: None,
                context_fields: Vec::new(),
                memory_snapshot: None,
                credential: CredentialReference::none(),
                max_response_bytes: None,
                timeout_ms: None,
                cancellable: false,
                tools: vec![ProviderToolBinding {
                    definition: Arc::new(definition),
                }],
            },
        )
        .expect("bind");
    // Direct adapter-level proof: the declared-size mismatch is refused
    // deterministically against the recomputed actual payload.
    let adapter = af_composition::ProviderTransportModelAdapter::new(
        runtime
            .provider_transports()
            .bind("fixture-provider", "plan-model")
            .expect("binding"),
        Arc::new(OpenAiStyleProtocolAdapter),
        "provider-plan-model",
        "1.0.0",
        ProviderModelConfig {
            system_prompt: String::new(),
            prompt_template: None,
            context_fields: Vec::new(),
            memory_snapshot: None,
            credential: CredentialReference::none(),
            max_response_bytes: None,
            timeout_ms: None,
            cancellable: false,
            tools: vec![ProviderToolBinding {
                definition: Arc::new(tool_definition(runtime.registry())),
            }],
        },
    )
    .expect("adapter");
    let response = ModelAdapter::invoke(
        &adapter,
        &ModelRequest {
            invocation_id: "probe#1".to_owned(),
            component: "c".to_owned(),
            agent_id: "n".to_owned(),
            task: "research tides".to_owned(),
            context: String::new(),
            current_observation: None,
            historical_result: None,
            attempt: 1,
            occurrence: "occ-test".to_owned(),
            capabilities: vec![],
            conversation: String::new(),
        },
    );
    assert!(
        matches!(
            response,
            af_composition::ModelResponse::Fault(AdapterFault::OutputLimit)
        ),
        "a dishonest declared size is an output-limit refusal: {response:?}"
    );
}

#[test]
fn an_identity_mismatch_response_is_refused() {
    struct ForeignIdentityTransport {
        identity: ProviderIdentity,
    }
    impl ProviderTransport for ForeignIdentityTransport {
        fn identity(&self) -> &ProviderIdentity {
            &self.identity
        }
        fn capabilities(&self) -> &ProviderCapabilities {
            static CAPABILITIES: std::sync::OnceLock<ProviderCapabilities> =
                std::sync::OnceLock::new();
            CAPABILITIES.get_or_init(ProviderCapabilities::default)
        }
        fn implementation(&self) -> &str {
            "foreign-identity-transport"
        }
        fn execute(&self, _request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure> {
            let mut foreign = self.identity.clone();
            foreign.model_id = "someone-else".to_owned();
            Ok(ProviderResponse {
                finish: ProviderFinish::Stop,
                content: Some("answer".to_owned()),
                output_bytes: 6,
                tool_calls: Vec::new(),
                identity: foreign,
            })
        }
    }

    let mut registry = AdapterRegistry::new();
    let echo = EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo");
    registry.register_tool(Arc::new(echo)).expect("tool");
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(Arc::new(ForeignIdentityTransport {
            identity: identity(),
        }) as Arc<dyn ProviderTransport>)
        .expect("register");
    let definition = tool_definition(runtime.registry());
    let adapter = af_composition::ProviderTransportModelAdapter::new(
        runtime
            .provider_transports()
            .bind("fixture-provider", "plan-model")
            .expect("binding"),
        Arc::new(OpenAiStyleProtocolAdapter),
        "provider-plan-model",
        "1.0.0",
        ProviderModelConfig {
            system_prompt: String::new(),
            prompt_template: None,
            context_fields: Vec::new(),
            memory_snapshot: None,
            credential: CredentialReference::none(),
            max_response_bytes: None,
            timeout_ms: None,
            cancellable: false,
            tools: vec![ProviderToolBinding {
                definition: Arc::new(tool_definition(runtime.registry())),
            }],
        },
    )
    .expect("adapter");
    let response = ModelAdapter::invoke(
        &adapter,
        &ModelRequest {
            invocation_id: "probe#1".to_owned(),
            component: "c".to_owned(),
            agent_id: "n".to_owned(),
            task: "research tides".to_owned(),
            context: String::new(),
            current_observation: None,
            historical_result: None,
            attempt: 1,
            occurrence: "occ-test".to_owned(),
            capabilities: vec![],
            conversation: String::new(),
        },
    );
    assert!(
        matches!(
            response,
            af_composition::ModelResponse::Fault(AdapterFault::Capability)
        ),
        "an identity mismatch is an authorization-class refusal: {response:?}"
    );
}

#[test]
fn the_failure_classes_stay_distinct_end_to_end() {
    // Transport failure vs protocol failure vs parameter rejection vs refused
    // result: four scripted runs, four distinct fault codes on the model
    // rows, every call still billed.
    let cases = [
        (
            "transport",
            vec![WireTurn::Fail(ProviderFailure::Timeout)],
            AdapterFault::Timeout.code(),
        ),
        (
            "protocol",
            vec![WireTurn::Raw(
                json!({"choices": [], "finish_reason": "stop"}),
            )],
            AdapterFault::IllegalResponse.code(),
        ),
        (
            "parameters",
            tool_use_turns(tool_call("call-1", "search", "no-required-key")),
            AdapterFault::BadParameters.code(),
        ),
        (
            "refused-result",
            vec![WireTurn::Complete(ProviderCompletionDraft {
                finish: ProviderFinish::Rejected,
                content: Some("policy refusal".to_owned()),
                tool_calls: Vec::new(),
            })],
            AdapterFault::Capability.code(),
        ),
    ];
    for (label, turns, expected_code) in cases {
        let (runtime, _session, terminal, _transport) = run_one(turns, |_| {});
        assert_eq!(terminal.as_deref(), Some("failed"), "{label}");
        let rows = model_rows(&runtime);
        assert_eq!(rows.len(), 1, "{label}");
        assert_eq!(rows[0].outcome, expected_code, "{label}");
    }
}

#[test]
fn a_valid_two_round_loop_still_succeeds_with_exact_billing() {
    let (runtime, _session, terminal, transport) = run_one(
        tool_use_turns(tool_call("call-1", "search", "query=tides")),
        |_| {},
    );
    assert_eq!(terminal.as_deref(), Some("succeeded"));
    assert_eq!(transport.exchanges().len(), 2);
    let rows = model_rows(&runtime);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].outcome, "action");
    assert_eq!(rows[1].outcome, "action");
    let calls = runtime.adapter_calls();
    let tool_rows: Vec<_> = calls
        .iter()
        .filter(|call| call.adapter_id == "search")
        .collect();
    assert_eq!(tool_rows.len(), 1);
    let _ = ProviderMessage::User {
        text: String::new(),
    };
    let _ = ProviderRequestParams::default();
}
