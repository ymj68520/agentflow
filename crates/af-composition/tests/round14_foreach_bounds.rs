//! Empty and single-item foreach. Empty is refused before a run. One item is
//! one occurrence and one call. New target. Does not re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::user_harness::assemble_user_harness;
use af_composition::{CompileWorld, RunRepository, WorkflowDocument};
use serde_json::json;

fn foreach_document(id: &str, items: &[&str]) -> serde_json::Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            {
                "id": "tool",
                "kind": "tool",
                "component": "bound-tool",
                "behavior": "echo",
                "version": "1.0.0"
            },
            {"id": "scan", "kind": "foreach", "items": items, "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    })
}

#[test]
fn empty_foreach_is_refused_and_one_item_calls_once() {
    let empty = assemble_user_harness(&foreach_document("empty-bound", &[]).to_string())
        .expect_err("an empty constant foreach is not a legal loop");
    assert_eq!(
        empty.code(),
        "empty_loop",
        "an empty constant foreach must fail closed before a run: {}",
        empty.message()
    );
    let assembled = assemble_user_harness(&foreach_document("one-bound", &["solo"]).to_string())
        .expect("assemble");
    assert!(
        assembled
            .assembly
            .to_workflow_json()
            .contains("\"kind\":\"loop\""),
        "one item stays on the existing foreach loop, not a new opcode"
    );
    let parsed = WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse");
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&parsed, &BTreeMap::new(), Some("one-bound"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("succeeded"),
        "{:?}",
        report.invocations
    );
    let calls: Vec<_> = report
        .invocations
        .iter()
        .map(|call| {
            (
                call.component.as_str(),
                call.occurrence.as_str(),
                call.inputs.get("in").map(String::as_str).unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        calls,
        vec![(
            "bound-tool",
            calls.first().map(|call| call.1).unwrap_or(""),
            "solo"
        )],
        "one item is one call, then stop: {calls:?}"
    );
    assert_eq!(calls.len(), 1, "a single item must not start a second call");
    assert!(
        calls[0].1.contains("iter.0"),
        "the single item needs its own occurrence: {calls:?}"
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    let record = json!({
        "source": "committed-store",
        "empty": {"code": empty.code(), "message": empty.message()},
        "calls": calls,
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("foreach-bounds.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("FOREACH_BOUNDS {record}");
}
