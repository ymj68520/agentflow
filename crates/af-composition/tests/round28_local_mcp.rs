//! Round28 fixed local MCP contract and one bounded live-process acceptance.
//! Only `live_fixed_stdio_server_executes_two_pure_tools_and_closes` starts a
//! process. All other tests are pure and never consume a live tools/call slot.

use af_composition::{
    AdapterFault, AdapterRegistry, McpLocalExperiment, McpLocalServerState, ToolAdapter,
    ToolRequest, ToolResult, active_local_mcp_processes, expected_tool_declarations,
    handle_fixed_server_message, verify_fixed_owner_grant, verify_fixed_server_binary,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn encoded(value: &str) -> String {
    af_composition::extension::encode_param_value_segment(value)
}

fn observation(result: ToolResult) -> Value {
    let ToolResult::Observation { observation } = result else {
        panic!("fixed MCP tool must return an observation");
    };
    let outer: Value = serde_json::from_str(observation.strip_prefix("json:").expect("outer json"))
        .expect("outer observation JSON");
    let text = outer["text"].as_str().expect("nested local text");
    serde_json::from_str(text.strip_prefix("json:").expect("inner json"))
        .expect("inner observation JSON")
}

#[test]
fn persisted_owner_grant_matches_the_declared_marker_scoped_digest() {
    verify_fixed_owner_grant().expect("exact marker-scoped Owner authorization bytes");
}

#[test]
fn fixed_server_state_admits_only_the_pinned_lifecycle_and_two_schemas() {
    let declarations = expected_tool_declarations();
    assert_eq!(declarations.len(), 2);
    assert_eq!(declarations[0]["name"], "text_search");
    assert_eq!(declarations[1]["name"], "validate_compare");
    assert!(af_composition::MCP_LOCAL_MAX_MESSAGE_BYTES <= 64 * 1024);
    assert_eq!(af_composition::MCP_LOCAL_MAX_TOOL_CALLS, 16);
    assert_eq!(af_composition::MCP_LOCAL_CALL_TIMEOUT.as_secs(), 5);

    let mut state = McpLocalServerState::default();
    let initialized = handle_fixed_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0", "id": "init", "method": "initialize",
            "params": {
                "protocolVersion": af_composition::MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "af-round28-local-adapter", "version": "1.0.0"}
            }
        }),
    )
    .expect("initialize")
    .expect("initialize response");
    assert_eq!(
        initialized["result"]["serverInfo"]["name"],
        "round28-local-data"
    );
    assert_eq!(
        handle_fixed_server_message(
            &mut state,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        )
        .expect("initialized notification"),
        None
    );
    let listed = handle_fixed_server_message(
        &mut state,
        &json!({"jsonrpc": "2.0", "id": "list", "method": "tools/list", "params": {}}),
    )
    .expect("discovery")
    .expect("discovery response");
    assert_eq!(listed["result"]["tools"], json!(declarations));
    let closed = handle_fixed_server_message(
        &mut state,
        &json!({"jsonrpc": "2.0", "id": "close", "method": "shutdown", "params": {}}),
    )
    .expect("shutdown")
    .expect("shutdown response");
    assert_eq!(closed["result"], json!({"closed": true}));
    assert!(state.is_closing());
    assert_eq!(state.tool_calls(), 0);
    assert!(
        handle_fixed_server_message(
            &mut state,
            &json!({"jsonrpc": "2.0", "id": "late", "method": "tools/list", "params": {}}),
        )
        .is_err()
    );
}

#[test]
fn fixed_server_rejects_changed_identity_and_unknown_tool_without_data_access() {
    let mut state = McpLocalServerState::default();
    let wrong = handle_fixed_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0", "id": "init", "method": "initialize",
            "params": {"protocolVersion": "other", "capabilities": {}, "clientInfo": {}}
        }),
    );
    assert_eq!(
        wrong.expect_err("wrong identity").code(),
        "mcp_protocol_rejected"
    );
    let unknown = handle_fixed_server_message(
        &mut state,
        &json!({"jsonrpc": "2.0", "id": "x", "method": "tools/call", "params": {}}),
    );
    assert!(unknown.is_err(), "call before initialization is refused");
    assert_eq!(state.tool_calls(), 0);
}

#[test]
fn oversized_server_response_degrades_to_a_bounded_null_id_error() {
    let encoded = af_composition::mcp_local::encode_fixed_server_response(&json!({
        "jsonrpc": "2.0",
        "id": "x".repeat(70_000),
        "error": {"code": -32600, "message": "rejected"}
    }))
    .expect("bounded fallback");
    assert!(encoded.len() + 1 <= 64 * 1024);
    let decoded: Value = serde_json::from_slice(&encoded).expect("fallback JSON");
    assert_eq!(decoded["id"], Value::Null);
    assert_eq!(decoded["error"]["code"], -32002);
    let valid_id = af_composition::mcp_local::encode_fixed_server_response(&json!({
        "jsonrpc": "2.0", "id": "bounded-call",
        "result": {"content": [{"type": "text", "text": "x".repeat(70_000)}]}
    }))
    .expect("bounded valid-id fallback");
    let decoded: Value = serde_json::from_slice(&valid_id).expect("valid-id fallback JSON");
    assert_eq!(decoded["id"], "bounded-call");
    assert_eq!(decoded["error"]["code"], -32002);
}

#[test]
fn studio_registration_cannot_supply_a_program_or_launch_options() {
    let mut manager = af_composition::SessionManager::load().expect("session manager");
    let created = manager.dispatch(&json!({
        "request_id": "create", "op": "session.create",
        "params": {"session_id": "round28-pure"}
    }));
    assert_eq!(created["ok"], true);
    let rejected = manager.dispatch(&json!({
        "request_id": "mcp", "op": "studio.mcp.local.register",
        "params": {
            "session_id": "round28-pure",
            "binary_path": "/bin/anything",
            "arguments": ["--anything"],
            "environment": {"PATH": "anything"}
        }
    }));
    assert_eq!(rejected["ok"], false);
    assert_eq!(rejected["error"]["code"], "mcp_request_rejected");
    let status = manager.dispatch(&json!({
        "request_id": "status", "op": "studio.mcp.local.status",
        "params": {"session_id": "round28-pure"}
    }));
    assert_eq!(status["ok"], true);
    assert_eq!(status["data"]["enabled"], false);
    assert_eq!(status["data"]["external_network"], false);
    manager.shutdown();
}

#[test]
fn live_fixed_stdio_server_executes_two_pure_tools_and_closes() {
    verify_fixed_owner_grant().expect("exact Owner source");
    assert_eq!(active_local_mcp_processes(), 0);
    assert_eq!(
        verify_fixed_server_binary(&"0".repeat(64))
            .expect_err("wrong digest cannot admit the fixed binary")
            .code(),
        "mcp_binary_rejected"
    );

    let mut registry = AdapterRegistry::new();
    let experiment = McpLocalExperiment::connect_fixed(&mut registry).expect("one live server");
    assert_eq!(active_local_mcp_processes(), 1);
    assert_eq!(
        registry.tool_len(),
        1,
        "one shared live adapter implementation"
    );
    assert_eq!(experiment.admissions.len(), 2);
    let second = McpLocalExperiment::connect_fixed(&mut registry);
    assert!(matches!(second, Err(ref failure) if failure.code() == "mcp_process_limit"));
    assert_eq!(active_local_mcp_processes(), 1);

    let admissions = experiment
        .admissions
        .iter()
        .map(|admission| (admission.tool_name.as_str(), admission))
        .collect::<BTreeMap<_, _>>();
    let search = admissions["text_search"];
    let search_request = ToolRequest {
        invocation_id: "round28-search-1".to_owned(),
        component: "search-tool".to_owned(),
        tool: search.definition.tool_id.clone(),
        args: format!(
            "text={};query={};ignore_case=true;max_results=2",
            encoded("harbor log\n港口日志：北泊位开放\n山地记录"),
            encoded("港口")
        ),
        context: String::new(),
        attempt: 1,
    };
    let first = experiment.adapter.invoke(&search_request);
    let first = observation(first);
    assert_eq!(first["count"], 1);
    assert_eq!(first["matches"][0]["line"], 2);
    assert_eq!(first["matches"][0]["text"], "港口日志：北泊位开放");
    let repeated = observation(experiment.adapter.invoke(&search_request));
    assert_eq!(repeated, first, "same admitted input is deterministic");

    let compare = admissions["validate_compare"];
    let left = "json:{\"records\":[{\"score\":7}],\"title\":\"港口\"}";
    let right = "json:{\"records\":[{\"score\":8}],\"title\":\"港口\"}";
    let compare_request = ToolRequest {
        invocation_id: "round28-compare-1".to_owned(),
        component: "compare-tool".to_owned(),
        tool: compare.definition.tool_id.clone(),
        args: format!(
            "left={};right={};parse_json=true;required={}",
            encoded(left),
            encoded(right),
            encoded("json:[{\"path\":\"/records\",\"type\":\"array\"}]")
        ),
        context: String::new(),
        attempt: 1,
    };
    let compared = observation(experiment.adapter.invoke(&compare_request));
    assert_eq!(compared["valid"], true);
    assert_eq!(compared["equal"], false);
    assert_eq!(compared["differences"], json!(["/records/0/score"]));

    let before_rejection = experiment.adapter.status()["tool_calls_attempted"]
        .as_u64()
        .expect("call count");
    assert_eq!(before_rejection, 3);
    let mut illegal = search_request.clone();
    illegal.args.push_str(";shell=anything");
    assert_eq!(
        experiment.adapter.invoke(&illegal),
        ToolResult::Fault(AdapterFault::BadParameters),
        "unknown executable-like fields never reach the server"
    );
    let mut negative_limit = search_request.clone();
    negative_limit.args = format!(
        "text={};query={};max_results=-1",
        encoded("bounded text"),
        encoded("bounded")
    );
    assert_eq!(
        experiment.adapter.invoke(&negative_limit),
        ToolResult::Fault(AdapterFault::BadParameters),
        "fixed server data ranges are checked before budget consumption"
    );
    assert_eq!(
        experiment.adapter.status()["tool_calls_attempted"],
        Value::from(before_rejection)
    );
    let output_limit = af_composition::decode_tool_result(
        search,
        "output-limit-probe",
        &json!({"jsonrpc": "2.0", "id": "output-limit-probe", "error": {"code": -32002}}),
    )
    .expect("output-limit mapping");
    assert_eq!(output_limit, ToolResult::Fault(AdapterFault::OutputLimit));

    let closed = experiment.shutdown().expect("bounded close");
    assert_eq!(closed["clean_exit"], true);
    assert_eq!(closed["reaped"], true);
    assert_eq!(closed["io_joined"], true);
    assert_eq!(closed["cleanup_pending"], false);
    assert_eq!(closed["process_active"], 0);
    assert_eq!(closed["tool_calls_attempted"], 3);
    assert_eq!(active_local_mcp_processes(), 0);
    let records = experiment.adapter.message_records();
    assert_eq!(
        records.len(),
        7,
        "init, notification, discovery, three calls, close"
    );
    assert_eq!(records[0].phase, "initialize");
    assert_eq!(records[1].phase, "initialized");
    assert_eq!(records[2].phase, "discovery");
    assert_eq!(records.last().expect("close").phase, "shutdown");
    for record in &records {
        assert!(record.request_bytes <= 64 * 1024);
        assert!(record.response_bytes <= 64 * 1024);
        assert!(record.elapsed_ms <= 5000);
        assert_eq!(record.outcome, "ok");
        assert!(record.error_code.is_none());
    }
    assert_eq!(records[1].response_bytes, 0);
    assert_eq!(
        experiment.adapter.invoke(&search_request),
        ToolResult::Fault(AdapterFault::Capability),
        "a closed process cannot be revived by a later tool call"
    );
    assert_eq!(experiment.adapter.status()["tool_calls_attempted"], 3);
}
