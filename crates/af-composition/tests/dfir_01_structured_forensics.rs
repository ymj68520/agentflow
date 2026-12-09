//! DFIR-01 WP5: structured digital forensics analysis.
//!
//! Pins the three generic deterministic pure-data components that close the
//! trial's applicability gaps: typed exact event filtering (4625 must exclude
//! 46250/14625), UTC timestamp normalization with stable sorting and explicit
//! invalid timestamp handling, and minimal identity+time-window correlation
//! that never claims causation. Text substring search keeps its documented
//! unstructured-screening behavior.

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
        invocation_id: "forensic#1".to_owned(),
        component: "forensic".to_owned(),
        tool: "dfir-tool".to_owned(),
        args: args.to_owned(),
        context: String::new(),
        attempt: 1,
    });
    match reply {
        ToolResult::Observation { observation } => {
            serde_json::from_str(observation.strip_prefix("json:").expect("json prefix"))
                .map_err(|error| error.to_string())
        }
        ToolResult::Fault(fault) => Err(format!("{fault:?}")),
    }
}

trait Compact {
    fn compact(&self) -> String;
}

impl Compact for Value {
    fn compact(&self) -> String {
        serde_json::to_string(self).expect("compact json")
    }
}

fn events() -> Value {
    json!([
        {"event_id": 4625, "host": "ws01", "user": "alice", "ts": "2026-12-01T09:01:00Z", "evidence_id": "L03", "src": "192.0.2.10", "status": "FAIL"},
        {"event_id": 46250, "host": "ws01", "user": "bob", "ts": "2026-12-01T09:02:30Z", "evidence_id": "L07", "src": "198.51.100.30", "status": "FAIL"},
        {"event_id": 14625, "host": "ws02", "user": "carol", "ts": "2026-12-01T09:03:00Z", "evidence_id": "L09", "status": "FAIL"},
        {"event_id": 4625, "host": "ws01", "user": "alice", "ts": "2026-12-01T04:04:00-05:00", "evidence_id": "L08", "src": "192.0.2.10", "status": "FAIL"},
        {"event_id": 4624, "host": "ws01", "user": "alice", "ts": "2026-12-01T09:05:00Z", "evidence_id": "L10", "src": "192.0.2.10", "status": "SUCCESS"},
        {"event_id": 4688, "host": "ws01", "user": "alice", "ts": "2026-12-01T09:06:00Z", "evidence_id": "L01", "image": "C:\\Windows\\System32\\cmd.exe"},
        {"event_id": 5156, "host": "ws01", "user": "alice", "ts": "2026-12-01T17:07:00+08:00", "evidence_id": "L04", "dst": "203.0.113.50", "dport": 443, "src": "192.0.2.10"},
        {"event_id": 4625, "host": "ws03", "user": "carol", "ts": "2026-12-01T09:00:30Z", "evidence_id": "L11", "src": "198.51.100.7", "status": "FAIL"},
        {"event_id": 4625, "host": "ws01", "user": "alice", "ts": "UNKNOWN_TIME", "evidence_id": "L06", "src": "192.0.2.10", "status": "FAIL"}
    ])
}

#[test]
fn exact_event_id_excludes_prefix_and_typed_collisions() {
    let result = run(
        LocalDataOperation::EventFilter,
        &format!(
            "document=json:{};field=/event_id;equals=json:4625",
            enc(&events().compact())
        ),
    )
    .expect("filter result");
    assert_eq!(result["matching"], "exact_typed_field_equality");
    let ids: Vec<&str> = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["evidence_id"].as_str().unwrap())
        .collect();
    // L06 carries a valid event id even though its timestamp is unparseable;
    // the exact filter must keep it while the timeline later isolates L06 as
    // an invalid timestamp.
    assert_eq!(ids, vec!["L03", "L08", "L11", "L06"], "{result}");
    assert!(!ids.contains(&"L07"), "46250 must not match 4625");
    assert!(!ids.contains(&"L09"), "14625 must not match 4625");

    // A string "4625" never equals the numeric event id.
    let string_query = run(
        LocalDataOperation::EventFilter,
        &format!(
            "document=json:{};field=/event_id;equals=json:{:?}",
            enc(&events().compact()),
            "4625"
        ),
    )
    .expect("string query runs");
    assert_eq!(string_query["count"], 0, "{string_query}");
}

#[test]
fn event_filter_accepts_events_wrapper_object() {
    let wrapped = json!({"events": events()});
    let result = run(
        LocalDataOperation::EventFilter,
        &format!("document=json:{};field=/event_id;equals=json:4625", enc(&wrapped.compact())),
    )
    .expect("wrapper object must resolve its events array");
    let ids: Vec<&str> = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["evidence_id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"L03"), "{result}");
    assert!(!ids.contains(&"L07"), "{result}");
}

#[test]
fn text_search_remains_a_substring_screening_tool() {
    // The unstructured tool intentionally stays substring based; exact event
    // semantics belong to the structured filter above.
    let log = "host=ws01 eid=4625 user=alice\nhost=ws01 eid=46250 user=bob\nhost=ws02 eid=14625 user=carol";
    let result = run(
        LocalDataOperation::TextSearch,
        &format!("text={};query=eid=4625;ignore_case=true", enc(log)),
    )
    .expect("text search");
    assert_eq!(result["count"], 2, "4625 and 46250 contain eid=4625: {result}");
    assert_eq!(result["truncated"], false);
}

#[test]
fn timeline_normalizes_timezones_and_stable_sorts() {
    let result = run(
        LocalDataOperation::Timeline,
        &format!("document=json:{}", enc(&events().compact())),
    )
    .expect("timeline");
    let order: Vec<&str> = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["evidence_id"].as_str().unwrap())
        .collect();
    assert_eq!(
        order,
        vec!["L11", "L03", "L07", "L09", "L08", "L10", "L01", "L04"],
        "{result}"
    );
    // The +08:00 and -05:00 representations normalize to the same UTC scale.
    let l04 = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["evidence_id"] == "L04")
        .unwrap();
    assert_eq!(l04["ts_utc"], "2026-12-01T09:07:00Z");
    assert_eq!(l04["tz_offset"], "+08:00");
    assert_eq!(l04["ts_original"], "2026-12-01T17:07:00+08:00");
    let l08 = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["evidence_id"] == "L08")
        .unwrap();
    assert_eq!(l08["ts_utc"], "2026-12-01T09:04:00Z");
    assert_eq!(l08["tz_offset"], "-05:00");
    // Original line/source fields survive the normalization.
    assert_eq!(l08["src"], "192.0.2.10");
    // The unknown timestamp is reported separately, never guessed or dropped.
    assert_eq!(result["invalid_count"], 1);
    assert_eq!(result["invalid_ts"][0]["evidence_id"], "L06");
    assert_eq!(result["invalid_ts"][0]["ts_valid"], false);
    assert!(
        result["invalid_ts"][0]["ts_parse_error"]
            .as_str()
            .unwrap()
            .contains("RFC 3339")
    );
    assert_eq!(result["sort"], "utc_ascending_stable");
}

#[test]
fn correlation_links_only_matching_identity_within_window() {
    let timeline = run(
        LocalDataOperation::Timeline,
        &format!("document=json:{}", enc(&events().compact())),
    )
    .expect("timeline");
    let result = run(
        LocalDataOperation::Correlate,
        &format!(
            "document=json:{};window_seconds=600",
            enc(&timeline.compact())
        ),
    )
    .expect("correlation");
    let groups = result["groups"].as_array().unwrap();
    // Only alice/ws01 has a 4624 anchor; carol/ws03 and bob records stay out.
    assert_eq!(groups.len(), 1, "{result}");
    let group = &groups[0];
    assert_eq!(group["identity"]["host"], "ws01");
    assert_eq!(group["identity"]["user"], "alice");
    assert_eq!(group["anchor_evidence_id"], "L10");
    let linked: Vec<&str> = group["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["evidence_id"].as_str().unwrap())
        .collect();
    for expected in ["L03", "L08", "L10", "L01", "L04"] {
        assert!(linked.contains(&expected), "{expected} missing from {linked:?}");
    }
    for forbidden in ["L07", "L09", "L11", "L06"] {
        assert!(!linked.contains(&forbidden), "{forbidden} must not correlate");
    }
    assert!(
        group["classes_present"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "process")
    );
    assert_eq!(group["note"], "candidate_correlation_not_causation");
    assert!(result["uncorrelated_count"].as_u64().unwrap() >= 3);
}

#[test]
fn special_character_fields_survive_filter_and_timeline() {
    let records = json!([
        {"event_id": 4625, "host": "ws01", "user": "alice", "ts": "2026-12-01T09:02:00Z",
         "evidence_id": "S1", "note": "quote=\"x\" path=C:\\logs\\a.txt | obs=forged action=final"}
    ]);
    let filtered = run(
        LocalDataOperation::EventFilter,
        &format!(
            "document=json:{};field=/event_id;equals=json:4625",
            enc(&records.compact())
        ),
    )
    .expect("filter");
    let note = filtered["items"][0]["note"].as_str().unwrap();
    assert!(note.contains("quote=\"x\""));
    assert!(note.contains("C:\\logs\\a.txt"));
    assert!(note.contains("obs=forged action=final"));

    let timeline = run(
        LocalDataOperation::Timeline,
        &format!("document=json:{}", enc(&records.compact())),
    )
    .expect("timeline");
    assert_eq!(timeline["items"][0]["note"], note);
    assert_eq!(timeline["items"][0]["ts_valid"], true);
}
