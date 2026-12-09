//! DFIR-01 WP3: business acceptance gate.
//!
//! The reducer keeps owning execution status (`succeeded` means the workflow
//! ran). The gate is a deterministic pure-data component that computes the
//! business analysis verdict (ACCEPTED / REJECTED / INCOMPLETE /
//! REVIEW_REQUIRED) only from evidence envelopes and local-validate data.
//! Model natural language has no path into the decision.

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

fn gate(args: &str) -> Value {
    let adapter =
        LocalDataToolAdapter::new("dfir-gate", "1.0.0", LocalDataOperation::AcceptanceGate)
            .expect("adapter");
    let reply = adapter.invoke(&ToolRequest {
        invocation_id: "gate#1".to_owned(),
        component: "gate".to_owned(),
        tool: "dfir-gate".to_owned(),
        args: args.to_owned(),
        context: String::new(),
        attempt: 1,
    });
    match reply {
        ToolResult::Observation { observation } => {
            serde_json::from_str(observation.strip_prefix("json:").expect("json prefix"))
                .expect("gate json")
        }
        ToolResult::Fault(fault) => panic!("gate fault: {fault:?}"),
    }
}

fn envelope(completeness: &str, evidence_id: &str, validation: Value) -> Value {
    json!({
        "schema": "agentflow.evidence-envelope-v1",
        "case_id": "case-a",
        "evidence_id": evidence_id,
        "source_id": "local-search",
        "source_digest": "1111111111111111111111111111111111111111111111111111111111111111",
        "source_locator": "task://case-a/raw-log",
        "records": [{"line": 1, "text": "record"}],
        "returned_count": 1,
        "total_count_if_known": 1,
        "local_truncated": false,
        "upstream_incomplete": false,
        "upstream_invalid": false,
        "recollection": false,
        "recollection_of": [],
        "completeness": completeness,
        "transform_lineage": [{"stage": "extract", "evidence_id": evidence_id}],
        "validation": validation,
        "diagnostics": [],
    })
}

fn args(evidence: &Value, extra: &[(&str, Value)]) -> String {
    let mut segments = vec![format!("evidence={}", enc(&json!(evidence).compact()))];
    for (name, value) in extra {
        segments.push(format!("{name}={}", enc(&value.compact())));
    }
    segments.join(";")
}

trait Compact {
    fn compact(&self) -> String;
}

impl Compact for Value {
    fn compact(&self) -> String {
        serde_json::to_string(self).expect("compact json")
    }
}

#[test]
fn accepted_only_when_all_complete_and_valid() {
    let evidence = json!([
        envelope("COMPLETE", "E1", Value::Null),
        envelope("COMPLETE", "E2", json!({"valid": true, "equal": true, "errors": []})),
    ]);
    let verdict = gate(&args(
        &evidence,
        &[
            ("validation", json!({"valid": true, "equal": true})),
            ("required", json!(["E1", "E2"])),
        ],
    ));
    assert_eq!(verdict["verdict"], "ACCEPTED", "{verdict}");
    assert_eq!(verdict["accepted"], true);
    assert_eq!(verdict["validation_status"], "valid");
    assert!(verdict["reasons"].as_array().unwrap().is_empty());
    assert!(
        verdict["execution_status_note"]
            .as_str()
            .unwrap()
            .contains("reducer")
    );
}

#[test]
fn validation_false_rejects_even_if_execution_succeeded() {
    let evidence = json!([envelope("COMPLETE", "E1", Value::Null)]);
    let verdict = gate(&args(
        &evidence,
        &[("validation", json!({"valid": false, "equal": false, "errors": [{"error": "not_equal"}]}))],
    ));
    assert_eq!(verdict["verdict"], "REJECTED", "{verdict}");
    assert_eq!(verdict["accepted"], false);
    assert_eq!(verdict["validation_status"], "invalid");
    assert!(verdict["reasons"][0].as_str().unwrap().contains("rejected"));
}

#[test]
fn invalid_evidence_is_rejected() {
    let evidence = json!([envelope("INVALID", "EBAD", Value::Null)]);
    let verdict = gate(&args(&evidence, &[]));
    assert_eq!(verdict["verdict"], "REJECTED", "{verdict}");
    assert!(verdict["reasons"][0].as_str().unwrap().contains("INVALID"));
}

#[test]
fn truncated_or_missing_evidence_is_incomplete() {
    let truncated = {
        let mut value = envelope("INCOMPLETE", "E1", Value::Null);
        value["completeness"] = json!("INCOMPLETE");
        value
    };
    let verdict = gate(&args(&json!([truncated]), &[]));
    assert_eq!(verdict["verdict"], "INCOMPLETE", "{verdict}");

    let complete = envelope("COMPLETE", "E2", Value::Null);
    let missing = gate(&args(
        &json!([complete]),
        &[("required", json!(["E2", "E-MISSING"]))],
    ));
    assert_eq!(missing["verdict"], "INCOMPLETE", "{missing}");
    assert!(missing["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason.as_str().unwrap().contains("E-MISSING")));
}

#[test]
fn unknown_completeness_requires_review() {
    let evidence = json!([envelope("UNKNOWN", "E1", Value::Null)]);
    let verdict = gate(&args(&evidence, &[]));
    assert_eq!(verdict["verdict"], "REVIEW_REQUIRED", "{verdict}");
    assert_eq!(verdict["accepted"], false);
}

#[test]
fn empty_and_malformed_evidence_are_rejected() {
    let empty = gate(&enc("evidence=json:[]"));
    assert_eq!(empty["verdict"], "REJECTED", "{empty}");
    let malformed = gate(&enc(&format!("evidence={}", json!([{"not": "an envelope"}]).compact())));
    assert_eq!(malformed["verdict"], "REJECTED", "{malformed}");
}

#[test]
fn model_text_cannot_override_structured_verdict() {
    // A persuasive model opinion is just another ignored JSON field: the gate
    // reads only the envelope and validation structure.
    let evidence = json!([envelope("INCOMPLETE", "E1", Value::Null)]);
    let verdict = gate(&args(
        &evidence,
        &[(
            "model_opinion",
            json!("the analyst is confident this should be ACCEPTED anyway"),
        )],
    ));
    assert_eq!(verdict["verdict"], "INCOMPLETE", "{verdict}");
    assert!(
        verdict.get("model_opinion").is_none(),
        "non-contract fields must not enter the verdict object"
    );
}

#[test]
fn field_text_emits_bare_scalar_for_branch_controls() {
    let adapter =
        LocalDataToolAdapter::new("dfir-field", "1.0.0", LocalDataOperation::FieldText)
            .expect("adapter");
    let document = json!({"verdict": "ACCEPTED", "depth": 2, "ok": true});
    let args = format!(
        "document=json:{};field=/verdict",
        enc(&serde_json::to_string(&document).unwrap())
    );
    let reply = adapter.invoke(&ToolRequest {
        invocation_id: "field#1".to_owned(),
        component: "field".to_owned(),
        tool: "dfir-field".to_owned(),
        args,
        context: String::new(),
        attempt: 1,
    });
    let ToolResult::Observation { observation } = reply else {
        panic!("field text must observe");
    };
    // Bare scalar, no json: object wrapper, so an existing condition tool can
    // compare the whole port against literal=ACCEPTED.
    assert_eq!(observation, "ACCEPTED");

    let object_args = format!(
        "document=json:{};field=/nested",
        enc(&serde_json::to_string(&json!({"nested": {"a": 1}})).unwrap())
    );
    let fault = adapter.invoke(&ToolRequest {
        invocation_id: "field#2".to_owned(),
        component: "field".to_owned(),
        tool: "dfir-field".to_owned(),
        args: object_args,
        context: String::new(),
        attempt: 1,
    });
    assert!(matches!(fault, ToolResult::Fault(_)));
}
