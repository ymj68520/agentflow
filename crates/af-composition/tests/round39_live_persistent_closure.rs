//! AF-R39-LIVE-PERSISTENT-GRANT-001 offline closure tests.
//! No task is submitted and no HTTP request is executed. Only the exact live
//! identity may enter R32; another provider identity stays rejected.

use std::sync::Arc;

use af_composition::{
    AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld,
    CredentialReference, EchoToolAdapter, GRANT_CREDENTIAL_HANDLE, GRANT_MODEL_ID,
    GRANT_PROVIDER_ID, LiveHttpsProviderTransport, LiveRequestLedger, ModelProtocolAdapter,
    OpenAiChatCompletionsLiveAdapter, OpenAiStyleProtocolAdapter, ProviderModelConfig,
    ProviderToolBinding, ProviderTransport, ScriptedProtocolTransport, ToolDefinition,
    WorkflowDocument, admit_live_provider_config,
};
use serde_json::json;

fn registry_with_search() -> AdapterRegistry {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool"),
        ))
        .expect("register search");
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
    .expect("search definition")
}

fn live_config(registry: &AdapterRegistry) -> ProviderModelConfig {
    let config = ProviderModelConfig {
        system_prompt: "offline closure only".to_owned(),
        prompt_template: None,
        context_fields: Vec::new(),
        memory_snapshot: None,
        credential: CredentialReference::with_handle(GRANT_CREDENTIAL_HANDLE),
        max_response_bytes: Some(4096),
        timeout_ms: Some(30_000),
        cancellable: false,
        tools: vec![ProviderToolBinding {
            definition: Arc::new(search_tool(registry)),
        }],
    };
    admit_live_provider_config(&config).expect("live admission");
    config
}

fn register_harness(runtime: &mut AgentRuntime, adapter_id: &str, instance_id: &str) -> String {
    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("r39-closure", 2))
        .expect("react harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let bindings = document
        .components
        .iter()
        .filter_map(
            |(component, spec)| match (component.as_str(), spec.role.as_str()) {
                ("h-model", "agent") => Some(AgentAdapterBinding {
                    component: component.clone(),
                    adapter_id: adapter_id.to_owned(),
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
    let definition = AgentDefinition::new(
        "r39-closure",
        "1.0.0",
        document,
        "task",
        "answer",
        bindings,
        vec!["research".to_owned()],
    )
    .expect("definition");
    runtime
        .register_definition(definition)
        .expect("register definition");
    runtime
        .register_tool_definition(search_tool(runtime.registry()))
        .expect("register tool definition");
    runtime
        .instantiate("r39-closure", "1.0.0", instance_id)
        .expect("instance")
}

#[test]
fn r39_exact_live_identity_enters_r32_without_network() {
    let ledger = Arc::new(LiveRequestLedger::new());
    let transport = LiveHttpsProviderTransport::new(ledger).expect("live transport construction");
    let mut runtime =
        AgentRuntime::new(CompileWorld::load().expect("world"), registry_with_search());
    runtime
        .register_provider_transport(Arc::new(transport) as Arc<dyn ProviderTransport>)
        .expect("register live transport");
    runtime
        .bind_provider_model(
            GRANT_PROVIDER_ID,
            GRANT_MODEL_ID,
            "live-r39-closure",
            "1.0.0",
            Arc::new(OpenAiChatCompletionsLiveAdapter) as Arc<dyn ModelProtocolAdapter>,
            live_config(runtime.registry()),
        )
        .expect("bind live model");
    let instance = register_harness(
        &mut runtime,
        "live-r39-closure",
        "instance-r39-live-closure",
    );
    let (_document, handler) = runtime
        .persistent_execution(&instance, "r39-offline-closure-run")
        .expect("persistent handler");
    let closure = handler
        .r32_execution_closure()
        .expect("exact live identity admitted by the R39 grant");
    let identities = closure["adapter_identities"].as_array().unwrap();
    assert!(identities.iter().any(|identity| {
        identity["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("provider:cordapp"))
            && identity["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("model:deepseek-flash"))
    }));
}

#[test]
fn r39_other_provider_identity_still_refused_without_network() {
    let transport = ScriptedProtocolTransport::new(
        af_composition::ProviderIdentity {
            provider_id: "fixture-other-provider".to_owned(),
            model_id: "other-model".to_owned(),
            model_version: "1.0.0".to_owned(),
            transport: "scripted".to_owned(),
        },
        Arc::new(OpenAiStyleProtocolAdapter),
        Vec::new(),
    );
    let mut runtime =
        AgentRuntime::new(CompileWorld::load().expect("world"), registry_with_search());
    runtime
        .register_provider_transport(Arc::new(transport) as Arc<dyn ProviderTransport>)
        .expect("register other transport");
    let config = ProviderModelConfig {
        credential: CredentialReference::none(),
        ..live_config(runtime.registry())
    };
    runtime
        .bind_provider_model(
            "fixture-other-provider",
            "other-model",
            "other-provider-adapter",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn ModelProtocolAdapter>,
            config,
        )
        .expect("bind other provider");
    let instance = register_harness(
        &mut runtime,
        "other-provider-adapter",
        "instance-r39-other-closure",
    );
    let (_document, handler) = runtime
        .persistent_execution(&instance, "r39-other-closure-run")
        .expect("persistent handler");
    let error = handler
        .r32_execution_closure()
        .expect_err("another provider must not inherit the R39 exception");
    assert_eq!(error.code(), "r32_execution_closure_capability_rejected");
}

#[test]
fn r39_forged_live_labels_cannot_substitute_scripted_transport() {
    let transport = ScriptedProtocolTransport::new(
        af_composition::ProviderIdentity {
            provider_id: GRANT_PROVIDER_ID.to_owned(),
            model_id: GRANT_MODEL_ID.to_owned(),
            model_version: "grant-001-pinned".to_owned(),
            transport: "scripted".to_owned(),
        },
        Arc::new(OpenAiChatCompletionsLiveAdapter),
        Vec::new(),
    );
    let mut runtime =
        AgentRuntime::new(CompileWorld::load().expect("world"), registry_with_search());
    runtime
        .register_provider_transport(Arc::new(transport) as Arc<dyn ProviderTransport>)
        .expect("register forged transport");
    runtime
        .bind_provider_model(
            GRANT_PROVIDER_ID,
            GRANT_MODEL_ID,
            "forged-live-adapter",
            "1.0.0",
            Arc::new(OpenAiChatCompletionsLiveAdapter) as Arc<dyn ModelProtocolAdapter>,
            live_config(runtime.registry()),
        )
        .expect("bind forged live labels");
    let instance = register_harness(
        &mut runtime,
        "forged-live-adapter",
        "instance-r39-forged-live",
    );
    let (_document, handler) = runtime
        .persistent_execution(&instance, "r39-forged-live-run")
        .expect("persistent handler");
    let error = handler
        .r32_execution_closure()
        .expect_err("self-reported live labels cannot replace the actual pinned transport");
    assert_eq!(error.code(), "r39_live_persistent_implementation_rejected");
}
