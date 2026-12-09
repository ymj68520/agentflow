//! DFIR-01A §六 forensic correlation acceptance: explicit per-item assertions
//! for the six required checks (goal §六):
//!   1. actual event_id set (not just counts)
//!   2. host/user identity
//!   3. applicable source_ip
//!   4. time window membership around the logon-success anchor
//!   5. unrelated record exclusion (wrong identity / outside window)
//!   6. missing identity and invalid timestamp handling
//!
//! The correlate component only links records sharing an explicit identity
//! (host/user) inside a bounded UTC window around a 4624 anchor, normalizes
//! offsets via the timeline step, and never claims causation. Everything is
//! computed from the input facts; no expected result is pre-assigned.
#![forbid(unsafe_code)]

use af_composition::adapter::{ToolAdapter, ToolRequest, ToolResult};
use af_composition::local_data::{LocalDataOperation, LocalDataToolAdapter};
use serde_json::{Value, json};

trait Compact {
    fn compact(&self) -> String;
}

impl Compact for Value {
    fn compact(&self) -> String {
        serde_json::to_string(self).expect("compact json")
    }
}

fn enc(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace(';', "%3B")
        .replace('&', "%26")
        .replace('|', "%7C")
}

fn run(operation: LocalDataOperation, args: &str) -> Result<Value, String> {
    let adapter = LocalDataToolAdapter::new("dfir01a-corr", "1.0.0", operation).expect("adapter");
    let reply = adapter.invoke(&ToolRequest {
        invocation_id: "corr#1".to_owned(),
        component: "corr".to_owned(),
        tool: "dfir01a-corr".to_owned(),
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

/// A crafted dataset that contains:
/// - an alice/ws01 cluster (4625 failures, a 4624 anchor, a 4688 process, a 5156 network)
///   all inside a 600-second window, with a source_ip;
/// - a carol/ws03 event with a different identity (must be excluded);
/// - an alice event far outside the window (must be excluded);
/// - an event with an unparseable timestamp (invalid_ts, must be skipped);
/// - an event missing the user identity field (must be rejected).
fn dataset() -> Value {
    json!([
        // alice/ws01 cluster around anchor 09:05:00Z (epoch 1796115900).
        {"event_id": 4625, "evidence_id": "E1", "host": "ws01", "user": "alice",
         "src": "192.0.2.10", "status": "FAIL", "ts": "2026-12-01T09:01:00Z"},
        {"event_id": 4625, "evidence_id": "E2", "host": "ws01", "user": "alice",
         "src": "192.0.2.10", "status": "FAIL", "ts": "2026-12-01T04:04:00-05:00"},
        {"event_id": 4624, "evidence_id": "ANCHOR", "host": "ws01", "user": "alice",
         "src": "192.0.2.10", "status": "SUCCESS", "ts": "2026-12-01T09:05:00Z"},
        {"event_id": 4688, "evidence_id": "PROC", "host": "ws01", "user": "alice",
         "image": "C:\\Windows\\System32\\cmd.exe", "ts": "2026-12-01T09:06:00Z"},
        {"event_id": 5156, "evidence_id": "NET", "host": "ws01", "user": "alice",
         "src": "192.0.2.10", "dst": "203.0.113.50", "dport": 443,
         "ts": "2026-12-01T17:07:00+08:00"},
        // Different identity: must never join the alice group.
        {"event_id": 4624, "evidence_id": "CAROL", "host": "ws03", "user": "carol",
         "src": "198.51.100.7", "status": "SUCCESS", "ts": "2026-12-01T09:05:30Z"},
        // Same identity but hours outside the window: excluded by the window bound.
        {"event_id": 4625, "evidence_id": "FAR", "host": "ws01", "user": "alice",
         "src": "192.0.2.10", "status": "FAIL", "ts": "2026-12-01T20:00:00Z"},
        // Invalid timestamp: normalized as ts_valid=false and skipped by correlate.
        {"event_id": 4625, "evidence_id": "BADTS", "host": "ws01", "user": "alice",
         "src": "192.0.2.10", "status": "FAIL", "ts": "not-a-timestamp"},
    ])
}

#[test]
fn six_item_correlation_acceptance() {
    // Timeline normalizes offsets and flags the invalid timestamp. An
    // unparseable timestamp is moved into `invalid_ts` (not the valid items).
    let timeline = run(
        LocalDataOperation::Timeline,
        &format!("document=json:{}", enc(&dataset().compact())),
    )
    .expect("timeline");
    assert!(
        timeline["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["ts_valid"] == true),
        "valid items never carry an invalid timestamp"
    );
    let invalid = timeline["invalid_ts"].as_array().expect("invalid_ts array");
    let bad = invalid
        .iter()
        .find(|item| item["evidence_id"] == "BADTS")
        .expect("bad-ts record moved to invalid_ts");
    assert_eq!(bad["ts_valid"], false, "invalid timestamp is flagged");
    assert!(bad["ts_parse_error"].is_string(), "a parse error is recorded");
    assert_eq!(timeline["invalid_count"], json!(1));

    // Correlate over the normalized records with an explicit 600s window.
    let result = run(
        LocalDataOperation::Correlate,
        &format!(
            "document=json:{};window_seconds=600",
            enc(&timeline.compact())
        ),
    )
    .expect("correlation");
    let groups = result["groups"].as_array().expect("groups");
    // Only the alice/ws01 4624 anchor creates a group; carol's anchor forms its
    // own single-identity group and never merges with alice.
    let alice = groups
        .iter()
        .find(|g| g["identity"]["user"] == "alice")
        .expect("alice group");
    let linked: Vec<&str> = alice["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["evidence_id"].as_str().unwrap())
        .collect();

    // (1) Actual event_id set — structural, not a count.
    let event_ids: Vec<i64> = {
        let mut ids: Vec<i64> = alice["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["event_id"].as_i64().unwrap())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    for expected in [4625i64, 4624, 4688, 5156] {
        assert!(event_ids.contains(&expected), "event_id {expected} must be linked: {event_ids:?}");
    }
    for expected_id in ["E1", "E2", "ANCHOR", "PROC", "NET"] {
        assert!(linked.contains(&expected_id), "{expected_id} must be in the group: {linked:?}");
    }

    // (2) host/user identity is explicit and preserved on every linked event.
    assert_eq!(alice["identity"]["host"], "ws01");
    assert_eq!(alice["identity"]["user"], "alice");
    for event in alice["events"].as_array().unwrap() {
        assert_eq!(event["host"], "ws01", "identity host must match");
        assert_eq!(event["user"], "alice", "identity user must match");
    }

    // (3) Applicable source_ip is carried where the source record has one.
    let network = alice["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["evidence_id"] == "NET")
        .expect("network event");
    assert_eq!(network["src"], "192.0.2.10");
    assert_eq!(network["dst"], "203.0.113.50");
    // A process event legitimately has no source_ip; the component does not
    // fabricate one.
    let process = alice["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["evidence_id"] == "PROC")
        .expect("process event");
    assert!(process.get("src").is_none(), "no fabricated source_ip for a process event");

    // (4) Time window: every linked event is within 600s of the anchor epoch.
    let anchor_epoch = alice["anchor_ts_utc"]
        .as_str()
        .and_then(|_| {
            alice["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["evidence_id"] == "ANCHOR")
        })
        .and_then(|e| e["ts_epoch_seconds"].as_i64())
        .expect("anchor epoch");
    for event in alice["events"].as_array().unwrap() {
        let epoch = event["ts_epoch_seconds"].as_i64().expect("epoch seconds");
        assert!(
            (epoch - anchor_epoch).abs() <= 600,
            "{} outside the 600s window (delta {})",
            event["evidence_id"],
            epoch - anchor_epoch
        );
    }
    assert_eq!(alice["window_seconds"], 600);

    // (5) Unrelated records are excluded: wrong identity and out-of-window.
    assert!(!linked.contains(&"CAROL"), "different-identity record must be excluded");
    assert!(!linked.contains(&"FAR"), "out-of-window record must be excluded");
    let carol_group = groups.iter().find(|g| g["identity"]["user"] == "carol");
    assert!(carol_group.is_some(), "carol forms her own identity group, never merged");
    assert!(
        carol_group
            .unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["user"] == "carol"),
        "carol group contains only carol events"
    );

    // (6a) Invalid timestamp record is never correlated.
    assert!(!linked.contains(&"BADTS"), "invalid-timestamp record must be skipped");
    // (6b) A record missing an identity field is rejected rather than silently
    // grouped: feed one through correlate and require an explicit error.
    let missing_identity = json!([
        {"event_id": 4624, "evidence_id": "NOUSER", "host": "ws09",
         "ts": "2026-12-01T09:05:00Z", "ts_epoch_seconds": 1796115900, "ts_valid": true}
    ]);
    let err = run(
        LocalDataOperation::Correlate,
        &format!(
            "document=json:{};window_seconds=600",
            enc(&missing_identity.compact())
        ),
    );
    assert!(err.is_err(), "a record missing the user identity must be rejected");
    // The rejection is an explicit BadParameters fault (the identity_key lookup
    // fails), never a silent grouping into an unrelated cluster.
    assert_eq!(err.unwrap_err(), "BadParameters");

    // The component never claims causation.
    assert_eq!(alice["note"], "candidate_correlation_not_causation");
    assert!(result["uncorrelated_count"].as_u64().unwrap() >= 1, "uncorrelated records are counted");
}
