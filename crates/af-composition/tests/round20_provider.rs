//! Round20 provider-agnostic execution and capability contract: request and
//! response normalization, structured tool calls, classifiable failures,
//! declared ceilings, honest capability declarations and an opaque credential
//! reference — all validated through the offline deterministic fixture
//! transport. A new provider implementation registers behind the contract
//! without touching the core handler dispatch, the compiler or the reducer.
//! No network is used and no external service connection is claimed. New
//! dedicated target: it may run as a whole; no legacy target is included.

use std::sync::Arc;

use af_composition::provider::{
    CredentialReference, FixtureProviderTransport, FixtureScript, ProviderCapabilities,
    ProviderExecutionRegistry, ProviderFailure, ProviderFinish, ProviderIdentity, ProviderMessage,
    ProviderRequest, ProviderRequestParams, ProviderToolDeclaration, ProviderTransport,
};
use serde_json::json;

fn identity() -> ProviderIdentity {
    ProviderIdentity {
        provider_id: "fixture-provider".to_owned(),
        model_id: "fixture-model".to_owned(),
        model_version: "1.0.0".to_owned(),
        transport: "fixture".to_owned(),
    }
}

fn request(tools: &[&str], credential: CredentialReference) -> ProviderRequest {
    ProviderRequest {
        identity: identity(),
        messages: vec![
            ProviderMessage::System {
                text: "be deterministic".to_owned(),
            },
            ProviderMessage::User {
                text: "research tides".to_owned(),
            },
            ProviderMessage::ToolResult {
                call_id: "fixture-call-0".to_owned(),
                text: "obs=executed".to_owned(),
            },
        ],
        tools: tools
            .iter()
            .map(|tool| ProviderToolDeclaration {
                name: (*tool).to_owned(),
                declaration_digest: af_composition::adapter::adapter_digest(&json!(tool)),
                parameter_schema: serde_json::Value::Null,
                json_schema: serde_json::Value::Null,
            })
            .collect(),
        params: ProviderRequestParams {
            attempt: 1,
            max_request_bytes: 64 * 1024,
            max_response_bytes: 64 * 1024,
            timeout_ms: None,
            cancellable: false,
        },
        credential,
    }
}

#[test]
fn fixture_transport_normalizes_requests_and_structured_calls_offline() {
    let transport = FixtureProviderTransport::new(identity(), FixtureScript::Normal);
    // No tool declarations: a normal stop with normalized content.
    let response = transport
        .execute(&request(&[], CredentialReference::none()))
        .expect("normalized response");
    assert_eq!(response.finish, ProviderFinish::Stop);
    assert_eq!(
        response.content.as_deref(),
        Some("echo:research tides"),
        "the response normalizes the last user turn"
    );
    assert!(response.tool_calls.is_empty());
    assert_eq!(response.identity, identity());

    // Declared tools produce structured calls for exactly the declared tools.
    let response = transport
        .execute(&request(&["search"], CredentialReference::none()))
        .expect("structured response");
    assert_eq!(response.finish, ProviderFinish::ToolUse);
    assert_eq!(response.content, None);
    assert_eq!(response.tool_calls.len(), 1);
    assert_eq!(response.tool_calls[0].tool, "search");
    assert!(response.tool_calls[0].call_id.starts_with("fixture-call-"));
    // Capability declaration stays honest: offline, no streaming.
    let capabilities = transport.capabilities();
    assert!(!capabilities.external_network);
    assert!(!capabilities.streaming);
    assert!(capabilities.structured_tool_calls);
}

#[test]
fn declared_ceilings_truncate_and_classify_failures() {
    // Truncation honors the declared ceiling and reports the truncated finish.
    let tight = ProviderCapabilities {
        max_request_bytes: 64 * 1024,
        max_response_bytes: 5,
        ..ProviderCapabilities::default()
    };
    let transport = FixtureProviderTransport::new(identity(), FixtureScript::Truncate(64))
        .with_capabilities(tight);
    let response = transport
        .execute(&request(&[], CredentialReference::none()))
        .expect("truncated response");
    assert_eq!(response.finish, ProviderFinish::Truncated);
    assert!(response.output_bytes <= 5);

    // An over-limit request is classified, not silently clamped.
    let tiny = ProviderCapabilities {
        max_request_bytes: 4,
        ..ProviderCapabilities::default()
    };
    let transport =
        FixtureProviderTransport::new(identity(), FixtureScript::Normal).with_capabilities(tiny);
    let error = transport
        .execute(&request(&[], CredentialReference::none()))
        .expect_err("over-limit request");
    assert_eq!(error, ProviderFailure::OverLimit { field: "request" });
    assert_eq!(error.adapter_fault().code(), "adapter_output_limit");

    // Scripted classifiable failures keep their identity.
    let transport =
        FixtureProviderTransport::new(identity(), FixtureScript::Fail(ProviderFailure::Timeout));
    let error = transport
        .execute(&request(&[], CredentialReference::none()))
        .expect_err("scripted timeout");
    assert_eq!(error, ProviderFailure::Timeout);
    assert_eq!(error.adapter_fault().code(), "adapter_timeout");
}

#[test]
fn illegal_tool_calls_and_credential_policy_are_refused() {
    // A structurally illegal tool call is produced as evidence and the caller
    // validates it against its declarations.
    let transport = FixtureProviderTransport::new(identity(), FixtureScript::IllegalToolCall);
    let response = transport
        .execute(&request(&[], CredentialReference::none()))
        .expect("illegal call response");
    assert_eq!(response.finish, ProviderFinish::ToolUse);
    assert_eq!(response.tool_calls[0].tool, "undeclared_tool");
    assert!(
        !response.tool_calls.iter().any(|call| call.tool == "search"),
        "the illegal call does not impersonate a declared tool"
    );

    // A foreign identity is refused before anything is converted.
    let transport = FixtureProviderTransport::new(identity(), FixtureScript::Normal);
    let mut foreign = request(&[], CredentialReference::none());
    foreign.identity.provider_id = "someone-else".to_owned();
    let error = transport.execute(&foreign).expect_err("foreign identity");
    assert_eq!(error, ProviderFailure::BadRequest);

    // The credential interface is opaque: a present-but-unregistered handle
    // is refused, and the evidence form never carries the material.
    let transport = FixtureProviderTransport::new(identity(), FixtureScript::Normal);
    let error = transport
        .execute(&request(
            &[],
            CredentialReference::with_handle("real-secret-material"),
        ))
        .expect_err("unregistered credential");
    assert_eq!(error, ProviderFailure::Unauthorized);
    let accepted = transport
        .execute(&request(
            &[],
            CredentialReference::with_handle("fixture-credential"),
        ))
        .expect("declared fixture credential");
    assert_eq!(accepted.finish, ProviderFinish::Stop);
    let reference = CredentialReference::with_handle("fixture-credential");
    let evidence = reference.evidence();
    assert_eq!(evidence["material_stored"], json!(false));
    assert!(
        evidence["handle_digest"].as_str().is_some(),
        "only a digest is retained, never the handle itself"
    );
    assert!(!evidence.to_string().contains("fixture-credential"));
}

#[test]
fn a_new_provider_registers_without_core_changes_and_stays_swappable() {
    let mut registry = ProviderExecutionRegistry::new();
    let normal = Arc::new(FixtureProviderTransport::new(
        identity(),
        FixtureScript::Normal,
    ));
    registry.register(normal).expect("first registration");
    assert_eq!(registry.provider_ids(), vec!["fixture-provider".to_owned()]);

    // Round21 identity closure: the same provider may legitimately serve a
    // second model (multi-model providers are explicit registrations), but
    // the same (provider id, model id) key can never change identity: a
    // different model version or transport token under the same key is an
    // identity conflict, so a provider can never be silently swapped.
    let mut second_model = identity();
    second_model.model_id = "other-model".to_owned();
    registry
        .register(Arc::new(FixtureProviderTransport::new(
            second_model,
            FixtureScript::Normal,
        )))
        .expect("second model of the same provider");
    let mut replaced = identity();
    replaced.model_version = "2.0.0".to_owned();
    let swapped = Arc::new(FixtureProviderTransport::new(
        replaced,
        FixtureScript::Normal,
    ));
    let error = registry.register(swapped).expect_err("identity conflict");
    assert_eq!(error, ProviderFailure::IdentityConflict);
    let mut renamed = identity();
    renamed.transport = "other-transport".to_owned();
    let error = registry
        .register(Arc::new(FixtureProviderTransport::new(
            renamed,
            FixtureScript::Normal,
        )))
        .expect_err("transport token conflict");
    assert_eq!(error, ProviderFailure::IdentityConflict);
    assert_eq!(registry.model_ids("fixture-provider").len(), 2);

    // A second provider joins alongside; resolution stays exact.
    let mut second = identity();
    second.provider_id = "second-provider".to_owned();
    let second_identity = second.clone();
    registry
        .register(Arc::new(FixtureProviderTransport::new(
            second,
            FixtureScript::Fail(ProviderFailure::Unavailable),
        )))
        .expect("second registration");
    assert_eq!(registry.provider_ids().len(), 2);
    let resolved = registry.resolve("second-provider").expect("resolve");
    let error = resolved
        .transport()
        .execute(&ProviderRequest {
            identity: second_identity,
            messages: vec![ProviderMessage::User {
                text: "hi".to_owned(),
            }],
            tools: Vec::new(),
            params: ProviderRequestParams::default(),
            credential: CredentialReference::none(),
        })
        .expect_err("scripted unavailability");
    assert_eq!(error, ProviderFailure::Unavailable);

    // The registry evidence names capabilities and identities without
    // claiming any external service. Three registrations: two models of the
    // first provider plus the second provider's single model.
    let rows = registry.evidence();
    assert_eq!(rows.len(), 3);
    for row in &rows {
        assert_eq!(row["capabilities"]["external_network"], json!(false));
        assert_eq!(row["identity"]["external_service"], json!(false));
    }
    // The cancel report exists and stays honest for the in-process fixture.
    // A multi-model provider no longer resolves by provider id alone.
    let first = registry
        .bind("fixture-provider", "fixture-model")
        .expect("exact model binding");
    assert_eq!(
        first.transport().cancel("unknown-call"),
        af_composition::provider::ProviderCancelDisposition::NotPending
    );
    assert!(
        registry.resolve("fixture-provider").is_none(),
        "a multi-model provider never resolves by provider id alone"
    );
}
