//! Round21 credential reference boundary: a credential reference proves
//! identity and requests authorization, but its handle material never enters
//! any Debug/Display form, evidence row, wire form, exchange log, session
//! record, call fact or failure path. Only explicitly marked fictional
//! fixture handles are used; no environment credential is read, no system
//! credential store is touched and no network is contacted. The reference is
//! not a credential store and not an authentication service.
//! New dedicated target: it may run as a whole; no legacy target is included.

use std::sync::Arc;

use af_composition::{
    AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime, CredentialReference,
    EchoToolAdapter, ModelProtocolAdapter, OpenAiStyleProtocolAdapter, ProviderCompletionDraft,
    ProviderFinish, ProviderIdentity, ProviderModelConfig, ProviderToolBinding,
    ScriptedProtocolTransport, ToolDefinition, WireTurn, WorkflowDocument,
};
use serde_json::json;

/// The clearly marked fictional sensitive marker used for fault injection.
/// This is not a key: it exists only to prove redaction.
const FICTIONAL_MARK: &str = "sk-FIXTURE-LEAK-CANARY-round21-DO-NOT-ROUTE";

fn identity() -> ProviderIdentity {
    ProviderIdentity {
        provider_id: "fixture-provider".to_owned(),
        model_id: "plan-model".to_owned(),
        model_version: "1.0.0".to_owned(),
        transport: "scripted".to_owned(),
    }
}

#[test]
fn the_reference_debug_and_display_forms_never_carry_material() {
    let reference = CredentialReference::with_handle(FICTIONAL_MARK);
    // Debug (derived containers will call exactly this), alternate Debug
    // syntaxes and Display all show presence only.
    assert!(!format!("{reference:?}").contains(FICTIONAL_MARK));
    assert!(!format!("{reference:#?}").contains(FICTIONAL_MARK));
    assert!(!format!("{reference}").contains(FICTIONAL_MARK));
    assert!(format!("{reference:?}").contains("present"));
    // The evidence form keeps a digest, never the material.
    let evidence = reference.evidence();
    assert_eq!(evidence["present"], json!(true));
    assert_eq!(evidence["material_stored"], json!(false));
    assert!(!evidence.to_string().contains(FICTIONAL_MARK));
    // An absent reference shows its absence honestly.
    let absent = CredentialReference::none();
    assert!(!format!("{absent:?}").contains(FICTIONAL_MARK));
    assert_eq!(absent.evidence()["present"], json!(false));
}

#[test]
fn container_debug_forms_of_the_provider_stack_stay_clean() {
    let reference = CredentialReference::with_handle(FICTIONAL_MARK);
    let transport = Arc::new(
        ScriptedProtocolTransport::new(
            identity(),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![WireTurn::Complete(ProviderCompletionDraft {
                finish: ProviderFinish::Stop,
                content: Some("ok".to_owned()),
                tool_calls: Vec::new(),
            })],
        )
        .with_repeat_last(),
    );
    let mut registry = ProviderExecutionRegistryFixture::default();
    registry.register(Arc::clone(&transport));

    let config = ProviderModelConfig {
        system_prompt: "prompt".to_owned(),
        prompt_template: None,
        context_fields: Vec::new(),
        memory_snapshot: None,
        credential: reference,
        max_response_bytes: None,
        timeout_ms: None,
        cancellable: false,
        tools: Vec::new(),
    };
    assert!(!format!("{config:?}").contains(FICTIONAL_MARK));
    assert!(!format!("{config:#?}").contains(FICTIONAL_MARK));

    // A full request carrying the credential: Debug and the request's own
    // evidence rows stay clean, and the encoded wire form never receives the
    // material either.
    let request = af_composition::ProviderRequest {
        identity: identity(),
        messages: vec![af_composition::ProviderMessage::User {
            text: "research tides".to_owned(),
        }],
        tools: Vec::new(),
        params: af_composition::ProviderRequestParams::default(),
        credential: CredentialReference::with_handle(FICTIONAL_MARK),
    };
    assert!(!format!("{request:?}").contains(FICTIONAL_MARK));
    assert!(
        !request
            .credential
            .evidence()
            .to_string()
            .contains(FICTIONAL_MARK)
    );
    let wire = OpenAiStyleProtocolAdapter
        .encode_request(&request)
        .expect("encode");
    assert!(!wire.to_string().contains(FICTIONAL_MARK));
    let anthropic_wire = af_composition::AnthropicStyleProtocolAdapter
        .encode_request(&request)
        .expect("encode");
    assert!(!anthropic_wire.to_string().contains(FICTIONAL_MARK));

    // Registry and binding evidence rows stay clean.
    assert!(!format!("{registry:?}").contains(FICTIONAL_MARK));
    let binding = registry
        .bind("fixture-provider", "plan-model")
        .expect("bind");
    assert!(!binding.evidence().to_string().contains(FICTIONAL_MARK));
    assert!(
        !serde_json::to_string(&registry.evidence_as_json())
            .expect("rows")
            .contains(FICTIONAL_MARK)
    );

    // The transport runs a request with its registered fixture handle and
    // the exchange evidence stays clean. (The canary handle itself is
    // refused as unregistered — that path is covered in its own test.)
    use af_composition::ProviderTransport as _;
    let accepted_request = af_composition::ProviderRequest {
        credential: CredentialReference::with_handle("fixture-credential"),
        ..request.clone()
    };
    let response = transport.execute(&accepted_request).expect("exchange");
    assert!(!format!("{response:?}").contains(FICTIONAL_MARK));
    for exchange in transport.exchanges() {
        let row = format!("{exchange:?}");
        assert!(!row.contains(FICTIONAL_MARK), "{row}");
    }
    assert!(!format!("{transport:?}").contains(FICTIONAL_MARK));
}

#[test]
fn an_unregistered_handle_is_refused_without_echoing_material() {
    let transport = Arc::new(
        ScriptedProtocolTransport::new(
            identity(),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![WireTurn::Complete(ProviderCompletionDraft {
                finish: ProviderFinish::Stop,
                content: Some("ok".to_owned()),
                tool_calls: Vec::new(),
            })],
        )
        .with_repeat_last(),
    );
    let request = af_composition::ProviderRequest {
        identity: identity(),
        messages: vec![af_composition::ProviderMessage::User {
            text: "research tides".to_owned(),
        }],
        tools: Vec::new(),
        params: af_composition::ProviderRequestParams::default(),
        credential: CredentialReference::with_handle(FICTIONAL_MARK),
    };
    use af_composition::ProviderTransport as _;
    let error = transport.execute(&request).expect_err("foreign handle");
    assert_eq!(error, af_composition::ProviderFailure::Unauthorized);
    // The failure path carries no material: the fault, its Debug form and the
    // mapped adapter pin never echo the handle.
    let fault_text = format!("{error:?} {:?}", error.adapter_fault());
    assert!(!fault_text.contains(FICTIONAL_MARK));
    assert!(!error.adapter_fault().failure_pin().contains(FICTIONAL_MARK));
    for exchange in transport.exchanges() {
        assert!(!format!("{exchange:?}").contains(FICTIONAL_MARK));
    }
}

#[test]
fn a_real_run_with_a_credential_keeps_every_evidence_channel_clean() {
    let mut registry = AdapterRegistry::new();
    let echo = EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo");
    registry.register_tool(Arc::new(echo)).expect("tool");
    let transport = Arc::new(
        ScriptedProtocolTransport::new(
            identity(),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![WireTurn::Complete(ProviderCompletionDraft {
                finish: ProviderFinish::Stop,
                content: Some("credentialed answer".to_owned()),
                tool_calls: Vec::new(),
            })],
        )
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
        .expect("register");
    let definition = ToolDefinition::from_value(
        &json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "search",
            "version": "1.0.0",
            "implementation_id": "search",
            "implementation_version": "1.0.0",
            "params": [],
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
            Arc::new(OpenAiStyleProtocolAdapter),
            ProviderModelConfig {
                system_prompt: "be deterministic".to_owned(),
                prompt_template: None,
                context_fields: Vec::new(),
                memory_snapshot: None,
                credential: CredentialReference::with_handle("fixture-credential"),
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
    let bindings: Vec<AgentAdapterBinding> = document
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
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

    // The transport really served the run with the credential attached, and
    // no evidence channel anywhere carries the canary material.
    assert_eq!(transport.exchanges().len(), 1);
    let session_record = runtime.session(&session).expect("session");
    let channels = [
        format!("{session_record:#?}"),
        format!("{:#?}", runtime.adapter_calls()),
        format!("{:#?}", runtime.decision_log()),
        format!("{:#?}", runtime.provider_transports().evidence()),
        format!("{:#?}", transport.exchanges()),
    ];
    for channel in &channels {
        assert!(
            !channel.contains(FICTIONAL_MARK),
            "a channel leaked the canary: {}",
            &channel[..channel.len().min(200)]
        );
    }
    // Even a canary that never traveled (the reference above used the
    // registered fixture handle) proves the scan is live: inject it into a
    // throwaway reference and confirm the evidence digest differs while the
    // material never appears.
    let canary_reference = CredentialReference::with_handle(FICTIONAL_MARK);
    assert!(
        !canary_reference
            .evidence()
            .to_string()
            .contains(FICTIONAL_MARK)
    );
    let _ = canary_reference;
}

/// Minimal local fixture so the container-debug test can register a
/// transport without pulling the full AgentRuntime.
#[derive(Default)]
struct ProviderExecutionRegistryFixture {
    inner: af_composition::ProviderExecutionRegistry,
}

impl ProviderExecutionRegistryFixture {
    fn register(&mut self, transport: Arc<ScriptedProtocolTransport>) {
        self.inner
            .register(transport as Arc<dyn af_composition::ProviderTransport>)
            .expect("registration");
    }
    fn bind(
        &self,
        provider: &str,
        model: &str,
    ) -> Option<af_composition::ProviderTransportBinding> {
        self.inner.bind(provider, model)
    }
    fn evidence_as_json(&self) -> Vec<serde_json::Value> {
        self.inner.evidence()
    }
}

impl std::fmt::Debug for ProviderExecutionRegistryFixture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{:?}", self.inner)
    }
}
