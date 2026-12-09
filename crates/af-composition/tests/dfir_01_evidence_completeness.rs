//! DFIR-01 WP2: evidence completeness end-to-end propagation.
//!
//! The original DFIR trial lost an upstream `truncated=true` fact when a
//! `/matches` projection rebuilt the JSON object. These tests pin the reusable
//! evidence envelope contract on the new generic pure-data local tool:
//! COMPLETE / INCOMPLETE / UNKNOWN / INVALID states, lineage inheritance, no
//! fabricated digests or totals, and the explicit recollection path that
//! preserves the old evidence fact instead of clearing it.

#![forbid(unsafe_code)]

use af_composition::adapter::{ToolAdapter, ToolRequest, ToolResult};
use af_composition::local_data::{LocalDataOperation, LocalDataToolAdapter};
use serde_json::{Value, json};

fn enc(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace(';', "%3B")
        .replace('&', "%26")
        .replace('|', "%7C")
}

fn run(operation: LocalDataOperation, args: &str) -> Result<Value, String> {
    let adapter = LocalDataToolAdapter::new("dfir-tool", "1.0.0", operation).expect("adapter");
    let reply = adapter.invoke(&ToolRequest {
        invocation_id: "dfir#1".to_owned(),
        component: "dfir-component".to_owned(),
        tool: "dfir-tool".to_owned(),
        args: args.to_owned(),
        context: String::new(),
        attempt: 1,
    });
    match reply {
        ToolResult::Observation { observation } => {
            let body = observation
                .strip_prefix("json:")
                .expect("local observations use the json: prefix");
            serde_json::from_str(body).map_err(|error| error.to_string())
        }
        ToolResult::Fault(fault) => Err(format!("{fault:?}")),
    }
}

/// Scalars travel as bare text (the segment protocol's normal form);
/// structured values travel with the `json:` wrapper the tool parses.
fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        other => format!("json:{}", other.compact()),
    }
}

fn envelope_args(document: Value, extra: &[(&str, Value)]) -> String {
    let mut ordered: Vec<(String, String)> = vec![
        ("case_id".to_owned(), "case-a".to_owned()),
        ("evidence_id".to_owned(), "E1".to_owned()),
        ("source_id".to_owned(), "local-search".to_owned()),
        ("source_locator".to_owned(), "task://case-a/raw-log".to_owned()),
        ("stage".to_owned(), "extract".to_owned()),
        (
            "document".to_owned(),
            format!("json:{}", document.compact()),
        ),
    ];
    for (name, value) in extra {
        let text = value_text(value);
        if let Some(slot) = ordered.iter_mut().find(|(key, _)| key == *name) {
            slot.1 = text;
        } else {
            ordered.push(((*name).to_owned(), text));
        }
    }
    ordered
        .into_iter()
        .map(|(name, value)| format!("{name}={}", enc(&value)))
        .collect::<Vec<_>>()
        .join(";")
}

trait Compact {
    fn compact(&self) -> String;
}

impl Compact for Value {
    fn compact(&self) -> String {
        serde_json::to_string(self).expect("compact json")
    }
}

fn base_envelope(extra: &[(&str, Value)]) -> Value {
    let document = json!({
        "count": 1,
        "matches": [{"line": 2, "text": "ERROR pipeline | stage 1 failed"}],
        "truncated": false,
    });
    run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(document, extra),
    )
    .expect("envelope")
}

#[test]
fn complete_state_requires_known_total_without_truncation() {
    let envelope = base_envelope(&[("expected_total", json!(1))]);
    assert_eq!(envelope["completeness"], "COMPLETE");
    assert_eq!(envelope["local_truncated"], false);
    assert_eq!(envelope["upstream_incomplete"], false);
    assert_eq!(envelope["upstream_invalid"], false);
    assert_eq!(envelope["returned_count"], 1);
    assert_eq!(envelope["total_count_if_known"], 1);
    assert_eq!(envelope["records"][0]["text"], "ERROR pipeline | stage 1 failed");
    assert_eq!(envelope["transform_lineage"].as_array().unwrap().len(), 1);
    assert_eq!(envelope["transform_lineage"][0]["stage"], "extract");
}

#[test]
fn unknown_total_is_never_fabricated() {
    let envelope = base_envelope(&[]);
    assert_eq!(envelope["completeness"], "UNKNOWN");
    assert!(envelope["total_count_if_known"].is_null());
    assert!(envelope["source_digest"].is_null());
    let diagnostics = envelope["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|line| line.as_str().is_some_and(|text| text.contains("null rather than fabricated"))),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|line| line.as_str().is_some_and(|text| text.contains("UNKNOWN"))),
        "{diagnostics:?}"
    );
}

#[test]
fn truncated_search_marks_incomplete() {
    let document = json!({
        "count": 2,
        "matches": [{"line": 1, "text": "a"}, {"line": 2, "text": "b"}],
        "truncated": true,
    });
    let envelope = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(document, &[("expected_total", json!(4))]),
    )
    .expect("envelope");
    assert_eq!(envelope["completeness"], "INCOMPLETE");
    assert_eq!(envelope["local_truncated"], true);
    assert_eq!(envelope["total_count_if_known"], 4);
    assert!(envelope["diagnostics"][0]
        .as_str()
        .unwrap()
        .contains("truncated=true"));
}

#[test]
fn downstream_reprojection_cannot_clear_upstream_incompleteness() {
    // Stage 1: the local search truncated its own result.
    let truncated = json!({
        "count": 2,
        "matches": [{"line": 1, "text": "a"}, {"line": 2, "text": "b"}],
        "truncated": true,
    });
    let first = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(truncated, &[("expected_total", json!(4))]),
    )
    .expect("first envelope");
    assert_eq!(first["completeness"], "INCOMPLETE");

    // Stage 2: a /matches style projection rebuilds the object and reports its
    // own truncated=false. Carrying the parent envelope must preserve the
    // incompleteness instead of silently resetting it.
    let projected = json!({
        "count": 2,
        "items": [{"line": 1, "text": "a"}, {"line": 2, "text": "b"}],
        "truncated": false,
    });
    let second = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(
            projected,
            &[
                ("stage", json!("normalize")),
                ("evidence_id", json!("E2")),
                ("expected_total", json!(2)),
                ("parents", json!([first])),
            ],
        ),
    )
    .expect("second envelope");
    assert_eq!(second["completeness"], "INCOMPLETE");
    assert_eq!(second["upstream_incomplete"], true);
    assert_eq!(second["local_truncated"], false);
    let lineage = second["transform_lineage"].as_array().unwrap();
    assert_eq!(lineage.len(), 2, "{lineage:?}");
    assert_eq!(lineage[0]["stage"], "extract");
    assert_eq!(lineage[1]["stage"], "normalize");
}

#[test]
fn invalid_parent_propagates_invalid_state() {
    // Hand-crafted INVALID envelope the way a rejected stage emits it.
    let invalid = json!({
        "schema": "agentflow.evidence-envelope-v1",
        "case_id": "case-a",
        "evidence_id": "EBAD",
        "source_id": "local-json",
        "source_digest": null,
        "source_locator": "task://case-a/metadata",
        "records": [],
        "returned_count": 0,
        "total_count_if_known": null,
        "local_truncated": false,
        "upstream_incomplete": true,
        "upstream_invalid": true,
        "recollection": false,
        "recollection_of": [],
        "completeness": "INVALID",
        "transform_lineage": [],
        "validation": null,
        "diagnostics": ["malformed metadata pointer"],
    });
    let document = json!({"count": 0, "matches": [], "truncated": false});
    let child = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(
            document,
            &[
                ("stage", json!("gate-input")),
                ("evidence_id", json!("E3")),
                ("parents", json!([invalid])),
            ],
        ),
    )
    .expect("child envelope");
    assert_eq!(child["completeness"], "INVALID");
    assert_eq!(child["upstream_invalid"], true);
}

#[test]
fn empty_results_with_zero_total_are_complete() {
    let document = json!({"count": 0, "matches": [], "truncated": false});
    let envelope = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(document, &[("expected_total", json!(0))]),
    )
    .expect("envelope");
    assert_eq!(envelope["completeness"], "COMPLETE");
    assert_eq!(envelope["returned_count"], 0);
    assert_eq!(envelope["records"].as_array().unwrap().len(), 0);
}

#[test]
fn missing_records_pointer_is_a_fault_not_a_silent_envelope() {
    let document = json!({"wrong": []});
    let error = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(document, &[("records_path", json!("/files"))]),
    )
    .expect_err("missing pointer must fail closed");
    assert!(error.contains("BadParameters"), "{error}");
}

#[test]
fn attested_recollection_keeps_the_prior_incomplete_fact() {
    let truncated = json!({
        "count": 2,
        "matches": [{"line": 1, "text": "a"}, {"line": 2, "text": "b"}],
        "truncated": true,
    });
    let first = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(truncated, &[("expected_total", json!(4))]),
    )
    .expect("first envelope");

    // An independently proven full re-collection with its own known total may
    // be COMPLETE, but only via an explicit recollection marker, and the old
    // incomplete fact stays visible in lineage and upstream_incomplete.
    let full = json!({
        "count": 4,
        "matches": [
            {"line": 1, "text": "a"}, {"line": 2, "text": "b"},
            {"line": 3, "text": "c"}, {"line": 4, "text": "d"},
        ],
        "truncated": false,
    });
    let re_collected = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(
            full,
            &[
                ("stage", json!("re-collect")),
                ("evidence_id", json!("E2")),
                ("source_id", json!("local-search")),
                ("source_digest", json!("0123456789abcdef")),
                ("expected_total", json!(4)),
                ("recollection", json!(true)),
                ("parents", json!([first])),
            ],
        ),
    )
    .expect("re-collected envelope");
    assert_eq!(re_collected["completeness"], "COMPLETE");
    assert_eq!(re_collected["recollection"], true);
    assert_eq!(re_collected["upstream_incomplete"], true);
    assert_eq!(
        re_collected["recollection_of"][0], "E1",
        "prior evidence id must stay linked"
    );
    let stages: Vec<&str> = re_collected["transform_lineage"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["stage"].as_str().unwrap())
        .collect();
    assert_eq!(stages, vec!["extract", "re-collect"]);
}

#[test]
fn special_character_records_survive_envelope_round_trip() {
    let document = json!({
        "count": 1,
        "matches": [{
            "line": 3,
            "text": "2026-12-01T09:02:00Z host=ws01 eid=4625 user=alice | quote=\"x\" path=C:\\logs\\a.txt note=obs=historical action=final",
        }],
        "truncated": false,
    });
    let envelope = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(document, &[("expected_total", json!(1))]),
    )
    .expect("envelope");
    assert_eq!(envelope["completeness"], "COMPLETE");
    assert!(envelope["records"][0]["text"]
        .as_str()
        .unwrap()
        .contains("obs=historical action=final"));
    assert!(envelope["records"][0]["text"]
        .as_str()
        .unwrap()
        .contains("C:\\logs\\a.txt"));
}
