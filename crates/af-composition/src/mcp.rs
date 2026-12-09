//! Offline MCP discovery/JSON-RPC conversion at the existing ToolDefinition
//! boundary. This module contains no connector, server, subprocess, socket,
//! registry or runtime. Discovered tools are candidates, never authority.

use crate::adapter::{AdapterFault, AdapterRegistry, ToolRequest, ToolResult};
use crate::error::CompositionError;
use crate::extension::{ParamSpec, ParamType, SideEffectClass, ToolDefinition, ToolDefinitionPin};
use af_durability::journal::internal_sha2;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fmt::Write as _;

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
pub const MCP_LIVE_EXECUTION: &str = "NOT_AUTHORIZED";
pub const MCP_MAX_DOCUMENT_BYTES: usize = 64 * 1024;
pub const MCP_MAX_CONTENT_ITEMS: usize = 32;
const MCP_TOOL_DECLARATION_FIELDS: &[&str] = &["name", "version", "inputSchema", "outputSchema"];

fn error(code: &'static str, message: impl Into<String>) -> CompositionError {
    CompositionError::new(code, message)
}

fn safe_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

fn required_string(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| safe_token(value))
        .map(str::to_owned)
        .ok_or_else(|| {
            error(
                "mcp_schema_rejected",
                format!("{key} must be a bounded safe token"),
            )
        })
}

/// Fixed remote identity declaration. No URL, executable, environment or
/// credential field is admitted into this authoring value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerIdentity {
    pub server_id: String,
    pub protocol_version: String,
    pub server_version: String,
    pub host_binding: String,
}

impl McpServerIdentity {
    pub fn new(
        server_id: &str,
        protocol_version: &str,
        server_version: &str,
        host_binding: &str,
    ) -> Result<Self, CompositionError> {
        if protocol_version != MCP_PROTOCOL_VERSION
            || !safe_token(server_id)
            || !safe_token(server_version)
            || !safe_token(host_binding)
        {
            return Err(error(
                "mcp_server_rejected",
                "server identity, protocol, version and host must be exact bounded tokens",
            ));
        }
        Ok(Self {
            server_id: server_id.to_owned(),
            protocol_version: protocol_version.to_owned(),
            server_version: server_version.to_owned(),
            host_binding: host_binding.to_owned(),
        })
    }

    fn canonical_json(&self) -> Value {
        serde_json::json!({
            "server_id": self.server_id,
            "protocol_version": self.protocol_version,
            "server_version": self.server_version,
            "host_binding": self.host_binding,
        })
    }
}

/// A discovered but unauthorized MCP tool declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct McpToolCandidate {
    pub server: McpServerIdentity,
    pub tool_name: String,
    pub tool_version: String,
    pub input_schema: Value,
    pub output_schema: Value,
    pub candidate_digest: String,
}

impl McpToolCandidate {
    /// Converts one `tools/list` entry into a candidate. It does not register
    /// anything and cannot produce a ToolDefinition without an explicit grant.
    pub fn discover(
        server: McpServerIdentity,
        declaration: &Value,
    ) -> Result<Self, CompositionError> {
        let encoded = serde_json::to_vec(declaration)
            .map_err(|failure| error("mcp_schema_rejected", failure.to_string()))?;
        if encoded.len() > MCP_MAX_DOCUMENT_BYTES {
            return Err(error("mcp_limit_rejected", "tool declaration is too large"));
        }
        let object = declaration
            .as_object()
            .ok_or_else(|| error("mcp_schema_rejected", "tool declaration must be an object"))?;
        if object
            .keys()
            .any(|key| !MCP_TOOL_DECLARATION_FIELDS.contains(&key.as_str()))
        {
            return Err(error(
                "mcp_schema_rejected",
                "tool declaration contains fields outside the closed mapping",
            ));
        }
        let tool_name = required_string(object, "name")?;
        let tool_version = required_string(object, "version")?;
        let input_schema = object
            .get("inputSchema")
            .cloned()
            .ok_or_else(|| error("mcp_schema_rejected", "inputSchema is required"))?;
        let output_schema = object
            .get("outputSchema")
            .cloned()
            .ok_or_else(|| error("mcp_schema_rejected", "outputSchema is required"))?;
        let mut candidate = Self {
            server,
            tool_name,
            tool_version,
            input_schema,
            output_schema,
            candidate_digest: String::new(),
        };
        candidate.candidate_digest = digest(&candidate.canonical_json());
        Ok(candidate)
    }

    fn canonical_json(&self) -> Value {
        serde_json::json!({
            "server": self.server.canonical_json(),
            "tool_name": self.tool_name,
            "tool_version": self.tool_version,
            "input_schema": self.input_schema,
            "output_schema": self.output_schema,
        })
    }

    /// Stable logical id; the original server/tool names remain pinned in the
    /// candidate and seal rather than being parsed as paths or URLs.
    #[must_use]
    pub fn logical_tool_id(&self) -> String {
        let suffix = digest(&Value::String(format!(
            "{}:{}",
            self.server.server_id, self.tool_name
        )));
        format!("mcp-{}-{}", self.server.server_id, &suffix[..16])
    }
}

/// Explicit admission values that are distinct from the discovered candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpToolGrant {
    pub implementation_id: String,
    pub implementation_version: String,
    pub required_capabilities: Vec<String>,
    pub granted_capabilities: Vec<String>,
    pub side_effect: SideEffectClass,
    pub host_binding: String,
    pub max_execution_ms: Option<u64>,
}

/// The exact declaration/implementation/authority seal. It is evidence only;
/// live MCP execution remains outside this round's authorization.
#[derive(Debug, Clone, PartialEq)]
pub struct McpAdmission {
    pub definition: ToolDefinition,
    pub candidate_digest: String,
    pub server: McpServerIdentity,
    pub tool_name: String,
    pub tool_version: String,
    pub granted_capabilities: Vec<String>,
}

impl McpAdmission {
    /// Rejects rediscovered/changed declarations under an old seal.
    pub fn verify_rediscovery(&self, candidate: &McpToolCandidate) -> Result<(), CompositionError> {
        if candidate.candidate_digest != self.candidate_digest
            || candidate.server != self.server
            || candidate.tool_name != self.tool_name
            || candidate.tool_version != self.tool_version
            || self.definition.pin().tool_id != candidate.logical_tool_id()
        {
            return Err(error(
                "mcp_declaration_changed",
                "rediscovered MCP declaration does not match the old seal",
            ));
        }
        Ok(())
    }

    #[must_use]
    pub fn definition_pin(&self) -> ToolDefinitionPin {
        self.definition.pin()
    }
}

fn schema_params(schema: &Value) -> Result<Vec<ParamSpec>, CompositionError> {
    let object = schema
        .as_object()
        .ok_or_else(|| error("mcp_schema_rejected", "inputSchema must be an object"))?;
    if object.get("type").and_then(Value::as_str) != Some("object")
        || object.get("additionalProperties").and_then(Value::as_bool) != Some(false)
    {
        return Err(error(
            "mcp_schema_rejected",
            "MCP inputSchema must be an object with additionalProperties:false",
        ));
    }
    let properties = object
        .get("properties")
        .and_then(Value::as_object)
        .ok_or_else(|| error("mcp_schema_rejected", "inputSchema.properties is required"))?;
    if properties.len() > 32 {
        return Err(error("mcp_limit_rejected", "too many MCP parameters"));
    }
    let required = object
        .get("required")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| error("mcp_schema_rejected", "required must contain strings"))
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    properties
        .iter()
        .map(|(name, declaration)| {
            if !safe_token(name) {
                return Err(error("mcp_schema_rejected", "unsafe MCP parameter name"));
            }
            let value_type = match declaration.get("type").and_then(Value::as_str) {
                Some("string") => ParamType::String,
                Some("boolean") => ParamType::Bool,
                Some("integer") => ParamType::Int64,
                Some("array") => ParamType::List,
                _ => {
                    return Err(error(
                        "mcp_schema_rejected",
                        "unsupported MCP parameter type",
                    ));
                }
            };
            Ok(ParamSpec {
                name: name.clone(),
                value_type,
                required: required.contains(name),
                max_bytes: 64 * 1024,
            })
        })
        .collect()
}

/// Converts a candidate plus an explicit grant through the existing live
/// AdapterRegistry into one ToolDefinition. Nothing is registered automatically.
pub fn admit_candidate(
    candidate: &McpToolCandidate,
    grant: &McpToolGrant,
    registry: &AdapterRegistry,
) -> Result<McpAdmission, CompositionError> {
    let granted: BTreeSet<&str> = grant
        .granted_capabilities
        .iter()
        .map(String::as_str)
        .collect();
    if grant
        .required_capabilities
        .iter()
        .any(|capability| !granted.contains(capability.as_str()))
    {
        return Err(error(
            "mcp_capability_not_granted",
            "required MCP capabilities are not explicitly granted",
        ));
    }
    let definition = ToolDefinition::from_value(
        &serde_json::json!({
            "format": crate::extension::TOOL_DEFINITION_FORMAT,
            "tool_id": candidate.logical_tool_id(),
            "version": candidate.tool_version,
            "implementation_id": grant.implementation_id,
            "implementation_version": grant.implementation_version,
            "params": schema_params(&candidate.input_schema)?.iter().map(|param| serde_json::json!({
                "name": param.name,
                "value_type": param.value_type.as_str(),
                "required": param.required,
                "max_bytes": param.max_bytes,
            })).collect::<Vec<_>>(),
            "returns": {"value_type": "string", "max_bytes": MCP_MAX_DOCUMENT_BYTES},
            "capabilities": grant.required_capabilities,
            "side_effect": grant.side_effect.as_str(),
            "max_request_bytes": MCP_MAX_DOCUMENT_BYTES,
            "host_binding": grant.host_binding,
            "failure_types": [
                "adapter_bad_parameters", "adapter_illegal_response", "adapter_unknown",
                "adapter_timeout", "adapter_cancelled", "adapter_output_limit"
            ],
            "max_execution_ms": grant.max_execution_ms,
        }),
        registry,
    )?;
    Ok(McpAdmission {
        candidate_digest: candidate.candidate_digest.clone(),
        server: candidate.server.clone(),
        tool_name: candidate.tool_name.clone(),
        tool_version: candidate.tool_version.clone(),
        definition,
        granted_capabilities: grant.granted_capabilities.clone(),
    })
}

/// Encodes an already-admitted invocation as JSON-RPC. This pure conversion is
/// not an MCP connection and does not assert that the request was authorized;
/// the normal ToolAdapter/Worker admission path must establish that first.
pub fn encode_tool_call(
    admission: &McpAdmission,
    request: &ToolRequest,
    arguments: &Value,
) -> Result<Value, CompositionError> {
    if request.tool != admission.definition.tool_id
        || request.invocation_id.is_empty()
        || request.attempt == 0
        || !arguments.is_object()
        || serde_json::to_vec(arguments).map_or(true, |bytes| bytes.len() > MCP_MAX_DOCUMENT_BYTES)
    {
        return Err(error(
            "mcp_invocation_rejected",
            "tool identity, attempt, arguments or size does not match the seal",
        ));
    }
    Ok(serde_json::json!({
        "jsonrpc": "2.0",
        "id": request.invocation_id,
        "method": "tools/call",
        "params": {
            "name": admission.tool_name,
            "arguments": arguments,
        }
    }))
}

/// Decodes bounded MCP text content as data. Text never becomes an instruction,
/// capability grant, new tool call, filesystem scope or network target.
pub fn decode_tool_result(
    admission: &McpAdmission,
    expected_id: &str,
    response: &Value,
) -> Result<ToolResult, CompositionError> {
    if serde_json::to_vec(response).map_or(true, |bytes| bytes.len() > MCP_MAX_DOCUMENT_BYTES) {
        return Ok(ToolResult::Fault(AdapterFault::OutputLimit));
    }
    let object = response
        .as_object()
        .ok_or_else(|| error("mcp_protocol_rejected", "response must be an object"))?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || object.get("id").and_then(Value::as_str) != Some(expected_id)
    {
        return Err(error("mcp_protocol_rejected", "JSON-RPC identity mismatch"));
    }
    if let Some(failure) = object.get("error") {
        let code = failure
            .get("code")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        let fault = match code {
            -32601 => AdapterFault::Unknown,
            -32602 => AdapterFault::BadParameters,
            -32000 => AdapterFault::Timeout,
            -32002 => AdapterFault::OutputLimit,
            _ => AdapterFault::IllegalResponse,
        };
        return Ok(ToolResult::Fault(fault));
    }
    let result = object
        .get("result")
        .and_then(Value::as_object)
        .ok_or_else(|| error("mcp_protocol_rejected", "result must be an object"))?;
    let content = result
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| error("mcp_protocol_rejected", "result.content must be an array"))?;
    if content.len() > MCP_MAX_CONTENT_ITEMS {
        return Ok(ToolResult::Fault(AdapterFault::OutputLimit));
    }
    let mut text = String::new();
    for item in content {
        if item.get("type").and_then(Value::as_str) != Some("text") {
            return Ok(ToolResult::Fault(AdapterFault::IllegalResponse));
        }
        let chunk = item
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| error("mcp_protocol_rejected", "text content needs a string"))?;
        if text.len() + chunk.len() > MCP_MAX_DOCUMENT_BYTES {
            return Ok(ToolResult::Fault(AdapterFault::OutputLimit));
        }
        text.push_str(chunk);
    }
    let observation = crate::local_data::encode_local_output(&serde_json::json!({
        "tool": admission.tool_name,
        "text": text,
        "is_error": result.get("isError").and_then(Value::as_bool).unwrap_or(false),
    }))?;
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        Ok(ToolResult::Fault(AdapterFault::Unknown))
    } else {
        Ok(ToolResult::Observation { observation })
    }
}

fn digest(value: &Value) -> String {
    internal_sha2(value.to_string().as_bytes())
        .iter()
        .fold(String::new(), |mut output, byte| {
            write!(output, "{byte:02x}").expect("writing to a String cannot fail");
            output
        })
}
