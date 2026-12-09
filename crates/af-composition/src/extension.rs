//! Unified model/provider/tool extension contracts (INTERNAL / NON-WIRE).
//!
//! This module is the Round17 extension layer over the existing adapter
//! contracts. It separates the six identities the adapter path already
//! distinguishes and gives each one an explicit description:
//!
//! * **Provider Definition** — who offers model contracts
//!   ([`ProviderDefinition`]), registered in a [`ProviderRegistry`].
//! * **Model Definition** — one model contract with legal parameters, tool
//!   catalog and byte/budget limits ([`ModelDefinition`]).
//! * **Tool Definition** — one tool contract with typed parameters, return
//!   schema, capability and side-effect classification ([`ToolDefinition`]).
//! * **Implementation** — the registered [`crate::adapter::ModelAdapter`] /
//!   [`crate::adapter::ToolAdapter`] with its immutable contract pin and
//!   implementation digest. A definition is refused unless it names a live
//!   implementation and matches its pin and digest.
//! * **Profile** — the immutable configuration identity of one implementation
//!   ([`crate::adapter_profile::AdapterProfile`], unchanged here).
//! * **Component Instance / Invocation / Attempt** — the reducer-owned run
//!   facts; the extension layer never fabricates them.
//!
//! # Boundaries
//!
//! * No new opcode, journal event, HashV1 domain, plan wire ABI or reducer.
//!   Everything here compiles onto the existing adapter traits and the frozen
//!   string ports.
//! * No dynamic library loading, shell plug-ins, script execution or external
//!   process. A new model or tool is a plain Rust implementation of the
//!   existing adapter traits plus a definition document, registered through
//!   the existing [`crate::adapter::AdapterRegistry`] — the handler's core
//!   dispatch logic, the compiler and the reducer are untouched.
//! * The transport boundary ([`ModelTransport`]) is deterministic and local.
//!   The built-in [`DeterministicLocalTransport`] encodes and decodes the
//!   typed request/response without any network. It is a test transport, not
//!   a real provider connection; no API key exists anywhere in this path.
//! * Typed parameters travel in the experimental `name=value;name2=value2`
//!   encoding over the existing string args port. Values containing the
//!   separators are refused, never escaped silently. This is not a record
//!   type: the ports remain admitted strings.

use crate::adapter::{
    AdapterFault, AdapterIdentity, AdapterKind, AdapterRegistry, ModelAction, ModelRequest,
    ModelResponse, ToolResult, adapter_digest,
};
use crate::envelope::parse_envelope;
use crate::error::CompositionError;
use crate::structured::{NativeValue, validate_tool_return};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Format token for provider definition documents.
pub const PROVIDER_FORMAT: &str = "agentflow.provider-definition.experimental";
/// Format token for tool definition documents.
pub const TOOL_DEFINITION_FORMAT: &str = "agentflow.tool-definition.experimental";
const TOOL_DEFINITION_FIELDS: &[&str] = &[
    "format",
    "tool_id",
    "version",
    "implementation_id",
    "implementation_version",
    "implementation_pin",
    "implementation_digest",
    "params",
    "returns",
    "capabilities",
    "side_effect",
    "max_request_bytes",
    "host_binding",
    "failure_types",
    "max_execution_ms",
];
/// Separator between typed `name=value` parameter segments.
pub const PARAM_SEGMENT_SEPARATOR: &str = ";";
/// Declared response shape of a deterministic local model contract.
pub const ACTION_ENVELOPE_RESPONSE: &str = "action-envelope";
/// Terminal `action=final` response whose answer is the actual task text.
pub const TASK_FINAL_RESPONSE: &str = "task-final";
/// Declared failure policy of a deterministic local model contract.
pub const FAIL_CLOSED_POLICY: &str = "fail-closed";

/// Percent-encodes the round-trip-unsafe characters of one parameter VALUE
/// inside the internal `name=value;...` segment protocol (Round25 goal §七):
/// `%` (the escape introducer), `;` (the segment separator) and `&` (the
/// action-envelope field separator). A wire-JSON string value can therefore
/// never inject an extra segment, split the action envelope, or be
/// truncated by string handling; the encoded form decodes back to the exact
/// original bytes.
#[must_use]
pub fn encode_param_value_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            ';' => encoded.push_str("%3B"),
            '&' => encoded.push_str("%26"),
            _ => encoded.push(ch),
        }
    }
    encoded
}

/// Decodes one [`encode_param_value_segment`] parameter value. Only
/// complete `%HH` sequences with two hex digits decode; a lone `%` stays
/// literal, so historical values that never contained the protocol are
/// returned byte-for-byte unchanged.
#[must_use]
pub fn decode_param_value_segment(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3])
                .ok()
                .and_then(|text| u8::from_str_radix(text, 16).ok());
            if let Some(byte) = hex {
                decoded.push(byte);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

/// The legal typed parameter kinds. These are the value types the frozen
/// catalog already admits; no record kind is introduced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamType {
    /// An admitted string, including structured text that is not decoded.
    String,
    /// `true` or `false`.
    Bool,
    /// A signed 64-bit integer.
    Int64,
    /// A comma-separated string list without whitespace.
    List,
}

impl ParamType {
    /// Stable token used in documents and evidence rows.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Bool => "bool",
            Self::Int64 => "int64",
            Self::List => "list",
        }
    }

    fn from_str(token: &str) -> Option<Self> {
        match token {
            "string" => Some(Self::String),
            "bool" => Some(Self::Bool),
            "int64" => Some(Self::Int64),
            "list" => Some(Self::List),
            _ => None,
        }
    }
}

/// One declared parameter of a model or tool contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamSpec {
    /// Parameter name (ascii token).
    pub name: String,
    /// Legal value kind.
    pub value_type: ParamType,
    /// Whether an invocation must supply it.
    pub required: bool,
    /// Maximum encoded bytes of one value.
    pub max_bytes: usize,
}

/// Side-effect classification of a tool implementation. A classification is a
/// declaration the operator makes; the runtime still keeps every registered
/// tool deterministic and local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideEffectClass {
    /// Pure function of its arguments.
    Pure,
    /// Produces an observation but consumes no exclusive resource.
    Observable,
    /// Acts on a resource that requires exclusive, budgeted access.
    Exclusive,
}

impl SideEffectClass {
    /// Stable token used in documents and evidence rows.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pure => "pure",
            Self::Observable => "observable",
            Self::Exclusive => "exclusive",
        }
    }

    fn from_str(token: &str) -> Option<Self> {
        match token {
            "pure" => Some(Self::Pure),
            "observable" => Some(Self::Observable),
            "exclusive" => Some(Self::Exclusive),
            _ => None,
        }
    }
}

/// The declared return schema of one tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnSpec {
    /// Legal return kind. Only the admitted string kind is accepted for now;
    /// other kinds are refused at registration, not silently remapped.
    pub value_type: ParamType,
    /// Maximum observation bytes the tool may return.
    pub max_bytes: usize,
}

/// An exact ToolDefinition reference sealed into an Agent component binding.
/// It selects a version independently of the implementation adapter id and
/// prevents a later catalog version from changing an existing definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDefinitionPin {
    /// Logical tool id.
    pub tool_id: String,
    /// Exact definition version.
    pub version: String,
    /// Expected canonical definition digest.
    pub definition_digest: String,
}

impl ToolDefinitionPin {
    /// Parses one exact pin from its session/asset JSON representation.
    pub fn from_value(value: &Value) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            CompositionError::new("tool_definition_pin_rejected", "pin must be an object")
        })?;
        Ok(Self {
            tool_id: required_ascii_token(object, "tool_id")?,
            version: required_version_token(object, "version")?,
            definition_digest: required_ascii_token(object, "definition_digest")?,
        })
    }

    /// Stable JSON embedded in Agent bindings and provider declarations.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "tool_id": self.tool_id,
            "version": self.version,
            "definition_digest": self.definition_digest,
        })
    }

    /// Verifies the complete exact reference, not merely a matching tool id.
    pub fn verify(&self, definition: &ToolDefinition) -> Result<(), CompositionError> {
        if definition.tool_id != self.tool_id
            || definition.version != self.version
            || definition.definition_digest != self.definition_digest
        {
            return Err(CompositionError::new(
                "tool_definition_pin_mismatch",
                format!(
                    "tool pin {}@{} does not match the selected definition",
                    self.tool_id, self.version
                ),
            ));
        }
        Ok(())
    }
}

/// The unified contract of one tool implementation. Registration requires the
/// named implementation to be live in the [`AdapterRegistry`] with a matching
/// pin and digest, so a definition can never describe a different body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDefinition {
    /// Tool id referenced by catalogs.
    pub tool_id: String,
    /// Exact immutable version.
    pub version: String,
    /// Registered implementation adapter id.
    pub implementation_id: String,
    /// Registered implementation version.
    pub implementation_version: String,
    /// Implementation contract pin (copied from the live registry).
    pub implementation_pin: String,
    /// Implementation digest (copied from the live registry).
    pub implementation_digest: String,
    /// Declared typed parameters, in declaration order.
    pub params: Vec<ParamSpec>,
    /// Declared return schema.
    pub returns: ReturnSpec,
    /// Declared capability tokens.
    pub capabilities: Vec<String>,
    /// Declared side-effect classification.
    pub side_effect: SideEffectClass,
    /// Maximum encoded request bytes the tool accepts.
    pub max_request_bytes: usize,
    /// Required execution host. `in-process-worker` requires the existing
    /// bounded Worker facility; `in-process` preserves legacy inline support.
    pub host_binding: String,
    /// Stable AdapterFault codes this implementation may surface. Empty is the
    /// legacy unrestricted declaration; new local tools use a closed list.
    pub failure_types: Vec<String>,
    /// Optional real dispatch deadline in milliseconds, enforced through the
    /// existing InvocationPolicy/Worker path rather than descriptive metadata.
    pub max_execution_ms: Option<u64>,
    /// Digest over the canonical definition document.
    pub definition_digest: String,
}

impl ToolDefinition {
    /// Builds a definition from a document and the live adapter registry.
    ///
    /// # Errors
    /// [`CompositionError`] when the format, identity, implementation binding
    /// or schema is illegal.
    pub fn from_value(value: &Value, registry: &AdapterRegistry) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            CompositionError::new("tool_definition_rejected", "must be an object")
        })?;
        if object.get("format").and_then(Value::as_str) != Some(TOOL_DEFINITION_FORMAT) {
            return Err(CompositionError::new(
                "tool_definition_rejected",
                "unknown tool definition format",
            ));
        }
        if let Some(unknown) = object
            .keys()
            .find(|key| !TOOL_DEFINITION_FIELDS.contains(&key.as_str()))
        {
            return Err(CompositionError::new(
                "tool_definition_rejected",
                format!(
                    "unknown ToolDefinition field {unknown}; executable/network payloads are not admitted"
                ),
            ));
        }
        let tool_id = required_ascii_token(object, "tool_id")?;
        let version = required_version_token(object, "version")?;
        let implementation_id = required_ascii_token(object, "implementation_id")?;
        let implementation_version = required_version_token(object, "implementation_version")?;
        let identity = registry
            .tool_identities()
            .find(|row| row.id == implementation_id)
            .ok_or_else(|| {
                CompositionError::new(
                    "tool_implementation_unknown",
                    format!("tool implementation {implementation_id} is not registered"),
                )
            })?;
        if identity.kind != AdapterKind::Tool {
            return Err(CompositionError::new(
                "tool_implementation_kind_rejected",
                format!("{implementation_id} is not a tool implementation"),
            ));
        }
        if identity.version != implementation_version {
            return Err(CompositionError::new(
                "tool_implementation_mismatch",
                format!(
                    "implementation {implementation_id} version is {}, not {implementation_version}",
                    identity.version
                ),
            ));
        }
        let claimed_pin = object
            .get("implementation_pin")
            .and_then(Value::as_str)
            .unwrap_or(identity.contract_pin.as_str());
        if claimed_pin != identity.contract_pin {
            return Err(CompositionError::new(
                "tool_implementation_mismatch",
                format!(
                    "pin {claimed_pin} does not match registered {}",
                    identity.contract_pin
                ),
            ));
        }
        if object
            .get("implementation_digest")
            .and_then(Value::as_str)
            .is_some_and(|claimed| claimed != identity.implementation_digest)
        {
            return Err(CompositionError::new(
                "tool_implementation_mismatch",
                "claimed implementation digest does not match the live registry",
            ));
        }
        let params = params_from_value(object.get("params"), "params")?;
        let returns = return_spec_from_value(object.get("returns"))?;
        let capabilities = string_list(object, "capabilities")?;
        let side_effect = object
            .get("side_effect")
            .and_then(Value::as_str)
            .and_then(SideEffectClass::from_str)
            .ok_or_else(|| {
                CompositionError::new(
                    "tool_definition_rejected",
                    "side_effect must be pure, observable or exclusive",
                )
            })?;
        if let Some(actual) = identity
            .capabilities
            .iter()
            .find_map(|token| token.strip_prefix("effect:"))
        {
            if actual != side_effect.as_str() {
                return Err(CompositionError::new(
                    "tool_side_effect_mismatch",
                    format!(
                        "implementation is pinned as effect:{actual}, not {}",
                        side_effect.as_str()
                    ),
                ));
            }
        }
        let max_request_bytes = object
            .get("max_request_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(4096);
        if max_request_bytes == 0 {
            return Err(CompositionError::new(
                "tool_definition_rejected",
                "max_request_bytes must be at least 1",
            ));
        }
        if returns.value_type != ParamType::String {
            return Err(CompositionError::new(
                "tool_return_type_rejected",
                "tool returns are admitted strings; bool/int64/list returns are not remapped",
            ));
        }
        let host_binding = object
            .get("host_binding")
            .and_then(Value::as_str)
            .unwrap_or("in-process")
            .to_owned();
        if !matches!(host_binding.as_str(), "in-process" | "in-process-worker") {
            return Err(CompositionError::new(
                "tool_host_binding_rejected",
                "host_binding must be in-process or in-process-worker",
            ));
        }
        if host_binding == "in-process-worker"
            && !identity
                .capabilities
                .iter()
                .any(|token| token == "host:in-process-worker")
        {
            return Err(CompositionError::new(
                "tool_host_binding_rejected",
                "implementation does not declare the in-process-worker host",
            ));
        }
        let failure_types = string_list(object, "failure_types")?;
        let legal_failures = BTreeSet::from([
            "adapter_timeout",
            "adapter_cancelled",
            "adapter_illegal_response",
            "adapter_bad_parameters",
            "adapter_unknown",
            "adapter_capability_refused",
            "adapter_attempt_conflict",
            "adapter_output_limit",
        ]);
        if failure_types
            .iter()
            .any(|failure| !legal_failures.contains(failure.as_str()))
        {
            return Err(CompositionError::new(
                "tool_failure_contract_rejected",
                "failure_types contains an unknown AdapterFault code",
            ));
        }
        let max_execution_ms = object
            .get("max_execution_ms")
            .and_then(Value::as_u64)
            .filter(|value| *value > 0 && *value <= 60_000);
        if object
            .get("max_execution_ms")
            .is_some_and(|value| !value.is_null())
            && max_execution_ms.is_none()
        {
            return Err(CompositionError::new(
                "tool_resource_contract_rejected",
                "max_execution_ms must be between 1 and 60000",
            ));
        }
        let mut definition = Self {
            tool_id,
            version,
            implementation_id,
            implementation_version,
            implementation_pin: identity.contract_pin.clone(),
            implementation_digest: identity.implementation_digest.clone(),
            params,
            returns,
            capabilities,
            side_effect,
            max_request_bytes: usize::try_from(max_request_bytes).unwrap_or(usize::MAX),
            host_binding,
            failure_types,
            max_execution_ms,
            definition_digest: String::new(),
        };
        definition.definition_digest = adapter_digest(&definition.canonical_json());
        Ok(definition)
    }

    /// Exact reference to this immutable definition version.
    #[must_use]
    pub fn pin(&self) -> ToolDefinitionPin {
        ToolDefinitionPin {
            tool_id: self.tool_id.clone(),
            version: self.version.clone(),
            definition_digest: self.definition_digest.clone(),
        }
    }

    /// Stable JSON used for the digest, the project file and evidence rows.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "format": TOOL_DEFINITION_FORMAT,
            "tool_id": self.tool_id,
            "version": self.version,
            "implementation_id": self.implementation_id,
            "implementation_version": self.implementation_version,
            "implementation_pin": self.implementation_pin,
            "implementation_digest": self.implementation_digest,
            "params": self.params.iter().map(|param| json!({
                "name": param.name,
                "value_type": param.value_type.as_str(),
                "required": param.required,
                "max_bytes": param.max_bytes,
            })).collect::<Vec<_>>(),
            "returns": {
                "value_type": self.returns.value_type.as_str(),
                "max_bytes": self.returns.max_bytes,
            },
            "capabilities": self.capabilities,
            "side_effect": self.side_effect.as_str(),
            "max_request_bytes": self.max_request_bytes,
            "host_binding": self.host_binding,
            "failure_types": self.failure_types,
            "max_execution_ms": self.max_execution_ms,
        })
    }

    /// Validates one encoded argument string against the declared parameters
    /// and returns the typed values. The encoding is
    /// `name=value;name2=value2`; a single `name=value` without separators is
    /// the one-parameter form. Duplicate names, unknown names, missing
    /// required names, oversized values and illegal kinds are refused.
    ///
    /// # Errors
    /// [`CompositionError`] with a stable code for each refusal class.
    pub fn validate_params(
        &self,
        args: &str,
    ) -> Result<BTreeMap<String, NativeValue>, CompositionError> {
        if args.len() > self.max_request_bytes {
            return Err(CompositionError::new(
                "tool_request_limit_rejected",
                format!(
                    "request is {} bytes, over the declared {}",
                    args.len(),
                    self.max_request_bytes
                ),
            ));
        }
        let mut declared: BTreeMap<&str, &ParamSpec> = BTreeMap::new();
        for param in &self.params {
            declared.insert(param.name.as_str(), param);
        }
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let mut values: BTreeMap<String, NativeValue> = BTreeMap::new();
        for segment in split_segments(args) {
            let Some((name, raw_value)) = segment.split_once('=') else {
                return Err(CompositionError::new(
                    "tool_param_malformed",
                    format!("segment {segment:?} is not name=value"),
                ));
            };
            // Round-trip decode of the escape protocol first: declared size
            // caps and type rules always see the actual value bytes, never
            // the transport encoding (Round25 goal §七).
            let value = decode_param_value_segment(raw_value);
            if name.is_empty() || value.is_empty() {
                return Err(CompositionError::new(
                    "tool_param_malformed",
                    "parameter name and value must be non-empty",
                ));
            }
            let count = seen.entry(name.to_owned()).or_insert(0);
            *count += 1;
            if *count > 1 {
                return Err(CompositionError::new(
                    "tool_param_duplicate",
                    format!("parameter {name} appears more than once"),
                ));
            }
            let Some(spec) = declared.get(name) else {
                return Err(CompositionError::new(
                    "tool_param_unknown",
                    format!("parameter {name} is not declared by tool {}", self.tool_id),
                ));
            };
            if value.len() > spec.max_bytes {
                return Err(CompositionError::new(
                    "tool_param_limit_rejected",
                    format!(
                        "parameter {name} is {} bytes, over the declared {}",
                        value.len(),
                        spec.max_bytes
                    ),
                ));
            }
            let typed = parse_param_value(spec.value_type, &value)?;
            values.insert(name.to_owned(), typed);
        }
        for spec in &self.params {
            if spec.required && !values.contains_key(&spec.name) {
                return Err(CompositionError::new(
                    "tool_param_missing",
                    format!("required parameter {} is missing", spec.name),
                ));
            }
        }
        Ok(values)
    }

    /// Validates one observation against the declared return schema. Returns
    /// the parsed native value so evidence can carry the typed view.
    ///
    /// # Errors
    /// [`CompositionError`] `tool_return_limit_rejected` when the observation
    /// is over the declared byte cap, or the existing return-type codes when
    /// the observation is empty, a JSON record or otherwise illegal.
    pub fn validate_return(&self, observation: &str) -> Result<NativeValue, CompositionError> {
        if observation.len() > self.returns.max_bytes {
            return Err(CompositionError::new(
                "tool_return_limit_rejected",
                format!(
                    "return is {} bytes, over the declared {}",
                    observation.len(),
                    self.returns.max_bytes
                ),
            ));
        }
        validate_tool_return(self.returns.value_type.as_str(), observation)?;
        Ok(NativeValue::String(observation.to_owned()))
    }
}

pub(crate) fn split_segments(args: &str) -> Vec<&str> {
    if args.trim().is_empty() {
        return Vec::new();
    }
    args.split(PARAM_SEGMENT_SEPARATOR).collect()
}

fn parse_param_value(value_type: ParamType, value: &str) -> Result<NativeValue, CompositionError> {
    match value_type {
        ParamType::String => {
            if value.trim().is_empty() {
                return Err(CompositionError::new(
                    "tool_param_type_rejected",
                    "string parameter must not be empty or whitespace",
                ));
            }
            crate::structured::native_string(value)?;
            Ok(NativeValue::String(value.to_owned()))
        }
        ParamType::Bool => match value {
            "true" => Ok(NativeValue::Bool(true)),
            "false" => Ok(NativeValue::Bool(false)),
            other => Err(CompositionError::new(
                "tool_param_type_rejected",
                format!("bool parameter must be true or false, not {other:?}"),
            )),
        },
        ParamType::Int64 => value.parse::<i64>().map(NativeValue::Int).map_err(|_| {
            CompositionError::new(
                "tool_param_type_rejected",
                format!("int64 parameter must parse as i64, not {value:?}"),
            )
        }),
        ParamType::List => {
            let mut items = Vec::new();
            for part in value.split(',') {
                if part.is_empty() || part.chars().any(char::is_whitespace) {
                    return Err(CompositionError::new(
                        "tool_param_type_rejected",
                        format!("list parameter {value:?} is not a comma-separated string list"),
                    ));
                }
                items.push(NativeValue::String(part.to_owned()));
            }
            Ok(NativeValue::List(items))
        }
    }
}

fn params_from_value(value: Option<&Value>, key: &str) -> Result<Vec<ParamSpec>, CompositionError> {
    let Some(rows) = value else {
        return Ok(Vec::new());
    };
    let rows = rows.as_array().ok_or_else(|| {
        CompositionError::new(
            "tool_definition_rejected",
            format!("{key} must be an array"),
        )
    })?;
    let mut params = Vec::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    for row in rows {
        let object = row.as_object().ok_or_else(|| {
            CompositionError::new("tool_definition_rejected", "each param must be an object")
        })?;
        let name = required_ascii_token(object, "name")?;
        let type_token = object
            .get("value_type")
            .and_then(Value::as_str)
            .and_then(ParamType::from_str)
            .ok_or_else(|| {
                CompositionError::new(
                    "tool_definition_rejected",
                    "param value_type must be string, bool, int64 or list",
                )
            })?;
        if !names.insert(name.clone()) {
            return Err(CompositionError::new(
                "tool_definition_rejected",
                format!("param {name} is declared twice"),
            ));
        }
        params.push(ParamSpec {
            name,
            value_type: type_token,
            required: object
                .get("required")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            max_bytes: usize::try_from(
                object
                    .get("max_bytes")
                    .and_then(Value::as_u64)
                    .unwrap_or(4096),
            )
            .unwrap_or(usize::MAX),
        });
    }
    Ok(params)
}

fn return_spec_from_value(value: Option<&Value>) -> Result<ReturnSpec, CompositionError> {
    let Some(object) = value.and_then(Value::as_object) else {
        return Ok(ReturnSpec {
            value_type: ParamType::String,
            max_bytes: 4096,
        });
    };
    let value_type = object
        .get("value_type")
        .and_then(Value::as_str)
        .and_then(ParamType::from_str)
        .ok_or_else(|| {
            CompositionError::new(
                "tool_definition_rejected",
                "returns.value_type must be string, bool, int64 or list",
            )
        })?;
    Ok(ReturnSpec {
        value_type,
        max_bytes: usize::try_from(
            object
                .get("max_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(4096),
        )
        .unwrap_or(usize::MAX),
    })
}

fn string_list(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Vec<String>, CompositionError> {
    let Some(rows) = object.get(key) else {
        return Ok(Vec::new());
    };
    rows.as_array()
        .ok_or_else(|| {
            CompositionError::new(
                "tool_definition_rejected",
                format!("{key} must be an array"),
            )
        })?
        .iter()
        .map(|row| {
            row.as_str().map(str::to_owned).ok_or_else(|| {
                CompositionError::new("tool_definition_rejected", format!("{key} must be strings"))
            })
        })
        .collect()
}

fn required_ascii_token(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<String, CompositionError> {
    let value = object.get(key).and_then(Value::as_str).ok_or_else(|| {
        CompositionError::new("tool_definition_rejected", format!("missing {key}"))
    })?;
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(CompositionError::new(
            "tool_definition_rejected",
            format!("{key} must be an ascii token"),
        ));
    }
    Ok(value.to_owned())
}

fn required_version_token(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<String, CompositionError> {
    let value = object.get(key).and_then(Value::as_str).ok_or_else(|| {
        CompositionError::new("tool_definition_rejected", format!("missing {key}"))
    })?;
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(CompositionError::new(
            "tool_definition_rejected",
            format!("{key} must be a version token"),
        ));
    }
    Ok(value.to_owned())
}

// ---------------------------------------------------------------------------
// Provider and model definitions
// ---------------------------------------------------------------------------

/// One model contract inside a provider definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDefinition {
    /// Model id referenced by catalogs and profiles.
    pub model_id: String,
    /// Exact immutable version.
    pub version: String,
    /// Registered implementation adapter id.
    pub implementation_id: String,
    /// Registered implementation version.
    pub implementation_version: String,
    /// Implementation contract pin (copied from the live registry).
    pub implementation_pin: String,
    /// Implementation digest (copied from the live registry).
    pub implementation_digest: String,
    /// Declared legal model parameters.
    pub params: Vec<ParamSpec>,
    /// Prompt template. Placeholders are native field names.
    pub prompt_template: String,
    /// Fields the prompt may bind.
    pub context_fields: Vec<String>,
    /// Tool ids this model contract may select.
    pub tool_catalog: Vec<String>,
    /// Maximum assembled input bytes.
    pub max_input_bytes: usize,
    /// Maximum response bytes.
    pub max_output_bytes: usize,
    /// Model-call budget declared by the contract.
    pub model_budget: u64,
    /// Tool-call budget declared by the contract.
    pub tool_budget: u64,
    /// Failure codes this contract may surface.
    pub failure_types: Vec<String>,
    /// Declared response shape (`action-envelope`).
    pub response_type: String,
    /// Declared failure policy (`fail-closed`).
    pub failure_policy: String,
    /// Digest over the canonical model document.
    pub definition_digest: String,
}

impl ModelDefinition {
    /// Stable JSON used for the digest and evidence rows.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "model_id": self.model_id,
            "version": self.version,
            "implementation_id": self.implementation_id,
            "implementation_version": self.implementation_version,
            "implementation_pin": self.implementation_pin,
            "implementation_digest": self.implementation_digest,
            "params": self.params.iter().map(|param| json!({
                "name": param.name,
                "value_type": param.value_type.as_str(),
                "required": param.required,
                "max_bytes": param.max_bytes,
            })).collect::<Vec<_>>(),
            "prompt_template": self.prompt_template,
            "context_fields": self.context_fields,
            "tool_catalog": self.tool_catalog,
            "max_input_bytes": self.max_input_bytes,
            "max_output_bytes": self.max_output_bytes,
            "model_budget": self.model_budget,
            "tool_budget": self.tool_budget,
            "failure_types": self.failure_types,
            "response_type": self.response_type,
            "failure_policy": self.failure_policy,
        })
    }
}

/// One provider definition: a named source that offers one or more model
/// contracts. Registration requires every model to bind a live model
/// implementation in the [`AdapterRegistry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDefinition {
    /// Provider id referenced by catalogs.
    pub provider_id: String,
    /// Exact immutable version.
    pub version: String,
    /// Declared provider kind. Only the local deterministic kind is admitted.
    pub kind: String,
    /// Model contracts this provider offers.
    pub models: Vec<ModelDefinition>,
    /// Digest over the canonical provider document.
    pub definition_digest: String,
}

/// The declared kind of a registered provider. No external or networked kind
/// exists; this token exists so a document cannot imply one.
pub const LOCAL_DETERMINISTIC_PROVIDER: &str = "local-deterministic";

impl ProviderDefinition {
    /// Builds a provider definition from a document and the live registry.
    ///
    /// # Errors
    /// [`CompositionError`] when the format, identity, kind or any model
    /// binding is illegal.
    pub fn from_value(value: &Value, registry: &AdapterRegistry) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            CompositionError::new("provider_rejected", "provider must be an object")
        })?;
        if object.get("format").and_then(Value::as_str) != Some(PROVIDER_FORMAT) {
            return Err(CompositionError::new(
                "provider_rejected",
                "unknown provider format",
            ));
        }
        let provider_id = object
            .get("provider_id")
            .and_then(Value::as_str)
            .filter(|value| {
                !value.is_empty()
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
            .ok_or_else(|| {
                CompositionError::new("provider_rejected", "provider_id must be an ascii token")
            })?
            .to_owned();
        let version = object
            .get("version")
            .and_then(Value::as_str)
            .filter(|value| {
                !value.is_empty()
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            })
            .ok_or_else(|| {
                CompositionError::new("provider_rejected", "version must be a version token")
            })?
            .to_owned();
        let kind = object
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or(LOCAL_DETERMINISTIC_PROVIDER);
        if kind != LOCAL_DETERMINISTIC_PROVIDER {
            return Err(CompositionError::new(
                "provider_kind_rejected",
                "only the local-deterministic provider kind is admitted; no network provider exists",
            ));
        }
        let rows = object
            .get("models")
            .and_then(Value::as_array)
            .ok_or_else(|| CompositionError::new("provider_rejected", "models must be an array"))?;
        if rows.is_empty() {
            return Err(CompositionError::new(
                "provider_rejected",
                "a provider must declare at least one model contract",
            ));
        }
        let mut models = Vec::new();
        let mut model_names: BTreeSet<String> = BTreeSet::new();
        for row in rows {
            let model = model_from_value(row, registry)?;
            if !model_names.insert(model.model_id.clone()) {
                return Err(CompositionError::new(
                    "provider_rejected",
                    format!("model {} is declared twice", model.model_id),
                ));
            }
            models.push(model);
        }
        let mut definition = Self {
            provider_id,
            version,
            kind: kind.to_owned(),
            models,
            definition_digest: String::new(),
        };
        definition.definition_digest = adapter_digest(&definition.canonical_json());
        Ok(definition)
    }

    /// Stable JSON used for the digest and evidence rows.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "format": PROVIDER_FORMAT,
            "provider_id": self.provider_id,
            "version": self.version,
            "kind": self.kind,
            "models": self.models.iter().map(ModelDefinition::canonical_json).collect::<Vec<_>>(),
        })
    }
}

#[allow(clippy::too_many_lines)]
fn model_from_value(
    value: &Value,
    registry: &AdapterRegistry,
) -> Result<ModelDefinition, CompositionError> {
    let object = value.as_object().ok_or_else(|| {
        CompositionError::new("provider_rejected", "each model must be an object")
    })?;
    let model_id = object
        .get("model_id")
        .and_then(Value::as_str)
        .filter(|value| {
            !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .ok_or_else(|| {
            CompositionError::new("provider_rejected", "model_id must be an ascii token")
        })?
        .to_owned();
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .filter(|value| {
            !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        })
        .ok_or_else(|| {
            CompositionError::new("provider_rejected", "model version must be a version token")
        })?
        .to_owned();
    let implementation_id = object
        .get("implementation_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            CompositionError::new("provider_rejected", "model implementation_id is required")
        })?
        .to_owned();
    let identity = registry
        .model_identities()
        .find(|row| row.id == implementation_id)
        .ok_or_else(|| {
            CompositionError::new(
                "model_implementation_unknown",
                format!("model implementation {implementation_id} is not registered"),
            )
        })?;
    if identity.kind != AdapterKind::Model {
        return Err(CompositionError::new(
            "model_implementation_kind_rejected",
            format!("{implementation_id} is not a model implementation"),
        ));
    }
    let implementation_version = object
        .get("implementation_version")
        .and_then(Value::as_str)
        .unwrap_or(identity.version.as_str());
    if identity.version != implementation_version {
        return Err(CompositionError::new(
            "model_implementation_mismatch",
            format!(
                "implementation {implementation_id} version is {}, not {implementation_version}",
                identity.version
            ),
        ));
    }
    let claimed_pin = object
        .get("implementation_pin")
        .and_then(Value::as_str)
        .unwrap_or(identity.contract_pin.as_str());
    if claimed_pin != identity.contract_pin {
        return Err(CompositionError::new(
            "model_implementation_mismatch",
            format!(
                "pin {claimed_pin} does not match registered {}",
                identity.contract_pin
            ),
        ));
    }
    let params = params_from_value(object.get("params"), "params")?;
    let prompt_template = object
        .get("prompt_template")
        .and_then(Value::as_str)
        .unwrap_or("task={task}\nobs={observation}")
        .to_owned();
    if !prompt_template.contains("{task}") {
        return Err(CompositionError::new(
            "provider_rejected",
            "model prompt_template must bind {task}",
        ));
    }
    let context_fields = object
        .get("context_fields")
        .and_then(Value::as_array)
        .map_or_else(
            || vec!["task".to_owned(), "observation".to_owned()],
            |rows| {
                rows.iter()
                    .map(|row| row.as_str().unwrap_or_default().to_owned())
                    .collect::<Vec<_>>()
            },
        );
    if !context_fields.iter().any(|name| name == "task") {
        return Err(CompositionError::new(
            "provider_rejected",
            "model context_fields must include task",
        ));
    }
    let tool_catalog = object
        .get("tool_catalog")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| row.as_str().unwrap_or_default().to_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let failure_types = object
        .get("failure_types")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| row.as_str().unwrap_or_default().to_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut model = ModelDefinition {
        model_id,
        version,
        implementation_id,
        implementation_version: implementation_version.to_owned(),
        implementation_pin: identity.contract_pin.clone(),
        implementation_digest: identity.implementation_digest.clone(),
        params,
        prompt_template,
        context_fields,
        tool_catalog,
        max_input_bytes: usize::try_from(
            object
                .get("max_input_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(65536),
        )
        .unwrap_or(usize::MAX),
        max_output_bytes: usize::try_from(
            object
                .get("max_output_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(16384),
        )
        .unwrap_or(usize::MAX),
        model_budget: object
            .get("model_budget")
            .and_then(Value::as_u64)
            .unwrap_or(8),
        tool_budget: object
            .get("tool_budget")
            .and_then(Value::as_u64)
            .unwrap_or(8),
        failure_types,
        response_type: object
            .get("response_type")
            .and_then(Value::as_str)
            .unwrap_or(ACTION_ENVELOPE_RESPONSE)
            .to_owned(),
        failure_policy: object
            .get("failure_policy")
            .and_then(Value::as_str)
            .unwrap_or(FAIL_CLOSED_POLICY)
            .to_owned(),
        definition_digest: String::new(),
    };
    if model.response_type != ACTION_ENVELOPE_RESPONSE && model.response_type != TASK_FINAL_RESPONSE
    {
        return Err(CompositionError::new(
            "provider_rejected",
            "response_type must be action-envelope or task-final",
        ));
    }
    if model.failure_policy != FAIL_CLOSED_POLICY {
        return Err(CompositionError::new(
            "provider_rejected",
            "failure_policy must be fail-closed",
        ));
    }
    model.definition_digest = adapter_digest(&model.canonical_json());
    Ok(model)
}

/// The process-local provider/model registry. Ids and versions are immutable;
/// re-registering the same identity with a different digest is refused.
#[derive(Debug, Clone, Default)]
pub struct ProviderRegistry {
    providers: BTreeMap<(String, String), ProviderDefinition>,
}

impl ProviderRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one provider definition.
    ///
    /// # Errors
    /// [`CompositionError`] when the same provider id/version is re-registered
    /// with a different digest.
    pub fn register(&mut self, provider: ProviderDefinition) -> Result<(), CompositionError> {
        let key = (provider.provider_id.clone(), provider.version.clone());
        if let Some(existing) = self.providers.get(&key) {
            if existing.definition_digest != provider.definition_digest {
                return Err(CompositionError::new(
                    "provider_immutable",
                    format!(
                        "provider {} {} is already registered with a different digest",
                        provider.provider_id, provider.version
                    ),
                ));
            }
            return Ok(());
        }
        self.providers.insert(key, provider);
        Ok(())
    }

    /// Resolves one exact provider version.
    #[must_use]
    pub fn get(&self, provider_id: &str, version: &str) -> Option<&ProviderDefinition> {
        self.providers
            .get(&(provider_id.to_owned(), version.to_owned()))
    }

    /// All providers in stable id/version order.
    pub fn iter(&self) -> impl Iterator<Item = &ProviderDefinition> {
        self.providers.values()
    }

    /// Locates one exact model contract across every registered provider.
    #[must_use]
    pub fn model(&self, model_id: &str, version: &str) -> Option<&ModelDefinition> {
        self.providers.values().find_map(|provider| {
            provider
                .models
                .iter()
                .find(|model| model.model_id == model_id && model.version == version)
        })
    }

    /// Number of registered providers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    /// Whether the registry is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Deterministic local transport boundary
// ---------------------------------------------------------------------------

/// The request/response adapter boundary between a model contract and its
/// implementation. A transport is deterministic and local: it encodes the
/// typed request into a provider-format text and decodes a provider-format
/// response back into a structured action or a classified fault. No transport
/// performs network I/O; a real provider client would be a separate,
/// explicitly approved integration.
pub trait ModelTransport: Send + Sync {
    /// A stable transport identity token used in evidence rows.
    fn name(&self) -> &'static str;
    /// Encodes one typed model request. Errors are classified faults.
    ///
    /// # Errors
    /// [`AdapterFault`] when the request cannot be encoded for the contract.
    fn encode(
        &self,
        request: &ModelRequest,
        model: &ModelDefinition,
    ) -> Result<String, AdapterFault>;
    /// Decodes one provider-format response.
    fn decode(&self, raw: &str, model: &ModelDefinition) -> ModelResponse;
}

/// The built-in deterministic local transport. The encoded form is a stable,
/// ordered field text derived from the typed request; the decoded form is the
/// historical action envelope (`action=tool&...` / `action=final&...`). This
/// transport proves the boundary is real: request encoding, response parsing,
/// parameter passthrough and error mapping all flow through
/// [`ModelTransport`], while remaining fully offline and deterministic.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeterministicLocalTransport;

impl ModelTransport for DeterministicLocalTransport {
    fn name(&self) -> &'static str {
        "deterministic-local"
    }

    fn encode(
        &self,
        request: &ModelRequest,
        model: &ModelDefinition,
    ) -> Result<String, AdapterFault> {
        let assembled_bytes = request.task.len() + request.context.len();
        if assembled_bytes > model.max_input_bytes {
            return Err(AdapterFault::BadParameters);
        }
        Ok(format!(
            "provider=model&model={}&attempt={}&task_len={}&context_len={}",
            model.model_id,
            request.attempt,
            request.task.len(),
            request.context.len()
        ))
    }

    fn decode(&self, raw: &str, model: &ModelDefinition) -> ModelResponse {
        if raw.len() > model.max_output_bytes {
            return ModelResponse::Fault(AdapterFault::OutputLimit);
        }
        let Ok(envelope) = parse_envelope(raw) else {
            return ModelResponse::Fault(AdapterFault::IllegalResponse);
        };
        match envelope.kind() {
            crate::envelope::EnvelopeKind::Tool => {
                let tool = envelope
                    .field("tool")
                    .map_or_else(|_| "", |value| value)
                    .to_owned();
                let args = envelope
                    .field("args")
                    .map_or_else(|_| "", |value| value)
                    .to_owned();
                if tool.is_empty() {
                    return ModelResponse::Fault(AdapterFault::IllegalResponse);
                }
                ModelResponse::Action(ModelAction::ToolCall { tool, args })
            }
            crate::envelope::EnvelopeKind::Final => {
                let answer = envelope
                    .field("answer")
                    .map_or_else(|_| "", |value| value)
                    .to_owned();
                if answer.is_empty() {
                    return ModelResponse::Fault(AdapterFault::IllegalResponse);
                }
                ModelResponse::Action(ModelAction::Final { answer })
            }
            crate::envelope::EnvelopeKind::Unknown => ModelResponse::Fault(AdapterFault::Unknown),
        }
    }
}

/// A model adapter driven by a [`ModelDefinition`] and a [`ModelTransport`].
/// This is the Round17 extension path: a new model enters the runtime by
/// registering this adapter (or any other [`crate::adapter::ModelAdapter`])
/// plus its definition — the handler's dispatch, the compiler and the reducer
/// are not modified. The implementation identity binds the transport and the
/// model id/version only: the definition's catalog, budgets and limits are
/// configuration, whose identity is carried by profiles, not by the
/// implementation digest.
pub struct TransportModelAdapter {
    identity: AdapterIdentity,
    model: ModelDefinition,
    transport: Arc<dyn ModelTransport>,
}

impl TransportModelAdapter {
    /// Builds the adapter from a model definition and a transport. The
    /// definition's implementation fields are advisory here; the provider
    /// document that references this adapter is verified against the live
    /// registry when it is registered.
    #[must_use]
    pub fn new(model: ModelDefinition, transport: Arc<dyn ModelTransport>) -> Self {
        let canonical = json!({
            "adapter": "transport_model",
            "model_id": model.model_id,
            "version": model.version,
            "transport": transport.name(),
        });
        let identity = AdapterIdentity {
            id: model.model_id.clone(),
            version: model.version.clone(),
            contract_pin: AdapterIdentity::pin_for(&model.model_id, &model.version),
            kind: AdapterKind::Model,
            implementation_digest: adapter_digest(&canonical),
            capabilities: vec!["model_invocation".to_owned()],
        };
        Self {
            identity,
            model,
            transport,
        }
    }

    /// The model contract this adapter serves.
    #[must_use]
    pub fn definition(&self) -> &ModelDefinition {
        &self.model
    }
}

impl crate::adapter::ModelAdapter for TransportModelAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ModelRequest) -> ModelResponse {
        // Request side of the boundary: encode and enforce input caps.
        let encoded = match self.transport.encode(request, &self.model) {
            Ok(encoded) => encoded,
            Err(fault) => return ModelResponse::Fault(fault),
        };
        // The deterministic local provider policy decides from the contract
        // and the request; a real provider would answer over its transport.
        let response_text = match deterministic_local_decision(&self.model, request) {
            ModelResponse::Action(action) => action.to_envelope(),
            ModelResponse::Fault(fault) => return ModelResponse::Fault(fault),
        };
        // Response side of the boundary: parse and enforce output caps. The
        // encoded request is the documented wire-side counterpart; decoding
        // always consumes the provider-format response text.
        debug_assert!(!encoded.is_empty());
        self.transport.decode(&response_text, &self.model)
    }
}

/// Renders the deterministic action a model contract produces for one task.
/// The deterministic local provider has no learning state: the contract
/// routes on the declared catalog and the observation, exactly like the
/// profile policy, but through the transport boundary.
#[must_use]
pub fn deterministic_local_decision(
    model: &ModelDefinition,
    request: &ModelRequest,
) -> ModelResponse {
    if request.task.trim().is_empty() {
        return ModelResponse::Action(ModelAction::Unknown {
            reason: "empty_task".to_owned(),
        });
    }
    if let Some(observation) = &request.current_observation {
        return ModelResponse::Action(ModelAction::Final {
            answer: observation.clone(),
        });
    }
    if let Some(historical) = crate::adapter::reusable_historical_result(request) {
        return ModelResponse::Action(ModelAction::Final {
            answer: historical.to_owned(),
        });
    }
    let Some(tool) = model.tool_catalog.first() else {
        return ModelResponse::Fault(AdapterFault::Capability);
    };
    ModelResponse::Action(ModelAction::ToolCall {
        tool: tool.clone(),
        args: request.task.clone(),
    })
}

/// A tool result projection used by evidence rows. Keeps the fault variant
/// out of [`ToolResult`] match arms that only need the observation text.
#[must_use]
pub fn observation_of(result: &ToolResult) -> Option<&str> {
    match result {
        ToolResult::Observation { observation } => Some(observation),
        ToolResult::Fault(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{EchoToolAdapter, ModelAdapter, ReactiveModelAdapter};

    fn registry_with() -> AdapterRegistry {
        let mut registry = AdapterRegistry::new();
        registry
            .register_model(Arc::new(
                ReactiveModelAdapter::new("route-model", "1.0.0", "search").expect("model"),
            ))
            .expect("register model");
        registry
            .register_tool(Arc::new(
                EchoToolAdapter::new("search", "1", "found").expect("tool"),
            ))
            .expect("register tool");
        registry
    }

    fn model_document() -> Value {
        json!({
            "model_id": "route-model",
            "version": "2.0.0",
            "implementation_id": "route-model",
            "implementation_version": "1.0.0",
            "tool_catalog": ["search"],
            "max_input_bytes": 1024,
            "max_output_bytes": 512,
        })
    }

    fn provider_document() -> Value {
        json!({
            "format": PROVIDER_FORMAT,
            "provider_id": "local-provider",
            "version": "1.0.0",
            "kind": LOCAL_DETERMINISTIC_PROVIDER,
            "models": [model_document()],
        })
    }

    #[test]
    fn provider_definition_binds_live_implementations_and_refuses_unknown() {
        let registry = registry_with();
        let provider =
            ProviderDefinition::from_value(&provider_document(), &registry).expect("provider");
        assert_eq!(provider.models.len(), 1);
        assert_eq!(
            provider.models[0].implementation_pin,
            AdapterIdentity::pin_for("route-model", "1.0.0")
        );
        assert_eq!(provider.models[0].response_type, ACTION_ENVELOPE_RESPONSE);
        assert_eq!(provider.models[0].failure_policy, FAIL_CLOSED_POLICY);

        let mut networked = provider_document();
        networked["kind"] = json!("external-cloud");
        let error = ProviderDefinition::from_value(&networked, &registry).unwrap_err();
        assert_eq!(error.code(), "provider_kind_rejected");

        let mut unknown = provider_document();
        unknown["models"][0]["implementation_id"] = json!("not-registered");
        let error = ProviderDefinition::from_value(&unknown, &registry).unwrap_err();
        assert_eq!(error.code(), "model_implementation_unknown");
    }

    #[test]
    fn provider_registry_is_immutable_per_id_version() {
        let mut providers = ProviderRegistry::new();
        let registry = registry_with();
        let provider =
            ProviderDefinition::from_value(&provider_document(), &registry).expect("provider");
        providers.register(provider).expect("register");
        // Identical re-registration is idempotent.
        let again =
            ProviderDefinition::from_value(&provider_document(), &registry).expect("provider");
        providers.register(again).expect("idempotent");
        // A changed model list under the same identity is refused.
        let mut changed = provider_document();
        changed["models"][0]["tool_catalog"] = json!(["search", "echo"]);
        let changed =
            ProviderDefinition::from_value(&changed, &registry).expect("changed provider");
        let error = providers.register(changed).unwrap_err();
        assert_eq!(error.code(), "provider_immutable");
        assert!(providers.model("route-model", "2.0.0").is_some());
        assert_eq!(providers.len(), 1);
    }

    #[test]
    fn tool_definition_schema_rejects_duplicates_unknown_missing_and_illegal_types() {
        let registry = registry_with();
        let document = json!({
            "format": TOOL_DEFINITION_FORMAT,
            "tool_id": "search",
            "version": "1.0.0",
            "implementation_id": "search",
            "implementation_version": "1",
            "params": [
                {"name": "query", "value_type": "string", "required": true, "max_bytes": 64},
                {"name": "limit", "value_type": "int64", "required": false, "max_bytes": 8},
                {"name": "verbose", "value_type": "bool", "required": false, "max_bytes": 5},
                {"name": "tags", "value_type": "list", "required": false, "max_bytes": 64},
            ],
            "returns": {"value_type": "string", "max_bytes": 256},
            "side_effect": "pure",
            "max_request_bytes": 128,
        });
        let definition = ToolDefinition::from_value(&document, &registry).expect("definition");
        assert_eq!(definition.params.len(), 4);
        assert_eq!(definition.side_effect, SideEffectClass::Pure);

        let ok = definition
            .validate_params("query=tides;limit=10;verbose=true;tags=a,b")
            .expect("valid params");
        assert_eq!(ok.get("limit"), Some(&NativeValue::Int(10)));
        assert_eq!(ok.get("verbose"), Some(&NativeValue::Bool(true)));
        assert!(matches!(ok.get("tags"), Some(NativeValue::List(items)) if items.len() == 2));

        // Duplicate parameter.
        let error = definition
            .validate_params("query=tides;query=again")
            .unwrap_err();
        assert_eq!(error.code(), "tool_param_duplicate");
        // Unknown parameter.
        let error = definition
            .validate_params("query=tides;nope=1")
            .unwrap_err();
        assert_eq!(error.code(), "tool_param_unknown");
        // Missing required parameter.
        let error = definition.validate_params("limit=3").unwrap_err();
        assert_eq!(error.code(), "tool_param_missing");
        // Illegal type.
        let error = definition
            .validate_params("query=tides;limit=abc")
            .unwrap_err();
        assert_eq!(error.code(), "tool_param_type_rejected");
        let error = definition
            .validate_params("query=tides;verbose=yes")
            .unwrap_err();
        assert_eq!(error.code(), "tool_param_type_rejected");
        let error = definition
            .validate_params("query=tides;tags=a, b")
            .unwrap_err();
        assert_eq!(error.code(), "tool_param_type_rejected");
        // Malformed segment.
        let error = definition.validate_params("query").unwrap_err();
        assert_eq!(error.code(), "tool_param_malformed");
        // Request size cap.
        let long = format!("query={}", "x".repeat(200));
        let error = definition.validate_params(&long).unwrap_err();
        assert_eq!(error.code(), "tool_request_limit_rejected");

        // Return validation.
        definition.validate_return("found:tides").expect("return");
        let error = definition.validate_return("").unwrap_err();
        assert_eq!(error.code(), "tool_return_rejected");
        let error = definition.validate_return(&"x".repeat(300)).unwrap_err();
        assert_eq!(error.code(), "tool_return_limit_rejected");
    }

    #[test]
    fn tool_definition_refuses_unregistered_or_wrong_version_implementations() {
        let registry = registry_with();
        let mut document = json!({
            "format": TOOL_DEFINITION_FORMAT,
            "tool_id": "search",
            "version": "1.0.0",
            "implementation_id": "search",
            "implementation_version": "2",
        });
        let error = ToolDefinition::from_value(&document, &registry).unwrap_err();
        assert_eq!(error.code(), "tool_implementation_mismatch");
        document["implementation_id"] = json!("ghost");
        let error = ToolDefinition::from_value(&document, &registry).unwrap_err();
        assert_eq!(error.code(), "tool_implementation_unknown");
        // A model implementation cannot back a tool definition: the tool
        // namespace lookup refuses it before any kind confusion is possible.
        document["implementation_id"] = json!("route-model");
        document["implementation_version"] = json!("1.0.0");
        let error = ToolDefinition::from_value(&document, &registry).unwrap_err();
        assert_eq!(error.code(), "tool_implementation_unknown");
    }

    #[test]
    fn deterministic_transport_encodes_parses_and_maps_errors() {
        let registry = registry_with();
        let provider =
            ProviderDefinition::from_value(&provider_document(), &registry).expect("provider");
        let model = provider.models[0].clone();
        let transport = DeterministicLocalTransport;
        let request = ModelRequest {
            invocation_id: "k#1".into(),
            component: "c".into(),
            agent_id: "n".into(),
            task: "tides".into(),
            context: String::new(),
            current_observation: None,
            historical_result: None,
            attempt: 1,
            occurrence: "occ-test".to_owned(),
            capabilities: vec![],
            conversation: String::new(),
        };
        let encoded = transport.encode(&request, &model).expect("encode");
        assert!(encoded.starts_with("provider=model&model=route-model"));
        // The encoded request is not itself a decision; decoding it maps to
        // the fail-closed unknown branch rather than inventing an action.
        assert!(matches!(
            transport.decode(&encoded, &model),
            ModelResponse::Fault(AdapterFault::Unknown)
        ));
        // A legal response envelope decodes into the structured action.
        let action = format!("action=tool&tool=search&args={}", request.task);
        assert!(matches!(
            transport.decode(&action, &model),
            ModelResponse::Action(ModelAction::ToolCall { ref tool, .. }) if tool == "search"
        ));
        let final_envelope = "action=final&answer=done";
        assert!(matches!(
            transport.decode(final_envelope, &model),
            ModelResponse::Action(ModelAction::Final { .. })
        ));
        // An over-limit response is classified, not truncated.
        let oversized = "x".repeat(model.max_output_bytes + 1);
        assert!(matches!(
            transport.decode(&oversized, &model),
            ModelResponse::Fault(AdapterFault::OutputLimit)
        ));
        // An over-limit request is refused before any response exists.
        let big_request = ModelRequest {
            task: "x".repeat(model.max_input_bytes + 1),
            ..request.clone()
        };
        assert!(matches!(
            transport.encode(&big_request, &model),
            Err(AdapterFault::BadParameters)
        ));
    }

    #[test]
    fn transport_adapter_identity_is_stable_across_configuration_changes() {
        let registry = registry_with();
        let provider =
            ProviderDefinition::from_value(&provider_document(), &registry).expect("provider");
        let model = provider.models[0].clone();
        let adapter =
            TransportModelAdapter::new(model.clone(), Arc::new(DeterministicLocalTransport));
        assert_eq!(adapter.identity().id, "route-model");
        assert_eq!(adapter.identity().version, "2.0.0");
        assert_eq!(
            adapter.identity().contract_pin,
            AdapterIdentity::pin_for("route-model", "2.0.0")
        );
        // A configuration-only change (a different catalog) does not change
        // the implementation identity: configuration is profile territory.
        let mut reconfigured = model.clone();
        reconfigured.tool_catalog = vec!["echo".to_owned()];
        let reconfigured =
            TransportModelAdapter::new(reconfigured, Arc::new(DeterministicLocalTransport));
        assert_eq!(
            adapter.identity().implementation_digest,
            reconfigured.identity().implementation_digest
        );
        // A different transport or model identity is a different
        // implementation.
        struct OtherTransport;
        impl ModelTransport for OtherTransport {
            fn name(&self) -> &'static str {
                "other"
            }
            fn encode(
                &self,
                _request: &ModelRequest,
                _model: &ModelDefinition,
            ) -> Result<String, AdapterFault> {
                Ok(String::new())
            }
            fn decode(&self, _raw: &str, _model: &ModelDefinition) -> ModelResponse {
                ModelResponse::Fault(AdapterFault::Unknown)
            }
        }
        let other_transport = TransportModelAdapter::new(model.clone(), Arc::new(OtherTransport));
        assert_ne!(
            adapter.identity().implementation_digest,
            other_transport.identity().implementation_digest
        );
        let mut renamed = model.clone();
        renamed.model_id = "other-model".to_owned();
        renamed.version = "1.0.0".to_owned();
        let other_model =
            TransportModelAdapter::new(renamed, Arc::new(DeterministicLocalTransport));
        assert_ne!(adapter.identity().id, other_model.identity().id);
    }

    #[test]
    fn deterministic_local_decision_routes_on_catalog_and_observation() {
        let registry = registry_with();
        let provider =
            ProviderDefinition::from_value(&provider_document(), &registry).expect("provider");
        let model = provider.models[0].clone();
        let request = ModelRequest {
            invocation_id: "k#1".into(),
            component: "c".into(),
            agent_id: "n".into(),
            task: "tides".into(),
            context: String::new(),
            current_observation: None,
            historical_result: None,
            attempt: 1,
            occurrence: "occ-test".to_owned(),
            capabilities: vec![],
            conversation: String::new(),
        };
        assert!(matches!(
            deterministic_local_decision(&model, &request),
            ModelResponse::Action(ModelAction::ToolCall { ref tool, .. }) if tool == "search"
        ));
        let observed = ModelRequest {
            context: "obs=search:tide-table".into(),
            current_observation: Some("search:tide-table".into()),
            ..request.clone()
        };
        assert!(matches!(
            deterministic_local_decision(&model, &observed),
            ModelResponse::Action(ModelAction::Final { ref answer }) if answer == "search:tide-table"
        ));
        let empty = ModelRequest {
            task: "  ".into(),
            ..request
        };
        assert!(matches!(
            deterministic_local_decision(&model, &empty),
            ModelResponse::Action(ModelAction::Unknown { .. })
        ));
    }

    #[test]
    fn observation_of_projection_keeps_faults_explicit() {
        let observation = ToolResult::Observation {
            observation: "value".into(),
        };
        assert_eq!(observation_of(&observation), Some("value"));
        let fault = ToolResult::Fault(AdapterFault::Timeout);
        assert!(observation_of(&fault).is_none());
    }
}
