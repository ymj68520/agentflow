//! Round21 generic model protocol adaptation: two offline protocol adapters
//! with concretely different message and tool-call structures (an
//! OpenAI-style flat role/message form and an Anthropic-style system/block
//! form) drive the same execution contract through the actual provider
//! adapter and runtime. Local fixtures only: no network, no real service,
//! no API-compatibility claim. New dedicated target: it may run as a whole;
//! no legacy target is included.

use std::sync::Arc;

use af_composition::{
    AdapterFault, AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime,
    AnthropicStyleProtocolAdapter, CredentialReference, EchoToolAdapter, ModelProtocolAdapter,
    ModelRequest, OpenAiStyleProtocolAdapter, ProviderCompletionDraft, ProviderFinish,
    ProviderIdentity, ProviderModelConfig, ProviderRequest, ProviderRequestParams,
    ProviderToolBinding, ProviderToolCall, ScriptedProtocolTransport, ToolDefinition, WireTurn,
    WorkflowDocument,
};
use serde_json::{Value, json};

fn identity() -> ProviderIdentity {
    ProviderIdentity {
        provider_id: "fixture-provider".to_owned(),
        model_id: "plan-model".to_owned(),
        model_version: "1.0.0".to_owned(),
        transport: "scripted".to_owned(),
    }
}

fn simple_request() -> ProviderRequest {
    ProviderRequest {
        identity: identity(),
        messages: vec![
            af_composition::ProviderMessage::System {
                text: "be deterministic".to_owned(),
            },
            af_composition::ProviderMessage::User {
                text: "research tides".to_owned(),
            },
            af_composition::ProviderMessage::Assistant {
                text: "calling tool search".to_owned(),
            },
            af_composition::ProviderMessage::ToolCall {
                call_id: "call-1".to_owned(),
                tool: "search".to_owned(),
                arguments: "query=tides".to_owned(),
            },
            af_composition::ProviderMessage::ToolResult {
                call_id: "call-1".to_owned(),
                text: "search:tide-table::query=tides".to_owned(),
            },
        ],
        tools: vec![],
        params: ProviderRequestParams::default(),
        credential: CredentialReference::none(),
    }
}

fn tool_call_draft(call_id: &str) -> ProviderCompletionDraft {
    ProviderCompletionDraft {
        finish: ProviderFinish::ToolUse,
        content: None,
        tool_calls: vec![ProviderToolCall {
            call_id: call_id.to_owned(),
            tool: "search".to_owned(),
            arguments: "query=tides".to_owned(),
        }],
    }
}

fn final_draft(answer: &str) -> ProviderCompletionDraft {
    ProviderCompletionDraft {
        finish: ProviderFinish::Stop,
        content: Some(answer.to_owned()),
        tool_calls: Vec::new(),
    }
}

#[test]
fn the_two_protocol_adapters_produce_concretely_different_wire_shapes() {
    let request = simple_request();
    let openai = OpenAiStyleProtocolAdapter;
    let anthropic = AnthropicStyleProtocolAdapter;

    let openai_wire = openai.encode_request(&request).expect("openai encode");
    let anthropic_wire = anthropic
        .encode_request(&request)
        .expect("anthropic encode");

    // OpenAI style: the system instruction is a flat message row.
    let openai_messages = openai_wire["messages"].as_array().expect("messages");
    assert_eq!(openai_messages[0]["role"], json!("system"));
    assert_eq!(openai_messages[0]["content"], json!("be deterministic"));
    assert!(openai_wire.get("system").is_none());
    // The tool call is an assistant row with a `tool_calls` array; the tool
    // result is a `role: "tool"` row with `tool_call_id`.
    assert!(
        openai_messages
            .iter()
            .any(|message| message.get("tool_calls").is_some())
    );
    assert!(
        openai_messages
            .iter()
            .any(|message| message["role"] == json!("tool")
                && message["tool_call_id"] == json!("call-1"))
    );

    // Anthropic style: the system instruction is a top-level field and the
    // messages carry typed content blocks.
    assert_eq!(anthropic_wire["system"], json!("be deterministic"));
    let anthropic_messages = anthropic_wire["messages"].as_array().expect("messages");
    assert!(
        anthropic_messages
            .iter()
            .all(|message| message["role"] != json!("system"))
    );
    let blocks = anthropic_messages[1]["content"].as_array().expect("blocks");
    // The assistant turn carries its text block plus the typed tool_use
    // block with the transport-assigned call id.
    assert!(
        blocks
            .iter()
            .any(|block| block["type"] == json!("tool_use") && block["id"] == json!("call-1")),
        "{blocks:?}"
    );
    assert!(blocks.iter().any(|block| block["type"] == json!("text")));
    assert!(
        anthropic_messages
            .iter()
            .any(
                |message| message["content"][0]["type"] == json!("tool_result")
                    && message["content"][0]["tool_use_id"] == json!("call-1")
            )
    );

    // The same completion renders onto two different response shapes.
    let draft = tool_call_draft("call-9");
    let openai_response = openai.encode_response(&draft, &request).expect("openai");
    assert_eq!(
        openai_response["choices"][0]["finish_reason"],
        json!("tool_calls")
    );
    let anthropic_response = anthropic
        .encode_response(&draft, &request)
        .expect("anthropic");
    assert_eq!(anthropic_response["stop_reason"], json!("tool_use"));
    assert_eq!(anthropic_response["content"][0]["type"], json!("tool_use"));

    // Both decode back onto the same normalized contract.
    let openai_back = openai
        .decode_response(&openai_response, &request)
        .expect("decode");
    assert_eq!(openai_back.finish, ProviderFinish::ToolUse);
    assert_eq!(openai_back.tool_calls.len(), 1);
    assert_eq!(openai_back.tool_calls[0].call_id, "call-9");
    let anthropic_back = anthropic
        .decode_response(&anthropic_response, &request)
        .expect("decode");
    assert_eq!(anthropic_back.finish, ProviderFinish::ToolUse);
    assert_eq!(anthropic_back.tool_calls.len(), 1);
    assert_eq!(anthropic_back.tool_calls[0].call_id, "call-9");
}

#[test]
fn unknown_finish_tokens_and_duplicate_fields_are_decode_refusals() {
    let request = simple_request();
    let openai = OpenAiStyleProtocolAdapter;
    let anthropic = AnthropicStyleProtocolAdapter;

    // An unknown finish token is an illegal response, never a guess.
    let unknown = json!({"choices": [{"message": {"role": "assistant", "content": "x"}, "finish_reason": "detonate"}]});
    let error = openai
        .decode_response(&unknown, &request)
        .expect_err("unknown finish token");
    assert_eq!(error, af_composition::ProviderFailure::IllegalResponse);

    let unknown_anthropic =
        json!({"content": [{"type": "text", "text": "x"}], "stop_reason": "detonate"});
    let error = anthropic
        .decode_response(&unknown_anthropic, &request)
        .expect_err("unknown stop reason");
    assert_eq!(error, af_composition::ProviderFailure::IllegalResponse);

    // A duplicated field is modelled by the fixture's explicit twin key (the
    // internal value model has no duplicate-key representation): its presence
    // is a decode refusal, not a silent last-write-wins.
    let duplicated = json!({"choices": [], "choices__duplicate": [], "finish_reason": "stop"});
    let error = openai
        .decode_response(&duplicated, &request)
        .expect_err("duplicate choices field");
    assert_eq!(error, af_composition::ProviderFailure::IllegalResponse);
    let duplicated_anthropic = json!({"content": [], "content__duplicate": [], "stop_reason": "end_turn", "stop_reason__duplicate": "end_turn"});
    let error = anthropic
        .decode_response(&duplicated_anthropic, &request)
        .expect_err("duplicate content field");
    assert_eq!(error, af_composition::ProviderFailure::IllegalResponse);

    // A structurally illegal tool call (missing id) is classified as such.
    let broken_call = json!({"choices": [{"message": {"role": "assistant", "tool_calls": [{"id": "", "type": "function", "function": {"name": "search", "arguments": ""}}]}, "finish_reason": "tool_calls"}]});
    let error = openai
        .decode_response(&broken_call, &request)
        .expect_err("empty call id");
    assert_eq!(error, af_composition::ProviderFailure::IllegalToolCall);
}

/// One definition + one provider-bound harness driven by a given protocol
/// transport. Returns the runtime, session id, instance id and transport.
fn runtime_with_protocol(
    protocol: Arc<dyn ModelProtocolAdapter>,
    turns: Vec<WireTurn>,
) -> (AgentRuntime, String, String, Arc<ScriptedProtocolTransport>) {
    let mut registry = AdapterRegistry::new();
    let echo = EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool");
    registry.register_tool(Arc::new(echo)).expect("tool");
    let transport = Arc::new(
        ScriptedProtocolTransport::new(identity(), Arc::clone(&protocol), turns).with_repeat_last(),
    );
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(
            Arc::clone(&transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("register");
    let definition = ToolDefinition::from_value(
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
        runtime.registry(),
    )
    .expect("definition");
    runtime
        .register_tool_definition(definition.clone())
        .expect("define");
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan-model",
            "1.0.0",
            // Round22: the binding executes the registered transport's own
            // protocol — the pairing is pinned, never silently crossed.
            protocol.clone(),
            ProviderModelConfig {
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
            },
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

#[test]
fn one_harness_switches_protocol_adapters_with_identical_contract() {
    // Case C: the same harness, the same tool definition and the same
    // two-round execution contract run over two protocol adapters whose wire
    // shapes genuinely differ.
    let scripted = vec![
        WireTurn::Complete(tool_call_draft("call-round-1")),
        WireTurn::Complete(final_draft("the tides answer")),
    ];
    let mut outcomes = Vec::new();
    for protocol in [
        Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
        Arc::new(AnthropicStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
    ] {
        let (mut runtime, instance, session, transport) =
            runtime_with_protocol(Arc::clone(&protocol), scripted.clone());
        let task = runtime
            .submit_task(&session, "research tides", Some("task-1"))
            .expect("submit");
        let progress = runtime
            .run_task_to_terminal(&session, &task, 16)
            .expect("run");
        let record = runtime.session(&session).expect("session");
        let finalized = record
            .conversation
            .messages()
            .iter()
            .any(|message| message.content == "action=final&answer=the tides answer");
        outcomes.push((
            protocol.name().to_owned(),
            progress.terminal.map(String::from),
            finalized,
            transport.exchanges(),
        ));
    }
    assert_eq!(outcomes.len(), 2);
    for (name, terminal, finalized, exchanges) in &outcomes {
        assert_eq!(terminal.as_deref(), Some("succeeded"), "{name}");
        assert!(finalized, "{name}");
        assert_eq!(exchanges.len(), 2, "{name}");
        assert_eq!(exchanges[0].outcome, "ok:tool_use", "{name}");
        assert_eq!(exchanges[1].outcome, "ok:stop", "{name}");
    }
    // The wire requests really differ by protocol while the outcome contract
    // is identical: the OpenAI wire keeps the system role inside `messages`,
    // the Anthropic wire carries a top-level `system` field.
    let openai = &outcomes[0].3;
    let anthropic = &outcomes[1].3;
    assert_eq!(openai[0].protocol, "openai-style-fixture");
    assert_eq!(anthropic[0].protocol, "anthropic-style-fixture");
    assert_ne!(
        openai[0].wire_request_digest, anthropic[0].wire_request_digest,
        "the two protocols encode the same conversation differently"
    );
    assert!(
        openai[0].wire_request["messages"][0]["role"] == json!("system"),
        "{:?}",
        openai[0].wire_request
    );
    assert_eq!(
        anthropic[0].wire_request["system"],
        json!("be deterministic")
    );
    // Round two's Anthropic wire binds the answered call id as a typed block.
    let round_two = &anthropic[1].wire_request;
    let has_bound_result = round_two["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .any(|message| {
            message["content"]
                .as_array()
                .map(|blocks| {
                    blocks.iter().any(|block| {
                        block["type"] == json!("tool_result")
                            && block["tool_use_id"] == json!("call-round-1")
                    })
                })
                .unwrap_or(false)
        });
    assert!(has_bound_result, "{round_two:?}");
}

#[test]
fn truncation_is_refused_and_billable_not_auto_accepted() {
    // A truncated completion is never auto-success: the call happened and is
    // billed, but the turn fails with the output-limit fault under the
    // existing result-acceptance contract.
    let scripted = vec![WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::Truncated,
        content: Some("partial answer".to_owned()),
        tool_calls: Vec::new(),
    })];
    for protocol in [
        Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
        Arc::new(AnthropicStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
    ] {
        let (mut runtime, instance, session, transport) =
            runtime_with_protocol(Arc::clone(&protocol), scripted.clone());
        let task = runtime
            .submit_task(&session, "research tides", Some("task-1"))
            .expect("submit");
        let progress = runtime
            .run_task_to_terminal(&session, &task, 16)
            .expect("run");
        assert_eq!(progress.terminal.as_deref(), Some("failed"));
        // The real provider call happened exactly once and was recorded.
        assert_eq!(transport.exchanges().len(), 1);
        let calls = runtime.adapter_calls();
        let model_rows: Vec<_> = calls
            .iter()
            .filter(|call| call.adapter_id == "provider-plan-model")
            .collect();
        assert_eq!(model_rows.len(), 1, "the refused result is still billable");
        assert_eq!(model_rows[0].outcome, AdapterFault::OutputLimit.code());
    }
}

#[test]
fn illegal_wire_payloads_fail_closed_through_the_runtime() {
    // An exact raw wire payload with an unknown finish token reaches the
    // decode layer inside the real transport; the run fails closed.
    let raw = json!({"choices": [{"message": {"role": "assistant", "content": "x"}, "finish_reason": "detonate"}]});
    let (mut runtime, instance, session, transport) = runtime_with_protocol(
        Arc::new(OpenAiStyleProtocolAdapter),
        vec![WireTurn::Raw(raw)],
    );
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("failed"));
    let exchange = &transport.exchanges()[0];
    assert_eq!(exchange.outcome, "provider_illegal_response");
    let calls = runtime.adapter_calls();
    let model_rows: Vec<_> = calls
        .iter()
        .filter(|call| call.adapter_id == "provider-plan-model")
        .collect();
    assert_eq!(model_rows.len(), 1);
    assert_eq!(model_rows[0].outcome, AdapterFault::IllegalResponse.code());
}

#[test]
fn transport_failures_map_onto_the_existing_fault_vocabulary() {
    // A transport-level timeout is a Timeout-classified fault: the local
    // observation is classified without claiming the provider stopped.
    let (mut runtime, instance, session, _transport) = runtime_with_protocol(
        Arc::new(OpenAiStyleProtocolAdapter),
        vec![WireTurn::Fail(af_composition::ProviderFailure::Timeout)],
    );
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("failed"));
    let calls = runtime.adapter_calls();
    let model_rows: Vec<_> = calls
        .iter()
        .filter(|call| call.adapter_id == "provider-plan-model")
        .collect();
    assert_eq!(model_rows.len(), 1);
    assert_eq!(model_rows[0].outcome, AdapterFault::Timeout.code());
    assert_eq!(model_rows[0].implementation_digest.is_empty(), false);
    let _ = instance;
}

#[test]
fn the_unified_request_validates_conversation_order_before_dispatch() {
    // A tool result that answers nobody is refused before any transport run.
    let transport = Arc::new(ScriptedProtocolTransport::new(
        identity(),
        Arc::new(OpenAiStyleProtocolAdapter),
        vec![WireTurn::Complete(final_draft("unused"))],
    ));
    let mut request = simple_request();
    request
        .messages
        .push(af_composition::ProviderMessage::ToolResult {
            call_id: "nobody-made-this-call".to_owned(),
            text: "orphan".to_owned(),
        });
    let errors = request.message_order_errors();
    assert_eq!(errors, vec!["tool_result_without_matching_call"]);
    // The transport boundary refuses the same request as BadRequest before
    // any wire encoding.
    let error = af_composition::ProviderTransport::execute(&*transport, &request)
        .expect_err("orphan result");
    assert_eq!(error, af_composition::ProviderFailure::BadRequest);
}

#[test]
fn value_shapes_stay_internal_and_credential_free() {
    // The encoded wire shapes are worker evidence only: no credential
    // material ever enters an encoded request, and no new formal value type,
    // ABI or hash domain is introduced by the protocol layer.
    let mut request = simple_request();
    request.credential = CredentialReference::with_handle("fixture-credential");
    for protocol in [
        Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
        Arc::new(AnthropicStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
    ] {
        let wire = protocol.encode_request(&request).expect("encode");
        assert!(
            !wire.to_string().contains("fixture-credential"),
            "the credential handle never enters the wire form: {wire}"
        );
    }
    let _ = Value::Null;
    let _ = ModelRequest {
        invocation_id: "probe".to_owned(),
        component: "c".to_owned(),
        agent_id: "n".to_owned(),
        task: String::new(),
        context: String::new(),
        current_observation: None,
        historical_result: None,
        attempt: 1,
        occurrence: "occ-test".to_owned(),
        capabilities: vec![],
        conversation: String::new(),
    };
}
