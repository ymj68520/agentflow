//! AF-BC-Final-Fix dedicated acceptance target.
//!
//! Closes the two defects found by the independent boundary-closure review:
//! strict review binding (AF-B03) and correlation group identity namespace
//! collisions (AF-B13). Each test drives the real local-data components.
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

fn tool_args(pairs: &[(&str, Value)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| {
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                other => format!("json:{other}"),
            };
            format!("{name}={}", enc(&text))
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn decode_tool_observation(observation: &str) -> Value {
    let body = observation
        .split_once(":json:")
        .map_or(observation, |(_, rest)| rest);
    let body = body.strip_prefix("json:").unwrap_or(body);
    serde_json::from_str(body).expect("json observation")
}

fn run_tool(operation: LocalDataOperation, pairs: &[(&str, Value)]) -> Value {
    let adapter =
        LocalDataToolAdapter::new("af-final-fix", "1.0.0", operation).expect("adapter");
    match adapter.invoke(&ToolRequest {
        invocation_id: "af-final-fix#1".to_owned(),
        component: "af-final-fix".to_owned(),
        tool: "af-final-fix".to_owned(),
        args: tool_args(pairs),
        context: String::new(),
        attempt: 1,
    }) {
        ToolResult::Observation { observation } => decode_tool_observation(&observation),
        ToolResult::Fault(fault) => panic!("unexpected fault: {fault:?}"),
    }
}

fn sha_hex(bytes: &[u8]) -> String {
    af_durability::journal::internal_sha2(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn canonical_digest(value: &Value) -> String {
    sha_hex(&serde_json::to_vec(value).expect("canonical json"))
}

fn quality() -> Value {
    json!({
        "attested_total": 1,
        "collected_count": 1,
        "collection_state": "COMPLETE",
        "digest_state": "VERIFIED",
        "source_authenticity": "KNOWN",
        "attested_source_id": "local-collection",
        "attested_source_locator": "task://case-a/collection",
        "attested_source_digest": "a".repeat(64),
    })
}

fn envelope(evidence_id: &str, records: &Value) -> Value {
    let count = records.as_array().map_or(0, Vec::len);
    json!({
        "schema": "agentflow.evidence-envelope-v1",
        "case_id": "case-a",
        "evidence_id": evidence_id,
        "source_id": "local-stage",
        "source_digest": null,
        "source_locator": "task://case-a/stage",
        "records": records,
        "returned_count": count,
        "total_count_if_known": count,
        "local_truncated": false,
        "upstream_incomplete": false,
        "upstream_invalid": false,
        "recollection": false,
        "parents": [],
        "completeness": "COMPLETE",
        "source_quality": quality(),
        "validation": {"valid": true, "errors": []},
        "diagnostics": [],
    })
}

fn contract(required_evidence: Value) -> Value {
    json!({
        "case_id": "case-a",
        "required_evidence": required_evidence,
        "required_reviews": ["review-1"],
        "source_scope": {"source_ids": ["local-collection"],
                          "locator_prefixes": ["task://"]},
    })
}

fn produced_review(records: &Value, evidence_id: &str) -> Value {
    run_tool(
        LocalDataOperation::ForensicReview,
        &[
            ("review_id", json!("review-1")),
            ("case_id", json!("case-a")),
            ("evidence_id", json!(evidence_id)),
            ("left", records.clone()),
            ("reference", records.clone()),
        ],
    )
}

fn strict_gate(evidence: Value, reviews: Value, contract: Value) -> Value {
    run_tool(
        LocalDataOperation::AcceptanceGate,
        &[
            ("mode", json!("strict")),
            ("evidence", evidence),
            ("reviews", reviews),
            ("contract", contract),
        ],
    )
}

fn mutate(review: &Value, change: Value) -> Value {
    let mut object = review.as_object().unwrap().clone();
    for (key, value) in change.as_object().unwrap() {
        if value.is_null() && key.starts_with("__remove__") {
            continue;
        }
        object.insert(key.clone(), value.clone());
    }
    Value::Object(object)
}

fn without(review: &Value, keys: &[&str]) -> Value {
    let mut object = review.as_object().unwrap().clone();
    for key in keys {
        object.remove(*key);
    }
    Value::Object(object)
}

#[test]
fn b03_review_must_bind_required_evidence_subject_reference_and_differences() {
    let records = json!([{"id": "r1", "v": 1}]);
    let evidence = json!([envelope("E1", &records)]);
    let review = produced_review(&records, "E1");
    assert_eq!(review["status"], json!("PASS"), "{review}");
    assert!(review["subject_digest"].is_string(), "{review}");
    assert_eq!(review["reference_digest"], review["subject_digest"], "{review}");
    let control = strict_gate(evidence.clone(), json!([review.clone()]), contract(json!(["E1"])));
    assert_eq!(control["verdict"], json!("ACCEPTED"), "{control}");

    // A: both evidence identity and subject digest disappear.
    let missing_binding = without(&review, &["evidence_id", "subject_digest"]);
    let verdict = strict_gate(
        evidence.clone(),
        json!([missing_binding]),
        contract(json!(["E1"])),
    );
    assert_eq!(verdict["verdict"], json!("REVIEW_REQUIRED"), "A: {verdict}");

    // B: subject digest is right but the independent reference digest differs
    // while the review still claims equality.
    let wrong_reference = mutate(&review, json!({"reference_digest": "b".repeat(64)}));
    let verdict = strict_gate(
        evidence.clone(),
        json!([wrong_reference]),
        contract(json!(["E1"])),
    );
    assert_eq!(verdict["verdict"], json!("REJECTED"), "B: {verdict}");

    // C: the reference digest is missing.
    let missing_reference = without(&review, &["reference_digest"]);
    let verdict = strict_gate(
        evidence.clone(),
        json!([missing_reference]),
        contract(json!(["E1"])),
    );
    assert_eq!(verdict["verdict"], json!("REVIEW_REQUIRED"), "C: {verdict}");

    // D: PASS/valid/equal but a non-empty difference list.
    let with_differences = mutate(&review, json!({"differences": [{"path": "/v"}]}));
    let verdict = strict_gate(
        evidence.clone(),
        json!([with_differences]),
        contract(json!(["E1"])),
    );
    assert_eq!(verdict["verdict"], json!("REJECTED"), "D: {verdict}");

    // A truncated difference comparison cannot claim exact equality.
    let truncated = mutate(&review, json!({"differences_truncated": true}));
    let verdict = strict_gate(
        evidence.clone(),
        json!([truncated]),
        contract(json!(["E1"])),
    );
    assert_eq!(verdict["verdict"], json!("REJECTED"), "truncated: {verdict}");

    // Missing error/difference/truncation facts are REVIEW_REQUIRED.
    for (label, changed) in [
        ("missing errors", without(&review, &["errors"])),
        ("missing differences", without(&review, &["differences"])),
        ("missing differences_truncated", without(&review, &["differences_truncated"])),
    ] {
        let verdict = strict_gate(
            evidence.clone(),
            json!([changed]),
            contract(json!(["E1"])),
        );
        assert_eq!(verdict["verdict"], json!("REVIEW_REQUIRED"), "{label}: {verdict}");
    }

    // A review bound to a different required envelope must not pass by
    // presenting that envelope's valid digest.
    let other_records = json!([{"id": "r2", "v": 2}]);
    let both = json!([envelope("E1", &records), envelope("E2", &other_records)]);
    let review_other = produced_review(&other_records, "E2");
    let verdict = strict_gate(
        both.clone(),
        json!([review_other.clone()]),
        contract(json!(["E1"])),
    );
    assert_ne!(verdict["verdict"], json!("ACCEPTED"), "wrong required evidence: {verdict}");

    // The explicit contract mapping pins review-1 to E1. A review that binds
    // the otherwise valid required E2 must not substitute for it.
    let mapped = json!({
        "case_id": "case-a",
        "required_evidence": ["E1", "E2"],
        "required_reviews": [{"review_id": "review-1", "evidence_id": "E1"}],
        "source_scope": {"source_ids": ["local-collection"],
                          "locator_prefixes": ["task://"]},
    });
    let mapped_control = strict_gate(both.clone(), json!([review.clone()]), mapped.clone());
    assert_eq!(mapped_control["verdict"], json!("ACCEPTED"), "{mapped_control}");
    let misbound = strict_gate(both, json!([review_other]), mapped);
    assert_eq!(misbound["verdict"], json!("REJECTED"), "mapped misbinding: {misbound}");
    assert!(
        misbound["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "review_evidence_mismatch"),
        "{misbound}"
    );

    // Wrong subject content under the same evidence id.
    let stale = strict_gate(
        json!([envelope("E1", &other_records)]),
        json!([review.clone()]),
        contract(json!(["E1"])),
    );
    assert_eq!(stale["verdict"], json!("REJECTED"), "stale subject: {stale}");

    // Wrong subject digest (independent of envelope content).
    let wrong_subject = mutate(&review, json!({
        "subject_digest": canonical_digest(&other_records),
        "reference_digest": canonical_digest(&other_records),
    }));
    let verdict = strict_gate(
        evidence,
        json!([wrong_subject]),
        contract(json!(["E1"])),
    );
    assert_eq!(verdict["verdict"], json!("REJECTED"), "wrong subject: {verdict}");
}

#[test]
fn b13_group_ids_use_one_unambiguous_namespace_and_are_unique() {
    // Original two duplicate evidence ids.
    let duplicate = json!([
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 100, "ts_utc": "1970-01-01T00:01:40Z"},
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 1000, "ts_utc": "1970-01-01T00:16:40Z"}
    ]);
    let first = run_tool(
        LocalDataOperation::Correlate,
        &[("document", duplicate.clone()), ("window_seconds", json!(10))],
    );
    let ids: Vec<&str> = first["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["group_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2, "{first}");
    assert_eq!(ids.len(), ids.iter().collect::<std::collections::BTreeSet<_>>().len());

    // Reproduce the reported namespace collision: a user evidence id equal
    // to the system-generated suffix of another group.
    let generated = ids[0].strip_prefix("group-").unwrap_or(ids[0]);
    let third_id = generated.to_owned();
    let three = json!([
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 100, "ts_utc": "1970-01-01T00:01:40Z"},
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 1000, "ts_utc": "1970-01-01T00:16:40Z"},
        {"evidence_id": third_id, "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 2000, "ts_utc": "1970-01-01T00:33:20Z"}
    ]);
    let collision = run_tool(
        LocalDataOperation::Correlate,
        &[("document", three), ("window_seconds", json!(10))],
    );
    let collision_ids: Vec<&str> = collision["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["group_id"].as_str().unwrap())
        .collect();
    assert_eq!(collision["count"], json!(3), "{collision}");
    assert_eq!(
        collision_ids.len(),
        collision_ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
        "three distinct groups must have three unique ids: {collision}"
    );

    // Different sources with the same evidence name.
    let same_name = json!([
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 100, "src": "one"},
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 1000, "src": "two"}
    ]);
    let sources = run_tool(
        LocalDataOperation::Correlate,
        &[("document", same_name), ("window_seconds", json!(10))],
    );
    let source_ids: Vec<&str> = sources["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["group_id"].as_str().unwrap())
        .collect();
    assert_eq!(source_ids.len(), 2, "{sources}");
    assert_eq!(source_ids.len(), source_ids.iter().collect::<std::collections::BTreeSet<_>>().len());

    // Identical repeat: one group, no duplicated membership across groups.
    let identical = json!([
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 100},
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 100}
    ]);
    let repeated = run_tool(
        LocalDataOperation::Correlate,
        &[("document", identical), ("window_seconds", json!(10))],
    );
    let members: Vec<&str> = repeated["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["events"].as_array().unwrap())
        .map(|row| row["evidence_id"].as_str().unwrap())
        .collect();
    assert_eq!(members, vec!["a", "a"], "{repeated}");
    assert_eq!(repeated["count"], json!(1), "{repeated}");

    // Input order changes keep the same group identity set.
    let ordered = json!([
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 100, "src": "one"},
        {"evidence_id": "b", "host": "ws", "user": "bob", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 1000, "src": "two"}
    ]);
    let mut reversed = ordered.as_array().unwrap().clone();
    reversed.reverse();
    let forward = run_tool(
        LocalDataOperation::Correlate,
        &[("document", ordered.clone()), ("window_seconds", json!(600))],
    );
    let backward = run_tool(
        LocalDataOperation::Correlate,
        &[("document", Value::Array(reversed)), ("window_seconds", json!(600))],
    );
    let mut forward_ids: Vec<String> = forward["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["group_id"].as_str().unwrap().to_owned())
        .collect();
    let mut backward_ids: Vec<String> = backward["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["group_id"].as_str().unwrap().to_owned())
        .collect();
    forward_ids.sort();
    backward_ids.sort();
    assert_eq!(forward_ids, backward_ids, "{forward} {backward}");

    // Same input replays byte-identically.
    let replay = run_tool(
        LocalDataOperation::Correlate,
        &[("document", ordered), ("window_seconds", json!(600))],
    );
    assert_eq!(forward, replay);
}
