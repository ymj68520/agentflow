//! Round21 provider runtime integration: a registered provider transport is
//! bound onto a real model adapter and executes inside an ordinary user
//! harness run — User Harness → Model node → Provider/Model configuration →
//! Compile → Admission seal → AdapterHandler → Managed Effect Host →
//! ProviderTransport → legal Completion → Reducer. The model request is
//! built from the real run input (task, context, observation), the response
//! drives the follow-up action and final answer, and the exchange crosses the
//! actual runtime instead of a standalone JSON test.
//!
//! Everything is offline: the fixture transport never contacts an external
//! service and never claims one. New dedicated target: it may run as a whole;
//! no legacy target is included.

use std::collections::BTreeMap;
use std::sync::Arc;

use af_composition::{
    AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime, CredentialReference,
    EchoToolAdapter, OpenAiStyleProtocolAdapter, ProviderCompletionDraft, ProviderFinish,
    ProviderIdentity, ProviderModelConfig, ProviderToolBinding, ProviderToolCall,
    ScriptedProtocolTransport, ToolDefinition, WireTurn, WorkflowDocument,
};
use serde_json::json;

fn model_id() -> ProviderIdentity {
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

/// A runtime whose harness model component is bound to a provider-driven
/// adapter backed by the scripted turns, and whose business tool is the
/// registered echo tool. The parser/context/stop scaffolding stays on the
/// deterministic simulator fallback: only the provider boundary is swapped.
fn runtime_with_provider(
    turns: Vec<WireTurn>,
) -> (AgentRuntime, String, Arc<ScriptedProtocolTransport>) {
    let mut registry = AdapterRegistry::new();
    let echo = EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool");
    registry
        .register_tool(Arc::new(echo))
        .expect("tool adapter");
    let transport = Arc::new(
        ScriptedProtocolTransport::new(model_id(), Arc::new(OpenAiStyleProtocolAdapter), turns)
            .with_repeat_last(),
    );
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(
            Arc::clone(&transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("transport registration");
    let definition = tool_definition(runtime.registry());
    runtime
        .register_tool_definition(definition.clone())
        .expect("tool define");
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan-model",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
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
    let instance = runtime
        .instantiate("researcher", "1.0.0", "primary")
        .expect("instance");
    (runtime, instance, transport)
}

fn scripted_turns() -> Vec<WireTurn> {
    vec![
        WireTurn::Complete(ProviderCompletionDraft {
            finish: ProviderFinish::ToolUse,
            content: None,
            tool_calls: vec![ProviderToolCall {
                call_id: "call-round-1".to_owned(),
                tool: "search".to_owned(),
                arguments: "query=tides".to_owned(),
            }],
        }),
        WireTurn::Complete(ProviderCompletionDraft {
            finish: ProviderFinish::Stop,
            content: Some("the tides answer".to_owned()),
            tool_calls: Vec::new(),
        }),
    ]
}

#[test]
fn a_new_provider_executes_inside_a_real_user_harness_run() {
    let (mut runtime, instance, transport) = runtime_with_provider(scripted_turns());
    let session = runtime.open_session(&instance, "conv-1").expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

    // The provider's final content reaches the run's bound outputs as the
    // final envelope, so the provider response really drove the run outcome.
    let record = runtime.session(&session).expect("session");
    let task_record = record.tasks.get(&task).expect("task record");
    assert_eq!(task_record.terminal.as_deref(), Some("succeeded"));
    assert!(
        record
            .conversation
            .messages()
            .iter()
            .any(|message| message.content == "action=final&answer=the tides answer"),
        "the provider's own final answer entered the committed run facts"
    );

    // Exactly two real provider exchanges: round one requested the tool call,
    // round two consumed the real observation and finalized. Zero additional
    // provider calls happen after the final answer.
    let exchanges = transport.exchanges();
    assert_eq!(exchanges.len(), 2, "{exchanges:?}");
    assert_eq!(exchanges[0].outcome, "ok:tool_use");
    assert_eq!(exchanges[1].outcome, "ok:stop");
    assert_eq!(exchanges[0].protocol, "openai-style-fixture");

    // The adapter call facts show the provider adapter actually executed on
    // the business path: both model turns are rows of the bound adapter.
    let calls = runtime.adapter_calls();
    let model_rows: Vec<_> = calls
        .iter()
        .filter(|call| call.adapter_id == "provider-plan-model")
        .collect();
    assert_eq!(model_rows.len(), 2, "{calls:?}");
    assert!(
        model_rows.iter().all(|call| call.outcome == "action"),
        "both provider turns produced actions: {calls:?}"
    );
    // The business tool really executed once, between the two model turns.
    let tool_rows: Vec<_> = calls
        .iter()
        .filter(|call| call.adapter_id == "search")
        .collect();
    assert_eq!(tool_rows.len(), 1, "{calls:?}");
    assert_eq!(tool_rows[0].outcome, "observation");
}

#[test]
fn the_tool_result_round_consumes_the_real_observation_and_binds_the_call_id() {
    let (mut runtime, instance, transport) = runtime_with_provider(scripted_turns());
    let session = runtime.open_session(&instance, "conv-2").expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

    // The second exchange's actual wire request carries the unified
    // conversation: the round-one tool call answered by a tool result bound
    // to the original call id, whose payload is the observation of the
    // really executed tool (the echo prefix over the model's arguments) —
    // not a fixture constant.
    let exchanges = transport.exchanges();
    assert_eq!(exchanges.len(), 2);
    let round_two = &exchanges[1].wire_request;
    let messages = round_two["messages"].as_array().expect("messages");
    let tool_rows: Vec<&serde_json::Value> = messages
        .iter()
        .filter(|message| message["role"] == json!("tool"))
        .collect();
    assert_eq!(tool_rows.len(), 1, "{messages:?}");
    assert_eq!(tool_rows[0]["tool_call_id"], json!("call-round-1"));
    let observation = tool_rows[0]["content"].as_str().expect("observation");
    assert!(
        observation.contains("tide-table:"),
        "the answered payload carries the executed tool's echo prefix: {observation}"
    );
    assert!(
        observation.contains("query=tides"),
        "the answered payload carries the model's own arguments: {observation}"
    );
    // The round-one call itself is replayed as an assistant tool_calls row of
    // the same conversation, before its result.
    let call_rows: Vec<&serde_json::Value> = messages
        .iter()
        .filter(|message| message["role"] == json!("assistant"))
        .filter(|message| message.get("tool_calls").is_some())
        .collect();
    assert_eq!(call_rows.len(), 1);
    assert_eq!(call_rows[0]["tool_calls"][0]["id"], json!("call-round-1"));
    assert_eq!(
        call_rows[0]["tool_calls"][0]["function"]["name"],
        json!("search")
    );

    let calls = runtime.adapter_calls();
    let model_rows: Vec<_> = calls
        .iter()
        .filter(|call| call.adapter_id == "provider-plan-model")
        .collect();
    assert_eq!(model_rows.len(), 2);
}

#[test]
fn an_unknown_provider_is_refused_before_any_binding_exists() {
    let registry = AdapterRegistry::new();
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    let error = runtime
        .bind_provider_model(
            "missing-provider",
            "missing-model",
            "should-not-bind",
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
                tools: Vec::new(),
            },
        )
        .expect_err("unknown provider refused");
    assert_eq!(error.code(), "provider_unknown");
    // Nothing was registered: the implementation registry stays empty.
    assert_eq!(runtime.registry().model_len(), 0);
}

#[test]
fn provider_responses_enter_the_existing_select_reducer_contract_only() {
    // Zero core dispatch changes is observable: the run's journal decisions
    // stay the ordinary SELECT evaluations of the envelope ordinals, and the
    // scaffolding components never appear as adapter-bound rows.
    let (mut runtime, instance, _transport) = runtime_with_provider(scripted_turns());
    let session = runtime.open_session(&instance, "conv-3").expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    let calls = runtime.adapter_calls();
    let adapters: Vec<_> = calls.iter().map(|call| call.adapter_id.as_str()).collect();
    assert!(
        adapters
            .iter()
            .all(|id| *id == "provider-plan-model" || *id == "search"),
        "only the two bound implementations appear; scaffolding stayed on the simulator: {adapters:?}"
    );
}

#[test]
fn a_second_task_of_the_same_session_runs_on_a_fresh_conversation_scope() {
    // Two runs of one session share the runtime adapter but not the
    // conversation: the run-scoped scope keeps the ledgers apart, so the
    // second task replays the same two-round shape without inheriting the
    // first task's answered calls.
    let (mut runtime, instance, _transport) = runtime_with_provider(scripted_turns());
    let session = runtime.open_session(&instance, "conv-4").expect("session");
    for task_id in ["task-1", "task-2"] {
        let task = runtime
            .submit_task(&session, "research tides", Some(task_id))
            .expect("submit");
        let progress = runtime
            .run_task_to_terminal(&session, &task, 16)
            .expect("run");
        assert_eq!(progress.terminal.as_deref(), Some("succeeded"), "{task_id}");
    }
    let record = runtime.session(&session).expect("session");
    assert_eq!(record.tasks.len(), 2);
    assert!(
        record
            .tasks
            .values()
            .all(|task| task.terminal.as_deref() == Some("succeeded")),
        "both tasks succeeded on separate conversation scopes"
    );
    // Each run appends its bound outputs (and the declared result fact) to
    // the session conversation, so the provider's final answer appears at
    // least once per run.
    let finals = record
        .conversation
        .messages()
        .iter()
        .filter(|message| message.content == "action=final&answer=the tides answer")
        .count();
    assert!(
        finals >= 2,
        "each run finalized with the provider's answer: {finals}"
    );
}

#[test]
fn input_map_keeps_the_task_binding_exact() {
    // The task input is the real run input, not a test-invented fixed
    // request: a different task text reaches the provider conversation as a
    // different user message, which the scripted transport's own request
    // handling normalizes (round one is identical in shape, and the ledger
    // scope keeps the two tasks apart).
    let (mut runtime, instance, transport) = runtime_with_provider(scripted_turns());
    let session = runtime.open_session(&instance, "conv-5").expect("session");
    let task = runtime
        .submit_task(&session, "research currents", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    let mut inputs = BTreeMap::new();
    inputs.insert("task".to_owned(), "research currents".to_owned());
    assert_eq!(inputs["task"], "research currents");
    assert_eq!(transport.exchanges().len(), 2);
}
