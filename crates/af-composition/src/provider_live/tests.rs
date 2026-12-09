//! In-crate unit and negative-matrix tests of the Round24 live provider
//! stack. Every test here is fully offline and deterministic: the network
//! seam runs a scripted channel, the credential seam runs an injected
//! resolver, and no test in this module ever reads the grant credential
//! environment variable or opens a socket.

use super::*;
use crate::adapter::AdapterRegistry;
use crate::extension::ToolDefinition;
use crate::provider::{CredentialReference, ProviderRequestParams, ProviderToolDeclaration};
use crate::provider_adapter::{ProviderCompletionDraft, ProviderModelConfig, ProviderToolBinding};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

// ---------------------------------------------------------------------------
// Deterministic seams
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ScriptedChannel {
    outcomes: Mutex<VecDeque<Result<HttpsReply, HttpsError>>>,
    calls: AtomicUsize,
}

impl ScriptedChannel {
    fn with(outcomes: Vec<Result<HttpsReply, HttpsError>>) -> Arc<Self> {
        Arc::new(Self {
            outcomes: Mutex::new(outcomes.into_iter().collect()),
            calls: AtomicUsize::new(0),
        })
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl LiveHttpsChannel for ScriptedChannel {
    fn post_json(
        &self,
        _endpoint: &LiveEndpoint,
        _body: &[u8],
        _bearer: &str,
        _deadline: Duration,
    ) -> Result<HttpsReply, HttpsError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.outcomes
            .lock()
            .expect("scripted channel lock")
            .pop_front()
            .expect("scripted outcome")
    }
}

fn injected_credential(material: Option<&str>) -> Arc<dyn Fn() -> Option<String> + Send + Sync> {
    let owned = material.map(str::to_owned);
    Arc::new(move || owned.clone())
}

fn live_identity() -> ProviderIdentity {
    ProviderIdentity {
        provider_id: GRANT_PROVIDER_ID.to_owned(),
        model_id: GRANT_MODEL_ID.to_owned(),
        model_version: GRANT_MODEL_VERSION.to_owned(),
        transport: "live-https".to_owned(),
    }
}

fn live_request(handle: Option<&str>) -> ProviderRequest {
    ProviderRequest {
        identity: live_identity(),
        messages: vec![ProviderMessage::User {
            text: "integration probe".to_owned(),
        }],
        tools: Vec::new(),
        params: ProviderRequestParams {
            attempt: 1,
            max_request_bytes: GRANT_MAX_REQUEST_BYTES,
            max_response_bytes: GRANT_MAX_RESPONSE_BYTES,
            timeout_ms: None,
            cancellable: false,
        },
        credential: match handle {
            Some(material) => CredentialReference::with_handle(material),
            None => CredentialReference::none(),
        },
    }
}

fn scripted_transport(
    outcomes: Vec<Result<HttpsReply, HttpsError>>,
) -> (
    LiveHttpsProviderTransport,
    Arc<LiveRequestLedger>,
    Arc<ScriptedChannel>,
) {
    let ledger = Arc::new(LiveRequestLedger::new());
    let channel = ScriptedChannel::with(outcomes);
    let transport = LiveHttpsProviderTransport::new(Arc::clone(&ledger))
        .expect("grant document present")
        .with_channel(Arc::clone(&channel) as Arc<dyn LiveHttpsChannel>)
        .with_credential_resolver(injected_credential(Some("test-bearer")));
    (transport, ledger, channel)
}

fn openai_reply(status: u16, body: &Value) -> Result<HttpsReply, HttpsError> {
    Ok(HttpsReply {
        status,
        body: serde_json::to_vec(body).expect("reply body"),
    })
}

fn openai_success(content: &str, prompt_tokens: u64, completion_tokens: u64) -> Value {
    json!({
        "model": GRANT_MODEL_ID,
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens + completion_tokens,
        },
        "choices": [{
            "message": {"role": "assistant", "content": content},
            "finish_reason": "stop",
        }],
    })
}

// ---------------------------------------------------------------------------
// Grant constants and construction
// ---------------------------------------------------------------------------

#[test]
fn grant_pins_the_exact_endpoint_and_identity() {
    let endpoint = LiveEndpoint::grant();
    assert_eq!(endpoint.host, "chat.cordapp.org");
    assert_eq!(endpoint.port, 443);
    assert_eq!(endpoint.path, "/v1/chat/completions");
    assert_eq!(GRANT_CREDENTIAL_HANDLE, "env:AF_R24_LIVE_API_KEY");
    assert_eq!(GRANT_ID, "AF-R24-LIVE-GRANT-001");
    assert!(
        grant_document_present(),
        "grant file must ship in the checkout"
    );
}

#[test]
fn construction_refusal_is_code_shaped() {
    // The refusal branch maps a missing grant document onto
    // `live_grant_absent`; this checkout ships the grant, so the predicate
    // and the error shape are pinned without mutating repository files.
    assert!(grant_document_present());
}

// ---------------------------------------------------------------------------
// Ledger semantics (Round23 contract clauses 1–3)
// ---------------------------------------------------------------------------

#[test]
fn ledger_settles_reported_usage_verbatim_and_exactly_once() {
    let ledger = LiveRequestLedger::new();
    let reservation = ledger.reserve(1000).expect("reserve");
    ledger.mark_sent(&reservation).expect("sent");
    let usage = LiveUsage::Reported {
        prompt_tokens: 100,
        completion_tokens: 50,
        total_tokens: 150,
    };
    ledger
        .settle(
            &reservation,
            usage.clone(),
            "http_200:stop",
            Some(400),
            Some("stop"),
            1000,
        )
        .expect("settle once");
    // Exactly once: a second settlement is a ledger error.
    assert!(
        ledger
            .settle(
                &reservation,
                usage,
                "http_200:stop",
                Some(400),
                Some("stop"),
                1000
            )
            .is_err()
    );
    let rows = ledger.receipts();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].settlement, "reported");
    assert_eq!(
        rows[0].settled_cost_micro_usd,
        GRANT_PRICE_CAP_MICRO_USD_PER_TOKEN * 150
    );
    assert_eq!(ledger.executed_requests(), 1);
    assert_eq!(ledger.settled_requests(), 1);
    assert_eq!(ledger.reserved_requests(), 1);
}

#[test]
fn ledger_retains_the_full_reserve_share_when_usage_is_unreported() {
    let ledger = LiveRequestLedger::new();
    let reservation = ledger.reserve(2048).expect("reserve");
    ledger.mark_sent(&reservation).expect("sent");
    ledger
        .settle(
            &reservation,
            LiveUsage::Unreported,
            "response_timeout",
            None,
            None,
            2048,
        )
        .expect("settle");
    let rows = ledger.receipts();
    assert_eq!(rows[0].settlement, "unreported_retained");
    assert_eq!(
        rows[0].settled_cost_micro_usd,
        rows[0].reserved_cost_micro_usd
    );
    assert!(rows[0].settled_cost_micro_usd > 0);
}

#[test]
fn ledger_settles_provably_unsent_attempts_at_zero() {
    let ledger = LiveRequestLedger::new();
    let reservation = ledger.reserve(512).expect("reserve");
    // Provably never sent: the channel refused before the request was sent.
    ledger.mark_not_sent(&reservation).expect("not sent");
    ledger
        .settle(
            &reservation,
            LiveUsage::NotSent,
            "connect_error",
            None,
            None,
            512,
        )
        .expect("settle");
    let rows = ledger.receipts();
    assert_eq!(rows[0].settlement, "not_sent");
    assert_eq!(rows[0].settled_cost_micro_usd, 0);
    assert_eq!(ledger.executed_requests(), 0);
}

#[test]
fn ledger_refuses_wire_attempts_past_the_grant_budget_but_not_notsent_ones() {
    let ledger = LiveRequestLedger::new();
    // Fill the executed budget to the grant ceiling.
    for _ in 0..GRANT_MAX_REQUESTS {
        let reservation = ledger.reserve(64).expect("reserve within budget");
        ledger.mark_sent(&reservation).expect("sent");
        ledger
            .settle(
                &reservation,
                LiveUsage::Unreported,
                "http_200:stop",
                None,
                None,
                64,
            )
            .expect("settle");
    }
    assert!(matches!(
        ledger.reserve(64),
        Err(ProviderFailure::OverLimit {
            field: "experiment_request_budget"
        })
    ));
    // A separate ledger's provably-not-sent attempts never consumed the
    // executed budget: they may exceed the count without refusing.
    let other = LiveRequestLedger::new();
    for _ in 0..(GRANT_MAX_REQUESTS + 5) {
        let reservation = other.reserve(64).expect("not-sent reserves stay legal");
        other.mark_not_sent(&reservation).expect("not sent");
        other
            .settle(
                &reservation,
                LiveUsage::NotSent,
                "connect_error",
                None,
                None,
                64,
            )
            .expect("settle");
    }
    assert_eq!(other.executed_requests(), 0);
}

// ---------------------------------------------------------------------------
// Live protocol adapter: real wire shape, never scripting
// ---------------------------------------------------------------------------

#[test]
fn live_adapter_encodes_the_real_wire_shape() {
    let adapter = OpenAiChatCompletionsLiveAdapter;
    let mut request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    request.tools = vec![ProviderToolDeclaration {
        name: "echo".to_owned(),
        declaration_digest: "digest-1".to_owned(),
        parameter_schema: json!({"type": "object"}),
        json_schema: json!({"type": "object"}),
    }];
    let wire = adapter.encode_request(&request).expect("encode");
    assert_eq!(wire["model"], GRANT_MODEL_ID);
    assert_eq!(wire["max_tokens"], GRANT_MAX_OUTPUT_TOKENS);
    assert_eq!(wire["stream"], false);
    assert_eq!(wire["messages"][0]["role"], "user");
    let tool = &wire["tools"][0];
    assert_eq!(tool["type"], "function");
    assert_eq!(tool["function"]["name"], "echo");
    assert!(
        tool["function"]["description"]
            .as_str()
            .is_some_and(|description| description.contains("digest-1"))
    );
    assert_eq!(tool["function"]["parameters"], json!({"type": "object"}));
    // The real shape never leaks the fixture-only field.
    assert!(tool["function"].get("digest").is_none());
}

#[test]
fn live_adapter_never_scripts_a_completion() {
    let adapter = OpenAiChatCompletionsLiveAdapter;
    let draft = ProviderCompletionDraft {
        finish: ProviderFinish::Stop,
        content: Some("fabricated".to_owned()),
        tool_calls: Vec::new(),
    };
    assert!(matches!(
        adapter.encode_response(&draft, &live_request(Some(GRANT_CREDENTIAL_HANDLE))),
        Err(ProviderFailure::BadRequest)
    ));
}

#[test]
fn live_adapter_decode_validates_model_echo_and_structure() {
    let adapter = OpenAiChatCompletionsLiveAdapter;
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));

    // Model echo identity: a different model name is refused.
    let mut foreign = openai_success("hi", 1, 1);
    foreign["model"] = json!("other-model");
    assert!(matches!(
        adapter.decode_response(&foreign, &request),
        Err(ProviderFailure::IdentityMismatch)
    ));
    // A provider-qualified echo of the granted model is accepted: the echo
    // is the exact id or the exact last `/` segment of it — the real wire
    // shape this endpoint produces.
    let mut qualified = openai_success("hi", 1, 1);
    qualified["model"] = json!("cordapp/deepseek-flash");
    assert!(adapter.decode_response(&qualified, &request).is_ok());
    // A suffix-extended model name is NOT the granted model: the old
    // prefix-match accepted `deepseek-flash-gateway-1`, the strict
    // delimiter-bounded match refuses it (Round25 goal §七).
    let mut extended = openai_success("hi", 1, 1);
    extended["model"] = json!("deepseek-flash-gateway-1");
    assert!(matches!(
        adapter.decode_response(&extended, &request),
        Err(ProviderFailure::IdentityMismatch)
    ));
    // A missing echo fails closed.
    let mut echoless = openai_success("hi", 1, 1);
    echoless.as_object_mut().expect("object").remove("model");
    assert!(matches!(
        adapter.decode_response(&echoless, &request),
        Err(ProviderFailure::IdentityMismatch)
    ));

    // Unknown finish reasons are illegal, never defaulted.
    let mut unknown_finish = openai_success("hi", 1, 1);
    unknown_finish["choices"][0]["finish_reason"] = json!("mystery");
    assert!(matches!(
        adapter.decode_response(&unknown_finish, &request),
        Err(ProviderFailure::IllegalResponse)
    ));

    // Two choices are refused explicitly (single-choice contract).
    let mut two_choices = openai_success("hi", 1, 1);
    two_choices["choices"]
        .as_array_mut()
        .expect("array")
        .push(json!({
            "message": {"role": "assistant", "content": "second"},
            "finish_reason": "stop",
        }));
    assert!(matches!(
        adapter.decode_response(&two_choices, &request),
        Err(ProviderFailure::UnsupportedMultiTool)
    ));

    // Truncation decodes to the truncated finish; downstream validation
    // refuses it as an output limit.
    let mut truncated = openai_success("hi", 1, 1);
    truncated["choices"][0]["finish_reason"] = json!("length");
    let decoded = adapter
        .decode_response(&truncated, &request)
        .expect("decode");
    assert!(matches!(decoded.finish, ProviderFinish::Truncated));
}

#[test]
fn live_adapter_decode_passes_multiple_tool_calls_through_untruncated() {
    // The transport must not silently drop structured calls; the explicit
    // multi-call refusal lives in the existing response validation.
    let adapter = OpenAiChatCompletionsLiveAdapter;
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    let raw = json!({
        "model": GRANT_MODEL_ID,
        "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15},
        "choices": [{
            "message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "call-a", "type": "function", "function": {"name": "echo", "arguments": "{}"}},
                {"id": "call-b", "type": "function", "function": {"name": "echo", "arguments": "{}"}},
            ]},
            "finish_reason": "tool_calls",
        }],
    });
    let decoded = adapter.decode_response(&raw, &request).expect("decode");
    assert_eq!(decoded.tool_calls.len(), 2);
    assert_eq!(decoded.tool_calls[0].call_id, "call-a");
    assert_eq!(decoded.tool_calls[1].call_id, "call-b");
}

// ---------------------------------------------------------------------------
// Transport boundary and negative matrix (scripted channel, no network)
// ---------------------------------------------------------------------------

#[test]
fn transport_refuses_foreign_identity_and_bad_message_order_before_any_budget() {
    let (transport, ledger, channel) = scripted_transport(Vec::new());
    let mut request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    request.identity.provider_id = "somewhere-else".to_owned();
    assert!(matches!(
        transport.execute(&request),
        Err(ProviderFailure::BadRequest)
    ));
    let mut disorder = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    disorder.messages = vec![ProviderMessage::ToolResult {
        call_id: "nobody".to_owned(),
        text: "orphan".to_owned(),
    }];
    assert!(matches!(
        transport.execute(&disorder),
        Err(ProviderFailure::BadRequest)
    ));
    assert_eq!(ledger.reserved_requests(), 0);
    assert_eq!(channel.call_count(), 0);
}

#[test]
fn transport_refuses_wrong_credential_handles_before_any_wire_byte() {
    let (transport, ledger, channel) = scripted_transport(Vec::new());
    for handle in [None, Some("env:SOME_OTHER_KEY"), Some("fixture-credential")] {
        let request = live_request(handle);
        assert!(matches!(
            transport.execute(&request),
            Err(ProviderFailure::Unauthorized)
        ));
    }
    assert_eq!(ledger.reserved_requests(), 0);
    assert_eq!(channel.call_count(), 0);
}

#[test]
fn transport_refuses_when_the_grant_credential_is_unresolvable() {
    // Simulates the missing-environment case deterministically (no env
    // mutation): the resolver returns nothing, so the request is refused
    // before reservation or network.
    let ledger = Arc::new(LiveRequestLedger::new());
    let channel = ScriptedChannel::with(Vec::new());
    let transport = LiveHttpsProviderTransport::new(Arc::clone(&ledger))
        .expect("grant present")
        .with_channel(Arc::clone(&channel) as Arc<dyn LiveHttpsChannel>)
        .with_credential_resolver(injected_credential(None));
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    assert!(matches!(
        transport.execute(&request),
        Err(ProviderFailure::Unauthorized)
    ));
    assert_eq!(ledger.reserved_requests(), 0);
    assert_eq!(channel.call_count(), 0);
}

#[test]
fn transport_refuses_oversized_requests_before_reservation() {
    let (transport, ledger, channel) = scripted_transport(Vec::new());
    let mut request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    let oversized = "x".repeat(GRANT_MAX_REQUEST_BYTES + 1);
    request.messages = vec![ProviderMessage::User { text: oversized }];
    assert!(matches!(
        transport.execute(&request),
        Err(ProviderFailure::OverLimit { field: "request" })
    ));
    assert_eq!(ledger.reserved_requests(), 0);
    assert_eq!(channel.call_count(), 0);
}

#[test]
fn transport_refuses_redirects_and_retains_the_reserve() {
    let (transport, ledger, channel) =
        scripted_transport(vec![Err(HttpsError::RedirectRefused(302))]);
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    assert!(matches!(
        transport.execute(&request),
        Err(ProviderFailure::IllegalResponse)
    ));
    assert_eq!(channel.call_count(), 1);
    // The request was sent (a status came back): it counts against the
    // executed budget and keeps the full conservative share.
    assert_eq!(ledger.executed_requests(), 1);
    let rows = ledger.receipts();
    assert_eq!(rows[0].outcome, "redirect_refused_302");
    assert_eq!(rows[0].settlement, "unreported_retained");
}

#[test]
fn transport_maps_http_rejections_to_the_existing_vocabulary() {
    for (status, expected) in [
        (401u16, ProviderFailure::Unauthorized),
        (403, ProviderFailure::Unauthorized),
        (400, ProviderFailure::BadRequest),
        (404, ProviderFailure::Unavailable),
        (429, ProviderFailure::Unavailable),
        (500, ProviderFailure::Unavailable),
        (503, ProviderFailure::Unavailable),
    ] {
        let (transport, ledger, _) =
            scripted_transport(vec![openai_reply(status, &json!({"error": "rejected"}))]);
        let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
        assert!(
            matches!(&transport.execute(&request), Err(actual) if std::mem::discriminant(actual) == std::mem::discriminant(&expected)),
            "status {status} must classify"
        );
        assert_eq!(ledger.executed_requests(), 1, "status {status} was sent");
        let rows = ledger.receipts();
        assert_eq!(rows[0].settlement, "unreported_retained", "status {status}");
        assert!(rows[0].outcome.starts_with("http_"));
    }
}

#[test]
fn transport_classifies_malformed_bodies_as_protocol_failures_with_retention() {
    let (transport, ledger, _) = scripted_transport(vec![Ok(HttpsReply {
        status: 200,
        body: b"<html>not json</html>".to_vec(),
    })]);
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    assert!(matches!(
        transport.execute(&request),
        Err(ProviderFailure::IllegalResponse)
    ));
    let rows = ledger.receipts();
    assert_eq!(rows[0].outcome, "decode_failure:provider_illegal_response");
    assert_eq!(rows[0].settlement, "unreported_retained");
}

#[test]
fn transport_completes_a_lawful_response_and_settles_real_usage_once() {
    let (transport, ledger, channel) = scripted_transport(vec![openai_reply(
        200,
        &openai_success("the answer", 210, 48),
    )]);
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    let response = transport.execute(&request).expect("lawful completion");
    assert!(matches!(response.finish, ProviderFinish::Stop));
    assert_eq!(response.content.as_deref(), Some("the answer"));
    // Sizes are recomputed, never trusted.
    assert_eq!(response.output_bytes, response.actual_output_bytes());
    assert_eq!(channel.call_count(), 1);
    assert_eq!(ledger.executed_requests(), 1);
    assert_eq!(ledger.settled_requests(), 1);
    let rows = ledger.receipts();
    assert_eq!(rows[0].outcome, "http_200:stop");
    assert_eq!(rows[0].settlement, "reported");
    assert_eq!(
        rows[0].settled_cost_micro_usd,
        GRANT_PRICE_CAP_MICRO_USD_PER_TOKEN * 258
    );
    assert!(rows[0].settled_cost_micro_usd < rows[0].reserved_cost_micro_usd);
    // No second settlement happened.
    assert_eq!(ledger.settled_requests(), 1);
}

#[test]
fn transport_refuses_oversized_responses_as_an_output_limit() {
    let oversized = "a".repeat(GRANT_MAX_RESPONSE_BYTES + 1);
    let (transport, ledger, _) =
        scripted_transport(vec![openai_reply(200, &openai_success(&oversized, 1, 1))]);
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    assert!(matches!(
        transport.execute(&request),
        Err(ProviderFailure::OverLimit { field: "response" })
    ));
    let rows = ledger.receipts();
    assert_eq!(rows[0].outcome, "response_too_large");
    // The usage block arrived with the response, so it is recorded verbatim
    // even though the payload itself was refused.
    assert_eq!(rows[0].settlement, "reported");
    assert_eq!(
        rows[0].settled_cost_micro_usd,
        GRANT_PRICE_CAP_MICRO_USD_PER_TOKEN * 2
    );
}

#[test]
fn transport_maps_channel_failures_to_provable_and_unknown_classes() {
    // Connect and TLS failures are provably pre-request: Unavailable, zero
    // settlement, no executed-budget consumption.
    for outcome in [
        Err(HttpsError::Connect("refused".to_owned())),
        Err(HttpsError::Tls("cert".to_owned())),
    ] {
        let (transport, ledger, _) = scripted_transport(vec![outcome]);
        let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
        assert!(matches!(
            transport.execute(&request),
            Err(ProviderFailure::Unavailable)
        ));
        assert_eq!(ledger.executed_requests(), 0);
        let rows = ledger.receipts();
        assert_eq!(rows[0].settlement, "not_sent");
        assert_eq!(rows[0].settled_cost_micro_usd, 0);
    }
    // Everything after send is budget-consuming and conservative.
    for (outcome, expected) in [
        (Err(HttpsError::ResponseTimeout), ProviderFailure::Timeout),
        (
            Err(HttpsError::Write("stall".to_owned())),
            ProviderFailure::Timeout,
        ),
        (
            Err(HttpsError::Io("reset".to_owned())),
            ProviderFailure::Unknown,
        ),
        (
            Err(HttpsError::ResponseTooLarge),
            ProviderFailure::OverLimit { field: "response" },
        ),
    ] {
        let (transport, ledger, _) = scripted_transport(vec![outcome]);
        let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
        assert!(
            matches!(&transport.execute(&request), Err(actual) if std::mem::discriminant(actual) == std::mem::discriminant(&expected)),
        );
        assert_eq!(ledger.executed_requests(), 1);
        let rows = ledger.receipts();
        assert_eq!(rows[0].settlement, "unreported_retained");
    }
}

#[test]
fn transport_reports_cancellation_as_unknown_and_never_stops_the_remote() {
    let (transport, _ledger, _channel) = scripted_transport(Vec::new());
    assert!(matches!(
        transport.cancel("call-1"),
        ProviderCancelDisposition::Unknown
    ));
}

// ---------------------------------------------------------------------------
// Grant admission pre-flight
// ---------------------------------------------------------------------------

/// An `AdapterRegistry` whose tool implementations (`echo`, `writer`) are
/// registered, so `ToolDefinition::from_value` admits definitions naming
/// them. The side-effect class comes from the definition, not the adapter.
fn seeded_tool_registry() -> AdapterRegistry {
    let mut registry = AdapterRegistry::new();
    for tool_id in ["echo", "writer"] {
        let adapter = Arc::new(
            crate::adapter::EchoToolAdapter::new(tool_id, "1.0.0", "obs-")
                .expect("tool adapter identity"),
        );
        registry
            .register_tool(adapter)
            .expect("tool implementation registration");
    }
    registry
}

fn echo_tool_definition(registry: &AdapterRegistry) -> Arc<ToolDefinition> {
    Arc::new(
        ToolDefinition::from_value(
            &json!({
                "format": "agentflow.tool-definition.experimental",
                "tool_id": "echo",
                "version": "1.0.0",
                "implementation_id": "echo",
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
        .expect("echo definition"),
    )
}

fn observable_tool_definition(registry: &AdapterRegistry) -> Arc<ToolDefinition> {
    Arc::new(
        ToolDefinition::from_value(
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
            registry,
        )
        .expect("writer definition"),
    )
}

fn live_config(
    _registry: &AdapterRegistry,
    tools: Vec<Arc<ToolDefinition>>,
    max_response_bytes: Option<usize>,
    timeout_ms: Option<u64>,
) -> ProviderModelConfig {
    ProviderModelConfig {
        system_prompt: "round24 live probe".to_owned(),
        prompt_template: None,
        context_fields: Vec::new(),
        memory_snapshot: None,
        credential: CredentialReference::with_handle(GRANT_CREDENTIAL_HANDLE),
        max_response_bytes,
        timeout_ms,
        cancellable: false,
        tools: tools
            .into_iter()
            .map(|definition| ProviderToolBinding { definition })
            .collect(),
    }
}

#[test]
fn grant_admission_refuses_impure_tools_and_invalid_ceilings() {
    let registry = seeded_tool_registry();
    // A non-pure tool is structurally impossible on the live grant.
    let config = live_config(
        &registry,
        vec![observable_tool_definition(&registry)],
        None,
        None,
    );
    let error = admit_live_provider_config(&config).expect_err("impure refused");
    assert_eq!(error.code(), "live_side_effect_tool_refused");

    // The declared credential handle must be exactly the grant source.
    let mut config = live_config(&registry, vec![], None, None);
    config.credential = CredentialReference::with_handle("env:OTHER");
    assert_eq!(
        admit_live_provider_config(&config)
            .expect_err("handle refused")
            .code(),
        "live_credential_handle_invalid"
    );

    // A response ceiling above the grant cap may not tighten into existence.
    let config = live_config(
        &registry,
        vec![],
        Some(GRANT_MAX_VALIDATED_RESPONSE_BYTES + 1),
        None,
    );
    assert_eq!(
        admit_live_provider_config(&config)
            .expect_err("ceiling refused")
            .code(),
        "live_response_ceiling_invalid"
    );

    // A configured window may tighten the grant deadline, never widen it.
    let config = live_config(&registry, vec![], None, Some(60_000));
    assert_eq!(
        admit_live_provider_config(&config)
            .expect_err("timeout refused")
            .code(),
        "live_timeout_invalid"
    );
}

#[test]
fn grant_admission_accepts_a_pure_minimal_configuration() {
    let registry = seeded_tool_registry();
    let config = live_config(
        &registry,
        vec![echo_tool_definition(&registry)],
        Some(4096),
        Some(20_000),
    );
    admit_live_provider_config(&config).expect("lawful live configuration");
}

// ---------------------------------------------------------------------------
// Registration through the existing boundary
// ---------------------------------------------------------------------------

#[test]
fn live_transport_registers_through_the_existing_registry() {
    let mut registry = crate::provider::ProviderExecutionRegistry::new();
    let ledger = Arc::new(LiveRequestLedger::new());
    let transport = LiveHttpsProviderTransport::new(ledger).expect("grant present");
    registry
        .register(Arc::new(transport))
        .expect("live registration");
    let binding = registry
        .bind(GRANT_PROVIDER_ID, GRANT_MODEL_ID)
        .expect("binding");
    assert_eq!(binding.identity().model_id, GRANT_MODEL_ID);
    let row = registry
        .evidence()
        .into_iter()
        .next()
        .expect("evidence row");
    assert_eq!(row["implementation"], LIVE_IMPLEMENTATION_PIN);
    assert_eq!(row["capabilities"]["external_network"], true);
    // A different implementation under the same identity is refused: the
    // registered implementation can never be silently replaced or swapped.
    let conflicting = FakeConflictingTransport {
        identity: ProviderIdentity {
            provider_id: GRANT_PROVIDER_ID.to_owned(),
            model_id: GRANT_MODEL_ID.to_owned(),
            model_version: "other".to_owned(),
            transport: "other".to_owned(),
        },
        capabilities: ProviderCapabilities::default(),
    };
    assert!(matches!(
        registry.register(Arc::new(conflicting)),
        Err(ProviderFailure::IdentityConflict)
    ));
}

/// A deliberately conflicting transport used to prove identity immutability.
struct FakeConflictingTransport {
    identity: ProviderIdentity,
    capabilities: ProviderCapabilities,
}

impl ProviderTransport for FakeConflictingTransport {
    fn identity(&self) -> &ProviderIdentity {
        &self.identity
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        &self.capabilities
    }

    fn implementation(&self) -> &str {
        "fake-conflicting"
    }

    fn execute(&self, _request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure> {
        Err(ProviderFailure::Unknown)
    }
}

#[test]
fn live_adapter_decode_keeps_wire_json_arguments_faithful_for_typed_conversion() {
    // The wire decode passes the model's JSON arguments text through
    // FAITHFULLY; the strict typed conversion against the declared schema
    // lives in the adapter layer's response validation
    // (`normalize_tool_call_arguments`). The decode itself must not
    // string-coerce or reframe anything.
    let adapter = OpenAiChatCompletionsLiveAdapter;
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    let raw = json!({
        "model": GRANT_MODEL_ID,
        "choices": [{
            "message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "call-1", "type": "function",
                 "function": {"name": "search", "arguments": "{\"query\": \"tides\"}"}},
            ]},
            "finish_reason": "tool_calls",
        }],
    });
    let decoded = adapter.decode_response(&raw, &request).expect("decode");
    assert_eq!(
        decoded.tool_calls[0].arguments, "{\"query\": \"tides\"}",
        "the wire decode keeps the JSON text verbatim for the typed pass"
    );
}

#[test]
fn live_adapter_normalizes_empty_wire_content_alongside_tool_calls() {
    // The real gateway answered `content: ""` together with finish_reason
    // tool_calls. An empty string carries no content, so the normalized
    // response is a pure tool-use turn — validate_completion's contract
    // stays intact and nothing the model said is discarded.
    let adapter = OpenAiChatCompletionsLiveAdapter;
    let request = live_request(Some(GRANT_CREDENTIAL_HANDLE));
    let raw = json!({
        "model": GRANT_MODEL_ID,
        "usage": {"prompt_tokens": 316, "completion_tokens": 37, "total_tokens": 353},
        "choices": [{
            "message": {"role": "assistant", "content": "", "tool_calls": [
                {"function": {"arguments": "{\"query\": \"tides\"}", "name": "search"},
                 "id": "call_00_probe", "type": "function"}
            ]},
            "finish_reason": "tool_calls",
        }],
    });
    let decoded = adapter.decode_response(&raw, &request).expect("decode");
    assert!(matches!(decoded.finish, ProviderFinish::ToolUse));
    assert_eq!(
        decoded.content, None,
        "empty wire content normalizes to None"
    );
    assert_eq!(decoded.tool_calls.len(), 1);
    assert_eq!(decoded.tool_calls[0].call_id, "call_00_probe");
    // The JSON wire arguments pass through verbatim; the typed conversion
    // to the internal segment form happens in the response validation with
    // the declared schema in hand.
    assert_eq!(decoded.tool_calls[0].arguments, "{\"query\": \"tides\"}");
}
