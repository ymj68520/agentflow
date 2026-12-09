//! Typed structured envelopes for model actions, tool observations and final
//! answers (INTERNAL / NON-WIRE).
//!
//! The deterministic simulators exchange structured values as compact
//! `key=value&key=value` strings over the existing string ports. This module
//! gives those strings a strict, typed surface: parsing is total, unknown
//! shapes are classified explicitly rather than guessed, and field access
//! never allocates beyond the parsed map. No new value type reaches the
//! semantic IR — the envelope stays a structured view over an admitted
//! string, so the frozen opcode set is unchanged.

use crate::error::CompositionError;
use std::collections::BTreeMap;

/// Classified envelope kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeKind {
    /// `action=tool&tool=...&args=...` — the tool branch (ordinal 1).
    Tool,
    /// `action=final&answer=...` — the terminal final branch (ordinal 2).
    Final,
    /// Anything that is not a recognized model action (ordinal 3).
    Unknown,
}

/// A parsed structured envelope with typed field access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    kind: EnvelopeKind,
    fields: BTreeMap<String, String>,
}

impl Envelope {
    /// The classified kind.
    #[must_use]
    pub fn kind(&self) -> EnvelopeKind {
        self.kind
    }

    /// Whether this is the terminal final answer.
    #[must_use]
    pub fn is_final(&self) -> bool {
        self.kind == EnvelopeKind::Final
    }

    /// Whether the model asked for a tool call.
    #[must_use]
    pub fn is_tool_call(&self) -> bool {
        self.kind == EnvelopeKind::Tool
    }

    /// Typed field access; missing fields are an explicit error rather than
    /// an empty-string guess.
    ///
    /// # Errors
    /// [`CompositionError`] when the field is absent.
    pub fn field(&self, name: &str) -> Result<&str, CompositionError> {
        self.fields.get(name).map(String::as_str).ok_or_else(|| {
            CompositionError::new(
                "envelope_field_missing",
                format!("envelope has no field {name}"),
            )
        })
    }

    /// All parsed fields in stable order.
    pub fn fields(&self) -> &BTreeMap<String, String> {
        &self.fields
    }

    /// The reducer branch ordinal used by the ReAct SELECT: 1 tool, 2 final,
    /// 3 unknown — identical to the historical parser mapping.
    #[must_use]
    pub fn decision_ordinal(&self) -> u8 {
        match self.kind {
            EnvelopeKind::Tool => 1,
            EnvelopeKind::Final => 2,
            EnvelopeKind::Unknown => 3,
        }
    }
}

/// Parses a structured envelope. Every segment must be `key=value`; empty
/// segments or empty keys fail closed. An unrecognized `action` value
/// classifies as [`EnvelopeKind::Unknown`] rather than erroring, matching the
/// reducer's fail-closed third branch.
///
/// # Errors
/// [`CompositionError`] for malformed segment encoding.
pub fn parse_envelope(text: &str) -> Result<Envelope, CompositionError> {
    if text.trim().is_empty() {
        return Err(CompositionError::new(
            "envelope_malformed",
            "envelope text is empty",
        ));
    }
    let mut fields = BTreeMap::new();
    for segment in text.split('&') {
        let Some((key, value)) = segment.split_once('=') else {
            return Err(CompositionError::new(
                "envelope_malformed",
                format!("segment {segment:?} is not key=value"),
            ));
        };
        if key.is_empty() {
            return Err(CompositionError::new(
                "envelope_malformed",
                "envelope segment has an empty key",
            ));
        }
        fields.insert(key.to_owned(), value.to_owned());
    }
    // Classification deliberately matches the historical parser prefix
    // rule byte-for-byte so runtime behavior cannot drift; field access is
    // still available through the typed map.
    let kind = if text.starts_with("action=tool&") {
        EnvelopeKind::Tool
    } else if text.starts_with("action=final&") {
        EnvelopeKind::Final
    } else {
        EnvelopeKind::Unknown
    };
    Ok(Envelope { kind, fields })
}

/// Parses and returns the decision ordinal, classifying malformed text as the
/// unknown branch (3) exactly as the historical `react_parser` behavior.
#[must_use]
pub fn parser_ordinal(text: &str) -> u8 {
    parse_envelope(text).map_or(3, |envelope| envelope.decision_ordinal())
}

/// Builds a deterministic tool-action envelope, used by tests and authoring
/// tools. The encoding round-trips through [`parse_envelope`].
#[must_use]
pub fn tool_action(tool: &str, args: &str) -> String {
    format!("action=tool&tool={tool}&args={args}")
}

/// Builds a deterministic final-answer envelope.
#[must_use]
pub fn final_answer(answer: &str) -> String {
    format!("action=final&answer={answer}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tool_and_final_envelopes_with_typed_fields() {
        let tool = parse_envelope("action=tool&tool=search&args=tides").expect("tool");
        assert!(tool.is_tool_call());
        assert_eq!(tool.decision_ordinal(), 1);
        assert_eq!(tool.field("tool").unwrap(), "search");
        assert_eq!(tool.field("args").unwrap(), "tides");

        let final_envelope = parse_envelope(&final_answer("done")).expect("final");
        assert!(final_envelope.is_final());
        assert_eq!(final_envelope.decision_ordinal(), 2);
        assert_eq!(final_envelope.field("answer").unwrap(), "done");
    }

    #[test]
    fn unknown_and_malformed_inputs_are_classified_or_rejected() {
        let unknown = parse_envelope("action=frobnicate").expect("unknown");
        assert_eq!(unknown.kind(), EnvelopeKind::Unknown);
        assert_eq!(unknown.decision_ordinal(), 3);
        assert_eq!(parser_ordinal("not an envelope"), 3);
        assert_eq!(parser_ordinal(""), 3);
        assert!(parse_envelope("a=b&").is_err());
        assert!(parse_envelope("=value").is_err());
        assert!(parse_envelope("noequals").is_err());
        assert!(unknown.field("missing").is_err());
    }

    #[test]
    fn builders_round_trip_through_the_parser() {
        let text = tool_action("atlas", "currents");
        let envelope = parse_envelope(&text).expect("round trip");
        assert_eq!(envelope.field("tool").unwrap(), "atlas");
        assert_eq!(envelope.field("args").unwrap(), "currents");
    }
}
