//! Bounded deterministic data functions used by the experimental local tools.
//!
//! These functions consume admitted call parameters only. They deliberately
//! have no filesystem, network, process, credential, or ambient-project access.
//! JSON results are encoded as strings by [`encode_local_output`]; no formal
//! Value or Record variant is introduced.

use crate::adapter::{
    AdapterFault, AdapterIdentity, AdapterKind, ToolAdapter, ToolRequest, ToolResult,
    adapter_digest,
};
use crate::error::CompositionError;
use crate::extension::decode_param_value_segment;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub const LOCAL_DATA_MAX_INPUT_BYTES: usize = 64 * 1024;
pub const LOCAL_DATA_MAX_OUTPUT_BYTES: usize = 64 * 1024;
pub const LOCAL_DATA_MAX_NODES: usize = 4096;
pub const LOCAL_DATA_MAX_DEPTH: usize = 32;
pub const LOCAL_DATA_MAX_RESULTS: usize = 128;
pub const LOCAL_DATA_MAX_QUERY_BYTES: usize = 1024;

pub(crate) fn argument_error(message: impl Into<String>) -> CompositionError {
    CompositionError::new("local_argument_rejected", message)
}

pub(crate) fn object(params: &Value) -> Result<&Map<String, Value>, CompositionError> {
    params
        .as_object()
        .ok_or_else(|| argument_error("tool parameters must be a JSON object"))
}

pub(crate) fn inspect_params(params: &Value) -> Result<(), CompositionError> {
    let bytes = serde_json::to_vec(params)
        .map_err(|error| argument_error(format!("parameters are not serializable: {error}")))?;
    if bytes.len() > LOCAL_DATA_MAX_INPUT_BYTES {
        return Err(CompositionError::new(
            "local_input_limit",
            format!("serialized parameters exceed {LOCAL_DATA_MAX_INPUT_BYTES} bytes"),
        ));
    }
    let mut nodes = 0usize;
    inspect_value(params, 0, &mut nodes)
}

fn inspect_value(value: &Value, depth: usize, nodes: &mut usize) -> Result<(), CompositionError> {
    if depth > LOCAL_DATA_MAX_DEPTH {
        return Err(CompositionError::new(
            "local_depth_limit",
            format!("JSON nesting exceeds {LOCAL_DATA_MAX_DEPTH}"),
        ));
    }
    *nodes = nodes.saturating_add(1);
    if *nodes > LOCAL_DATA_MAX_NODES {
        return Err(CompositionError::new(
            "local_scan_limit",
            format!("JSON value exceeds {LOCAL_DATA_MAX_NODES} nodes"),
        ));
    }
    match value {
        Value::Array(items) => {
            for item in items {
                inspect_value(item, depth + 1, nodes)?;
            }
        }
        Value::Object(fields) => {
            for field in fields.values() {
                inspect_value(field, depth + 1, nodes)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn result(value: Value) -> Result<Value, CompositionError> {
    let bytes = serde_json::to_vec(&value)
        .map_err(|error| argument_error(format!("result is not serializable: {error}")))?;
    if bytes.len() > LOCAL_DATA_MAX_OUTPUT_BYTES {
        return Err(CompositionError::new(
            "local_output_limit",
            format!("result exceeds {LOCAL_DATA_MAX_OUTPUT_BYTES} bytes"),
        ));
    }
    Ok(value)
}

pub(crate) fn bool_param(
    params: &Map<String, Value>,
    name: &str,
    default: bool,
) -> Result<bool, CompositionError> {
    match params.get(name) {
        None => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(Value::String(value)) => value
            .parse::<bool>()
            .map_err(|_| argument_error(format!("{name} must be true or false"))),
        _ => Err(argument_error(format!("{name} must be a boolean"))),
    }
}

pub(crate) fn flexible_json(value: &Value) -> Result<Value, CompositionError> {
    match value {
        Value::String(text) => parse_json_text(text),
        other => Ok(other.clone()),
    }
}

pub(crate) fn result_limit(params: &Map<String, Value>) -> Result<usize, CompositionError> {
    let Some(value) = params.get("max_results") else {
        return Ok(LOCAL_DATA_MAX_RESULTS);
    };
    let limit = match value {
        Value::Number(number) => number
            .as_u64()
            .and_then(|number| usize::try_from(number).ok()),
        Value::String(text) => text.parse::<usize>().ok(),
        _ => None,
    }
    .ok_or_else(|| argument_error("max_results must be a non-negative integer"))?;
    if limit > LOCAL_DATA_MAX_RESULTS {
        return Err(CompositionError::new(
            "local_result_limit",
            format!("max_results exceeds {LOCAL_DATA_MAX_RESULTS}"),
        ));
    }
    Ok(limit)
}

/// Searches line-oriented text and returns actual matching lines.
///
/// Parameters: `text`, `query`, optional `ignore_case`, and `max_results`.
/// Matching is deterministic Unicode lowercase folding when `ignore_case` is
/// true. No regular expression engine or arbitrary path is accepted.
pub fn text_search(params: &Value) -> Result<Value, CompositionError> {
    inspect_params(params)?;
    let params = object(params)?;
    let text = params
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| argument_error("text must be a string"))?;
    let query = params
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| argument_error("query must be a string"))?;
    if query.is_empty() || query.len() > LOCAL_DATA_MAX_QUERY_BYTES {
        return Err(argument_error(format!(
            "query must contain 1..={LOCAL_DATA_MAX_QUERY_BYTES} bytes"
        )));
    }
    let ignore_case = bool_param(params, "ignore_case", false)?;
    let limit = result_limit(params)?;
    let folded_query = if ignore_case {
        query.to_lowercase()
    } else {
        query.to_owned()
    };
    let mut matches = Vec::new();
    let mut truncated = false;
    for (index, line) in text.lines().enumerate() {
        let is_match = if ignore_case {
            line.to_lowercase().contains(&folded_query)
        } else {
            line.contains(query)
        };
        if !is_match {
            continue;
        }
        if matches.len() == limit {
            truncated = true;
            break;
        }
        matches.push(serde_json::json!({
            "line": index + 1,
            "text": line,
        }));
    }
    result(serde_json::json!({
        "count": matches.len(),
        "matches": matches,
        "truncated": truncated,
    }))
}

pub(crate) fn parse_json_text(text: &str) -> Result<Value, CompositionError> {
    // Round35 application chaining: upstream local tool observations reach
    // consumers wrapped in their deterministic transport envelopes (for
    // example `action=final&answer=local-search:json:{...}`). Tolerate one
    // leading `<transport-tag>:json:` wrapper when the tag carries no JSON
    // structure, and keep the historical `json:` prefix rule byte-compatible.
    let stripped = match text.split_once(":json:") {
        Some((tag, rest)) if !tag.contains(':') && !tag.contains('{') && !tag.contains('[') => rest,
        _ => text.strip_prefix("json:").unwrap_or(text),
    };
    serde_json::from_str(stripped).map_err(|error| {
        CompositionError::new(
            "local_json_rejected",
            format!("invalid JSON input: {error}"),
        )
    })
}

fn document(value: Option<&Value>) -> Result<Value, CompositionError> {
    match value {
        Some(Value::String(text)) => parse_json_text(text),
        Some(value) => Ok(value.clone()),
        None => Err(argument_error("document is required")),
    }
}

pub(crate) fn pointer<'a>(value: &'a Value, path: &str) -> Result<&'a Value, CompositionError> {
    value.pointer(path).ok_or_else(|| {
        CompositionError::new(
            "local_json_path",
            format!("JSON pointer {path:?} does not exist"),
        )
    })
}

fn projection_key(path: &str) -> Result<String, CompositionError> {
    if path.is_empty() {
        return Ok("value".to_owned());
    }
    if !path.starts_with('/') {
        return Err(argument_error("select entries must be JSON pointers"));
    }
    path.rsplit('/')
        .next()
        .map(|token| token.replace("~1", "/").replace("~0", "~"))
        .ok_or_else(|| argument_error("select path has no field name"))
}

/// Extracts a JSON pointer, optionally filters an array by equality, projects
/// selected fields, and applies a hard result limit.
///
/// Parameters: `document` (JSON text or an imported JSON value), optional
/// `path`, `where: {path, equals}`, `select: [JSON pointer]`, `max_results`.
pub fn json_transform(params: &Value) -> Result<Value, CompositionError> {
    inspect_params(params)?;
    let params = object(params)?;
    let document = document(params.get("document"))?;
    let mut document_nodes = 0usize;
    inspect_value(&document, 0, &mut document_nodes)?;
    let path = params.get("path").and_then(Value::as_str).unwrap_or("");
    let selected = pointer(&document, path)?;
    let filter = params.get("where").map(flexible_json).transpose()?;
    let select = params.get("select").map(flexible_json).transpose()?;
    let select = select
        .as_ref()
        .map(|value| {
            value
                .as_array()
                .ok_or_else(|| argument_error("select must be an array of JSON pointers"))
        })
        .transpose()?;
    let limit = result_limit(params)?;

    let candidates: Vec<&Value> = if filter.is_some() || select.is_some() {
        selected
            .as_array()
            .ok_or_else(|| argument_error("filter/projection requires an array at path"))?
            .iter()
            .collect()
    } else if let Value::Array(items) = selected {
        items.iter().collect()
    } else {
        vec![selected]
    };

    let mut items = Vec::new();
    let mut truncated = false;
    for candidate in candidates {
        if let Some(filter) = &filter {
            let filter = filter
                .as_object()
                .ok_or_else(|| argument_error("where must be an object"))?;
            if filter.len() != 2 {
                return Err(argument_error("where accepts exactly path and equals"));
            }
            let filter_path = filter
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| argument_error("where.path must be a JSON pointer"))?;
            let expected = filter
                .get("equals")
                .ok_or_else(|| argument_error("where.equals is required"))?;
            if pointer(candidate, filter_path)? != expected {
                continue;
            }
        }
        if items.len() == limit {
            truncated = true;
            break;
        }
        let projected = if let Some(select) = select {
            let mut output = Map::new();
            let mut names = BTreeSet::new();
            for path in select {
                let path = path
                    .as_str()
                    .ok_or_else(|| argument_error("select entries must be strings"))?;
                let name = projection_key(path)?;
                if !names.insert(name.clone()) {
                    return Err(argument_error(format!(
                        "select output field {name:?} is duplicated"
                    )));
                }
                output.insert(name, pointer(candidate, path)?.clone());
            }
            Value::Object(output)
        } else {
            candidate.clone()
        };
        items.push(projected);
    }
    result(serde_json::json!({
        "count": items.len(),
        "items": items,
        "truncated": truncated,
    }))
}

pub(crate) fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn escape_pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

pub(crate) fn differences(left: &Value, right: &Value, path: &str, output: &mut Vec<Value>) {
    if output.len() == LOCAL_DATA_MAX_RESULTS || left == right {
        return;
    }
    match (left, right) {
        (Value::Object(left), Value::Object(right)) => {
            let keys: BTreeSet<&String> = left.keys().chain(right.keys()).collect();
            for key in keys {
                if output.len() == LOCAL_DATA_MAX_RESULTS {
                    break;
                }
                let child = format!("{path}/{}", escape_pointer_token(key));
                match (left.get(key), right.get(key)) {
                    (Some(left), Some(right)) => differences(left, right, &child, output),
                    _ => output.push(Value::String(child)),
                }
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            for index in 0..left.len().max(right.len()) {
                let child = format!("{path}/{index}");
                match (left.get(index), right.get(index)) {
                    (Some(left), Some(right)) => differences(left, right, &child, output),
                    _ => output.push(Value::String(child)),
                }
                if output.len() == LOCAL_DATA_MAX_RESULTS {
                    break;
                }
            }
        }
        _ => output.push(if path.is_empty() {
            Value::String(String::new())
        } else {
            Value::String(path.to_owned())
        }),
    }
}

/// Validates required JSON pointers/types and compares two bounded values.
/// Validation failures are data (`valid: false`), not permission directives.
pub fn validate_compare(params: &Value) -> Result<Value, CompositionError> {
    inspect_params(params)?;
    let params = object(params)?;
    let parse_json = bool_param(params, "parse_json", false)?;
    let admitted = |name: &str| -> Result<Value, CompositionError> {
        let value = params
            .get(name)
            .ok_or_else(|| argument_error(format!("{name} is required")))?;
        if parse_json {
            if let Value::String(text) = value {
                return parse_json_text(text);
            }
        }
        Ok(value.clone())
    };
    let left = admitted("left")?;
    let right = admitted("right")?;
    let mut compared_nodes = 0usize;
    inspect_value(&left, 0, &mut compared_nodes)?;
    inspect_value(&right, 0, &mut compared_nodes)?;
    let mut errors = Vec::new();
    let required = params.get("required").map(flexible_json).transpose()?;
    if let Some(required) = &required {
        for rule in required
            .as_array()
            .ok_or_else(|| argument_error("required must be an array"))?
        {
            let rule = rule
                .as_object()
                .ok_or_else(|| argument_error("required entries must be objects"))?;
            if rule.len() > 3 || rule.len() < 2 || (rule.len() == 3 && !rule.contains_key("value"))
            {
                return Err(argument_error(
                    "required entries accept path, type and an optional independent value",
                ));
            }
            let path = rule
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| argument_error("required.path must be a string"))?;
            let expected = rule
                .get("type")
                .and_then(Value::as_str)
                .ok_or_else(|| argument_error("required.type must be a string"))?;
            let actual = left.pointer(path);
            match actual {
                Some(value) if value_kind(value) == expected => {}
                Some(value) => errors.push(serde_json::json!({
                    "path": path,
                    "error": "type_mismatch",
                    "expected": expected,
                    "actual": value_kind(value),
                })),
                None => errors.push(serde_json::json!({
                    "path": path,
                    "error": "missing",
                })),
            }
            if let (Some(actual), Some(independent)) = (actual, rule.get("value"))
                && actual != independent
            {
                errors.push(serde_json::json!({
                    "path": path,
                    "error": "value_mismatch",
                    "expected": independent,
                    "actual": actual,
                }));
            }
        }
    }
    let mut changed = Vec::new();
    differences(&left, &right, "", &mut changed);
    let equal = changed.is_empty();
    let differences_truncated = !equal && changed.len() == LOCAL_DATA_MAX_RESULTS;
    if bool_param(params, "expect_equal", false)? && !equal {
        errors.push(serde_json::json!({"error": "not_equal"}));
    }
    result(serde_json::json!({
        "valid": errors.is_empty(),
        "errors": errors,
        "equal": equal,
        "left_type": value_kind(&left),
        "right_type": value_kind(&right),
        "differences": changed,
        "differences_truncated": differences_truncated,
    }))
}

/// Encodes a local tool result as an admitted structured string. The prefix
/// prevents a JSON document from being mistaken for a native formal Record.
pub fn encode_local_output(value: &Value) -> Result<String, CompositionError> {
    let encoded = serde_json::to_string(value)
        .map_err(|error| argument_error(format!("result encoding failed: {error}")))?;
    let output = format!("json:{encoded}");
    if output.len() > LOCAL_DATA_MAX_OUTPUT_BYTES {
        return Err(CompositionError::new(
            "local_output_limit",
            format!("encoded result exceeds {LOCAL_DATA_MAX_OUTPUT_BYTES} bytes"),
        ));
    }
    Ok(output)
}

/// The closed local-data implementations admitted by the unified Adapter
/// Registry. No shell, dynamic library, network target, or user-supplied code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalDataOperation {
    TextSearch,
    JsonTransform,
    ValidateCompare,
    EvidenceEnvelope,
    EventFilter,
    Timeline,
    Correlate,
    AcceptanceGate,
    FieldText,
    SourceAttestation,
    CaseExpectations,
    ForensicReview,
}

impl LocalDataOperation {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TextSearch => "local-text-search@1",
            Self::JsonTransform => "local-json-transform@1",
            Self::ValidateCompare => "local-validate-compare@1",
            Self::EvidenceEnvelope => "local-evidence-envelope@1",
            Self::EventFilter => "local-event-filter@1",
            Self::Timeline => "local-timeline@1",
            Self::Correlate => "local-correlate@1",
            Self::AcceptanceGate => "local-acceptance-gate@1",
            Self::FieldText => "local-field-text@1",
            Self::SourceAttestation => "local-source-attestation@1",
            Self::CaseExpectations => "local-case-expectations@1",
            Self::ForensicReview => "local-forensic-review@1",
        }
    }

    /// Parses the host-declared implementation token used by Studio registration.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "local-text-search@1" => Some(Self::TextSearch),
            "local-json-transform@1" => Some(Self::JsonTransform),
            "local-validate-compare@1" => Some(Self::ValidateCompare),
            "local-evidence-envelope@1" => Some(Self::EvidenceEnvelope),
            "local-event-filter@1" => Some(Self::EventFilter),
            "local-timeline@1" => Some(Self::Timeline),
            "local-correlate@1" => Some(Self::Correlate),
            "local-acceptance-gate@1" => Some(Self::AcceptanceGate),
            "local-field-text@1" => Some(Self::FieldText),
            "local-source-attestation@1" => Some(Self::SourceAttestation),
            "local-case-expectations@1" => Some(Self::CaseExpectations),
            "local-forensic-review@1" => Some(Self::ForensicReview),
            _ => None,
        }
    }

    fn invoke(self, params: &Value) -> Result<Value, CompositionError> {
        match self {
            Self::TextSearch => text_search(params),
            Self::JsonTransform => json_transform(params),
            Self::ValidateCompare => validate_compare(params),
            Self::EvidenceEnvelope => crate::local_forensics::evidence_envelope(params),
            Self::EventFilter => crate::local_forensics::event_filter(params),
            Self::Timeline => crate::local_forensics::timeline(params),
            Self::Correlate => crate::local_forensics::correlate(params),
            Self::AcceptanceGate => crate::local_forensics::acceptance_gate(params),
            Self::FieldText => crate::local_forensics::field_text(params),
            Self::SourceAttestation => crate::local_forensics::source_attestation(params),
            Self::CaseExpectations => crate::local_forensics::case_expectations(params),
            Self::ForensicReview => crate::local_forensics::forensic_review(params),
        }
    }
}

/// One immutable local-data implementation/configuration. Distinct adapter ids
/// can expose different result ceilings of the same operation without changing
/// the core handler dispatch or sharing authorization state.
#[derive(Debug, Clone)]
pub struct LocalDataToolAdapter {
    identity: AdapterIdentity,
    operation: LocalDataOperation,
    result_cap: usize,
}

impl LocalDataToolAdapter {
    /// Creates an implementation with the global deterministic result ceiling.
    pub fn new(
        id: &str,
        version: &str,
        operation: LocalDataOperation,
    ) -> Result<Self, CompositionError> {
        Self::with_result_cap(id, version, operation, LOCAL_DATA_MAX_RESULTS)
    }

    /// Creates one legal configuration of a shared implementation.
    pub fn with_result_cap(
        id: &str,
        version: &str,
        operation: LocalDataOperation,
        result_cap: usize,
    ) -> Result<Self, CompositionError> {
        if id.trim().is_empty()
            || version.trim().is_empty()
            || result_cap == 0
            || result_cap > LOCAL_DATA_MAX_RESULTS
        {
            return Err(CompositionError::new(
                "local_adapter_config_rejected",
                format!(
                    "id/version are required and result_cap must be 1..={LOCAL_DATA_MAX_RESULTS}"
                ),
            ));
        }
        let canonical = serde_json::json!({
            "adapter": operation.as_str(),
            "id": id,
            "version": version,
            "config": {"result_cap": result_cap},
        });
        Ok(Self {
            identity: AdapterIdentity {
                id: id.to_owned(),
                version: version.to_owned(),
                contract_pin: AdapterIdentity::pin_for(id, version),
                kind: AdapterKind::Tool,
                implementation_digest: adapter_digest(&canonical),
                capabilities: vec![
                    "tool_invocation".to_owned(),
                    "local_data_read".to_owned(),
                    "effect:pure".to_owned(),
                    "host:in-process-worker".to_owned(),
                ],
            },
            operation,
            result_cap,
        })
    }
}

fn adapter_params(args: &str) -> Result<Value, CompositionError> {
    let mut params = Map::new();
    for segment in crate::extension::split_segments(args) {
        let Some((name, raw)) = segment.split_once('=') else {
            return Err(argument_error(
                "local arguments must be name=value segments",
            ));
        };
        if name.is_empty()
            || !name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        {
            return Err(argument_error("local argument name is not a safe token"));
        }
        let value = decode_param_value_segment(raw);
        if params
            .insert(name.to_owned(), Value::String(value))
            .is_some()
        {
            return Err(argument_error(format!("duplicate local argument {name}")));
        }
    }
    Ok(Value::Object(params))
}

fn adapter_fault(error: &CompositionError) -> AdapterFault {
    if error.code() == "local_output_limit" {
        AdapterFault::OutputLimit
    } else {
        AdapterFault::BadParameters
    }
}

impl ToolAdapter for LocalDataToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        let outcome = (|| -> Result<String, CompositionError> {
            let mut params = adapter_params(&request.args)?;
            if !matches!(
                self.operation,
                LocalDataOperation::ValidateCompare | LocalDataOperation::FieldText
            ) {
                let object = params
                    .as_object_mut()
                    .ok_or_else(|| argument_error("local parameters must be an object"))?;
                if let Some(limit) = object.get("max_results") {
                    let probe = Map::from_iter([("max_results".to_owned(), limit.clone())]);
                    if result_limit(&probe)? > self.result_cap {
                        return Err(CompositionError::new(
                            "local_result_limit",
                            format!(
                                "max_results exceeds this configuration's {}",
                                self.result_cap
                            ),
                        ));
                    }
                } else {
                    object.insert(
                        "max_results".to_owned(),
                        Value::Number(serde_json::Number::from(self.result_cap)),
                    );
                }
            }
            let value = self.operation.invoke(&params)?;
            if matches!(self.operation, LocalDataOperation::FieldText) {
                // Bare scalar text for condition/branch controls; no json:
                // object wrapper and no fabricated structure.
                match value {
                    Value::String(text) => Ok(text),
                    _ => Err(argument_error("field text must resolve to a string")),
                }
            } else {
                encode_local_output(&value)
            }
        })();
        match outcome {
            Ok(observation) => ToolResult::Observation { observation },
            Err(error) => ToolResult::Fault(adapter_fault(&error)),
        }
    }
}
