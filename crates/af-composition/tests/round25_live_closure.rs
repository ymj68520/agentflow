//! Round25 live-closure acceptance units (goals §五 §六 §七 §八).
//!
//! Deterministic offline counterexamples and matrices for the Round25 P0
//! fixes: the strict Owner-authorization binding, the staged global request
//! ledger, the strict tool-argument protocol conversion, and the
//! chain-identity tool-result provenance. No network, no provider, no
//! fixture fallback. Temp files live only under the process temp directory.
//!
//! New dedicated target: it may run as a whole; no legacy target is
//! included.

use std::sync::Arc;

use af_composition::adapter::ModelAdapter;
use af_composition::{
    CredentialReference, LiveProviderGrant, LiveRequestLedger, ModelProtocolAdapter,
    ProviderToolDeclaration, adapter_digest,
};
use serde_json::json;

// ---------------------------------------------------------------------------
// §五 — the LiveProviderGrant binding refuses everything but the real grant
// ---------------------------------------------------------------------------

fn grant_file(name: &str, content: &str) -> std::path::PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!(
        "round25-grant-{name}-{}-{}.txt",
        std::process::id(),
        name.len()
    ));
    std::fs::write(&path, content).expect("write grant fixture");
    path
}

const VALID_GRANT: &str = concat!(
    "base_url=\"https://chat.cordapp.org/\"\n",
    "api_key=\"sk-round25-fixture-not-a-real-key\"\n",
    "model_id=\"deepseek_flash\"\n",
    "授权：无请求次数和调用次数以及费用限制。\n"
);

#[test]
fn grant_binding_accepts_the_owner_spelling_and_maps_the_wire_model() {
    let path = grant_file("valid", VALID_GRANT);
    let grant = LiveProviderGrant::open(path.to_str().expect("utf8 path")).expect("binding");
    assert_eq!(grant.wire_model_id(), "deepseek-flash");
    let (host, port, grant_path) = grant.bound_endpoint();
    assert_eq!(
        (host, port, grant_path),
        ("chat.cordapp.org", 443, "/v1/chat/completions")
    );
    assert_eq!(grant.max_requests(), 4);
    let evidence = grant.evidence();
    assert_eq!(evidence["owner_model_spelling"], "deepseek_flash");
    assert_eq!(evidence["credential_material"], "<redacted>");
    assert!(
        evidence["credential_sha256"].as_str().expect("sha").len() == 64,
        "only the credential digest surfaces"
    );
    assert!(
        !serde_json::to_string(&evidence)
            .expect("json")
            .contains("sk-round25-fixture"),
        "the credential material never enters the sanitized evidence"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn grant_binding_refuses_empty_wrong_and_nongranting_files() {
    // Empty file.
    let path = grant_file("empty", "   \n");
    let error = LiveProviderGrant::open(path.to_str().unwrap()).expect_err("empty refuses");
    assert_eq!(error.code(), "live_grant_empty");
    let _ = std::fs::remove_file(path);

    // Missing fields: the decision line alone is not a binding; a file
    // with decision and endpoint but no credential refuses as malformed.
    let path = grant_file(
        "missing",
        "base_url=\"https://chat.cordapp.org/\"\n\u{6388}\u{6743}\u{ff1a}\u{65e0}\u{9650}\u{3002}\n",
    );
    let error = LiveProviderGrant::open(path.to_str().unwrap()).expect_err("missing fields");
    assert_eq!(error.code(), "live_grant_malformed");
    let _ = std::fs::remove_file(path);

    // Another host is never the grant endpoint.
    let path = grant_file(
        "host",
        &VALID_GRANT.replace("chat.cordapp.org", "evil.example"),
    );
    let error = LiveProviderGrant::open(path.to_str().unwrap()).expect_err("foreign host");
    assert_eq!(error.code(), "live_grant_endpoint_mismatch");
    let _ = std::fs::remove_file(path);

    // Plain http refuses.
    let path = grant_file("http", &VALID_GRANT.replace("https://", "http://"));
    let error = LiveProviderGrant::open(path.to_str().unwrap()).expect_err("plain http");
    assert_eq!(error.code(), "live_grant_endpoint_mismatch");
    let _ = std::fs::remove_file(path);

    // An unknown model refuses: no new model, no re-discovery.
    let path = grant_file("model", &VALID_GRANT.replace("deepseek_flash", "gpt-9"));
    let error = LiveProviderGrant::open(path.to_str().unwrap()).expect_err("unknown model");
    assert_eq!(error.code(), "live_grant_model_unknown");
    let _ = std::fs::remove_file(path);

    // An empty credential refuses.
    let path = grant_file(
        "nokey",
        &VALID_GRANT.replace("sk-round25-fixture-not-a-real-key", ""),
    );
    let error = LiveProviderGrant::open(path.to_str().unwrap()).expect_err("empty key");
    assert_eq!(error.code(), "live_grant_credential_invalid");
    let _ = std::fs::remove_file(path);

    // A file without the grant decision line refuses.
    let path = grant_file(
        "nodecision",
        "base_url=\"https://chat.cordapp.org/\"\napi_key=\"sk-x\"\nmodel_id=\"deepseek_flash\"\n",
    );
    let error = LiveProviderGrant::open(path.to_str().unwrap()).expect_err("no decision");
    assert_eq!(error.code(), "live_grant_not_granted");
    let _ = std::fs::remove_file(path);

    // An expired explicit term refuses.
    let path = grant_file("expired", &format!("{VALID_GRANT}expires=\"2020-01-01\"\n"));
    let error = LiveProviderGrant::open(path.to_str().unwrap()).expect_err("expired");
    assert_eq!(error.code(), "live_grant_expired");
    let _ = std::fs::remove_file(path);

    // A missing file refuses as absent.
    let error =
        LiveProviderGrant::open("/nonexistent/round25-grant.txt").expect_err("missing file");
    assert_eq!(error.code(), "live_grant_absent");
}

// ---------------------------------------------------------------------------
// §六 — the staged global ledger
// ---------------------------------------------------------------------------

#[test]
fn ledger_in_flight_reservations_occupy_the_quota_before_any_wire_byte() {
    let ledger = LiveRequestLedger::with_cap(2);
    let first = ledger.reserve(64).expect("reserve 1");
    let second = ledger.reserve(64).expect("reserve 2");
    // The third reservation refuses: two slots are in flight, before any
    // of them was even marked sending.
    assert!(matches!(
        ledger.reserve(64),
        Err(af_composition::ProviderFailure::OverLimit { .. })
    ));
    assert_eq!(ledger.in_flight_requests(), 2);
    // Sending does not free the slot.
    ledger.mark_sending(&first).expect("sending");
    assert!(matches!(
        ledger.reserve(64),
        Err(af_composition::ProviderFailure::OverLimit { .. })
    ));
    // A provably-not-sent attempt releases its slot exactly once.
    ledger.mark_not_sent(&second).expect("not sent");
    assert_eq!(ledger.in_flight_requests(), 1);
    assert_eq!(ledger.executed_requests(), 0);
    let third = ledger.reserve(64).expect("the released slot is reusable");
    // Proving the first attempt sent consumes the executed budget: the cap
    // counts sent attempts plus the remaining in-flight slot.
    ledger.mark_sent(&first).expect("sent");
    assert!(matches!(
        ledger.reserve(64),
        Err(af_composition::ProviderFailure::OverLimit { .. })
    ));
    ledger
        .settle(
            &first,
            af_composition::LiveUsage::Reported {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
            },
            "http_200:stop",
            Some(100),
            Some("stop"),
            64,
        )
        .expect("settle");
    // Still exhausted: one executed attempt + one in-flight slot = cap 2.
    assert!(matches!(
        ledger.reserve(64),
        Err(af_composition::ProviderFailure::OverLimit { .. })
    ));
    ledger
        .settle(
            &third,
            af_composition::LiveUsage::NotSent,
            "connect_error",
            None,
            None,
            64,
        )
        .expect("settle the not-sent reservation");
    // After both settle, one slot is free again.
    let _fourth = ledger.reserve(64).expect("slot freed by settlements");
}

#[test]
fn ledger_mark_sent_is_exactly_once_and_cross_ledger_settlement_refuses() {
    let ledger = LiveRequestLedger::with_cap(4);
    let reservation = ledger.reserve(64).expect("reserve");
    ledger.mark_sending(&reservation).expect("sending");
    ledger.mark_sent(&reservation).expect("sent");
    // A second mark_sent refuses and never increments the counter again.
    assert!(ledger.mark_sent(&reservation).is_err());
    assert_eq!(ledger.executed_requests(), 1);
    // Marking not-sent after sent refuses: the stage machine is forward-only.
    assert!(ledger.mark_not_sent(&reservation).is_err());
    assert_eq!(ledger.executed_requests(), 1);
    // Settlement against a DIFFERENT authorization ledger refuses.
    let other = LiveRequestLedger::with_cap(4);
    assert!(
        other
            .settle(
                &reservation,
                af_composition::LiveUsage::Unreported,
                "http_200:stop",
                None,
                None,
                64
            )
            .is_err()
    );
    assert_eq!(other.settled_requests(), 0);
    // The owning ledger settles exactly once.
    ledger
        .settle(
            &reservation,
            af_composition::LiveUsage::Unreported,
            "response_timeout",
            None,
            None,
            64,
        )
        .expect("settle once");
    assert!(
        ledger
            .settle(
                &reservation,
                af_composition::LiveUsage::Unreported,
                "response_timeout",
                None,
                None,
                64
            )
            .is_err()
    );
    assert_eq!(ledger.settled_requests(), 1);
    assert_eq!(ledger.executed_requests(), 1);
    // Unknown conservative retention: the receipt keeps the full reserve.
    let row = &ledger.receipts()[0];
    assert_eq!(row.settlement, "unreported_retained");
    assert_eq!(row.settled_cost_micro_usd, row.reserved_cost_micro_usd);
}

#[test]
fn the_global_ledger_is_one_process_wide_instance_at_the_experiment_cap() {
    let global = LiveRequestLedger::global();
    let again = LiveRequestLedger::global();
    assert!(
        Arc::ptr_eq(&global, &again),
        "every caller shares the same authorization budget"
    );
    assert_eq!(global.cap(), 4, "the round's fixed experiment ceiling");
    assert_eq!(global.executed_requests(), 0);
}

// ---------------------------------------------------------------------------
// §七 — the strict tool-argument conversion on the real adapter path
// ---------------------------------------------------------------------------

fn declaration_with(params: serde_json::Value) -> ProviderToolDeclaration {
    ProviderToolDeclaration {
        name: "search".to_owned(),
        declaration_digest: "digest".to_owned(),
        parameter_schema: serde_json::Value::Null,
        json_schema: json!({
            "type": "object",
            "properties": params,
            "additionalProperties": false,
        }),
    }
}

#[test]
fn the_live_wire_declaration_carries_strict_json_schema() {
    let adapter = af_composition::OpenAiChatCompletionsLiveAdapter;
    let mut request = af_composition::ProviderRequest {
        identity: af_composition::ProviderIdentity {
            provider_id: "cordapp".to_owned(),
            model_id: "deepseek-flash".to_owned(),
            model_version: "grant-001-pinned".to_owned(),
            transport: "live-https".to_owned(),
        },
        messages: vec![af_composition::ProviderMessage::User {
            text: "task".to_owned(),
        }],
        tools: vec![declaration_with(json!({
            "query": {"type": "string", "minLength": 1},
            "tags": {"type": "array", "items": {"type": "string"}},
        }))],
        params: af_composition::ProviderRequestParams::default(),
        credential: CredentialReference::none(),
    };
    let wire = adapter.encode_request(&request).expect("encode");
    let schema = &wire["tools"][0]["function"]["parameters"];
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["properties"]["query"]["type"], "string");
    assert_eq!(schema["properties"]["tags"]["type"], "array");
    assert!(
        schema.get("params").is_none(),
        "the internal segment schema never reaches the wire"
    );
    // The internal parameter_schema field stays untouched on the
    // declaration (offline fixtures keep their contract); the wire uses
    // json_schema only.
    request.tools[0].parameter_schema = json!({"params": []});
    let wire = adapter.encode_request(&request).expect("encode");
    assert!(
        wire["tools"][0]["function"]["parameters"]
            .get("params")
            .is_none(),
        "the live adapter never sends the internal schema"
    );
}

#[test]
fn replayed_tool_call_arguments_reach_the_wire_as_json_objects() {
    // The canonical internal segment form decodes back to the JSON object
    // text the protocol expects — the model's own round-one arguments.
    assert_eq!(
        af_composition::wire_arguments_from_segments("query=tides"),
        "{\"query\":\"tides\"}"
    );
    // Escaped special characters survive the round trip exactly.
    assert_eq!(
        af_composition::wire_arguments_from_segments("query=a%3Bb%26c%25d"),
        "{\"query\":\"a;b&c%d\"}"
    );
    // Empty arguments replay as an empty object, never a bare segment
    // string.
    assert_eq!(af_composition::wire_arguments_from_segments(""), "{}");
}

// ---------------------------------------------------------------------------
// §八 — the chain-identity provenance binding
// ---------------------------------------------------------------------------

fn alias_observation() -> &'static str {
    "tide-table:query=tides"
}

fn alias_envelope() -> String {
    "action=tool&tool=search&args=query=tides".to_owned()
}

fn alias_proof_row(
    model_occurrence: &str,
    tool_occurrence: &str,
    tool_attempt: u32,
) -> af_composition::ObservationProvenance {
    af_composition::ObservationProvenance {
        run_id: "run-alias".to_owned(),
        model_component: "model-a".to_owned(),
        model_occurrence: model_occurrence.to_owned(),
        model_attempt: 1,
        model_node_id: "node-a".to_owned(),
        action_digest: adapter_digest(&json!(alias_envelope())),
        tool_occurrence: tool_occurrence.to_owned(),
        tool_node_id: "node-a-tool".to_owned(),
        tool_attempt,
        observation_digest: adapter_digest(&json!(alias_observation())),
    }
}

fn alias_request(occurrence: &str, context: &str) -> af_composition::ModelRequest {
    af_composition::ModelRequest {
        invocation_id: format!("node-a#1"),
        component: "model-a".to_owned(),
        agent_id: "node-a".to_owned(),
        task: "task".to_owned(),
        context: context.to_owned(),
        current_observation: None,
        historical_result: None,
        attempt: 1,
        occurrence: occurrence.to_owned(),
        capabilities: vec!["provider-model".to_owned()],
        conversation: "run-alias".to_owned(),
    }
}

/// The Round25 goal §八 counterexample through the real adapter: chain one
/// completes its tool but its observation round NEVER runs (the chain is
/// abandoned). Chain two of the same run and component emits the
/// byte-identical action and receives the byte-identical observation while
/// its own tool never completed. The Round23 digest-only matcher joined
/// chain one's record to chain two; the identity binding refuses it — and
/// only chain two's OWN completion, once it genuinely arrives, is consumed.
#[test]
fn a_completed_but_unconsumed_chain_record_is_never_consumed_by_a_successor_chain() {
    let evidence: af_composition::ObservationProvenanceLog =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut registry = af_composition::AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            af_composition::EchoToolAdapter::new("search", "1.0.0", "tide-table:")
                .expect("echo tool"),
        ))
        .expect("tool adapter");
    let definition = af_composition::ToolDefinition::from_value(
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
        &registry,
    )
    .expect("definition");
    let scripted = af_composition::ScriptedProtocolTransport::new(
        af_composition::ProviderIdentity {
            provider_id: "fixture-provider".to_owned(),
            model_id: "plan-model".to_owned(),
            model_version: "1.0.0".to_owned(),
            transport: "scripted".to_owned(),
        },
        Arc::new(af_composition::OpenAiStyleProtocolAdapter)
            as Arc<dyn af_composition::ModelProtocolAdapter>,
        vec![
            af_composition::WireTurn::Complete(af_composition::ProviderCompletionDraft {
                finish: af_composition::ProviderFinish::ToolUse,
                content: None,
                tool_calls: vec![af_composition::ProviderToolCall {
                    call_id: "call-chain-1".to_owned(),
                    tool: "search".to_owned(),
                    arguments: "query=tides".to_owned(),
                }],
            }),
            // Chain two's act: byte-identical action.
            af_composition::WireTurn::Complete(af_composition::ProviderCompletionDraft {
                finish: af_composition::ProviderFinish::ToolUse,
                content: None,
                tool_calls: vec![af_composition::ProviderToolCall {
                    call_id: "call-chain-2".to_owned(),
                    tool: "search".to_owned(),
                    arguments: "query=tides".to_owned(),
                }],
            }),
            af_composition::WireTurn::Complete(af_composition::ProviderCompletionDraft {
                finish: af_composition::ProviderFinish::Stop,
                content: Some("chain-2 done".to_owned()),
                tool_calls: Vec::new(),
            }),
        ],
    );
    let mut transports = af_composition::ProviderExecutionRegistry::new();
    transports
        .register(Arc::new(scripted) as Arc<dyn af_composition::ProviderTransport>)
        .expect("registration");
    let bound = transports
        .bind("fixture-provider", "plan-model")
        .expect("binding");
    let adapter = af_composition::ProviderTransportModelAdapter::new(
        bound,
        Arc::new(af_composition::OpenAiStyleProtocolAdapter)
            as Arc<dyn af_composition::ModelProtocolAdapter>,
        "provider-plan",
        "1.0.0",
        af_composition::ProviderModelConfig {
            system_prompt: "be deterministic".to_owned(),
            prompt_template: None,
            context_fields: Vec::new(),
            memory_snapshot: None,
            credential: CredentialReference::none(),
            max_response_bytes: None,
            timeout_ms: None,
            cancellable: false,
            tools: vec![af_composition::ProviderToolBinding {
                definition: Arc::new(definition),
            }],
        },
    )
    .expect("adapter")
    .with_observation_evidence(Arc::clone(&evidence));

    // Chain one acts; its tool genuinely completes and the record lands.
    let chain1_act = adapter.invoke(&alias_request("occ-chain-1", ""));
    let af_composition::ModelResponse::Action(action1) = chain1_act else {
        panic!("chain one must act: {chain1_act:?}");
    };
    assert_eq!(action1.to_envelope(), alias_envelope());
    evidence
        .lock()
        .expect("log")
        .push(alias_proof_row("occ-chain-1", "occ-chain-1-tool", 1));

    // Chain one's observation round NEVER runs. Chain two starts a fresh
    // chain (the fresh-turn reset takes the stale open call) and emits the
    // byte-identical action.
    let chain2_act = adapter.invoke(&alias_request("occ-chain-2", ""));
    let af_composition::ModelResponse::Action(action2) = chain2_act else {
        panic!("chain two must act: {chain2_act:?}");
    };
    assert_eq!(
        action2.to_envelope(),
        alias_envelope(),
        "the counterexample premise: byte-identical action envelopes"
    );

    // Chain two's observation round: chain one's completed-but-unconsumed
    // record must NOT be joined — the identity binding refuses it.
    let stale_alias = adapter.invoke(&alias_request(
        "occ-chain-2",
        &format!("obs={}", alias_observation()),
    ));
    assert_eq!(
        stale_alias,
        af_composition::ModelResponse::Fault(af_composition::AdapterFault::IllegalResponse),
        "a successor chain never consumes an older chain's unconsumed record"
    );

    // Chain two's OWN completion genuinely arrives: exactly that row is
    // consumed and the chain finalizes.
    evidence
        .lock()
        .expect("log")
        .push(alias_proof_row("occ-chain-2", "occ-chain-2-tool", 2));
    let chain2_done = adapter.invoke(&alias_request(
        "occ-chain-2",
        &format!("obs={}", alias_observation()),
    ));
    let af_composition::ModelResponse::Action(final_action) = chain2_done else {
        panic!("chain two finalizes on its own completion: {chain2_done:?}");
    };
    let af_composition::ModelAction::Final { answer } = final_action else {
        panic!("chain two's own completion finalizes: {final_action:?}");
    };
    assert_eq!(answer, "chain-2 done");
}
