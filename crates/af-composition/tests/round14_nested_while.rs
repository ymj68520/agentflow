//! Two native while loops. The inner guard reads the outer bound carry.
//! New target. Does not re-run earlier Round 14 tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::CompileWorld;
use serde_json::json;

#[test]
fn inner_while_guard_reads_the_outer_bound_carry() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "nested-while",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "nest-tool", "behavior": "prefix", "prefix": "seen", "version": "1.0.0"},
            {"id": "tail", "kind": "tool", "component": "nest-tail", "behavior": "echo", "version": "1.0.0"},
            {"id": "steps", "kind": "sequence", "children": ["inner", "tail"]},
            {
                "id": "inner",
                "kind": "bounded_while",
                "body": "tool",
                "max_iterations": 4,
                "initial_carry": "ignored",
                "continue_token": "alpha"
            },
            {
                "id": "outer",
                "kind": "bounded_while",
                "body": "steps",
                "max_iterations": 1,
                "initial_carry": "alpha",
                "continue_token": "alpha"
            }
        ],
        "edges": [
            {"from": "outer", "from_port": "local", "to": "inner", "to_port": "local"},
            {"from": "inner", "from_port": "local", "to": "tool", "to_port": "in"},
            {"from": "outer", "from_port": "local", "to": "tail", "to_port": "in"}
        ]
    });
    let assembled = af_composition::user_harness::assemble_user_harness(&document.to_string())
        .expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        workflow.contains("while"),
        "both loops must lower to IterateBody::While"
    );
    assert!(!workflow.contains("bounded_unrolling"));
    let parsed = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let mut repo = af_composition::RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&parsed, &BTreeMap::new(), Some("nested-while"))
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
                call.inputs.get("in").map(String::as_str).unwrap_or(""),
                call.handler_output.as_deref().unwrap_or(""),
            )
        })
        .collect();
    assert!(
        calls.contains(&("nest-tool", "alpha", "seen:alpha")),
        "inner guard must see the outer carry alpha, not the unused constant ignored: {calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|call| call.0 == "nest-tool").count(),
        1,
        "{calls:?}"
    );
    let turn = repo.iterate_turn(&handle.run_id).expect("cursor");
    let mut frames: Vec<_> = turn
        .instances
        .iter()
        .filter(|row| row.opcode == "iterate")
        .collect();
    frames.sort_by_key(|row| row.occurrence.matches("iter.").count());
    assert_eq!(frames.len(), 2, "{:?}", turn.instances);
    let inner = frames
        .iter()
        .copied()
        .find(|row| row.occurrence.contains("iter."))
        .expect("inner while");
    assert_eq!(
        inner.guard_history,
        vec!["0:true".to_owned(), "1:false".to_owned()],
        "inner guard must proceed on the outer carry, then stop: {inner:?}"
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    let record = json!({
        "source": "committed-store",
        "lowering": "IterateBody::While",
        "calls": calls,
        "frames": frames.iter().map(|row| json!({
            "occurrence": row.occurrence,
            "level": row.occurrence.matches("iter.").count() + 1,
            "guards": row.guard_history,
            "carry": row.carry,
        })).collect::<Vec<_>>(),
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("nested-while.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("NESTED_WHILE {record}");
}
