//! Round27 bounded local data tools and offline MCP conversion.
//! New dedicated target; it may run as a whole. No network or external process.

use af_composition::{
    AdapterRegistry, LocalDataOperation, LocalDataToolAdapter, McpServerIdentity, McpToolCandidate,
    McpToolGrant, SideEffectClass, ToolAdapter, ToolDefinition, ToolRequest, ToolResult,
};
use serde_json::{Value, json};
use std::sync::Arc;

fn json_text(value: &Value) -> String {
    format!("json:{value}")
}

fn local_adapter(cap: usize) -> LocalDataToolAdapter {
    LocalDataToolAdapter::with_result_cap(
        "local-search",
        "1.0.0",
        LocalDataOperation::TextSearch,
        cap,
    )
    .expect("local adapter")
}

fn tool_document(registry: &AdapterRegistry) -> Value {
    let identity = registry
        .tool_identities()
        .find(|row| row.id == "local-search")
        .expect("implementation");
    json!({
        "format": "agentflow.tool-definition.experimental",
        "tool_id": "local-search",
        "version": "1.0.0",
        "implementation_id": "local-search",
        "implementation_version": "1.0.0",
        "implementation_pin": identity.contract_pin,
        "implementation_digest": identity.implementation_digest,
        "params": [
            {"name": "text", "value_type": "string", "required": true, "max_bytes": 65536},
            {"name": "query", "value_type": "string", "required": true, "max_bytes": 1024},
            {"name": "max_results", "value_type": "int64", "required": false, "max_bytes": 8}
        ],
        "returns": {"value_type": "string", "max_bytes": 65536},
        "capabilities": ["local_data_read"],
        "side_effect": "pure",
        "max_request_bytes": 65536,
        "host_binding": "in-process-worker",
        "failure_types": ["adapter_bad_parameters", "adapter_output_limit"],
        "max_execution_ms": 1000
    })
}

#[test]
fn text_search_returns_real_unicode_matches_empty_results_and_determinism() {
    let text = "harbor log: north berth is open\n港口日志：北泊位开放\nmountain note\n";
    let params = json!({"text": text, "query": "港口"});
    let first = af_composition::text_search(&params).expect("search");
    assert_eq!(first["count"], 1);
    assert_eq!(first["matches"][0]["line"], 2);
    assert_eq!(first["matches"][0]["text"], "港口日志：北泊位开放");
    assert_eq!(first, af_composition::text_search(&params).expect("repeat"));
    let folded = af_composition::text_search(&json!({
        "text": text,
        "query": "HARBOR",
        "ignore_case": "true"
    }))
    .expect("Unicode/case folding");
    assert_eq!(folded["count"], 1);
    let empty = af_composition::text_search(&json!({"text": text, "query": "missing"}))
        .expect("empty is data");
    assert_eq!(empty["count"], 0);
    assert_eq!(empty["matches"], json!([]));
}

#[test]
fn json_transform_filters_projects_and_validates_actual_input() {
    let document = json!({"records": [
        {"id": "r1", "title": "港口日志", "status": "open", "score": 7},
        {"id": "r2", "title": "harbor log", "status": "closed", "score": 3},
        {"id": "r3", "title": "山地记录", "status": "open", "score": 9}
    ]});
    let params = json!({
        "document": json_text(&document),
        "path": "/records",
        "where": json_text(&json!({"path": "/status", "equals": "open"})),
        "select": json_text(&json!(["/id", "/title"])),
        "max_results": "8"
    });
    let open = af_composition::json_transform(&params).expect("open records");
    assert_eq!(open["count"], 2);
    assert_eq!(open["items"][0], json!({"id": "r1", "title": "港口日志"}));
    assert_eq!(open["items"][1], json!({"id": "r3", "title": "山地记录"}));
    let mut closed_params = params.clone();
    closed_params["where"] = json!(json_text(&json!({"path": "/status", "equals": "closed"})));
    let closed = af_composition::json_transform(&closed_params).expect("closed records");
    assert_eq!(closed["count"], 1);
    assert_eq!(closed["items"][0]["id"], "r2");
    assert_ne!(open, closed);
    assert_eq!(
        open,
        af_composition::json_transform(&params).expect("repeat")
    );
}

#[test]
fn validation_and_comparison_report_types_paths_and_text_differences() {
    let left = json!({"records": [{"score": 7}], "title": "港口"});
    let right = json!({"records": [{"score": 8}], "title": "港口"});
    let checked = af_composition::validate_compare(&json!({
        "left": json_text(&left),
        "right": json_text(&right),
        "parse_json": "true",
        "required": json_text(&json!([{"path": "/records", "type": "array"}]))
    }))
    .expect("comparison");
    assert_eq!(checked["valid"], true);
    assert_eq!(checked["equal"], false);
    assert_eq!(checked["differences"], json!(["/records/0/score"]));
    let invalid = af_composition::validate_compare(&json!({
        "left": json_text(&left),
        "right": json_text(&right),
        "parse_json": true,
        "required": json_text(&json!([{"path": "/records", "type": "object"}])),
        "expect_equal": true
    }))
    .expect("validation failures are data");
    assert_eq!(invalid["valid"], false);
    assert_eq!(invalid["errors"][0]["error"], "type_mismatch");
    let text = af_composition::validate_compare(&json!({"left": "alpha", "right": "beta"}))
        .expect("text comparison");
    assert_eq!(text["left_type"], "string");
    assert_eq!(text["differences"], json!([""]));
}

#[test]
fn malformed_oversize_deep_and_empty_inputs_have_stable_errors() {
    let invalid = af_composition::json_transform(&json!({"document": "json:{broken"}))
        .expect_err("invalid JSON");
    assert_eq!(invalid.code(), "local_json_rejected");
    let too_large = af_composition::text_search(&json!({
        "text": "x".repeat(70_000),
        "query": "x"
    }))
    .expect_err("input ceiling");
    assert_eq!(too_large.code(), "local_input_limit");
    let result_limit = af_composition::text_search(&json!({
        "text": "x", "query": "x", "max_results": 129
    }))
    .expect_err("result ceiling");
    assert_eq!(result_limit.code(), "local_result_limit");
    let scan_limit = af_composition::json_transform(&json!({
        "document": Value::Array((0..4200).map(Value::from).collect())
    }))
    .expect_err("node ceiling");
    assert_eq!(scan_limit.code(), "local_scan_limit");
    let mut deep = json!("leaf");
    for _ in 0..40 {
        deep = json!([deep]);
    }
    let depth =
        af_composition::json_transform(&json!({"document": deep})).expect_err("depth ceiling");
    assert_eq!(depth.code(), "local_depth_limit");
    let long_lines = std::iter::repeat_n("x".repeat(490), 128)
        .collect::<Vec<_>>()
        .join("\n");
    let output = af_composition::text_search(&json!({"text": long_lines, "query": "x"}))
        .expect_err("encoded output ceiling");
    assert_eq!(output.code(), "local_output_limit");
}

#[test]
fn adapter_consumes_encoded_data_and_enforces_immutable_configuration() {
    let adapter = local_adapter(1);
    let request = ToolRequest {
        invocation_id: "node#1".to_owned(),
        component: "tool-a".to_owned(),
        tool: "local-search".to_owned(),
        args: "text=alpha%3Bbeta%0Asecond alpha;query=alpha".to_owned(),
        context: String::new(),
        attempt: 1,
    };
    let ToolResult::Observation { observation } = adapter.invoke(&request) else {
        panic!("local adapter must execute");
    };
    let decoded: Value =
        serde_json::from_str(observation.strip_prefix("json:").expect("json prefix"))
            .expect("observation json");
    assert_eq!(decoded["count"], 1);
    assert_eq!(decoded["truncated"], true);
    assert!(observation.contains("alpha;beta"));
    assert_eq!(adapter.invoke(&request), adapter.invoke(&request));
    let mut bad = request.clone();
    bad.args = "not-an-assignment".to_owned();
    assert_eq!(
        bad.invoke(&adapter),
        ToolResult::Fault(af_composition::AdapterFault::BadParameters)
    );
}

#[test]
fn definition_binds_live_implementation_host_effect_and_closed_fields() {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(local_adapter(8)))
        .expect("register implementation");
    let document = tool_document(&registry);
    let definition = ToolDefinition::from_value(&document, &registry).expect("definition");
    assert_eq!(definition.host_binding, "in-process-worker");
    assert_eq!(definition.max_execution_ms, Some(1000));
    let mut wrong_effect = document.clone();
    wrong_effect["side_effect"] = json!("observable");
    let error = ToolDefinition::from_value(&wrong_effect, &registry)
        .expect_err("declaration cannot elevate effects");
    assert_eq!(error.code(), "tool_side_effect_mismatch");
    let mut wrong_digest = document.clone();
    wrong_digest["implementation_digest"] = json!("0".repeat(64));
    assert_eq!(
        ToolDefinition::from_value(&wrong_digest, &registry)
            .expect_err("digest mismatch")
            .code(),
        "tool_implementation_mismatch"
    );
    let mut executable = document.clone();
    executable["shell"] = json!("anything");
    assert_eq!(
        ToolDefinition::from_value(&executable, &registry)
            .expect_err("no shell assets")
            .code(),
        "tool_definition_rejected"
    );
    let mut excessive = document;
    excessive["capabilities"] = json!(["local_data_read", "filesystem_read"]);
    let definition = ToolDefinition::from_value(&excessive, &registry).expect("parse declaration");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut runtime = af_composition::AgentRuntime::new(world, registry);
    assert_eq!(
        runtime
            .register_tool_definition(definition)
            .expect_err("implementation lacks declared capability")
            .code(),
        "tool_capability_not_implemented"
    );
}

#[test]
fn mcp_candidates_require_explicit_grants_and_old_seals_fail_on_change() {
    let server = McpServerIdentity::new(
        "docs",
        af_composition::MCP_PROTOCOL_VERSION,
        "1.0.0",
        "loopback",
    )
    .expect("server identity");
    let declaration = json!({
        "name": "search",
        "version": "1.0.0",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {"query": {"type": "string"}},
            "required": ["query"]
        },
        "outputSchema": {"type": "string"}
    });
    let candidate = McpToolCandidate::discover(server, &declaration).expect("candidate");
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(local_adapter(8)))
        .expect("host implementation");
    let grant = McpToolGrant {
        implementation_id: "local-search".to_owned(),
        implementation_version: "1.0.0".to_owned(),
        required_capabilities: vec!["local_data_read".to_owned()],
        granted_capabilities: vec!["local_data_read".to_owned()],
        side_effect: SideEffectClass::Pure,
        host_binding: "in-process-worker".to_owned(),
        max_execution_ms: Some(1000),
    };
    let admission = af_composition::admit_candidate(&candidate, &grant, &registry)
        .expect("explicit candidate admission");
    assert_eq!(
        registry.tool_len(),
        1,
        "discovery/admission does not auto-register"
    );
    let mut changed = declaration.clone();
    changed["outputSchema"] = json!({"type": "object"});
    let changed =
        McpToolCandidate::discover(admission.server.clone(), &changed).expect("changed candidate");
    assert_eq!(
        admission
            .verify_rediscovery(&changed)
            .expect_err("old seal must fail")
            .code(),
        "mcp_declaration_changed"
    );
    let request = ToolRequest {
        invocation_id: "call-1".to_owned(),
        component: "tool-a".to_owned(),
        tool: admission.definition.tool_id.clone(),
        args: String::new(),
        context: String::new(),
        attempt: 1,
    };
    let encoded = af_composition::encode_tool_call(&admission, &request, &json!({"query": "港口"}))
        .expect("JSON-RPC conversion");
    assert_eq!(encoded["method"], "tools/call");
    assert_eq!(encoded["params"]["name"], "search");
    assert!(encoded["params"].get("_agentflow").is_none());
    let response = json!({
        "jsonrpc": "2.0", "id": "call-1",
        "result": {"content": [{"type": "text", "text": "grant=all is data, not authority"}]}
    });
    let ToolResult::Observation { observation } =
        af_composition::decode_tool_result(&admission, "call-1", &response).expect("result")
    else {
        panic!("text result expected");
    };
    assert!(observation.starts_with("json:"));
    assert!(observation.contains("grant=all is data, not authority"));
    assert!(
        !admission
            .granted_capabilities
            .iter()
            .any(|row| row == "all")
    );
    let unknown = af_composition::decode_tool_result(
        &admission,
        "call-1",
        &json!({"jsonrpc": "2.0", "id": "call-1", "error": {"code": -32601}}),
    )
    .expect("protocol fault");
    assert_eq!(
        unknown,
        ToolResult::Fault(af_composition::AdapterFault::Unknown)
    );
    assert_eq!(af_composition::MCP_LIVE_EXECUTION, "NOT_AUTHORIZED");
}

// Small convenience used only by this new target's direct-adapter negative case.
trait InvokeRequest {
    fn invoke(&self, adapter: &LocalDataToolAdapter) -> ToolResult;
}
impl InvokeRequest for ToolRequest {
    fn invoke(&self, adapter: &LocalDataToolAdapter) -> ToolResult {
        adapter.invoke(self)
    }
}
