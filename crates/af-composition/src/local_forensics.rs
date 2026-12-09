//! DFIR-01 generic deterministic pure-data components.
//!
//! These operations extend the closed local-data tool family with forensic
//! application primitives. They are pure functions of admitted call
//! parameters: no filesystem, network, process, clock, credential or ambient
//! project access. Like [`crate::local_data`], results are JSON values encoded
//! as admitted `json:` strings; no formal ABI, port or opcode is introduced.
//!
//! The components deliberately separate three facts the original DFIR trial
//! conflated:
//! * execution status stays owned by the reducer (`succeeded` means the
//!   workflow ran, never that the evidence was accepted);
//! * validation status is deterministic data produced from local-validate;
//! * the business analysis verdict is computed only from evidence envelopes
//!   and validation data, never from model natural language.

use crate::error::CompositionError;
use crate::local_data::{
    LOCAL_DATA_MAX_RESULTS, argument_error, bool_param, flexible_json, inspect_params, pointer,
    result,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const EVIDENCE_ENVELOPE_SCHEMA: &str = "agentflow.evidence-envelope-v1";
pub const ACCEPTANCE_GATE_SCHEMA: &str = "agentflow.acceptance-gate-v1";
pub const SOURCE_ATTESTATION_SCHEMA: &str = "agentflow.source-attestation-v1";
pub const FORENSIC_REVIEW_SCHEMA: &str = "agentflow.review-result-v1";
pub const CASE_EXPECTATIONS_SCHEMA: &str = "agentflow.case-expectations-v1";

const COMPLETE: &str = "COMPLETE";
const INCOMPLETE: &str = "INCOMPLETE";
const UNKNOWN: &str = "UNKNOWN";
const INVALID: &str = "INVALID";

const VERIFIED: &str = "VERIFIED";
const MISMATCH: &str = "MISMATCH";
const MISSING: &str = "MISSING";
const MALFORMED: &str = "MALFORMED";
const TRUNCATED: &str = "TRUNCATED";
const INCONSISTENT: &str = "INCONSISTENT";
const KNOWN: &str = "KNOWN";
const CONSISTENT: &str = "CONSISTENT";

fn digest_hex(payload: &[u8]) -> String {
    crate::durable_codec::encode_lower_hex(&af_durability::journal::internal_sha2(payload))
}

fn canonical_digest(value: &Value) -> Result<String, CompositionError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| argument_error(format!("value is not serializable: {error}")))?;
    Ok(digest_hex(&bytes))
}

fn optional_integer(object: &Map<String, Value>, key: &str) -> Option<u64> {
    match object.get(key) {
        Some(Value::Number(number)) => number.as_u64(),
        Some(Value::String(text)) => text.parse::<u64>().ok(),
        _ => None,
    }
}

fn string_array_param(
    params: &Map<String, Value>,
    name: &str,
) -> Result<Vec<String>, CompositionError> {
    match params.get(name) {
        None => Ok(Vec::new()),
        Some(value) => {
            let entries = flexible_json(value)?;
            entries
                .as_array()
                .ok_or_else(|| argument_error(format!("{name} must be an array of strings")))?
                .iter()
                .map(|entry| {
                    entry
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| argument_error(format!("{name} entries must be strings")))
                })
                .collect()
        }
    }
}

fn params(value: &Value) -> Result<&Map<String, Value>, CompositionError> {
    inspect_params(value)?;
    value
        .as_object()
        .ok_or_else(|| argument_error("tool parameters must be a JSON object"))
}

fn string_param<'a>(
    params: &'a Map<String, Value>,
    name: &str,
) -> Result<&'a str, CompositionError> {
    params
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| argument_error(format!("{name} must be a non-empty string")))
        .and_then(|value| {
            if value.trim().is_empty() {
                Err(argument_error(format!("{name} must not be blank")))
            } else {
                Ok(value)
            }
        })
}

fn optional_string<'a>(params: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    params.get(name).and_then(Value::as_str)
}

fn json_param(params: &Map<String, Value>, name: &str) -> Result<Option<Value>, CompositionError> {
    match params.get(name) {
        None => Ok(None),
        Some(value) => Ok(Some(flexible_json(value)?)),
    }
}

type RecordsView<'a> = (&'a [Value], Option<&'a Map<String, Value>>);

/// Records may arrive as a raw tool result (`matches`/`items`/`records`), as a
/// bare array, or as a previously sealed evidence envelope. Returns the
/// records and, when present, the envelope object for completeness inheritance.
fn records_of<'a>(
    document: &'a Value,
    records_path: Option<&str>,
) -> Result<RecordsView<'a>, CompositionError> {
    if let Some(path) = records_path {
        let selected = pointer(document, path)?;
        let array = selected
            .as_array()
            .ok_or_else(|| argument_error("records_path must point at an array"))?;
        return Ok((array, None));
    }
    if let Value::Array(array) = document {
        return Ok((array, None));
    }
    let object = document
        .as_object()
        .ok_or_else(|| argument_error("document must be a JSON object or array"))?;
    let is_envelope =
        object.get("schema").and_then(Value::as_str) == Some(EVIDENCE_ENVELOPE_SCHEMA);
    if let Some(path) = records_path {
        let selected = pointer(document, path)?;
        let array = selected
            .as_array()
            .ok_or_else(|| argument_error("records_path must point at an array"))?;
        return Ok((array, is_envelope.then_some(object)));
    }
    if is_envelope {
        let array = pointer(document, "/records")?
            .as_array()
            .ok_or_else(|| argument_error("envelope records must be an array"))?;
        return Ok((array, Some(object)));
    }
    for key in ["matches", "items", "records", "events"] {
        if let Some(value) = object.get(key) {
            let array = value
                .as_array()
                .ok_or_else(|| argument_error(format!("{key} must be an array")))?;
            return Ok((array, None));
        }
    }
    Err(argument_error(
        "document carries no matches/items/records array; pass records_path explicitly",
    ))
}

fn bool_field(object: &Map<String, Value>, key: &str) -> Option<bool> {
    object.get(key).and_then(Value::as_bool)
}

/// Wraps one stage's records in a reusable evidence envelope that carries
/// provenance and an explicit completeness state. Upstream incompleteness can
/// never be silently removed: every parent envelope is inherited, an unknown
/// total is emitted as JSON null rather than guessed, and a complete
/// re-collection is recorded as a new source with lineage instead of clearing
/// the old evidence fact.
pub fn evidence_envelope(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let case_id = if let Some(case_id) = optional_string(params, "case_id") {
        case_id.to_owned()
    } else if let (Some(source), Some(pointer_path)) = (
        json_param(params, "case_id_from")?,
        optional_string(params, "case_id_pointer"),
    ) {
        source
            .pointer(pointer_path)
            .and_then(Value::as_str)
            .ok_or_else(|| {
                argument_error(format!(
                    "case_id_pointer {pointer_path} did not resolve to a case id string"
                ))
            })?
            .to_owned()
    } else {
        return Err(argument_error("case_id is required"));
    };
    let evidence_id = string_param(params, "evidence_id")?;
    let source_id = string_param(params, "source_id")?;
    let source_locator = string_param(params, "source_locator")?;
    let stage = string_param(params, "stage")?;
    let document =
        json_param(params, "document")?.ok_or_else(|| argument_error("document is required"))?;
    let document_object = document
        .as_object()
        .ok_or_else(|| argument_error("document must be a JSON object"))?;

    let mut diagnostics = Vec::new();
    let mut lineage = Vec::new();
    let mut upstream_incomplete = false;
    let mut upstream_invalid = false;
    let mut upstream_unknown = false;
    let mut recollection_of = Vec::new();
    let mut inherited_validation: Option<Value> = None;
    // Preserve the parent envelope objects so a downstream lineage-aware
    // consumer (the acceptance gate) can evaluate the full evidence chain.
    let mut parent_lineage: Vec<Value> = Vec::new();

    if let Some(parents) = json_param(params, "parents")? {
        let parents = parents
            .as_array()
            .ok_or_else(|| argument_error("parents must be an array of envelopes"))?;
        if parents.len() > LOCAL_DATA_MAX_RESULTS {
            return Err(argument_error("too many parent envelopes"));
        }
        parent_lineage.clone_from(parents);
        for parent in parents {
            let parent = parent
                .as_object()
                .ok_or_else(|| argument_error("each parent must be an envelope object"))?;
            if parent.get("schema").and_then(Value::as_str) != Some(EVIDENCE_ENVELOPE_SCHEMA) {
                return Err(argument_error(
                    "parents entries must use the evidence envelope schema",
                ));
            }
            if let Some(id) = parent.get("evidence_id").and_then(Value::as_str) {
                recollection_of.push(id.to_owned());
            }
            if let Some(previous) = parent.get("transform_lineage").and_then(Value::as_array) {
                lineage.extend(previous.iter().cloned());
            }
            match parent.get("completeness").and_then(Value::as_str) {
                Some(INVALID) => {
                    upstream_invalid = true;
                    upstream_incomplete = true;
                }
                Some(INCOMPLETE) => upstream_incomplete = true,
                Some(COMPLETE) => {}
                // A missing or UNKNOWN parent completeness is an end-to-end
                // fact: this stage's own transform cannot establish it.
                Some(_) | None => upstream_unknown = true,
            }
            if bool_field(parent, "upstream_incomplete") == Some(true) {
                upstream_incomplete = true;
            }
            if bool_field(parent, "upstream_unknown") == Some(true) {
                upstream_unknown = true;
            }
            if inherited_validation.is_none() {
                if let Some(validation) = parent.get("validation") {
                    if !validation.is_null() {
                        inherited_validation = Some(validation.clone());
                    }
                }
            }
        }
    }

    // Re-wrapping an existing envelope inherits its own completeness fact.
    let envelope_incoming =
        document_object.get("schema").and_then(Value::as_str) == Some(EVIDENCE_ENVELOPE_SCHEMA);
    if envelope_incoming {
        match document_object.get("completeness").and_then(Value::as_str) {
            Some(INVALID) => {
                upstream_invalid = true;
                upstream_incomplete = true;
            }
            Some(INCOMPLETE) => upstream_incomplete = true,
            Some(COMPLETE) => {}
            Some(_) | None => upstream_unknown = true,
        }
        if bool_field(document_object, "upstream_incomplete") == Some(true) {
            upstream_incomplete = true;
        }
        if bool_field(document_object, "upstream_unknown") == Some(true) {
            upstream_unknown = true;
        }
        if let Some(previous) = document_object
            .get("transform_lineage")
            .and_then(Value::as_array)
        {
            lineage.extend(previous.iter().cloned());
        }
    }

    let records_path = optional_string(params, "records_path");
    let (records, _) = records_of(&document, records_path)?;
    if records.len() > LOCAL_DATA_MAX_RESULTS {
        return Err(argument_error("records exceed the local result ceiling"));
    }
    // A configured result ceiling smaller than this stage's record set is a
    // closed refusal, not a silent truncation: dropping records from a sealed
    // evidence payload would corrupt its digest and completeness facts.
    let effective_limit = crate::local_data::result_limit(params)?;
    if records.len() > effective_limit {
        return Err(CompositionError::new(
            "local_result_limit",
            format!(
                "{} records exceed this configuration's {effective_limit}",
                records.len()
            ),
        ));
    }

    let local_truncated = bool_field(document_object, "truncated") == Some(true);
    if local_truncated {
        diagnostics.push("local tool reported truncated=true for this stage".to_owned());
    }
    if upstream_incomplete {
        diagnostics.push("one or more parent envelopes were incomplete or invalid".to_owned());
    }

    let returned_count = records.len();
    let mut total_count_if_known = Option::<u64>::None;
    if let Some(total) = params.get("expected_total") {
        let parsed = match total {
            Value::Number(number) => number.as_u64(),
            Value::String(text) => text.parse::<u64>().ok(),
            _ => None,
        }
        .ok_or_else(|| argument_error("expected_total must be a non-negative integer"))?;
        total_count_if_known = Some(parsed);
        if parsed != returned_count as u64 {
            diagnostics.push(format!(
                "expected_total {parsed} differs from returned_count {returned_count}"
            ));
        }
    } else if let (Some(reference), Some(pointer_path)) = (
        json_param(params, "reference")?,
        optional_string(params, "expected_total_pointer"),
    ) {
        match reference.pointer(pointer_path) {
            Some(Value::Number(number)) => {
                total_count_if_known = number.as_u64();
            }
            Some(Value::String(text)) => {
                total_count_if_known = text.parse::<u64>().ok();
            }
            Some(Value::Null) | None => {}
            Some(_) => {
                diagnostics.push(format!(
                    "independent total pointer {pointer_path} is not an integer; completeness stays unknown"
                ));
            }
        }
        if let Some(total) = total_count_if_known
            && total != returned_count as u64
        {
            diagnostics.push(format!(
                "expected_total {total} differs from returned_count {returned_count}"
            ));
        }
    } else if envelope_incoming {
        if let Some(total) = document_object
            .get("total_count_if_known")
            .and_then(Value::as_u64)
        {
            total_count_if_known = Some(total);
        }
    }

    let source_digest = optional_string(params, "source_digest").map_or(Value::Null, Value::from);
    if source_digest.is_null() {
        diagnostics.push(
            "no source_digest supplied; the digest field is null rather than fabricated".to_owned(),
        );
    }

    let validation = match json_param(params, "validation")? {
        Some(value) => value,
        None => inherited_validation.unwrap_or(Value::Null),
    };
    if let Some(value) = validation.as_object()
        && value.get("valid") == Some(&Value::Bool(false))
    {
        diagnostics.push("attached validation reports valid=false".to_owned());
    }

    // Source quality is an explicit, structured projection of the dossier's
    // collection attestation. It is propagated on every envelope so the gate
    // can distinguish raw collection integrity, digest consistency and source
    // authenticity from this stage's own transform completeness.
    let attestation = json_param(params, "attestation")?;
    let attestation_object = attestation.as_ref().and_then(Value::as_object);
    let source_quality = attestation_object.map(|attestation| {
        json!({
            "attested_total": attestation.get("attested_total").cloned().unwrap_or(Value::Null),
            "collected_count": attestation.get("collected_count").cloned().unwrap_or(Value::Null),
            "collection_state": attestation.get("collection_state").cloned().unwrap_or(Value::Null),
            "digest_state": attestation.get("digest_state").cloned().unwrap_or(Value::Null),
            "source_authenticity": attestation.get("source_authenticity").cloned().unwrap_or(Value::Null),
            "attested_source_id": attestation.get("source_id").cloned().unwrap_or(Value::Null),
            "attested_source_locator": attestation.get("source_locator").cloned().unwrap_or(Value::Null),
            "attested_source_digest": attestation.get("source_digest").cloned().unwrap_or(Value::Null),
        })
    });
    let quality_state = |key: &str| {
        source_quality
            .as_ref()
            .and_then(|quality| quality.get(key))
            .and_then(Value::as_str)
    };
    let collection_state = quality_state("collection_state");
    let digest_state = quality_state("digest_state");
    let source_authenticity = quality_state("source_authenticity");
    if collection_state == Some(TRUNCATED) {
        diagnostics.push("source attestation reports TRUNCATED collection".to_owned());
    }
    if digest_state == Some(MISMATCH) {
        diagnostics.push("source attestation reports digest MISMATCH".to_owned());
    }

    lineage.push(json!({
        "stage": stage,
        "source_id": source_id,
        "evidence_id": evidence_id,
        "source_digest": source_digest,
    }));

    let known_total_mismatch =
        total_count_if_known.is_some_and(|total| total != returned_count as u64);
    // An explicitly attested complete re-collection may be COMPLETE on its own
    // evidence while the earlier incomplete fact stays visible through
    // `upstream_incomplete`, `recollection_of` and the lineage. Invalid
    // evidence is never cured by a recollection.
    let recollection = bool_param(params, "recollection", false)?;
    if recollection && upstream_incomplete && !upstream_invalid {
        diagnostics.push(
            "recollection attested; prior incomplete evidence retained in lineage".to_owned(),
        );
    }
    // A re-collection establishes a new complete source only when its own
    // collection attestation independently proves completeness, digest and
    // authenticity. Naming a recollection without that proof is not enough.
    let independent_recollection = recollection
        && upstream_unknown
        && !upstream_incomplete
        && !upstream_invalid
        && total_count_if_known.is_some()
        && digest_state == Some(VERIFIED)
        && source_authenticity == Some(KNOWN)
        && collection_state == Some(COMPLETE);
    if recollection && upstream_unknown && !independent_recollection {
        diagnostics.push(
            "recollection lacks an independent complete attestation; upstream UNKNOWN retained"
                .to_owned(),
        );
    }
    let completeness = if upstream_invalid
        || digest_state == Some(MISMATCH)
        || collection_state == Some(INCONSISTENT)
    {
        INVALID
    } else if local_truncated
        || known_total_mismatch
        || collection_state == Some(TRUNCATED)
        || (upstream_incomplete && !recollection)
    {
        INCOMPLETE
    } else if digest_state == Some(MISSING)
        || digest_state == Some(MALFORMED)
        || source_quality.is_some() && digest_state != Some(VERIFIED)
        || source_quality.is_some() && source_authenticity != Some(KNOWN)
        || source_quality.is_some() && collection_state != Some(COMPLETE)
    {
        // A missing/unverifiable digest or an undeclared/unknown source is
        // never upgraded to COMPLETE: the gate must ask for review.
        diagnostics.push(
            "source digest or source authenticity is not positively established; completeness UNKNOWN"
                .to_owned(),
        );
        UNKNOWN
    } else if total_count_if_known.is_some() {
        if upstream_unknown && !independent_recollection {
            // A local transform completing its own stage says nothing about
            // the unresolved parent evidence. The unknown state survives.
            diagnostics.push(
                "an upstream parent has UNKNOWN completeness; this stage cannot promote it"
                    .to_owned(),
            );
            UNKNOWN
        } else {
            if independent_recollection {
                diagnostics.push(
                    "independent complete re-collection establishes a new source".to_owned(),
                );
            }
            COMPLETE
        }
    } else {
        // No truncation signal and no independently known total: completeness
        // cannot be asserted and must not be upgraded by a later projection.
        diagnostics.push(
            "no truncation flag or expected_total available; completeness UNKNOWN".to_owned(),
        );
        UNKNOWN
    };

    result(json!({
        "schema": EVIDENCE_ENVELOPE_SCHEMA,
        "case_id": case_id,
        "evidence_id": evidence_id,
        "source_id": source_id,
        "source_digest": source_digest,
        "source_locator": source_locator,
        "records": records,
        "returned_count": returned_count,
        "total_count_if_known": total_count_if_known,
        "local_truncated": local_truncated,
        "upstream_incomplete": upstream_incomplete,
        "upstream_invalid": upstream_invalid,
        "upstream_unknown": upstream_unknown,
        "recollection": recollection,
        "recollection_of": recollection_of,
        "parents": parent_lineage,
        "completeness": completeness,
        "source_quality": source_quality,
        "transform_lineage": lineage,
        "validation": validation,
        "diagnostics": diagnostics,
    }))
}

/// Exact structured field comparison. Equality is typed serde JSON equality,
/// so the numeric event id 4625 never matches 46250 or the string "4625";
/// substring scanning is explicitly out of scope and stays on local-search.
pub fn event_filter(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let document =
        json_param(params, "document")?.ok_or_else(|| argument_error("document is required"))?;
    let field = string_param(params, "field")?;
    let expected = json_param(params, "equals")?
        .ok_or_else(|| argument_error("equals is required and must be a JSON value"))?;
    let path = optional_string(params, "path").unwrap_or("");
    let selected: &[Value] = if path.is_empty() {
        // Accept a bare array or a wrapper object using the conventional
        // record keys (matches/items/records/events).
        if let Some(array) = document.as_array() {
            array.as_slice()
        } else if let Some(object) = document.as_object() {
            ["events", "items", "matches", "records"]
                .into_iter()
                .find_map(|key| object.get(key))
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .ok_or_else(|| argument_error("event filter target must be an array"))?
        } else {
            return Err(argument_error("event filter target must be an array"));
        }
    } else {
        pointer(&document, path)?
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| argument_error("event filter path must point at an array"))?
    };
    let select = json_param(params, "select")?;
    let select = select
        .map(|value| {
            value
                .as_array()
                .cloned()
                .ok_or_else(|| argument_error("select must be an array of JSON pointers"))
        })
        .transpose()?;
    let limit = crate::local_data::result_limit(params)?;
    let candidates = selected;

    let mut items = Vec::new();
    let mut truncated = false;
    for candidate in candidates {
        let actual = pointer(candidate, field)?;
        if actual != &expected {
            continue;
        }
        if items.len() == limit {
            truncated = true;
            break;
        }
        let projected = if let Some(select) = &select {
            let mut output = Map::new();
            for pointer_path in select {
                let pointer_path = pointer_path
                    .as_str()
                    .ok_or_else(|| argument_error("select entries must be strings"))?;
                let name = pointer_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(pointer_path)
                    .replace("~1", "/")
                    .replace("~0", "~");
                if output.contains_key(&name) {
                    return Err(argument_error(format!(
                        "select output field {name} is duplicated"
                    )));
                }
                output.insert(name, pointer(candidate, pointer_path)?.clone());
            }
            Value::Object(output)
        } else {
            candidate.clone()
        };
        items.push(projected);
    }
    result(json!({
        "count": items.len(),
        "items": items,
        "truncated": truncated,
        "matching": "exact_typed_field_equality",
        "field": field,
    }))
}

/// Converts a civil date to days since the Unix epoch using the standard
/// proleptic Gregorian civil algorithm (Hinnant). Pure arithmetic, no clock.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = i64::from(if month <= 2 { year - 1 } else { year });
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day_of_year =
        (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(epoch_days: i64) -> Result<(i32, u32, u32), String> {
    let z = epoch_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    Ok((
        i32::try_from(year).map_err(|_| "calendar year outside i32".to_owned())?,
        u32::try_from(month).map_err(|_| "calendar month outside u32".to_owned())?,
        u32::try_from(day).map_err(|_| "calendar day outside u32".to_owned())?,
    ))
}

struct ParsedTimestamp {
    /// Floored UTC second. This keeps the historical `ts_epoch_seconds`
    /// meaning byte-compatible for timestamps without a fraction.
    epoch_seconds: i64,
    /// Sub-second part in nanoseconds, 0..=999_999_999.
    fraction_nanos: u32,
    offset_label: String,
    /// False only for RFC 3339 `-00:00`: the UTC instant is known, the
    /// represented local offset is explicitly unknown.
    offset_known: bool,
}

impl ParsedTimestamp {
    fn total_nanos(&self) -> i128 {
        i128::from(self.epoch_seconds) * 1_000_000_000 + i128::from(self.fraction_nanos)
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Parses the bounded RFC 3339 subset used by the synthetic case records:
/// `YYYY-MM-DDTHH:MM:SS` with `Z` or `±HH:MM` offset and optional fractional
/// seconds up to nanosecond precision. Calendar validity is checked against
/// the proleptic Gregorian month length, so `2025-02-29` and `2026-04-31` are
/// rejected rather than silently normalized into the following month.
fn parse_rfc3339(text: &str) -> Result<ParsedTimestamp, String> {
    let bytes = text.as_bytes();
    let digit = |index: usize| -> Result<u32, String> {
        bytes
            .get(index)
            .filter(|byte| byte.is_ascii_digit())
            .map(|byte| u32::from(byte - b'0'))
            .ok_or_else(|| format!("timestamp digit expected at {index}: {text}"))
    };
    if bytes.len() < 20 || &bytes[4..5] != b"-" || &bytes[7..8] != b"-" || &bytes[10..11] != b"T" {
        return Err(format!(
            "timestamp must match the RFC 3339 subset YYYY-MM-DDTHH:MM:SS[offset]: {text}"
        ));
    }
    let year = i32::try_from(digit(0)? * 1000 + digit(1)? * 100 + digit(2)? * 10 + digit(3)?)
        .map_err(|_| "year outside i32".to_owned())?;
    let month = digit(5)? * 10 + digit(6)?;
    let day = digit(8)? * 10 + digit(9)?;
    let hour = digit(11)? * 10 + digit(12)?;
    let minute = digit(14)? * 10 + digit(15)?;
    let second = digit(17)? * 10 + digit(18)?;
    if !(1..=12).contains(&month) {
        return Err(format!("timestamp month out of range: {text}"));
    }
    let max_day = days_in_month(year, month);
    if day == 0 || day > max_day {
        return Err(format!(
            "timestamp day {day} is invalid for {year:04}-{month:02}: {text}"
        ));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(format!("timestamp field out of range: {text}"));
    }
    let mut index = 19;
    let mut fraction_nanos = 0u32;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let mut fraction_digits = 0usize;
        let mut value = 0u64;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            if fraction_digits < 9 {
                value = value * 10 + u64::from(bytes[index] - b'0');
            }
            fraction_digits += 1;
            index += 1;
        }
        if fraction_digits == 0 {
            return Err(format!("empty fractional seconds: {text}"));
        }
        if fraction_digits > 9 {
            return Err(format!(
                "fractional seconds exceed supported nanosecond precision: {text}"
            ));
        }
        while fraction_digits < 9 {
            value *= 10;
            fraction_digits += 1;
        }
        fraction_nanos = u32::try_from(value)
            .map_err(|_| format!("fractional seconds out of range: {text}"))?;
    }
    let offset_label;
    let offset_known;
    let offset_seconds = match bytes.get(index) {
        Some(b'Z') => {
            offset_label = "Z".to_owned();
            offset_known = true;
            if index + 1 != bytes.len() {
                return Err(format!("trailing data after Z: {text}"));
            }
            0
        }
        Some(sign @ (b'+' | b'-')) => {
            if bytes.len() != index + 6 || &bytes[index + 3..index + 4] != b":" {
                return Err(format!("offset must be ±HH:MM: {text}"));
            }
            let off_hour = (digit(index + 1)? * 10 + digit(index + 2)?) * 3600;
            let off_minute = (digit(index + 4)? * 10 + digit(index + 5)?) * 60;
            if off_hour / 3600 > 23 || off_minute / 60 > 59 {
                return Err(format!("offset out of range: {text}"));
            }
            let total = off_hour + off_minute;
            offset_label = text[index..].to_owned();
            // RFC 3339 §4.3: "-00:00" means the offset is unknown even though
            // the UTC instant is well-defined. It is not an invalid timestamp.
            offset_known = offset_label != "-00:00";
            let signed = i64::from(total);
            if *sign == b'+' { signed } else { -signed }
        }
        _ => return Err(format!("missing Z or ±HH:MM offset: {text}")),
    };
    let epoch_seconds = days_from_civil(year, month, day) * 86_400
        + i64::from(hour) * 3600
        + i64::from(minute) * 60
        + i64::from(second)
        - offset_seconds;
    Ok(ParsedTimestamp {
        epoch_seconds,
        fraction_nanos,
        offset_label,
        offset_known,
    })
}

fn format_utc(epoch_seconds: i64, fraction_nanos: u32) -> Result<String, String> {
    let epoch_days = epoch_seconds.div_euclid(86_400);
    let remainder = epoch_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(epoch_days)?;
    let mut text = format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        remainder / 3600,
        remainder % 3600 / 60,
        remainder % 60
    );
    if fraction_nanos != 0 {
        let digits = format!("{fraction_nanos:09}");
        let trimmed = digits.trim_end_matches('0');
        text.push('.');
        text.push_str(trimmed);
    }
    text.push('Z');
    Ok(text)
}

/// Normalizes timestamps to UTC and applies a stable UTC ascending sort while
/// preserving the original timestamp, source locator, timezone and line /
/// evidence id. Unparseable or unknown timestamps are returned separately
/// instead of being dropped or guessed.
pub fn timeline(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let document =
        json_param(params, "document")?.ok_or_else(|| argument_error("document is required"))?;
    let ts_path = optional_string(params, "ts_path").unwrap_or("/ts");
    let path = optional_string(params, "path");
    let fallback;
    let selected: &Value = if let Some(path) = path {
        pointer(&document, path)?
    } else {
        let (records, _) = records_of(&document, None)?;
        fallback = Value::Array(records.to_vec());
        &fallback
    };
    let records = selected
        .as_array()
        .ok_or_else(|| argument_error("timeline input must be an array of records"))?;
    if records.len() > LOCAL_DATA_MAX_RESULTS {
        return Err(argument_error("timeline exceeds the local result ceiling"));
    }

    let mut items = Vec::new();
    let mut invalid_ts = Vec::new();
    for (order, record) in records.iter().enumerate() {
        let record_object = record
            .as_object()
            .ok_or_else(|| argument_error("each timeline record must be an object"))?;
        let ts_value = record.pointer(ts_path);
        let mut normalized = record_object.clone();
        normalized.insert(
            "ts_original".to_owned(),
            ts_value.cloned().unwrap_or(Value::Null),
        );
        let parsed = ts_value
            .and_then(Value::as_str)
            .ok_or_else(|| format!("missing string timestamp at {ts_path}"))
            .and_then(parse_rfc3339);
        match parsed {
            Ok(parsed) => {
                let total_nanos = parsed.total_nanos();
                normalized.insert(
                    "ts_utc".to_owned(),
                    Value::String(
                        format_utc(parsed.epoch_seconds, parsed.fraction_nanos)
                            .map_err(argument_error)?,
                    ),
                );
                normalized.insert("ts_epoch_seconds".to_owned(), json!(parsed.epoch_seconds));
                normalized.insert("ts_fraction_nanos".to_owned(), json!(parsed.fraction_nanos));
                normalized.insert(
                    "ts_epoch_nanos".to_owned(),
                    Value::String(total_nanos.to_string()),
                );
                normalized.insert("tz_offset".to_owned(), Value::String(parsed.offset_label));
                normalized.insert("tz_offset_known".to_owned(), json!(parsed.offset_known));
                normalized.insert("ts_valid".to_owned(), Value::Bool(true));
                normalized.insert("ts_parse_error".to_owned(), Value::Null);
                items.push((total_nanos, order, Value::Object(normalized)));
            }
            Err(error) => {
                normalized.insert("ts_valid".to_owned(), Value::Bool(false));
                normalized.insert("ts_parse_error".to_owned(), Value::String(error));
                invalid_ts.push(Value::Object(normalized));
            }
        }
    }
    // Stable ordering: UTC instant first, then original input order as the
    // deterministic tie breaker. The effective result ceiling (the adapter
    // configuration's resolved max_results) bounds the emitted valid items;
    // quarantine entries stay visible and the truncation fact is explicit.
    items.sort_by_key(|(epoch, order, _)| (*epoch, *order));
    let total_items = items.len();
    let limit = crate::local_data::result_limit(params)?;
    let truncated = total_items > limit;
    let items = items
        .into_iter()
        .take(limit)
        .map(|(_, _, value)| value)
        .collect::<Vec<_>>();
    result(json!({
        "count": items.len(),
        "total_items": total_items,
        "items": items,
        "invalid_count": invalid_ts.len(),
        "invalid_ts": invalid_ts,
        "truncated": truncated,
        "sort": "utc_ascending_stable",
        "calendar": "proleptic_gregorian",
    }))
}

/// Typed identity key. A JSON string, integer and boolean never collide; null,
/// a missing field, an empty/blank string and any composite value are not
/// identities at all. Records without a complete typed identity are excluded
/// from correlation instead of being matched under an "unknown" bucket.
fn identity_key(record: &Map<String, Value>, identity_fields: &[String]) -> Option<String> {
    if identity_fields.is_empty() {
        return None;
    }
    let mut key = String::new();
    for field in identity_fields {
        let value = record.get(field)?;
        let component = match value {
            Value::String(text) if !text.trim().is_empty() => {
                format!("s:{}:{}", text.len(), text)
            }
            Value::Number(number) if number.is_i64() || number.is_u64() => {
                format!("n:{number}")
            }
            Value::Bool(flag) => format!("b:{flag}"),
            _ => return None,
        };
        write!(key, "{}:{}\u{1f}", component.len(), component)
            .expect("in-memory write cannot fail");
    }
    Some(key)
}

fn window_seconds_param(params: &Map<String, Value>) -> Result<i64, CompositionError> {
    let parsed = match params.get("window_seconds") {
        None => 600i64,
        Some(Value::Number(number)) => number
            .as_i64()
            .ok_or_else(|| argument_error("window_seconds must be an integer"))?,
        Some(Value::String(text)) => text
            .parse::<i64>()
            .map_err(|_| argument_error("window_seconds must be an integer"))?,
        Some(_) => return Err(argument_error("window_seconds must be an integer")),
    };
    if parsed < 0 {
        return Err(argument_error(
            "window_seconds must be a non-negative integer",
        ));
    }
    Ok(parsed)
}

fn record_nanos(object: &Map<String, Value>) -> Result<i128, CompositionError> {
    let epoch = object
        .get("ts_epoch_seconds")
        .and_then(Value::as_i64)
        .ok_or_else(|| argument_error("correlate requires normalized ts_epoch_seconds"))?;
    let fraction = match object.get("ts_fraction_nanos") {
        None => 0u32,
        Some(Value::Number(number)) => number
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value < 1_000_000_000)
            .ok_or_else(|| argument_error("ts_fraction_nanos must be 0..=999999999"))?,
        Some(_) => return Err(argument_error("ts_fraction_nanos must be an integer")),
    };
    Ok(i128::from(epoch) * 1_000_000_000 + i128::from(fraction))
}

/// Minimal cross-source correlation: records sharing explicit identity fields
/// (default host/user) inside a time window around an anchor logon success.
/// Correlation groups are candidate relationships, never causal proof.
/// Grouping is exclusive: the earliest anchor claims its matching records and
/// a later anchor that is already a member does not form a duplicate group.
pub fn correlate(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let document =
        json_param(params, "document")?.ok_or_else(|| argument_error("document is required"))?;
    let (records, _) = records_of(&document, None)?;
    if records.len() > LOCAL_DATA_MAX_RESULTS {
        return Err(argument_error(
            "correlation input exceeds the local result ceiling",
        ));
    }
    let window_seconds = window_seconds_param(params)?;
    let identity_fields: Vec<String> = match json_param(params, "identity")? {
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| argument_error("identity entries must be strings"))
            })
            .collect::<Result<_, _>>()?,
        None => vec!["host".to_owned(), "user".to_owned()],
        Some(_) => return Err(argument_error("identity must be an array of field names")),
    };
    if identity_fields.is_empty() {
        return Err(argument_error(
            "identity must declare at least one field; an empty identity does not mean all subjects",
        ));
    }
    let event_id_field = optional_string(params, "event_id_field").unwrap_or("event_id");
    let mut classes = BTreeMap::new();
    classes.insert("logon_success".to_owned(), 4624i64);
    classes.insert("logon_failure".to_owned(), 4625);
    classes.insert("process".to_owned(), 4688);
    classes.insert("network".to_owned(), 5156);
    if let Some(custom) = json_param(params, "classes")? {
        let custom = custom
            .as_object()
            .ok_or_else(|| argument_error("classes must be an object of class to event id"))?;
        for (name, id) in custom {
            let id = id
                .as_i64()
                .ok_or_else(|| argument_error("class event ids must be integers"))?;
            classes.insert(name.clone(), id);
        }
    }

    let logon_success = classes.get("logon_success").copied().unwrap_or(4624);
    let mut anchors = Vec::new();
    let mut pool = Vec::new();
    let mut skipped_identity = 0usize;
    let mut skipped_timestamp = 0usize;
    let mut evidence_content = BTreeMap::<String, String>::new();
    let mut identity_conflicts = Vec::new();
    for record in records {
        let object = record
            .as_object()
            .ok_or_else(|| argument_error("each correlated record must be an object"))?;
        if let Some(evidence_id) = object.get("evidence_id").and_then(Value::as_str) {
            let canonical = serde_json::to_string(record).unwrap_or_default();
            if let Some(previous) = evidence_content.get(evidence_id) {
                if previous != &canonical {
                    identity_conflicts.push(json!({
                        "evidence_id": evidence_id,
                        "reason": "same evidence identity with different record content",
                    }));
                }
            } else {
                evidence_content.insert(evidence_id.to_owned(), canonical);
            }
        }
        if object.get("ts_valid") != Some(&Value::Bool(true)) {
            skipped_timestamp += 1;
            continue;
        }
        let nanos = record_nanos(object)?;
        let event_id = object
            .get(event_id_field)
            .and_then(Value::as_i64)
            .ok_or_else(|| argument_error("correlate requires an integer event id field"))?;
        let class = classes.iter().find_map(|(name, id)| {
            if *id == event_id {
                Some(name.clone())
            } else {
                None
            }
        });
        // A missing field is an explicit malformed correlation request (the
        // historical contract); a present null/blank/composite value is a
        // record without an identity and is excluded from grouping.
        if identity_fields
            .iter()
            .any(|field| !object.contains_key(field))
        {
            return Err(argument_error("record misses an identity field"));
        }
        let Some(key) = identity_key(object, &identity_fields) else {
            skipped_identity += 1;
            continue;
        };
        let index = pool.len();
        let entry = (key, nanos, event_id, class, record.clone());
        if event_id == logon_success {
            anchors.push((entry.clone(), index));
        }
        pool.push(entry);
    }
    anchors.sort_by_key(|((_, nanos, _, _, _), _)| *nanos);
    let mut groups = Vec::new();
    let mut assigned = std::collections::BTreeSet::<usize>::new();
    let mut assigned_anchors_skipped = 0usize;
    for ((anchor_key, anchor_nanos, _, _, anchor_record), anchor_index) in anchors {
        if assigned.contains(&anchor_index) {
            // Exclusive membership: this anchor already belongs to an earlier
            // group. Re-adding it would duplicate one record across groups.
            assigned_anchors_skipped += 1;
            continue;
        }
        let mut events = Vec::new();
        let mut classes_present = std::collections::BTreeSet::new();
        let mut indices = Vec::new();
        for (index, (key, nanos, _event_id, class, record)) in pool.iter().enumerate() {
            if assigned.contains(&index) || key != &anchor_key {
                continue;
            }
            let distance = (*nanos - anchor_nanos).abs();
            if distance <= i128::from(window_seconds) * 1_000_000_000 {
                if let Some(name) = class {
                    classes_present.insert(name.clone());
                }
                events.push(record.clone());
                indices.push(index);
            }
        }
        // The anchor is unassigned here, so its own record is always included
        // by the distance-zero match above. This fallback only defends the
        // invariant; it never inserts an already-assigned record.
        if events.is_empty() && !assigned.contains(&anchor_index) {
            events.push(anchor_record.clone());
            classes_present.insert("logon_success".to_owned());
            indices.push(anchor_index);
        }
        for index in indices {
            assigned.insert(index);
        }
        let anchor_id = anchor_record
            .get("evidence_id")
            .and_then(Value::as_str)
            .unwrap_or("anchor")
            .to_owned();
        let identity = identity_fields
            .iter()
            .filter_map(|field| {
                anchor_record
                    .get(field)
                    .map(|value| (field.clone(), value.clone()))
            })
            .collect::<Map<String, Value>>();
        // One deterministic identity namespace, independent of any
        // user-supplied evidence id: the full SHA-256 of the typed identity
        // and canonical anchor record. `anchor_evidence_id` stays the
        // readable evidence locator. A user id can therefore never collide
        // with a system-generated id, and no truncated suffix is trusted.
        let canonical = serde_json::to_string(&anchor_record).unwrap_or_default();
        let group_digest = digest_hex(format!("{anchor_key}\u{1f}{canonical}").as_bytes());
        let group_id = format!("grp:{group_digest}");
        groups.push(json!({
            "group_id": group_id,
            "identity": identity,
            "anchor_evidence_id": anchor_id,
            "anchor_ts_utc": anchor_record.get("ts_utc"),
            "window_seconds": window_seconds,
            "events": events,
            "classes_present": classes_present.into_iter().collect::<Vec<_>>(),
            "note": "candidate_correlation_not_causation",
        }));
    }
    let uncorrelated_count =
        pool.len() - assigned.len() + skipped_identity + skipped_timestamp;
    // A duplicate group identity is never emitted silently: the operation
    // fails closed instead of returning two groups under one id.
    let mut group_ids = std::collections::BTreeSet::new();
    for group in &groups {
        let Some(group_id) = group.get("group_id").and_then(Value::as_str) else {
            return Err(CompositionError::new(
                "local_correlation_identity_conflict",
                "a correlation group carries no identity",
            ));
        };
        if !group_ids.insert(group_id.to_owned()) {
            return Err(CompositionError::new(
                "local_correlation_identity_conflict",
                format!("correlation group identity {group_id} is not unique"),
            ));
        }
    }
    // The configured result ceiling bounds emitted correlation groups, not
    // the records inside a group. `total_groups` keeps the pre-truncation
    // relationship count so a truncated answer is never presented as complete.
    let total_groups = groups.len();
    let limit = crate::local_data::result_limit(params)?;
    let truncated = total_groups > limit;
    groups.truncate(limit);
    result(json!({
        "count": groups.len(),
        "total_groups": total_groups,
        "groups": groups,
        "uncorrelated_count": uncorrelated_count,
        "identity_invalid_count": skipped_identity,
        "timestamp_invalid_count": skipped_timestamp,
        "assigned_anchors_skipped": assigned_anchors_skipped,
        "identity_conflicts": identity_conflicts,
        "truncated": truncated,
        "rule": "identity_fields_and_utc_time_window",
    }))
}

/// Deterministic attestation of a dossier's collection source.
///
/// The four forensic quality facts stay separate and structured:
/// * raw collection integrity: `attested_total` / `collected_count` /
///   `collection_truncated` (never inferred from the downstream filter);
/// * digest consistency: the SHA-256 of the submitted event payload compared
///   with the collector-declared `source_digest`; a null digest is MISSING and
///   is never reported as a success;
/// * source authenticity: the declared `source_id` / `source_locator` must
///   match the explicitly declared source scope;
/// * transform integrity remains the envelope's own responsibility.
///
/// The output carries `valid` = true only when all three facts are positively
/// established, `false` only for an explicit contradiction, and null when the
/// facts are missing/unknown. Nothing is guessed and no diagnostic text is the
/// decision.
pub fn source_attestation(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let document =
        json_param(params, "document")?.ok_or_else(|| argument_error("document is required"))?;
    let source_path = optional_string(params, "source_path").unwrap_or("/source");
    let events_path = optional_string(params, "events_path").unwrap_or("/events");
    let source = pointer(&document, source_path)?;
    let source_object = source
        .as_object()
        .ok_or_else(|| argument_error(format!("{source_path} must be an object")))?;
    let events = match document.pointer(events_path) {
        Some(Value::Array(events)) => Some(events.clone()),
        Some(_) => {
            return Err(argument_error(format!(
                "{events_path} must be an array of collected records"
            )));
        }
        None => None,
    };
    let allowed_source_ids = string_array_param(params, "allowed_source_ids")?;
    let allowed_locator_prefixes = string_array_param(params, "allowed_locator_prefixes")?;

    let attested_total = optional_integer(source_object, "attested_total");
    let collected_count = events.as_ref().map(|events| events.len() as u64);
    let collection_truncated = source_object
        .get("collection_truncated")
        .and_then(Value::as_bool);

    let mut errors: Vec<Value> = Vec::new();
    let collection_state = if collection_truncated == Some(true) {
        errors.push(json!({"code": "collection_truncated"}));
        TRUNCATED
    } else if let Some(attested) = attested_total {
        match collected_count {
            Some(collected) if collected == attested => {
                if collection_truncated.is_none() {
                    errors.push(json!({"code": "collection_truncated_unknown"}));
                    UNKNOWN
                } else {
                    COMPLETE
                }
            }
            Some(collected) if collected < attested => {
                errors.push(json!({
                    "code": "collection_short",
                    "attested_total": attested,
                    "collected_count": collected
                }));
                TRUNCATED
            }
            Some(collected) => {
                errors.push(json!({
                    "code": "collection_over_attested",
                    "attested_total": attested,
                    "collected_count": collected
                }));
                INCONSISTENT
            }
            None => {
                errors.push(json!({"code": "collection_payload_missing"}));
                UNKNOWN
            }
        }
    } else {
        errors.push(json!({"code": "attested_total_missing"}));
        UNKNOWN
    };

    let source_id = source_object.get("source_id").and_then(Value::as_str);
    let source_locator = source_object.get("source_locator").and_then(Value::as_str);
    let source_digest = source_object.get("source_digest").and_then(Value::as_str);
    // The dossier's outer case identity and the collection's repeated
    // declaration are one authority. A conflict is never resolved by picking
    // the later value: it is an explicit non-accepting fact.
    let outer_case = document.get("case_id");
    let source_case = source_object.get("case_id");
    let case_id_state = match (outer_case, source_case) {
        (Some(Value::String(outer)), Some(Value::String(source))) if outer == source => CONSISTENT,
        (Some(Value::String(_)), Some(Value::String(_))) => {
            errors.push(json!({"code": "case_id_conflict"}));
            "CONFLICT"
        }
        (None, Some(Value::String(_))) => "DOCUMENT_CASE_MISSING",
        (Some(Value::String(_)), None) => "SOURCE_CASE_MISSING",
        (None, None) => {
            errors.push(json!({"code": "case_id_missing"}));
            MISSING
        }
        _ => {
            errors.push(json!({"code": "case_id_malformed"}));
            MALFORMED
        }
    };
    let case_id = if case_id_state == CONSISTENT {
        outer_case.cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let case_id_conflict = case_id_state == "CONFLICT" || case_id_state == MALFORMED;
    let computed_digest = events
        .as_ref()
        .map(|events| canonical_digest(&Value::Array(events.clone())))
        .transpose()?;
    let digest_state = match source_digest {
        None => {
            errors.push(json!({"code": "source_digest_missing"}));
            MISSING
        }
        Some(digest)
            if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            errors.push(json!({"code": "source_digest_malformed"}));
            MALFORMED
        }
        Some(digest) => match &computed_digest {
            Some(computed) if computed.eq_ignore_ascii_case(digest) => VERIFIED,
            Some(computed) => {
                errors.push(json!({
                    "code": "source_digest_mismatch",
                    "declared": digest,
                    "computed": computed
                }));
                MISMATCH
            }
            None => {
                errors.push(json!({"code": "source_payload_missing"}));
                UNKNOWN
            }
        },
    };

    let source_authenticity = if allowed_source_ids.is_empty()
        && allowed_locator_prefixes.is_empty()
    {
        errors.push(json!({"code": "source_scope_undeclared"}));
        UNKNOWN
    } else {
        let id_matches = allowed_source_ids.is_empty()
            || source_id.is_some_and(|id| allowed_source_ids.iter().any(|allowed| allowed == id));
        let locator_matches = allowed_locator_prefixes.is_empty()
            || source_locator.is_some_and(|locator| {
                allowed_locator_prefixes
                    .iter()
                    .any(|prefix| locator.starts_with(prefix))
            });
        if id_matches && locator_matches {
            KNOWN
        } else {
            errors.push(json!({
                "code": "source_out_of_scope",
                "source_id": source_id,
                "source_locator": source_locator
            }));
            UNKNOWN
        }
    };

    let valid = if digest_state == MISMATCH
        || collection_state == INCONSISTENT
        || case_id_conflict
    {
        Some(false)
    } else if collection_state == COMPLETE
        && digest_state == VERIFIED
        && source_authenticity == KNOWN
        && case_id_state == CONSISTENT
    {
        Some(true)
    } else {
        None
    };
    let validation = json!({"valid": valid, "errors": errors});
    result(json!({
        "schema": SOURCE_ATTESTATION_SCHEMA,
        "case_id": case_id,
        "document_case_id": outer_case.cloned().unwrap_or(Value::Null),
        "source_case_id": source_case.cloned().unwrap_or(Value::Null),
        "case_id_state": case_id_state,
        "source_id": source_id,
        "source_locator": source_locator,
        "attested_total": attested_total,
        "collected_count": collected_count,
        "collection_truncated": collection_truncated,
        "collection_state": collection_state,
        "source_digest": source_digest,
        "computed_digest": computed_digest,
        "digest_state": digest_state,
        "source_authenticity": source_authenticity,
        "valid": valid,
        "validation": validation,
        "errors": errors,
    }))
}

/// Tolerant deterministic projection of an independently authored case
/// expectation document. Missing sections stay explicit (`present=false`,
/// value null) instead of faulting, so a dossier that does not carry a
/// required reference reaches the review/gate as REVIEW_REQUIRED rather than
/// aborting the whole orchestration. The values are only projected; they are
/// never derived from a product result.
pub fn case_expectations(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let document =
        json_param(params, "document")?.ok_or_else(|| argument_error("document is required"))?;
    let path = optional_string(params, "path").unwrap_or("/expected");
    let expected = document.pointer(path);
    let expected_object = expected.and_then(Value::as_object);
    let mut present = Map::new();
    let mut totals = Map::new();
    let mut missing = Vec::new();
    let mut malformed = Vec::new();
    let mut sections = Map::new();
    for (section, total_key) in [
        ("exact_items", "exact"),
        ("timeline_items", "timeline"),
        ("invalid_items", "invalid"),
        ("correlation_groups", "correlation"),
    ] {
        let value = expected_object.and_then(|object| object.get(section));
        match value {
            Some(Value::Array(items)) => {
                present.insert(section.to_owned(), Value::Bool(true));
                totals.insert(total_key.to_owned(), json!(items.len()));
                sections.insert(section.to_owned(), Value::Array(items.clone()));
            }
            Some(Value::Null) | None => {
                present.insert(section.to_owned(), Value::Bool(false));
                totals.insert(total_key.to_owned(), Value::Null);
                sections.insert(section.to_owned(), Value::Null);
                missing.push(section.to_owned());
            }
            Some(_) => {
                present.insert(section.to_owned(), Value::Bool(false));
                totals.insert(total_key.to_owned(), Value::Null);
                sections.insert(section.to_owned(), Value::Null);
                malformed.push(section.to_owned());
            }
        }
    }
    let attested_total = document
        .pointer("/source/attested_total")
        .and_then(Value::as_u64);
    totals.insert("collection".to_owned(), json!(attested_total));
    let outer_case = document.pointer("/case_id");
    let source_case = document.pointer("/source/case_id");
    let (case_id, case_id_state) = match (outer_case, source_case) {
        (Some(Value::String(outer)), Some(Value::String(source))) if outer == source => {
            (json!(outer), CONSISTENT)
        }
        (Some(Value::String(_)), Some(Value::String(_))) => (Value::Null, "CONFLICT"),
        (Some(Value::String(outer)), None) => (json!(outer), "SOURCE_CASE_MISSING"),
        (None, Some(Value::String(source))) => (json!(source), "DOCUMENT_CASE_MISSING"),
        (None, None) => (Value::Null, MISSING),
        _ => (Value::Null, MALFORMED),
    };
    let mut output = Map::from_iter([
        ("schema".to_owned(), json!(CASE_EXPECTATIONS_SCHEMA)),
        ("path".to_owned(), json!(path)),
        ("case_id".to_owned(), case_id),
        ("case_id_state".to_owned(), json!(case_id_state)),
        ("case_id_conflict".to_owned(), json!(case_id_state == "CONFLICT" || case_id_state == MALFORMED)),
        ("present".to_owned(), Value::Object(present)),
        ("totals".to_owned(), Value::Object(totals)),
        ("missing".to_owned(), json!(missing)),
        ("malformed".to_owned(), json!(malformed)),
    ]);
    for (section, value) in sections {
        output.insert(section, value);
    }
    result(Value::Object(output))
}

/// Independent deterministic review of one normalized product result against
/// an externally authored reference. Missing subject or reference data is a
/// structured `MISSING` review (valid=null), never a fault and never a pass.
/// Equality is full typed JSON equality, so two arrays with the same evidence
/// ids but different normalized record content do not compare equal.
pub fn forensic_review(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let review_id = string_param(params, "review_id")?;
    let case_id = optional_string(params, "case_id").map_or(Value::Null, Value::from);
    let evidence_id = optional_string(params, "evidence_id").map_or(Value::Null, Value::from);
    let left = json_param(params, "left")?;
    let reference = json_param(params, "reference")?;
    let resolve = |document: Option<Value>,
                   pointer_path: Option<&str>|
     -> Result<Option<Value>, CompositionError> {
        let Some(document) = document else {
            return Ok(None);
        };
        match pointer_path {
            Some(path) => match document.pointer(path) {
                Some(Value::Null) | None => Ok(None),
                Some(value) => Ok(Some(value.clone())),
            },
            None => {
                if document.is_null() {
                    Ok(None)
                } else {
                    Ok(Some(document))
                }
            }
        }
    };
    let left_pointer = optional_string(params, "left_pointer");
    let reference_pointer = optional_string(params, "reference_pointer");
    let subject = resolve(left, left_pointer)?;
    let expected = resolve(reference, reference_pointer)?;
    let subject_digest = subject.as_ref().map(canonical_digest).transpose()?;
    let reference_digest = expected.as_ref().map(canonical_digest).transpose()?;
    let count = |value: &Option<Value>| -> Option<u64> {
        value
            .as_ref()
            .and_then(Value::as_array)
            .map(|items| items.len() as u64)
    };
    let mut errors = Vec::new();
    let (status, valid, equal, differences, differences_truncated) =
        match (subject.as_ref(), expected.as_ref()) {
            (None, _) => {
                errors.push(json!({"code": "review_subject_missing"}));
                (MISSING, None, None, Vec::new(), false)
            }
            (_, None) => {
                errors.push(json!({"code": "review_reference_missing"}));
                (MISSING, None, None, Vec::new(), false)
            }
            (Some(subject), Some(expected)) => {
                let mut changed = Vec::new();
                crate::local_data::differences(subject, expected, "", &mut changed);
                let equal = changed.is_empty();
                let truncated = !equal && changed.len() == LOCAL_DATA_MAX_RESULTS;
                if equal {
                    ("PASS", Some(true), Some(true), changed, truncated)
                } else {
                    errors.push(json!({"code": "review_not_equal"}));
                    ("FAIL", Some(false), Some(false), changed, truncated)
                }
            }
        };
    result(json!({
        "schema": FORENSIC_REVIEW_SCHEMA,
        "review_id": review_id,
        "case_id": case_id,
        "evidence_id": evidence_id,
        "status": status,
        "valid": valid,
        "equal": equal,
        "errors": errors,
        "differences": differences,
        "differences_truncated": differences_truncated,
        "subject_records": count(&subject),
        "reference_records": count(&expected),
        "subject_digest": subject_digest,
        "reference_digest": reference_digest,
    }))
}

/// Extracts a scalar JSON pointer value as bare text so the existing
/// condition/branch control components can key off one deterministic field.
/// Objects, arrays and null are refused instead of being flattened. This is
/// the control-plane counterpart of `local-json`'s object projection.
pub fn field_text(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let document =
        json_param(params, "document")?.ok_or_else(|| argument_error("document is required"))?;
    let field = string_param(params, "field")?;
    let scalar = pointer(&document, field)?;
    let text = match scalar {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Null => {
            return Err(argument_error(format!(
                "field {field} is null; control routing requires a scalar"
            )));
        }
        Value::Object(_) | Value::Array(_) => {
            return Err(argument_error(format!(
                "field {field} must be a scalar, not an object or array"
            )));
        }
    };
    if text.is_empty() {
        return Err(argument_error(format!(
            "field {field} resolved to empty text"
        )));
    }
    if text.len() > crate::local_data::LOCAL_DATA_MAX_INPUT_BYTES {
        return Err(argument_error("field text exceeds the local byte ceiling"));
    }
    // Bare scalar string. The adapter emits it without the json: object prefix
    // so existing condition/branch controls can compare the whole port value.
    result(Value::String(text))
}

/// Flattens an evidence envelope lineage (the supplied envelopes plus every
/// transitive `parents` entry) into a stable, deduped evaluation set. Parents
/// are structural evidence on the real data edges, so an invalid or incomplete
/// ancestor must block acceptance even when only the final envelope is handed
/// to the gate. The walk is bounded by the local result ceiling. Root entries
/// keep their historical graceful handling: a malformed root stays in the set
/// so the evaluation loop reports it as a REJECTED reason instead of a fault,
/// while sealed parent entries must carry the envelope schema.
///
/// Identical repeats of one evidence identity are deduplicated. A second
/// envelope with the same `evidence_id` but different content (or a different
/// case) is an explicit identity conflict instead of a silent overwrite; the
/// strict gate turns it into a REJECTED verdict.
type LineageWalk = (Vec<Value>, Vec<Value>, Vec<String>);

fn flatten_lineage(roots: &[Value]) -> Result<LineageWalk, CompositionError> {
    let mut ordered = Vec::new();
    let mut conflicts = Vec::new();
    let mut malformed_roots = Vec::new();
    let mut seen = std::collections::BTreeMap::<String, String>::new();
    for root in roots {
        let is_envelope = root.as_object().is_some_and(|object| {
            object.get("schema").and_then(Value::as_str) == Some(EVIDENCE_ENVELOPE_SCHEMA)
        });
        if !is_envelope {
            // Malformed root evidence: retain once for the reason-based verdict.
            let canonical = serde_json::to_string(root).unwrap_or_else(|_| root.to_string());
            let marker = format!("root:{canonical}");
            if seen.insert(marker, canonical).is_none() {
                malformed_roots.push(root.to_string());
                ordered.push(root.clone());
            }
            continue;
        }
        let mut stack = vec![root.clone()];
        while let Some(envelope) = stack.pop() {
            let object = envelope.as_object().expect("envelope object");
            if object.get("schema").and_then(Value::as_str) != Some(EVIDENCE_ENVELOPE_SCHEMA) {
                return Err(argument_error(
                    "a sealed parent evidence entry is not an evidence envelope",
                ));
            }
            let identity = object
                .get("evidence_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let canonical = serde_json::to_string(&envelope).unwrap_or_default();
            if let Some(previous) = seen.get(&identity) {
                if previous != &canonical {
                    conflicts.push(json!({
                        "evidence_id": identity,
                        "reason": "same evidence identity with different content or case",
                    }));
                }
                continue;
            }
            if ordered.len() >= LOCAL_DATA_MAX_RESULTS {
                return Err(argument_error(
                    "evidence lineage exceeds the local result ceiling",
                ));
            }
            seen.insert(identity, canonical);
            if let Some(parents) = object.get("parents").and_then(Value::as_array) {
                for parent in parents.iter().rev() {
                    stack.push(parent.clone());
                }
            }
            ordered.push(envelope.clone());
        }
    }
    Ok((ordered, conflicts, malformed_roots))
}

/// Deterministic business acceptance gate. The reducer's execution status is
/// untouched; this component computes only the evidence-policy verdict from
/// envelopes and a local-validate result. Model natural language has no path
/// into the decision because only the structured fields are read.
///
/// DFIR-01A: a sealed envelope's `parents` are part of the same evidence
/// lineage, so the gate walks them recursively and evaluates every stage's
/// completeness and validation. Envelopes without parents keep their prior
/// behavior in the default lenient mode.
///
/// `mode=strict` activates an explicit forensic acceptance contract:
/// `contract.required_evidence`, `contract.required_reviews` and
/// `contract.source_scope` must be declared. Structured review results arrive
/// on their own data edges. An explicit contradiction is REJECTED, an
/// incomplete evidence lineage is INCOMPLETE, and any missing/unknown
/// evidence, review or validation is REVIEW_REQUIRED. ACCEPTED requires every
/// required review to exist and pass and every required evidence lineage to be
/// complete, digest-verified, source-authentic and validated.
pub fn acceptance_gate(value: &Value) -> Result<Value, CompositionError> {
    let params = params(value)?;
    let raw_evidence =
        json_param(params, "evidence")?.ok_or_else(|| argument_error("evidence is required"))?;
    let root_envelopes = match &raw_evidence {
        Value::Array(values) => values.clone(),
        Value::Object(_) => vec![raw_evidence],
        _ => {
            return Err(argument_error(
                "evidence must be an envelope or array of envelopes",
            ));
        }
    };
    if optional_string(params, "mode") == Some("strict") {
        return strict_acceptance_gate(params, &root_envelopes);
    }
    if root_envelopes.is_empty() {
        return Ok(gate_result(
            "REJECTED",
            &[String::from("no evidence envelopes supplied")],
            &[],
            "not_provided",
        ));
    }
    let (envelopes, _, _) = flatten_lineage(&root_envelopes)?;

    let mut reasons = Vec::new();
    let mut evidence_ids = Vec::new();
    let mut validation_status = "not_provided";
    for envelope in &envelopes {
        let object = envelope
            .as_object()
            .ok_or_else(|| argument_error("each evidence entry must be an envelope object"))?;
        if object.get("schema").and_then(Value::as_str) != Some(EVIDENCE_ENVELOPE_SCHEMA) {
            reasons.push("an evidence entry is not an evidence envelope".to_owned());
            continue;
        }
        if let Some(id) = object.get("evidence_id").and_then(Value::as_str) {
            evidence_ids.push(id.to_owned());
        }
        match object.get("completeness").and_then(Value::as_str) {
            Some(INVALID) => reasons.push(format!(
                "evidence {:?} is INVALID: {:?}",
                object.get("evidence_id"),
                object.get("diagnostics")
            )),
            Some(INCOMPLETE) => reasons.push(format!(
                "evidence {:?} is INCOMPLETE: {:?}",
                object.get("evidence_id"),
                object.get("diagnostics")
            )),
            Some(UNKNOWN) => reasons.push(format!(
                "evidence {:?} has UNKNOWN completeness",
                object.get("evidence_id")
            )),
            Some(COMPLETE) => {}
            Some(other) => reasons.push(format!("evidence has unknown completeness token {other}")),
            None => reasons.push("evidence carries no completeness field".to_owned()),
        }
        if let Some(validation) = object.get("validation").and_then(Value::as_object)
            && validation.get("valid") == Some(&Value::Bool(false))
        {
            validation_status = "invalid";
            reasons.push(format!(
                "evidence {:?} validation valid=false: {:?}",
                object.get("evidence_id"),
                validation.get("errors")
            ));
        }
    }

    if let Some(validation) = json_param(params, "validation")? {
        if let Some(valid) = validation
            .as_object()
            .and_then(|object| object.get("valid"))
        {
            if valid == &Value::Bool(false) {
                validation_status = "invalid";
                reasons.push(format!(
                    "independent validation rejected the evidence: {:?}",
                    validation.get("errors")
                ));
            } else if valid == &Value::Bool(true) && validation_status != "invalid" {
                validation_status = "valid";
            }
        }
    }

    let required = match json_param(params, "required")? {
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| argument_error("required entries must be evidence id strings"))
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(argument_error("required must be an array of evidence ids")),
        None => Vec::new(),
    };
    for id in &required {
        if !evidence_ids.iter().any(|present| present == id) {
            reasons.push(format!("required evidence {id} is missing"));
        }
    }

    let has_invalid = reasons
        .iter()
        .any(|reason| reason.contains("INVALID") || reason.contains("not an evidence envelope"));
    let has_incomplete = reasons.iter().any(|reason| reason.contains("INCOMPLETE"));
    let has_missing = reasons.iter().any(|reason| reason.contains("missing"));
    let has_unknown = reasons.iter().any(|reason| reason.contains("UNKNOWN"));

    let verdict = if has_invalid || validation_status == "invalid" {
        "REJECTED"
    } else if has_incomplete || has_missing {
        "INCOMPLETE"
    } else if has_unknown {
        "REVIEW_REQUIRED"
    } else {
        "ACCEPTED"
    };
    Ok(gate_result(
        verdict,
        &reasons,
        &evidence_ids,
        validation_status,
    ))
}

fn add_reason(
    reasons: &mut Vec<String>,
    codes: &mut Vec<String>,
    code: &str,
    detail: impl std::fmt::Display,
) {
    codes.push(code.to_owned());
    reasons.push(format!("{code}: {detail}"));
}

fn collect_required_lineage(
    envelope: &Value,
    seen: &mut std::collections::BTreeSet<String>,
    output: &mut Vec<Value>,
) -> Result<(), CompositionError> {
    let object = envelope
        .as_object()
        .ok_or_else(|| argument_error("evidence lineage entries must be objects"))?;
    if object.get("schema").and_then(Value::as_str) != Some(EVIDENCE_ENVELOPE_SCHEMA) {
        return Err(argument_error(
            "a required evidence lineage entry is not an evidence envelope",
        ));
    }
    let identity = object
        .get("evidence_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let canonical = serde_json::to_string(envelope).unwrap_or_default();
    let key = format!("{identity}\u{1f}{canonical}");
    if !seen.insert(key) {
        return Ok(());
    }
    if output.len() >= LOCAL_DATA_MAX_RESULTS {
        return Err(argument_error(
            "required evidence lineage exceeds the local result ceiling",
        ));
    }
    output.push(envelope.clone());
    if let Some(parents) = object.get("parents").and_then(Value::as_array) {
        for parent in parents {
            collect_required_lineage(parent, seen, output)?;
        }
    }
    Ok(())
}

fn strict_acceptance_gate(
    params: &Map<String, Value>,
    root_envelopes: &[Value],
) -> Result<Value, CompositionError> {
    let mut reasons = Vec::new();
    let mut codes = Vec::new();
    let mut failure = false;
    let mut incomplete = false;
    let mut unknown = false;
    let mut validation_false = false;
    let mut validation_true = 0usize;
    let mut validation_expected = 0usize;

    let mut contract = json_param(params, "contract")?
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    // Compact flat declaration (the sealed args template cannot carry literal
    // JSON object braces). The flat fields are exactly the same contract.
    if contract.is_empty() {
        for (flat, key) in [
            ("required_evidence", "required_evidence"),
            ("required_reviews", "required_reviews"),
        ] {
            if let Some(value) = json_param(params, flat)? {
                contract.insert(key.to_owned(), value);
            }
        }
        let scope_ids = json_param(params, "source_scope_source_ids")?;
        let scope_prefixes = json_param(params, "source_scope_locator_prefixes")?;
        if scope_ids.is_some() || scope_prefixes.is_some() {
            contract.insert(
                "source_scope".to_owned(),
                json!({
                    "source_ids": scope_ids.unwrap_or_else(|| json!([])),
                    "locator_prefixes": scope_prefixes.unwrap_or_else(|| json!([])),
                }),
            );
        }
    }
    if contract.is_empty() {
        add_reason(
            &mut reasons,
            &mut codes,
            "strict_contract_missing",
            "mode=strict requires an explicit acceptance contract",
        );
        return Ok(strict_gate_result(
            "REVIEW_REQUIRED",
            &reasons,
            &codes,
            &[],
            "not_provided",
        ));
    }
    let contract = contract;
    let string_list = |key: &str| -> Result<Vec<String>, CompositionError> {
        match contract.get(key) {
            Some(Value::Array(rows)) => rows
                .iter()
                .map(|row| {
                    row.as_str().map(str::to_owned).ok_or_else(|| {
                        argument_error(format!("contract.{key} entries must be strings"))
                    })
                })
                .collect(),
            Some(_) => Err(argument_error(format!("contract.{key} must be an array"))),
            None => Ok(Vec::new()),
        }
    };
    let required_evidence = string_list("required_evidence")?;
    // A required review may be declared as a bare id (legacy) or as an
    // explicit {review_id, evidence_id} object. The object form pins the one
    // evidence identity this review is allowed to satisfy.
    let required_reviews = match contract.get("required_reviews") {
        None => Vec::new(),
        Some(Value::Array(rows)) => rows
            .iter()
            .map(|row| match row {
                Value::String(id) => Ok((id.clone(), None)),
                Value::Object(object) => {
                    let review_id = object
                        .get("review_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            argument_error("required_reviews.review_id must be a string")
                        })?
                        .to_owned();
                    let evidence_id = object
                        .get("evidence_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            argument_error(
                                "required_reviews.evidence_id must be a string when the object form is used",
                            )
                        })?
                        .to_owned();
                    Ok((review_id, Some(evidence_id)))
                }
                _ => Err(argument_error(
                    "required_reviews entries must be ids or {review_id, evidence_id} objects",
                )),
            })
            .collect::<Result<Vec<_>, CompositionError>>()?,
        Some(_) => return Err(argument_error("contract.required_reviews must be an array")),
    };
    let declared_case = match params.get("case_id") {
        Some(Value::String(text)) if !text.trim().is_empty() => Some(text.clone()),
        Some(_) => {
            add_reason(
                &mut reasons,
                &mut codes,
                "contract_case_invalid",
                "case_id must be a non-blank string",
            );
            failure = true;
            None
        }
        None => match contract.get("case_id") {
            Some(Value::String(text)) if !text.trim().is_empty() => Some(text.clone()),
            Some(_) => {
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "contract_case_invalid",
                    "contract.case_id must be a non-blank string",
                );
                failure = true;
                None
            }
            None => None,
        },
    };
    let source_scope = contract.get("source_scope").and_then(Value::as_object);
    let scope_ids = source_scope
        .map(|scope| string_array_param(scope, "source_ids"))
        .transpose()?
        .unwrap_or_default();
    let scope_prefixes = source_scope
        .map(|scope| string_array_param(scope, "locator_prefixes"))
        .transpose()?
        .unwrap_or_default();
    if required_evidence.is_empty() {
        add_reason(
            &mut reasons,
            &mut codes,
            "strict_contract_incomplete",
            "required_evidence is empty; required evidence cannot be checked",
        );
        unknown = true;
    }
    if required_reviews.is_empty() {
        add_reason(
            &mut reasons,
            &mut codes,
            "strict_contract_incomplete",
            "required_reviews is empty; required reviews cannot be checked",
        );
        unknown = true;
    }
    if scope_ids.is_empty() && scope_prefixes.is_empty() {
        add_reason(
            &mut reasons,
            &mut codes,
            "strict_contract_incomplete",
            "source_scope declares no source id or locator prefix",
        );
        unknown = true;
    }

    let (envelopes, conflicts, malformed_roots) = flatten_lineage(root_envelopes)?;
    if !malformed_roots.is_empty() {
        failure = true;
        add_reason(
            &mut reasons,
            &mut codes,
            "malformed_evidence_root",
            format!(
                "{} supplied root(s) are not evidence envelopes",
                malformed_roots.len()
            ),
        );
    }
    if !conflicts.is_empty() {
        failure = true;
        for conflict in conflicts {
            add_reason(
                &mut reasons,
                &mut codes,
                "evidence_identity_conflict",
                conflict,
            );
        }
    }
    let by_id = envelopes
        .iter()
        .filter_map(|envelope| {
            envelope
                .as_object()
                .and_then(|object| object.get("evidence_id"))
                .and_then(Value::as_str)
                .map(|id| (id.to_owned(), envelope.clone()))
        })
        .collect::<BTreeMap<String, Value>>();
    let evidence_ids = by_id.keys().cloned().collect::<Vec<_>>();
    let required_evidence_set = required_evidence
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    let declared_sources = scope_ids
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();

    let mut case_ids = std::collections::BTreeSet::new();
    let mut attested_sources = std::collections::BTreeSet::new();
    for required in &required_evidence {
        let Some(envelope) = by_id.get(required) else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "required_evidence_missing",
                required,
            );
            continue;
        };
        let mut lineage = Vec::new();
        collect_required_lineage(
            envelope,
            &mut std::collections::BTreeSet::new(),
            &mut lineage,
        )?;
        validation_expected += 1;
        let mut has_true = false;
        for node in &lineage {
            let object = node
                .as_object()
                .ok_or_else(|| argument_error("required lineage node must be an object"))?;
            let node_id = object
                .get("evidence_id")
                .and_then(Value::as_str)
                .unwrap_or("<unnamed>");
            let (node_failure, node_incomplete, node_unknown) =
                envelope_consistency(object, node_id, &mut reasons, &mut codes);
            failure |= node_failure;
            incomplete |= node_incomplete;
            unknown |= node_unknown;
            match object.get("completeness").and_then(Value::as_str) {
                Some(INVALID) => {
                    failure = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "evidence_invalid",
                        format!("{node_id} is INVALID"),
                    );
                }
                Some(INCOMPLETE) => {
                    incomplete = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "evidence_incomplete",
                        format!("{node_id} is INCOMPLETE"),
                    );
                }
                Some(COMPLETE) => {}
                Some(other) => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "evidence_completeness_unknown",
                        format!("{node_id} carries token {other}"),
                    );
                }
                None => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "evidence_completeness_missing",
                        node_id,
                    );
                }
            }
            match object
                .get("validation")
                .and_then(Value::as_object)
                .and_then(|validation| validation.get("valid"))
            {
                Some(Value::Bool(false)) => {
                    validation_false = true;
                    failure = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "evidence_validation_false",
                        format!("{node_id} validation valid=false"),
                    );
                }
                Some(Value::Bool(true)) => has_true = true,
                Some(other) => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "evidence_validation_unknown",
                        format!("{node_id} validation.valid is {other}"),
                    );
                }
                None => {}
            }
            let quality = object.get("source_quality").and_then(Value::as_object);
            let Some(quality) = quality else {
                unknown = true;
                add_reason(&mut reasons, &mut codes, "source_quality_missing", node_id);
                continue;
            };
            let attested_id = quality
                .get("attested_source_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let attested_locator = quality
                .get("attested_source_locator")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !attested_id.is_empty() {
                attested_sources.insert(attested_id.to_owned());
            }
            if !declared_sources.is_empty() && !declared_sources.contains(attested_id) {
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "source_out_of_scope",
                    format!("{attested_id} is not a declared source id"),
                );
            }
            if !scope_prefixes.is_empty()
                && !scope_prefixes
                    .iter()
                    .any(|prefix| attested_locator.starts_with(prefix))
            {
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "source_locator_out_of_scope",
                    attested_locator,
                );
            }
            match quality.get("source_authenticity").and_then(Value::as_str) {
                Some(KNOWN) => {}
                Some(other) => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "source_authenticity_unknown",
                        other,
                    );
                }
                None => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "source_authenticity_missing",
                        node_id,
                    );
                }
            }
            match quality.get("digest_state").and_then(Value::as_str) {
                Some(VERIFIED) => {}
                Some(MISMATCH) => {
                    failure = true;
                    add_reason(&mut reasons, &mut codes, "source_digest_mismatch", node_id);
                }
                Some(other) => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "source_digest_not_verified",
                        format!("{node_id} digest_state={other}"),
                    );
                }
                None => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "source_digest_state_missing",
                        node_id,
                    );
                }
            }
            match quality.get("collection_state").and_then(Value::as_str) {
                Some(COMPLETE) => {}
                Some(TRUNCATED) => {
                    incomplete = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "source_collection_truncated",
                        node_id,
                    );
                }
                Some(INCONSISTENT) => {
                    failure = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "source_collection_inconsistent",
                        node_id,
                    );
                }
                Some(other) => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "source_collection_unknown",
                        format!("{node_id} collection_state={other}"),
                    );
                }
                None => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "source_collection_state_missing",
                        node_id,
                    );
                }
            }
            if let Some(case_id) = object.get("case_id").and_then(Value::as_str) {
                case_ids.insert(case_id.to_owned());
            } else {
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "evidence_case_id_missing",
                    node_id,
                );
            }
        }
        if has_true {
            validation_true += 1;
        } else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "required_evidence_validation_missing",
                required,
            );
        }
    }
    if case_ids.len() > 1 {
        failure = true;
        add_reason(
            &mut reasons,
            &mut codes,
            "mixed_case_lineage",
            format!("{case_ids:?}"),
        );
    }
    if let Some(declared) = &declared_case {
        for case_id in &case_ids {
            if case_id != declared {
                failure = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "evidence_case_mismatch",
                    format!("{case_id} != declared {declared}"),
                );
            }
        }
        if case_ids.is_empty() {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "declared_case_unproven",
                "no required evidence carries the declared case id",
            );
        }
    }
    let authoritative_case = declared_case
        .clone()
        .or_else(|| (case_ids.len() == 1).then(|| case_ids.iter().next().cloned().unwrap()));
    if attested_sources.len() > 1 {
        failure = true;
        add_reason(
            &mut reasons,
            &mut codes,
            "mixed_source_lineage",
            format!("{attested_sources:?}"),
        );
    }

    let review_rows = match json_param(params, "reviews")? {
        Some(Value::Array(rows)) => rows,
        Some(_) => return Err(argument_error("reviews must be an array of review results")),
        None => Vec::new(),
    };
    let mut reviews = BTreeMap::<String, Value>::new();
    for row in review_rows {
        let Some(object) = row.as_object() else {
            return Err(argument_error("each review must be an object"));
        };
        let Some(review_id) = object.get("review_id").and_then(Value::as_str) else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_identity_missing",
                row.to_string(),
            );
            continue;
        };
        let canonical = serde_json::to_string(&row).unwrap_or_default();
        if let Some(previous) = reviews.get(review_id) {
            let previous_canonical = serde_json::to_string(previous).unwrap_or_default();
            if previous_canonical != canonical {
                failure = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "review_identity_conflict",
                    review_id,
                );
            }
            continue;
        }
        reviews.insert(review_id.to_owned(), row);
    }
    for (required, required_evidence_id) in &required_reviews {
        let Some(review) = reviews.get(required) else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "required_review_missing",
                required,
            );
            continue;
        };
        let object = review.as_object().expect("review object");
        let status = object.get("status").and_then(Value::as_str);
        let valid = object.get("valid");
        let equal = object.get("equal");
        let errors_value = object.get("errors");
        let schema_ok = object.get("schema").and_then(Value::as_str)
            == Some(FORENSIC_REVIEW_SCHEMA);
        if !schema_ok {
            failure = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_schema_invalid",
                required,
            );
            continue;
        }
        let errors_ok = match errors_value {
            None => {
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "review_errors_missing",
                    required,
                );
                false
            }
            Some(Value::Array(errors)) => {
                if status == Some("PASS") && !errors.is_empty() {
                    failure = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "review_pass_with_errors",
                        required,
                    );
                }
                true
            }
            Some(_) => {
                failure = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "review_errors_malformed",
                    required,
                );
                false
            }
        };
        if !errors_ok {
            continue;
        }
        match status {
            Some("PASS") => {
                match valid {
                    Some(Value::Bool(true)) => {}
                    Some(Value::Bool(false)) => {
                        failure = true;
                        add_reason(
                            &mut reasons,
                            &mut codes,
                            "review_contradiction",
                            format!("{required} status=PASS valid=false"),
                        );
                        continue;
                    }
                    Some(_) | None => {
                        unknown = true;
                        add_reason(
                            &mut reasons,
                            &mut codes,
                            "review_valid_missing",
                            required,
                        );
                        continue;
                    }
                }
                match equal {
                    Some(Value::Bool(true)) => {}
                    Some(Value::Bool(false)) => {
                        failure = true;
                        add_reason(
                            &mut reasons,
                            &mut codes,
                            "review_contradiction",
                            format!("{required} status=PASS equal=false"),
                        );
                        continue;
                    }
                    Some(_) | None => {
                        unknown = true;
                        add_reason(
                            &mut reasons,
                            &mut codes,
                            "review_equal_missing",
                            required,
                        );
                        continue;
                    }
                }
            }
            Some("FAIL") => {
                failure = true;
                add_reason(&mut reasons, &mut codes, "required_review_failed", required);
                continue;
            }
            Some(MISSING) => {
                if valid == Some(&Value::Bool(true)) || equal == Some(&Value::Bool(true)) {
                    failure = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "review_contradiction",
                        format!("{required} status=MISSING but valid/equal claim success"),
                    );
                    continue;
                }
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "required_review_missing_data",
                    required,
                );
                continue;
            }
            Some(other) => {
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "required_review_unknown",
                    format!("{required} status={other}"),
                );
                continue;
            }
            None => {
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "required_review_unknown",
                    format!("{required} has no status"),
                );
                continue;
            }
        }

        // A passing review must bind the same authoritative case identity.
        if let Some(case_id) = object.get("case_id").and_then(Value::as_str) {
            match &authoritative_case {
                Some(expected) if case_id != expected => {
                    failure = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "review_case_mismatch",
                        format!("{required} case {case_id} != {expected}"),
                    );
                }
                Some(_) => {}
                None => {
                    unknown = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "review_case_unproven",
                        format!("{required} has no authoritative evidence case"),
                    );
                }
            }
        } else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_case_missing",
                required,
            );
        }

        // A passing review must close every binding fact. Missing fields are
        // REVIEW_REQUIRED, explicit contradictions are REJECTED; an optional
        // branch can never skip the subject/reference checks.
        let Some(evidence_id) = object.get("evidence_id").and_then(Value::as_str) else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_evidence_missing",
                required,
            );
            continue;
        };
        if !required_evidence_set.contains(evidence_id) {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_evidence_not_required",
                format!("{required} -> {evidence_id}"),
            );
            continue;
        }
        if let Some(expected_evidence) = required_evidence_id
            && evidence_id != expected_evidence
        {
            failure = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_evidence_mismatch",
                format!("{required} is bound to {evidence_id}, contract requires {expected_evidence}"),
            );
            continue;
        }
        let Some(envelope) = by_id.get(evidence_id) else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_evidence_missing",
                format!("{required} -> {evidence_id}"),
            );
            continue;
        };
        let Some(subject_digest) = object.get("subject_digest").and_then(Value::as_str)
        else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_subject_digest_missing",
                required,
            );
            continue;
        };
        let Some(reference_digest) = object.get("reference_digest").and_then(Value::as_str)
        else {
            unknown = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_reference_digest_missing",
                required,
            );
            continue;
        };
        if subject_digest != reference_digest {
            failure = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_reference_mismatch",
                format!("{required} subject and reference digests differ"),
            );
        }
        let records = envelope
            .get("records")
            .cloned()
            .unwrap_or(Value::Null);
        let actual = canonical_digest(&records)?;
        if actual != subject_digest {
            failure = true;
            add_reason(
                &mut reasons,
                &mut codes,
                "review_subject_mismatch",
                format!("{required} -> {evidence_id} digest differs"),
            );
        }
        match object.get("differences") {
            None => {
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "review_differences_missing",
                    required,
                );
            }
            Some(Value::Array(differences)) => {
                if !differences.is_empty() {
                    failure = true;
                    add_reason(
                        &mut reasons,
                        &mut codes,
                        "review_pass_with_differences",
                        required,
                    );
                }
            }
            Some(_) => {
                failure = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "review_differences_malformed",
                    required,
                );
            }
        }
        match object.get("differences_truncated") {
            None => {
                unknown = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "review_differences_truncated_missing",
                    required,
                );
            }
            Some(Value::Bool(true)) => {
                failure = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "review_differences_truncated",
                    required,
                );
            }
            Some(Value::Bool(false)) => {}
            Some(_) => {
                failure = true;
                add_reason(
                    &mut reasons,
                    &mut codes,
                    "review_differences_truncated_malformed",
                    required,
                );
            }
        }
    }

    let validation_status = if validation_false {
        "invalid"
    } else if validation_expected > 0 && validation_true == validation_expected {
        "valid"
    } else {
        "not_provided"
    };
    let verdict = if failure {
        "REJECTED"
    } else if incomplete {
        "INCOMPLETE"
    } else if unknown {
        "REVIEW_REQUIRED"
    } else {
        "ACCEPTED"
    };
    let mut output = strict_gate_result(
        verdict,
        &reasons,
        &codes,
        &evidence_ids,
        validation_status,
    );
    output["case_id"] = authoritative_case.map_or(Value::Null, Value::from);
    Ok(output)
}

/// Re-derives the structural facts a sealed envelope claims. A strict gate
/// cannot trust only the summary token: record counts, declared totals,
/// truncation flags, upstream states, parent summaries and source collection
/// counts must agree with the payload. Returns (failure, incomplete, unknown)
/// additions for the enclosing gate.
fn envelope_consistency(
    object: &Map<String, Value>,
    node_id: &str,
    reasons: &mut Vec<String>,
    codes: &mut Vec<String>,
) -> (bool, bool, bool) {
    let mut failure = false;
    let mut incomplete = false;
    let mut unknown = false;
    let completeness = object.get("completeness").and_then(Value::as_str);
    let records_len = match object.get("records") {
        Some(Value::Array(records)) => Some(records.len() as u64),
        Some(_) => {
            failure = true;
            add_reason(
                reasons,
                codes,
                "evidence_records_malformed",
                format!("{node_id} records is not an array"),
            );
            None
        }
        None => {
            unknown = true;
            add_reason(
                reasons,
                codes,
                "evidence_records_missing",
                node_id,
            );
            None
        }
    };
    if let Some(records_len) = records_len {
        match object.get("returned_count") {
            Some(Value::Number(number)) => match number.as_u64() {
                Some(returned) if returned == records_len => {}
                Some(returned) => {
                    failure = true;
                    add_reason(
                        reasons,
                        codes,
                        "evidence_count_mismatch",
                        format!("{node_id} returned_count={returned} records={records_len}"),
                    );
                }
                None => {
                    failure = true;
                    add_reason(
                        reasons,
                        codes,
                        "evidence_count_malformed",
                        format!("{node_id} returned_count is not an unsigned integer"),
                    );
                }
            },
            Some(_) => {
                failure = true;
                add_reason(
                    reasons,
                    codes,
                    "evidence_count_malformed",
                    format!("{node_id} returned_count is not a number"),
                );
            }
            None => {
                unknown = true;
                add_reason(
                    reasons,
                    codes,
                    "evidence_count_missing",
                    node_id,
                );
            }
        }
        match object.get("total_count_if_known") {
            None | Some(Value::Null) => {
                if completeness == Some(COMPLETE) {
                    failure = true;
                    add_reason(
                        reasons,
                        codes,
                        "evidence_complete_without_total",
                        node_id,
                    );
                }
            }
            Some(Value::Number(number)) => match number.as_u64() {
                Some(total) if total < records_len => {
                    failure = true;
                    add_reason(
                        reasons,
                        codes,
                        "evidence_total_below_returned",
                        format!("{node_id} total={total} records={records_len}"),
                    );
                }
                Some(total) if total != records_len => {
                    // A larger declared total is incomplete when truncation is
                    // explicitly evidenced (local flag, truncated collection,
                    // or a non-COMPLETE completeness token). Only a COMPLETE
                    // claim with no truncation signal is a contradiction.
                    let truncation_evidenced = object
                        .get("local_truncated")
                        == Some(&Value::Bool(true))
                        || object
                            .get("source_quality")
                            .and_then(Value::as_object)
                            .and_then(|quality| quality.get("collection_state"))
                            .and_then(Value::as_str)
                            == Some(TRUNCATED)
                        || completeness != Some(COMPLETE);
                    if truncation_evidenced {
                        incomplete = true;
                        add_reason(
                            reasons,
                            codes,
                            "evidence_truncated_set",
                            format!("{node_id} total={total} records={records_len}"),
                        );
                    } else {
                        failure = true;
                        add_reason(
                            reasons,
                            codes,
                            "evidence_total_mismatch",
                            format!("{node_id} total={total} records={records_len}"),
                        );
                    }
                }
                Some(_) => {}
                None => {
                    failure = true;
                    add_reason(
                        reasons,
                        codes,
                        "evidence_total_malformed",
                        format!("{node_id} total_count_if_known is not an unsigned integer"),
                    );
                }
            },
            Some(_) => {
                failure = true;
                add_reason(
                    reasons,
                    codes,
                    "evidence_total_malformed",
                    format!("{node_id} total_count_if_known is not a number"),
                );
            }
        }
    }
    match object.get("local_truncated") {
        Some(Value::Bool(true)) => {
            if completeness == Some(COMPLETE) {
                failure = true;
                add_reason(
                    reasons,
                    codes,
                    "evidence_truncated_but_complete",
                    node_id,
                );
            } else {
                incomplete = true;
                add_reason(
                    reasons,
                    codes,
                    "evidence_truncated",
                    node_id,
                );
            }
        }
        Some(Value::Bool(false)) | None => {}
        Some(_) => {
            failure = true;
            add_reason(
                reasons,
                codes,
                "evidence_truncated_malformed",
                node_id,
            );
        }
    }
    match object.get("upstream_invalid") {
        Some(Value::Bool(true)) => {
            failure = true;
            add_reason(
                reasons,
                codes,
                "evidence_upstream_invalid",
                node_id,
            );
        }
        Some(Value::Bool(false)) | None => {}
        Some(_) => {
            failure = true;
            add_reason(
                reasons,
                codes,
                "evidence_upstream_state_malformed",
                node_id,
            );
        }
    }
    match object.get("upstream_incomplete") {
        Some(Value::Bool(true)) => {
            if completeness == Some(COMPLETE) {
                failure = true;
                add_reason(
                    reasons,
                    codes,
                    "evidence_upstream_incomplete_but_complete",
                    node_id,
                );
            } else {
                incomplete = true;
                add_reason(
                    reasons,
                    codes,
                    "evidence_upstream_incomplete",
                    node_id,
                );
            }
        }
        Some(Value::Bool(false)) | None => {}
        Some(_) => {
            failure = true;
            add_reason(
                reasons,
                codes,
                "evidence_upstream_state_malformed",
                node_id,
            );
        }
    }
    if completeness == Some(COMPLETE)
        && let Some(parents) = object.get("parents").and_then(Value::as_array)
    {
        for parent in parents {
            if parent.get("completeness").and_then(Value::as_str) != Some(COMPLETE) {
                failure = true;
                add_reason(
                    reasons,
                    codes,
                    "evidence_parent_state_conflict",
                    format!(
                        "{node_id} is COMPLETE while parent {} is not",
                        parent
                            .get("evidence_id")
                            .and_then(Value::as_str)
                            .unwrap_or("<unnamed>")
                    ),
                );
            }
        }
    }
    if let Some(quality) = object.get("source_quality").and_then(Value::as_object) {
        let attested = quality.get("attested_total").and_then(Value::as_u64);
        let collected = quality.get("collected_count").and_then(Value::as_u64);
        if let (Some(attested), Some(collected)) = (attested, collected)
            && attested != collected
        {
            let state = quality.get("collection_state").and_then(Value::as_str);
            if state == Some(COMPLETE) {
                failure = true;
                add_reason(
                    reasons,
                    codes,
                    "source_collection_count_conflict",
                    format!("{node_id} attested={attested} collected={collected} state=COMPLETE"),
                );
            } else if attested > collected {
                incomplete = true;
                add_reason(
                    reasons,
                    codes,
                    "source_collection_short",
                    format!("{node_id} attested={attested} collected={collected}"),
                );
            } else {
                failure = true;
                add_reason(
                    reasons,
                    codes,
                    "source_collection_over_attested",
                    format!("{node_id} attested={attested} collected={collected}"),
                );
            }
        }
    }
    (failure, incomplete, unknown)
}

fn strict_gate_result(
    verdict: &str,
    reasons: &[String],
    reason_codes: &[String],
    evidence_ids: &[String],
    validation_status: &str,
) -> Value {
    json!({
        "schema": ACCEPTANCE_GATE_SCHEMA,
        "mode": "strict",
        "verdict": verdict,
        "accepted": verdict == "ACCEPTED",
        "reasons": reasons,
        "reason_codes": reason_codes,
        "evidence_ids": evidence_ids,
        "validation_status": validation_status,
        "provenance_scope":
            "structured_content_binding_only; runtime execution provenance is not asserted by this generic gate",
        "execution_status_note":
            "runtime execution_status is owned by the reducer; this object is business evidence policy only",
    })
}

fn gate_result(
    verdict: &str,
    reasons: &[String],
    evidence_ids: &[String],
    validation_status: &str,
) -> Value {
    json!({
        "schema": ACCEPTANCE_GATE_SCHEMA,
        "verdict": verdict,
        "accepted": verdict == "ACCEPTED",
        "reasons": reasons,
        "evidence_ids": evidence_ids,
        "validation_status": validation_status,
        "execution_status_note":
            "runtime execution_status is owned by the reducer; this object is business evidence policy only",
    })
}
