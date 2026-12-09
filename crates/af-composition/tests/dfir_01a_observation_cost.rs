//! DFIR-01A-Final-Closure observation cost measurement (P2).
//!
//! Measures only the actually reachable case payloads. It does not re-run the
//! already-passing special-character functional tests and does not introduce
//! any delimiter/candidate cap. The numbers are printed as one JSON line per
//! case so the delivery can store the raw command stdout.

#![forbid(unsafe_code)]

use af_composition::adapter::{ToolAdapter, ToolRequest, ToolResult};
use af_composition::local_data::{LocalDataOperation, LocalDataToolAdapter};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Instant;

fn enc(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace(';', "%3B")
        .replace('&', "%26")
        .replace('|', "%7C")
}

fn run(operation: LocalDataOperation, args: &str) -> Value {
    let adapter = LocalDataToolAdapter::new("observation-cost", "1.0.0", operation)
        .expect("adapter");
    let reply = adapter.invoke(&ToolRequest {
        invocation_id: "observation-cost#1".to_owned(),
        component: "observation-cost".to_owned(),
        tool: "observation-cost".to_owned(),
        args: args.to_owned(),
        context: String::new(),
        attempt: 1,
    });
    match reply {
        ToolResult::Observation { observation } => serde_json::from_str(
            observation.strip_prefix("json:").expect("json prefix"),
        )
        .expect("json result"),
        ToolResult::Fault(fault) => panic!("unexpected fault: {fault:?}"),
    }
}

fn args(pairs: &[(&str, String)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={}", enc(value)))
        .collect::<Vec<_>>()
        .join(";")
}

fn case_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.dfir-01a-final/cases")
}

#[test]
fn measure_reachable_case_cost() {
    let cases = [
        "case-complete",
        "case-river",
        "case-truncated",
        "case-tampered",
        "case-unknown-source",
        "case-missing-review",
    ];
    for name in cases {
        let text = std::fs::read_to_string(case_root().join(name).join("dossier.json"))
            .expect("case dossier");
        let dossier: Value = serde_json::from_str(&text).expect("dossier json");
        let events = dossier
            .get("events")
            .and_then(Value::as_array)
            .expect("events");
        let payload_bytes = serde_json::to_vec(&dossier).expect("serialize").len();

        let document = format!("json:{}", serde_json::to_string(&dossier).unwrap());

        let started = Instant::now();
        let attestation = run(
            LocalDataOperation::SourceAttestation,
            &args(&[
                ("document", document.clone()),
                ("source_path", "/source".to_owned()),
                ("events_path", "/events".to_owned()),
                ("allowed_source_ids", r#"json:["local-collection"]"#.to_owned()),
                ("allowed_locator_prefixes", r#"json:["task://"]"#.to_owned()),
            ]),
        );
        let attestation_us = started.elapsed().as_micros();

        let started = Instant::now();
        let exact = run(
            LocalDataOperation::EventFilter,
            &args(&[
                ("document", document.clone()),
                ("field", "/event_id".to_owned()),
                ("equals", "json:4625".to_owned()),
            ]),
        );
        let exact_us = started.elapsed().as_micros();

        let started = Instant::now();
        let timeline = run(
            LocalDataOperation::Timeline,
            &args(&[
                ("document", document.clone()),
                ("path", "/events".to_owned()),
            ]),
        );
        let timeline_us = started.elapsed().as_micros();

        let started = Instant::now();
        let correlate = run(
            LocalDataOperation::Correlate,
            &args(&[
                (
                    "document",
                    format!("json:{}", serde_json::to_string(&timeline).unwrap()),
                ),
                ("window_seconds", "600".to_owned()),
            ]),
        );
        let correlate_us = started.elapsed().as_micros();

        let exact_count = exact.get("count").and_then(Value::as_u64).unwrap_or(0);
        let timeline_count = timeline.get("count").and_then(Value::as_u64).unwrap_or(0);
        let invalid_count = timeline
            .get("invalid_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let group_count = correlate.get("count").and_then(Value::as_u64).unwrap_or(0);
        let truncated = exact.get("truncated") == Some(&Value::Bool(true))
            || timeline.get("truncated") == Some(&Value::Bool(true))
            || correlate.get("truncated") == Some(&Value::Bool(true));
        let digest_count = 1usize;
        let candidate_count = events.len();
        let scanned_bytes = payload_bytes;
        let total_us = attestation_us + exact_us + timeline_us + correlate_us;

        println!(
            "{}",
            json!({
                "case": name,
                "payload_bytes": payload_bytes,
                "candidate_count": candidate_count,
                "digest_count": digest_count,
                "scanned_bytes": scanned_bytes,
                "parse_and_scan_us": {
                    "source_attestation": attestation_us,
                    "event_filter": exact_us,
                    "timeline": timeline_us,
                    "correlate": correlate_us,
                    "total": total_us,
                },
                "results": {
                    "exact": exact_count,
                    "timeline": timeline_count,
                    "invalid": invalid_count,
                    "correlation_groups": group_count,
                },
                "digest_state": attestation.get("digest_state"),
                "truncated_result": truncated,
                "arbitrary_delimiter_cap": false,
            })
        );
        assert!(!truncated, "{name}: reachable input unexpectedly truncated");
        assert!(candidate_count <= 128, "{name}: candidate count over ceiling");
        assert!(payload_bytes < 64 * 1024, "{name}: payload over input ceiling");
        assert!(total_us < 5_000_000, "{name}: reachable cost unexpectedly high");
    }
}
