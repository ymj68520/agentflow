//! Native structured values for agent dataflow (INTERNAL / NON-WIRE).
//!
//! The frozen ports still carry admitted strings. This module is the typed
//! view over those strings: a JSON text is a string, never a native record.
//! Prompt binding, field selection and tool-return checks happen here so a
//! model input is an explicit assembly, not an ad-hoc concatenation the
//! caller invents per test.

use crate::error::CompositionError;
use std::collections::BTreeMap;

/// A native value. [`Self::String`] is the only way a JSON text appears:
/// it is not decoded into [`Self::Fields`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeValue {
    /// An admitted string, including a JSON document that was not decoded.
    String(String),
    /// A signed integer.
    Int(i64),
    /// A boolean.
    Bool(bool),
    /// An ordered list of native values.
    List(Vec<NativeValue>),
    /// A native record. Constructed only by field assembly, never by parsing
    /// a JSON string.
    Fields(BTreeMap<String, NativeValue>),
}

impl NativeValue {
    /// Stable kind token. A JSON string reports `string`, not `record`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::String(_) => "string",
            Self::Int(_) => "int64",
            Self::Bool(_) => "bool",
            Self::List(_) => "list",
            Self::Fields(_) => "fields",
        }
    }

    /// The string payload, when this value is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }
}

/// One explicitly assembled model input. The envelope string is what the
/// frozen port still carries; `fields` is the native assembly beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembledInput {
    /// Prompt text after variable binding.
    pub text: String,
    /// Native fields that produced `text`. A JSON string is not a field map.
    pub fields: BTreeMap<String, NativeValue>,
    /// Whether a prior tool observation was selected into the assembly.
    pub observation_bound: bool,
}

/// Rejects treating a JSON string as a native record.
///
/// # Errors
/// [`CompositionError`] with `json_string_is_not_record` when `text` is a
/// JSON object or array. Other strings are returned as [`NativeValue::String`].
pub fn native_string(text: &str) -> Result<NativeValue, CompositionError> {
    let trimmed = text.trim();
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        return Err(CompositionError::new(
            "json_string_is_not_record",
            "a JSON string is an admitted string, not a native record",
        ));
    }
    Ok(NativeValue::String(text.to_owned()))
}

/// Selects one string field from a native record.
///
/// # Errors
/// [`CompositionError`] when the field is missing or not a string.
pub fn select_field<'a>(
    fields: &'a BTreeMap<String, NativeValue>,
    name: &str,
) -> Result<&'a str, CompositionError> {
    match fields.get(name) {
        Some(NativeValue::String(value)) => Ok(value),
        Some(other) => Err(CompositionError::new(
            "structured_field_type",
            format!("field {name} is {}, not string", other.kind()),
        )),
        None => Err(CompositionError::new(
            "structured_field_missing",
            format!("field {name} is not in the assembled record"),
        )),
    }
}

/// Binds `{name}` placeholders from native string fields. Unknown
/// placeholders are rejected rather than left in the prompt.
///
/// # Errors
/// [`CompositionError`] when a placeholder has no string field.
pub fn bind_prompt(
    template: &str,
    fields: &BTreeMap<String, NativeValue>,
) -> Result<String, CompositionError> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                "prompt template has an unclosed placeholder",
            ));
        };
        let name = &after[..end];
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                format!("illegal prompt placeholder {name:?}"),
            ));
        }
        let value = select_field(fields, name)?;
        out.push_str(value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Splits a digest-valid AFINT1 Followup bound input into the current user
/// task and the explicitly historical prior result. The transcript remains in
/// the original string for context consumers; it is never interpreted as a
/// current Run observation here.
pub(crate) fn followup_task_parts(bound: &str) -> Option<(&str, Option<&str>)> {
    let (current, rest) = bound.rsplit_once("\n\n[follow-up of ")?;
    let (history, transcript) = rest.split_once("\n\n[confirmed transcript]\n")?;
    let value: serde_json::Value = serde_json::from_str(transcript).ok()?;
    let object = value.as_object()?;
    if object.len() != 3
        || object.get("schema").and_then(serde_json::Value::as_str)
            != Some("agent-followup-confirmed-transcript-v1")
    {
        return None;
    }
    let messages = object.get("messages")?.as_array()?;
    let expected = crate::adapter::adapter_digest(&serde_json::json!({
        "schema": crate::agent::AGENT_INPUT_SNAPSHOT_SCHEMA,
        "window": messages,
    }));
    if object.get("digest").and_then(serde_json::Value::as_str) != Some(expected.as_str()) {
        return None;
    }
    let prior_result = if history.ends_with("; no committed result]") {
        None
    } else {
        let (_, result) = history.split_once("]\n")?;
        Some(result)
    };
    Some((current, prior_result))
}

/// Whether the current user input is an explicit `name=value;...` tool
/// parameter document. This is syntax only: validation against the selected
/// ToolDefinition still happens at the real dispatch boundary. Natural-language
/// Followups may instead reuse their explicitly historical result.
pub(crate) fn explicit_parameter_document(task: &str) -> bool {
    let mut found = false;
    for segment in task.split(';') {
        let Some((name, _value)) = segment.split_once('=') else {
            return false;
        };
        if name.is_empty()
            || !name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        {
            return false;
        }
        found = true;
    }
    found
}

/// Whether the current user input is a structured task document rather than
/// conversational Followup prose. A structured document is the current task's
/// authoritative input for the bound tool, so a Followup carrying one must
/// execute the real tool instead of consuming the explicitly historical
/// result as a Final (AF-B17).
///
/// The check is a shape test over the structured forms the existing contract
/// already admits — it must not depend on any single lexical form: parameter
/// documents (`name=value;...`), `json:`-prefixed JSON documents (the local
/// transport form emitted and consumed throughout the local data contract)
/// and bare JSON object/array text (the admitted string form) all qualify.
/// The shape test is deliberately prefix-based, not a full parse: a malformed
/// document stays a current task so the real dispatch boundary refuses it,
/// instead of the Followup silently re-executing the historical result. No
/// new input protocol is introduced: every recognized form already exists in
/// the frozen ports, and unknown prose still reaches the historical path.
pub(crate) fn structured_task_document(task: &str) -> bool {
    let trimmed = task.trim_start();
    if trimmed.starts_with("json:") || trimmed.starts_with('{') || trimmed.starts_with('[') {
        return true;
    }
    explicit_parameter_document(task)
}

/// Pulls the latest `obs=` payload out of a transcript string as a native
/// string field. The payload is not parsed as JSON.
#[must_use]
pub fn observation_field(context: &str) -> Option<String> {
    if !context.contains("obs=") {
        return None;
    }
    let rest = context.rsplit("obs=").next().unwrap_or("");
    let payload = rest.split('|').next().unwrap_or(rest);
    if payload.is_empty() {
        None
    } else {
        Some(payload.to_owned())
    }
}

/// Assembles the model input from the task and an optional observation.
///
/// `context_fields` names which native fields the prompt may see. An
/// observation is bound only when it is listed. The result records whether
/// that binding happened.
///
/// # Errors
/// [`CompositionError`] on an illegal template or a missing placeholder.
pub fn assemble_model_input(
    template: &str,
    task: &str,
    observation: Option<&str>,
    context_fields: &[String],
) -> Result<AssembledInput, CompositionError> {
    let mut fields = BTreeMap::new();
    if context_fields.iter().any(|name| name == "task") {
        fields.insert("task".to_owned(), native_string(task)?);
    }
    let observation_listed = context_fields.iter().any(|name| name == "observation");
    let observation_bound = observation.is_some() && observation_listed;
    if observation_listed {
        // Absent on the first turn. Binding an empty string keeps the
        // template legal without pretending an observation arrived.
        fields.insert(
            "observation".to_owned(),
            native_string(observation.unwrap_or(""))?,
        );
    }
    let text = if template.is_empty() {
        task.to_owned()
    } else {
        bind_prompt(template, &fields)?
    };
    Ok(AssembledInput {
        text,
        fields,
        observation_bound,
    })
}

/// Checks a tool observation against the declared output type.
///
/// Only `string` is a legal tool return in this experimental profile. A
/// JSON object string stays a string and is rejected if the caller asked
/// for a native record.
///
/// # Errors
/// [`CompositionError`] when the return is empty or the declared type is
/// not `string`.
/// A projection over an admitted string. Not a value type, not a wire ABI
/// field, and not a hash domain. `field` reads an envelope field. `index`
/// reads one element of a comma-separated list. A JSON object or array is
/// refused; it is not decoded into a record or a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringProjection {
    /// Envelope field name, when this edge selects one.
    pub field: Option<String>,
    /// Element index, when this edge binds one list element.
    pub index: Option<u32>,
}

/// One consumer port that should see a projection of its producer string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataProjection {
    /// Consumer node id.
    pub to: String,
    /// Consumer port name.
    pub to_port: String,
    /// Projection to apply to the admitted producer string.
    pub projection: StringProjection,
}

/// One named result drawn from a committed node output. This is a mapping of
/// already-bound strings, not a workflow output expression and not a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputMapRow {
    /// Result name.
    pub name: String,
    /// Producer node id.
    pub node: String,
    /// Producer port. Only `out` is mapped; other ports are refused.
    pub port: String,
}

/// Projects a field or a list element out of an admitted string.
///
/// # Errors
/// [`CompositionError`] when the text is a JSON object or array, the envelope
/// field is missing, or the element index is outside the list.
pub fn project_admitted_string(
    text: &str,
    field: Option<&str>,
    index: Option<u32>,
) -> Result<String, CompositionError> {
    refuse_json_record(text)?;
    let mut value = text.to_owned();
    if let Some(field) = field {
        let envelope = crate::envelope::parse_envelope(&value)?;
        envelope.field(field)?.clone_into(&mut value);
        refuse_json_record(&value)?;
    }
    if let Some(index) = index {
        let parts = split_admitted_list(&value)?;
        let Some(element) = parts.get(usize::try_from(index).unwrap_or(usize::MAX)) else {
            return Err(CompositionError::new(
                "collection_index_rejected",
                format!("list element {index} is outside 0..{}", parts.len()),
            ));
        };
        value.clone_from(element);
    }
    Ok(value)
}

fn refuse_json_record(text: &str) -> Result<(), CompositionError> {
    let trimmed = text.trim();
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        return Err(CompositionError::new(
            "json_string_is_not_record",
            "a JSON string is an admitted string, not a native record or list",
        ));
    }
    Ok(())
}

fn split_admitted_list(text: &str) -> Result<Vec<String>, CompositionError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for part in text.split(',') {
        if part.is_empty() || part.chars().any(char::is_whitespace) {
            return Err(CompositionError::new(
                "collection_element_rejected",
                format!("list text {text:?} is not a comma-separated string list"),
            ));
        }
        items.push(part.to_owned());
    }
    Ok(items)
}

pub fn validate_tool_return(output_type: &str, observation: &str) -> Result<(), CompositionError> {
    if output_type != "string" {
        return Err(CompositionError::new(
            "tool_return_type_rejected",
            format!("tool return type {output_type} is not the admitted string type"),
        ));
    }
    if observation.trim().is_empty() {
        return Err(CompositionError::new(
            "tool_return_rejected",
            "tool return is empty",
        ));
    }
    native_string(observation)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structured_task_document_covers_every_admitted_current_form() {
        // Parameter documents stay recognized (AF-B01..B16 contract).
        assert!(structured_task_document(
            "text=a;query=ERROR;ignore_case=true"
        ));
        assert!(structured_task_document("obs=task-marker"));
        // json: transport-prefixed documents are current task data (AF-B17).
        assert!(structured_task_document(
            r#"json:{"received":[{"sku":"desk","qty":19,"status":"PASS"}]}"#
        ));
        // Bare JSON objects and arrays are admitted string documents.
        assert!(structured_task_document(r#"{"received":[{"qty":19}]}"#));
        assert!(structured_task_document(r#"[{"qty":19}]"#));
        // A malformed document stays a current task: the dispatch boundary
        // must refuse it, never the Followup's historical result.
        assert!(structured_task_document(r#"json:{"matches":"#));
        assert!(structured_task_document("{unclosed"));
        // Conversational review prose keeps the historical path.
        assert!(!structured_task_document(
            "review prior findings and summarize the confirmed tool facts"
        ));
        assert!(!structured_task_document(""));
        // Prose that merely mentions JSON markers inside a sentence is not a
        // document: the shape test reads the leading text only.
        assert!(!structured_task_document(
            "please check the json:{\"sku\":1} from last time"
        ));
    }

    #[test]
    fn json_text_is_a_string_not_a_record() {
        let error = native_string(r#"{"tool":"search"}"#).expect_err("json text");
        assert_eq!(error.code(), "json_string_is_not_record");
        let value = native_string("found:tide").expect("plain string");
        assert_eq!(value.kind(), "string");
    }

    #[test]
    fn prompt_binding_selects_only_declared_fields() {
        let assembled = assemble_model_input(
            "task={task}\nobs={observation}",
            "weather",
            Some("search:weather"),
            &["task".to_owned(), "observation".to_owned()],
        )
        .expect("assemble");
        assert!(assembled.observation_bound);
        assert!(assembled.text.contains("weather"));
        assert!(assembled.text.contains("search:weather"));
        assert_eq!(
            select_field(&assembled.fields, "observation").expect("field"),
            "search:weather"
        );
    }
}
