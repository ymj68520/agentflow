//! Round21 provider and model identity closure: one provider may serve
//! several models, every (provider, model) registration is immutable in
//! identity, implementation instance and declared capabilities, and an
//! admitted run keeps its original binding even when later registrations are
//! refused. Nothing here depends on display names or the latest registry
//! entry at call time. Offline fixtures only; no external service is claimed.
//! New dedicated target: it may run as a whole; no legacy target is included.

use std::sync::Arc;

use af_composition::{
    AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime, CredentialReference,
    EchoToolAdapter, OpenAiStyleProtocolAdapter, ProviderCapabilities, ProviderCompletionDraft,
    ProviderExecutionRegistry, ProviderFinish, ProviderIdentity, ProviderModelConfig,
    ProviderToolBinding, ScriptedProtocolTransport, ToolDefinition, WireTurn, WorkflowDocument,
};
use serde_json::json;

fn provider(provider_id: &str, model_id: &str, version: &str) -> ProviderIdentity {
    ProviderIdentity {
        provider_id: provider_id.to_owned(),
        model_id: model_id.to_owned(),
        model_version: version.to_owned(),
        transport: "scripted".to_owned(),
    }
}

fn final_turn(answer: &str) -> WireTurn {
    WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::Stop,
        content: Some(answer.to_owned()),
        tool_calls: Vec::new(),
    })
}

fn runtime_with_two_models() -> (
    AgentRuntime,
    Arc<ScriptedProtocolTransport>,
    Arc<ScriptedProtocolTransport>,
) {
    let mut registry = AdapterRegistry::new();
    let echo = EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool");
    registry.register_tool(Arc::new(echo)).expect("tool");
    let alpha = Arc::new(
        ScriptedProtocolTransport::new(
            provider("fixture-provider", "model-alpha", "1.0.0"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![final_turn("alpha answer")],
        )
        .with_repeat_last(),
    );
    let beta = Arc::new(
        ScriptedProtocolTransport::new(
            provider("fixture-provider", "model-beta", "1.0.0"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![final_turn("beta answer")],
        )
        .with_repeat_last(),
    );
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(
            Arc::clone(&alpha) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("alpha registration");
    runtime
        .register_provider_transport(
            Arc::clone(&beta) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("beta registration");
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
    .expect("tool definition");
    let config = |system: &str| ProviderModelConfig {
        system_prompt: system.to_owned(),
        prompt_template: None,
        context_fields: Vec::new(),
        memory_snapshot: None,
        credential: CredentialReference::none(),
        max_response_bytes: None,
        timeout_ms: None,
        cancellable: false,
        tools: vec![ProviderToolBinding {
            definition: Arc::new(definition.clone()),
        }],
    };
    runtime
        .bind_provider_model(
            "fixture-provider",
            "model-alpha",
            "provider-alpha",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            config("alpha prompt"),
        )
        .expect("alpha binding");
    runtime
        .bind_provider_model(
            "fixture-provider",
            "model-beta",
            "provider-beta",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            config("beta prompt"),
        )
        .expect("beta binding");

    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
        .expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let bindings_for = |adapter: &str| -> Vec<AgentAdapterBinding> {
        document
            .components
            .iter()
            .filter_map(
                |(name, component)| match (name.as_str(), component.role.as_str()) {
                    ("h-model", "agent") => Some(AgentAdapterBinding {
                        component: name.clone(),
                        adapter_id: adapter.to_owned(),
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
            .collect()
    };
    for (definition_id, adapter) in [
        ("researcher-alpha", "provider-alpha"),
        ("researcher-beta", "provider-beta"),
    ] {
        let agent = AgentDefinition::new(
            definition_id,
            "1.0.0",
            WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document"),
            "task",
            "answer",
            bindings_for(adapter),
            vec!["research".to_owned()],
        )
        .expect("definition");
        runtime.register_definition(agent).expect("register");
    }
    (runtime, alpha, beta)
}

#[test]
fn one_provider_serves_two_models_on_distinct_bindings_and_transports() {
    let (mut runtime, alpha, beta) = runtime_with_two_models();
    for (definition_id, instance_id, session_id, run_id) in [
        ("researcher-alpha", "inst-a", "conv-a", "task-alpha"),
        ("researcher-beta", "inst-b", "conv-b", "task-beta"),
    ] {
        let instance = runtime
            .instantiate(definition_id, "1.0.0", instance_id)
            .expect("instance");
        let session = runtime
            .open_session(&instance, session_id)
            .expect("session");
        let task = runtime
            .submit_task(&session, "research tides", Some(run_id))
            .expect("submit");
        let progress = runtime
            .run_task_to_terminal(&session, &task, 16)
            .expect("run");
        assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    }
    // Each model's own transport served exactly its own harness run.
    assert_eq!(alpha.exchanges().len(), 1, "{:?}", alpha.exchanges());
    assert_eq!(beta.exchanges().len(), 1, "{:?}", beta.exchanges());
    // The two bound adapters are distinct identities, not aliases of one
    // registration, and both carry the same provider id.
    let calls = runtime.adapter_calls();
    let alpha_rows: Vec<_> = calls
        .iter()
        .filter(|c| c.adapter_id == "provider-alpha")
        .collect();
    let beta_rows: Vec<_> = calls
        .iter()
        .filter(|c| c.adapter_id == "provider-beta")
        .collect();
    assert_eq!(alpha_rows.len(), 1);
    assert_eq!(beta_rows.len(), 1);
    let identities: Vec<_> = runtime
        .registry()
        .model_identities()
        .map(|identity| identity.id.clone())
        .collect();
    assert!(identities.contains(&"provider-alpha".to_owned()));
    assert!(identities.contains(&"provider-beta".to_owned()));
}

#[test]
fn registry_refuses_same_identity_implementation_and_capability_swaps() {
    let mut registry = ProviderExecutionRegistry::new();
    let original = Arc::new(
        ScriptedProtocolTransport::new(
            provider("fixture-provider", "model-alpha", "1.0.0"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![final_turn("a")],
        )
        .with_repeat_last(),
    );
    registry
        .register(Arc::clone(&original) as Arc<dyn af_composition::ProviderTransport>)
        .expect("original registration");

    // The identical instance re-registering is idempotent.
    registry
        .register(Arc::clone(&original) as Arc<dyn af_composition::ProviderTransport>)
        .expect("idempotent re-registration");
    assert_eq!(registry.model_ids("fixture-provider").len(), 1);

    // A different instance with the same declared identity and pins is still
    // a silent implementation replacement: refused.
    let clone = Arc::new(
        ScriptedProtocolTransport::new(
            provider("fixture-provider", "model-alpha", "1.0.0"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![final_turn("a")],
        )
        .with_repeat_last(),
    );
    let error = registry
        .register(clone as Arc<dyn af_composition::ProviderTransport>)
        .expect_err("instance swap refused");
    assert_eq!(
        error,
        af_composition::ProviderFailure::ImplementationConflict
    );

    // The same declared identity with different declared capabilities is
    // refused as well: a capability change is never a silent upgrade.
    let tightened = Arc::new(
        ScriptedProtocolTransport::new(
            provider("fixture-provider", "model-alpha", "1.0.0"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![final_turn("a")],
        )
        .with_repeat_last()
        .with_capabilities(ProviderCapabilities {
            max_request_bytes: 1024,
            ..ProviderCapabilities::default()
        }),
    );
    let error = registry
        .register(tightened as Arc<dyn af_composition::ProviderTransport>)
        .expect_err("capability swap refused");
    assert_eq!(
        error,
        af_composition::ProviderFailure::ImplementationConflict
    );

    // A version replacement under the same (provider, model) key is an
    // identity conflict, not an upgrade.
    let upgraded = Arc::new(
        ScriptedProtocolTransport::new(
            provider("fixture-provider", "model-alpha", "2.0.0"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![final_turn("a")],
        )
        .with_repeat_last(),
    );
    let error = registry
        .register(upgraded as Arc<dyn af_composition::ProviderTransport>)
        .expect_err("version swap refused");
    assert_eq!(error, af_composition::ProviderFailure::IdentityConflict);

    // The registration is still the original implementation.
    let binding = registry
        .bind("fixture-provider", "model-alpha")
        .expect("binding");
    // Round22: the declared implementation pin carries the exact script
    // digest — the scripted family prefix stays stable, the digest pins the
    // script content, the protocol implementation and the capabilities.
    assert!(
        binding
            .registration
            .implementation
            .starts_with("scripted-protocol-transport+"),
        "declared implementation: {}",
        binding.registration.implementation
    );
    assert_eq!(
        binding.identity().model_version,
        "1.0.0",
        "the registered model version is immutable"
    );
}

#[test]
fn old_runs_keep_their_binding_while_conflicting_registrations_are_refused() {
    let (mut runtime, alpha, beta) = runtime_with_two_models();
    let instance = runtime
        .instantiate("researcher-alpha", "1.0.0", "inst-a")
        .expect("instance");
    let session = runtime.open_session(&instance, "conv-a").expect("session");

    // Run one executes on the original binding.
    let first = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit 1");
    let progress = runtime
        .run_task_to_terminal(&session, &first, 16)
        .expect("run 1");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    let first_run_rows = runtime
        .adapter_calls()
        .iter()
        .filter(|call| call.run_id.as_deref() == Some(first.as_str()))
        .cloned()
        .collect::<Vec<_>>();

    // Conflicting registrations for the bound identity are refused, so a new
    // binding under the same (provider, model) key can never exist: the old
    // binding is the only one that can ever answer.
    let swapped = Arc::new(
        ScriptedProtocolTransport::new(
            provider("fixture-provider", "model-alpha", "9.9.9"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![final_turn("swapped")],
        )
        .with_repeat_last(),
    );
    let error = runtime
        .register_provider_transport(
            Arc::clone(&swapped) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect_err("version replacement refused");
    assert_eq!(error, af_composition::ProviderFailure::IdentityConflict);

    // Run two on the same definition still uses the original transport and
    // produces the original answer shape.
    let second = runtime
        .submit_task(&session, "research tides", Some("task-2"))
        .expect("submit 2");
    let progress = runtime
        .run_task_to_terminal(&session, &second, 16)
        .expect("run 2");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

    // The original transport served both runs; the refused transport served
    // none.
    assert_eq!(alpha.exchanges().len(), 2, "{:?}", alpha.exchanges());
    assert_eq!(
        beta.exchanges().len(),
        0,
        "beta was never bound to this harness"
    );
    assert_eq!(swapped.exchanges().len(), 0);

    // The call facts of run one are unchanged by everything that happened
    // after it: same rows, same outcomes, in the same order.
    let rows_now = runtime.adapter_calls();
    let first_rows_now: Vec<_> = rows_now
        .iter()
        .filter(|call| call.run_id.as_deref() == Some(first.as_str()))
        .collect();
    assert_eq!(first_rows_now.len(), first_run_rows.len());
    for (now, then) in first_rows_now.iter().zip(first_run_rows.iter()) {
        assert_eq!(now.outcome, then.outcome);
        assert_eq!(now.implementation_digest, then.implementation_digest);
    }
}
