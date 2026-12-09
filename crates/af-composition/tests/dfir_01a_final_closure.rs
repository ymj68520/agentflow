//! DFIR-01A-Final-Closure: strict business acceptance contract.
//!
//! These are the minimal direct positive/negative examples for the strict
//! forensic gate and its structured inputs. The default lenient gate remains
//! unchanged for generic applications; only `mode=strict` enables the
//! explicit contract.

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

fn run(operation: LocalDataOperation, args: &str) -> Value {
    let adapter = LocalDataToolAdapter::new("dfir-final", "1.0.0", operation).expect("adapter");
    let reply = adapter.invoke(&ToolRequest {
        invocation_id: "dfir-final#1".to_owned(),
        component: "dfir-final".to_owned(),
        tool: "dfir-final".to_owned(),
        args: args.to_owned(),
        context: String::new(),
        attempt: 1,
    });
    match reply {
        ToolResult::Observation { observation } => {
            serde_json::from_str(observation.strip_prefix("json:").expect("json prefix"))
                .expect("json result")
        }
        ToolResult::Fault(fault) => panic!("unexpected fault: {fault:?}"),
    }
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).expect("compact json")
}

fn args(pairs: &[(&str, Value)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| {
            let text = match value {
                Value::String(text) => text.clone(),
                other => format!("json:{}", compact(other)),
            };
            format!("{name}={}", enc(&text))
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn quality(collected: u64, state: &str, digest: &str, authenticity: &str) -> Value {
    json!({
        "attested_total": collected,
        "collected_count": collected,
        "collection_state": state,
        "digest_state": digest,
        "source_authenticity": authenticity,
        "attested_source_id": "local-collection",
        "attested_source_locator": "task://case-a/collection",
        "attested_source_digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    })
}

fn envelope(
    evidence_id: &str,
    case_id: &str,
    completeness: &str,
    validation: Value,
    source_quality: Value,
    parents: Vec<Value>,
) -> Value {
    json!({
        "schema": "agentflow.evidence-envelope-v1",
        "case_id": case_id,
        "evidence_id": evidence_id,
        "source_id": "local-stage",
        "source_digest": Value::Null,
        "source_locator": "task://case-a/stage",
        "records": [{"evidence_id": evidence_id}],
        "returned_count": 1,
        "total_count_if_known": 1,
        "local_truncated": false,
        "upstream_incomplete": false,
        "upstream_invalid": false,
        "recollection": false,
        "recollection_of": [],
        "parents": parents,
        "completeness": completeness,
        "source_quality": source_quality,
        "transform_lineage": [],
        "validation": validation,
        "diagnostics": [],
    })
}

fn canonical_digest(value: &Value) -> String {
    af_durability::journal::internal_sha2(&serde_json::to_vec(value).expect("canonical json"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn review_evidence_id(review_id: &str) -> &'static str {
    match review_id {
        "review-timeline" => "E2",
        "review-invalid" => "E3",
        "review-corr" => "E4",
        _ => "E1",
    }
}

fn review(review_id: &str, status: &str, valid: Value) -> Value {
    let evidence_id = review_evidence_id(review_id);
    let records = json!([{"evidence_id": evidence_id}]);
    let digest = canonical_digest(&records);
    json!({
        "schema": "agentflow.review-result-v1",
        "review_id": review_id,
        "status": status,
        "case_id": "case-a",
        "evidence_id": evidence_id,
        "subject_digest": digest,
        "reference_digest": digest,
        "valid": valid,
        "equal": if status == "PASS" { json!(true) } else if status == "FAIL" { json!(false) } else { Value::Null },
        "errors": [],
        "differences": [],
        "differences_truncated": false,
    })
}

fn contract(source_ids: &[&str], locators: &[&str]) -> Value {
    json!({
        "required_evidence": ["E1", "E2", "E3", "E4", "E5"],
        "required_reviews": ["review-exact", "review-timeline", "review-invalid", "review-corr"],
        "source_scope": {"source_ids": source_ids, "locator_prefixes": locators},
    })
}

fn complete_case() -> (Value, Value) {
    let quality = quality(1, "COMPLETE", "VERIFIED", "KNOWN");
    let parent = envelope(
        "E0",
        "case-a",
        "COMPLETE",
        json!({"valid": true, "errors": []}),
        quality.clone(),
        Vec::new(),
    );
    let ids = ["E1", "E2", "E3", "E4", "E5"];
    let evidence = ids
        .iter()
        .map(|id| {
            envelope(
                id,
                "case-a",
                "COMPLETE",
                Value::Null,
                quality.clone(),
                vec![parent.clone()],
            )
        })
        .collect::<Vec<_>>();
    let reviews = [
        ("review-exact", "PASS", json!(true)),
        ("review-timeline", "PASS", json!(true)),
        ("review-invalid", "PASS", json!(true)),
        ("review-corr", "PASS", json!(true)),
    ]
    .into_iter()
    .map(|(id, status, valid)| review(id, status, valid))
    .collect::<Vec<_>>();
    (json!(evidence), json!(reviews))
}

fn strict_gate(evidence: &Value, reviews: &Value, contract: &Value) -> Value {
    run(
        LocalDataOperation::AcceptanceGate,
        &args(&[
            ("mode", json!("strict")),
            ("evidence", evidence.clone()),
            ("reviews", reviews.clone()),
            ("contract", contract.clone()),
        ]),
    )
}

#[test]
fn strict_accepts_only_when_all_required_evidence_and_reviews_pass() {
    let (evidence, reviews) = complete_case();
    let verdict = strict_gate(
        &evidence,
        &reviews,
        &contract(&["local-collection"], &["task://"]),
    );
    assert_eq!(verdict["verdict"], "ACCEPTED", "{verdict}");
    assert_eq!(verdict["accepted"], true);
    assert_eq!(verdict["validation_status"], "valid");
    assert_eq!(verdict["mode"], "strict");
    assert!(verdict["reason_codes"].as_array().unwrap().is_empty());
}

#[test]
fn strict_empty_required_lists_never_accept() {
    let (evidence, reviews) = complete_case();
    let empty_evidence = json!({
        "required_evidence": [],
        "required_reviews": ["review-exact", "review-timeline", "review-invalid", "review-corr"],
        "source_scope": {"source_ids": ["local-collection"], "locator_prefixes": ["task://"]},
    });
    let verdict = strict_gate(&evidence, &reviews, &empty_evidence);
    assert_eq!(verdict["verdict"], "REVIEW_REQUIRED", "{verdict}");
    assert!(
        verdict["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "strict_contract_incomplete")
    );
    let empty_reviews = json!({
        "required_evidence": ["E1", "E2", "E3", "E4", "E5"],
        "required_reviews": [],
        "source_scope": {"source_ids": ["local-collection"], "locator_prefixes": ["task://"]},
    });
    let verdict = strict_gate(&evidence, &reviews, &empty_reviews);
    assert_eq!(verdict["verdict"], "REVIEW_REQUIRED", "{verdict}");
    let no_scope = json!({
        "required_evidence": ["E1", "E2", "E3", "E4", "E5"],
        "required_reviews": ["review-exact", "review-timeline", "review-invalid", "review-corr"],
        "source_scope": {"source_ids": [], "locator_prefixes": []},
    });
    let verdict = strict_gate(&evidence, &reviews, &no_scope);
    assert_eq!(verdict["verdict"], "REVIEW_REQUIRED", "{verdict}");
}

#[test]
fn strict_aggregates_real_ancestor_validation_true() {
    let (evidence, reviews) = complete_case();
    // Every required root carries validation=null; only the shared ancestor
    // E0 has a real valid=true. Strict aggregation must still accept.
    let verdict = strict_gate(
        &evidence,
        &reviews,
        &contract(&["local-collection"], &["task://"]),
    );
    assert_eq!(verdict["verdict"], "ACCEPTED", "{verdict}");
    assert_eq!(verdict["validation_status"], "valid");
}

#[test]
fn strict_ancestor_invalid_rejects_and_ancestor_incomplete_blocks() {
    let quality = quality(1, "COMPLETE", "VERIFIED", "KNOWN");
    let invalid_parent = envelope(
        "E0",
        "case-a",
        "INVALID",
        json!({"valid": true}),
        quality.clone(),
        Vec::new(),
    );
    let incomplete_parent = envelope(
        "E0",
        "case-a",
        "INCOMPLETE",
        json!({"valid": true}),
        quality.clone(),
        Vec::new(),
    );
    let reviews = json!([
        review("review-exact", "PASS", json!(true)),
        review("review-timeline", "PASS", json!(true)),
        review("review-invalid", "PASS", json!(true)),
        review("review-corr", "PASS", json!(true)),
    ]);
    for (parent, expected) in [
        (invalid_parent, "REJECTED"),
        // A child that claims COMPLETE over an INCOMPLETE parent is a
        // structural contradiction, not merely an incomplete lineage.
        (incomplete_parent, "REJECTED"),
    ] {
        let evidence = json!([
            envelope(
                "E1",
                "case-a",
                "COMPLETE",
                Value::Null,
                quality.clone(),
                vec![parent]
            ),
            envelope("E2", "case-a", "COMPLETE", Value::Null, quality.clone(), vec![]),
            envelope("E3", "case-a", "COMPLETE", Value::Null, quality.clone(), vec![]),
            envelope("E4", "case-a", "COMPLETE", Value::Null, quality.clone(), vec![]),
            envelope("E5", "case-a", "COMPLETE", Value::Null, quality.clone(), vec![]),
        ]);
        let verdict = strict_gate(
            &evidence,
            &reviews,
            &contract(&["local-collection"], &["task://"]),
        );
        assert_eq!(verdict["verdict"], expected, "{verdict}");
    }
}

#[test]
fn strict_unknown_validation_state_requires_review() {
    let quality = quality(1, "COMPLETE", "VERIFIED", "KNOWN");
    let reviews = json!([
        review("review-exact", "PASS", json!(true)),
        review("review-timeline", "PASS", json!(true)),
        review("review-invalid", "PASS", json!(true)),
        review("review-corr", "PASS", json!(true)),
    ]);
    for validation in [json!({"valid": "true"}), json!({}), Value::Null] {
        let evidence = json!([
            envelope("E1", "case-a", "COMPLETE", validation, quality.clone(), vec![]),
            envelope("E2", "case-a", "COMPLETE", Value::Null, quality.clone(), vec![]),
            envelope("E3", "case-a", "COMPLETE", Value::Null, quality.clone(), vec![]),
            envelope("E4", "case-a", "COMPLETE", Value::Null, quality.clone(), vec![]),
            envelope("E5", "case-a", "COMPLETE", Value::Null, quality.clone(), vec![]),
        ]);
        let verdict = strict_gate(
            &evidence,
            &reviews,
            &contract(&["local-collection"], &["task://"]),
        );
        assert_eq!(verdict["verdict"], "REVIEW_REQUIRED", "{verdict}");
    }
}

#[test]
fn strict_evidence_identity_conflict_is_rejected_not_deduped() {
    let quality = quality(1, "COMPLETE", "VERIFIED", "KNOWN");
    let reviews = json!([
        review("review-exact", "PASS", json!(true)),
        review("review-timeline", "PASS", json!(true)),
        review("review-invalid", "PASS", json!(true)),
        review("review-corr", "PASS", json!(true)),
    ]);
    let mut duplicate = envelope(
        "E1",
        "case-a",
        "COMPLETE",
        json!({"valid": true}),
        quality.clone(),
        vec![],
    );
    duplicate["records"] = json!([{"evidence_id": "DIFFERENT"}]);
    let evidence = json!([
        envelope("E1", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        duplicate,
        envelope("E2", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E3", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E4", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E5", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
    ]);
    let verdict = strict_gate(
        &evidence,
        &reviews,
        &contract(&["local-collection"], &["task://"]),
    );
    assert_eq!(verdict["verdict"], "REJECTED", "{verdict}");
    assert!(
        verdict["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "evidence_identity_conflict")
    );
}

#[test]
fn strict_each_required_review_alone_can_block_acceptance() {
    let (evidence, reviews) = complete_case();
    let rows = reviews.as_array().unwrap().clone();
    for (index, row) in rows.iter().enumerate() {
        let review_id = row["review_id"].as_str().unwrap().to_owned();
        let mut changed = rows.clone();
        changed[index] = review(&review_id, "FAIL", json!(false));
        let verdict = strict_gate(
            &evidence,
            &json!(changed),
            &contract(&["local-collection"], &["task://"]),
        );
        assert_eq!(verdict["verdict"], "REJECTED", "{verdict}");
        assert!(
            verdict["reason_codes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|code| code == "required_review_failed"),
            "{verdict}"
        );
        assert_eq!(verdict["accepted"], false);
    }
}

#[test]
fn strict_missing_review_requires_review() {
    let (evidence, reviews) = complete_case();
    let mut rows = reviews.as_array().unwrap().clone();
    rows[2] = review("review-invalid", "MISSING", Value::Null);
    let verdict = strict_gate(
        &evidence,
        &json!(rows),
        &contract(&["local-collection"], &["task://"]),
    );
    assert_eq!(verdict["verdict"], "REVIEW_REQUIRED", "{verdict}");
    let mut rows = reviews.as_array().unwrap().clone();
    rows.remove(2);
    let verdict = strict_gate(
        &evidence,
        &json!(rows),
        &contract(&["local-collection"], &["task://"]),
    );
    assert_eq!(verdict["verdict"], "REVIEW_REQUIRED", "{verdict}");
    assert!(
        verdict["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "required_review_missing")
    );
}

fn source_args(source: Value, allowed: Value) -> String {
    args(&[
        ("document", json!({"case_id": "case-a", "events": [{"event_id": 4625, "evidence_id": "L03"}], "source": source})),
        ("allowed_source_ids", allowed),
        ("allowed_locator_prefixes", json!(["task://"])),
    ])
}

#[test]
fn source_digest_null_is_missing_not_success_and_mismatch_is_explicit() {
    let truncated = run(
        LocalDataOperation::SourceAttestation,
        &source_args(
            json!({
                "case_id": "case-a",
                "attested_total": 1,
                "collection_truncated": false,
                "source_id": "local-collection",
                "source_locator": "task://case-a/collection"
            }),
            json!(["local-collection"]),
        ),
    );
    assert_eq!(truncated["digest_state"], "MISSING", "{truncated}");
    assert_eq!(truncated["valid"], Value::Null);
    assert_eq!(truncated["collection_state"], "COMPLETE");

    let computed = truncated["computed_digest"].as_str().unwrap().to_owned();
    let verified = run(
        LocalDataOperation::SourceAttestation,
        &source_args(
            json!({
                "case_id": "case-a",
                "attested_total": 1,
                "collection_truncated": false,
                "source_id": "local-collection",
                "source_locator": "task://case-a/collection",
                "source_digest": computed
            }),
            json!(["local-collection"]),
        ),
    );
    assert_eq!(verified["digest_state"], "VERIFIED", "{verified}");
    assert_eq!(verified["valid"], true);

    let mismatched = run(
        LocalDataOperation::SourceAttestation,
        &source_args(
            json!({
                "case_id": "case-a",
                "attested_total": 1,
                "collection_truncated": false,
                "source_id": "local-collection",
                "source_locator": "task://case-a/collection",
                "source_digest": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            }),
            json!(["local-collection"]),
        ),
    );
    assert_eq!(mismatched["digest_state"], "MISMATCH", "{mismatched}");
    assert_eq!(mismatched["valid"], false);
}

#[test]
fn source_attestation_separates_collection_digest_and_authenticity() {
    let truncated = run(
        LocalDataOperation::SourceAttestation,
        &source_args(
            json!({
                "case_id": "case-a",
                "attested_total": 6,
                "collection_truncated": true,
                "source_id": "local-collection",
                "source_locator": "task://case-a/collection"
            }),
            json!(["local-collection"]),
        ),
    );
    assert_eq!(truncated["collection_state"], "TRUNCATED", "{truncated}");
    assert_eq!(truncated["digest_state"], "MISSING", "{truncated}");
    assert_eq!(truncated["valid"], Value::Null);

    let unknown_source = run(
        LocalDataOperation::SourceAttestation,
        &source_args(
            json!({
                "case_id": "case-a",
                "attested_total": 1,
                "collection_truncated": false,
                "source_id": "external-drop",
                "source_locator": "task://case-a/collection"
            }),
            json!(["local-collection"]),
        ),
    );
    assert_eq!(
        unknown_source["source_authenticity"], "UNKNOWN",
        "{unknown_source}"
    );
    assert_eq!(unknown_source["valid"], Value::Null);
}

#[test]
fn review_compares_full_normalized_records_not_only_ids() {
    let left = json!({
        "items": [
            {"evidence_id": "L03", "ts_utc": "2026-12-01T09:01:00Z", "ts_valid": true},
            {"evidence_id": "L08", "ts_utc": "2026-12-01T09:04:00Z", "ts_valid": true}
        ]
    });
    let same_ids_different_content = json!({
        "timeline_items": [
            {"evidence_id": "L03", "ts_utc": "2026-12-01T09:01:00Z", "ts_valid": true},
            {"evidence_id": "L08", "ts_utc": "2026-12-01T09:05:00Z", "ts_valid": true}
        ]
    });
    let verdict = run(
        LocalDataOperation::ForensicReview,
        &args(&[
            ("review_id", json!("review-timeline")),
            ("left", left),
            ("left_pointer", json!("/items")),
            ("reference", same_ids_different_content),
            ("reference_pointer", json!("/timeline_items")),
        ]),
    );
    assert_eq!(verdict["status"], "FAIL", "{verdict}");
    assert_eq!(verdict["valid"], false);
    assert_eq!(verdict["equal"], false);

    let missing = run(
        LocalDataOperation::ForensicReview,
        &args(&[
            ("review_id", json!("review-invalid")),
            ("left", json!({"invalid_ts": []})),
            ("left_pointer", json!("/invalid_ts")),
            ("reference", json!({})),
            ("reference_pointer", json!("/invalid_items")),
        ]),
    );
    assert_eq!(missing["status"], "MISSING", "{missing}");
    assert_eq!(missing["valid"], Value::Null);
}

#[test]
fn envelope_consumes_source_quality_and_never_upgrades_missing_digest() {
    let base_source = json!({
        "case_id": "case-a",
        "attested_total": 1,
        "collection_truncated": false,
        "source_id": "local-collection",
        "source_locator": "task://case-a/collection"
    });
    let missing = run(
        LocalDataOperation::SourceAttestation,
        &source_args(base_source.clone(), json!(["local-collection"])),
    );
    let envelope_args = |attestation: &Value| {
        args(&[
            ("case_id", json!("case-a")),
            ("evidence_id", json!("dfir-exact")),
            ("source_id", json!("local-event-filter")),
            ("source_locator", json!("task://dfir/exact")),
            ("stage", json!("exact")),
            ("document", json!({"items": [{"evidence_id": "L03"}], "count": 1})),
            ("records_path", json!("/items")),
            ("expected_total_pointer", json!("/totals/exact")),
            ("reference", json!({"totals": {"exact": 1}})),
            ("attestation", attestation.clone()),
            ("validation", attestation.clone()),
        ])
    };
    let unknown = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(&missing),
    );
    assert_eq!(unknown["completeness"], "UNKNOWN", "{unknown}");

    let computed = missing["computed_digest"].as_str().unwrap().to_owned();
    let mut verified_source = base_source;
    verified_source["source_digest"] = json!(computed);
    let verified = run(
        LocalDataOperation::SourceAttestation,
        &source_args(verified_source, json!(["local-collection"])),
    );
    let complete = run(
        LocalDataOperation::EvidenceEnvelope,
        &envelope_args(&verified),
    );
    assert_eq!(complete["completeness"], "COMPLETE", "{complete}");
    assert_eq!(complete["total_count_if_known"], 1);
    assert_eq!(complete["source_quality"]["digest_state"], "VERIFIED");
}

#[test]
fn case_expectations_keeps_missing_sections_explicit() {
    let projected = run(
        LocalDataOperation::CaseExpectations,
        &args(&[(
            "document",
            json!({
                "expected": {"exact_items": [{"evidence_id": "L03"}]},
                "source": {"attested_total": 1}
            }),
        )]),
    );
    assert_eq!(projected["present"]["exact_items"], true);
    assert_eq!(projected["present"]["invalid_items"], false);
    assert_eq!(projected["totals"]["exact"], 1);
    assert_eq!(projected["totals"]["invalid"], Value::Null);
    assert_eq!(projected["missing"], json!(["timeline_items", "invalid_items", "correlation_groups"]));
}

#[test]
fn lenient_gate_keeps_generic_behavior() {
    // The generic lenient contract stays available: no contract required and
    // a complete envelope with an explicitly true validation still accepts.
    let evidence = json!([envelope(
        "E1",
        "case-a",
        "COMPLETE",
        json!({"valid": true}),
        Value::Null,
        vec![]
    )]);
    let verdict = run(
        LocalDataOperation::AcceptanceGate,
        &args(&[("evidence", evidence)]),
    );
    assert_eq!(verdict["verdict"], "ACCEPTED", "{verdict}");
    assert!(verdict.get("mode").is_none());
}

#[test]
fn strict_rejects_mixed_case_lineage() {
    let quality = quality(1, "COMPLETE", "VERIFIED", "KNOWN");
    let reviews = json!([
        review("review-exact", "PASS", json!(true)),
        review("review-timeline", "PASS", json!(true)),
        review("review-invalid", "PASS", json!(true)),
        review("review-corr", "PASS", json!(true)),
    ]);
    let evidence = json!([
        envelope("E1", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E2", "case-b", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E3", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E4", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E5", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
    ]);
    let verdict = strict_gate(
        &evidence,
        &reviews,
        &contract(&["local-collection"], &["task://"]),
    );
    assert_eq!(verdict["verdict"], "REJECTED", "{verdict}");
    assert!(
        verdict["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "mixed_case_lineage")
    );
}

#[test]
fn strict_contract_absent_is_not_a_fault() {
    let (evidence, reviews) = complete_case();
    let verdict = run(
        LocalDataOperation::AcceptanceGate,
        &args(&[
            ("mode", json!("strict")),
            ("evidence", evidence),
            ("reviews", reviews),
        ]),
    );
    assert_eq!(verdict["verdict"], "REVIEW_REQUIRED", "{verdict}");
    assert!(
        verdict["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "strict_contract_missing")
    );
}

#[test]
fn strict_gate_result_has_no_string_derived_decision() {
    // A reason-like diagnostic string on the envelope must not create a
    // REJECTED/INCOMPLETE state; only the structured fields decide.
    let quality = quality(1, "COMPLETE", "VERIFIED", "KNOWN");
    let mut value = envelope(
        "E1",
        "case-a",
        "COMPLETE",
        json!({"valid": true}),
        quality.clone(),
        vec![],
    );
    value["diagnostics"] = json!(["INVALID", "missing", "UNKNOWN"]);
    let reviews = json!([
        review("review-exact", "PASS", json!(true)),
        review("review-timeline", "PASS", json!(true)),
        review("review-invalid", "PASS", json!(true)),
        review("review-corr", "PASS", json!(true)),
    ]);
    let evidence = json!([
        value,
        envelope("E2", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E3", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E4", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
        envelope("E5", "case-a", "COMPLETE", json!({"valid": true}), quality.clone(), vec![]),
    ]);
    let verdict = strict_gate(
        &evidence,
        &reviews,
        &contract(&["local-collection"], &["task://"]),
    );
    assert_eq!(verdict["verdict"], "ACCEPTED", "{verdict}");
}
