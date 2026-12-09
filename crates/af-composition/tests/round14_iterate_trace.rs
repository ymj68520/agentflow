//! Round 14 iterate turn trace and lifecycle cases.
//! New target: may be run as a whole. It does not sweep the workspace.

use af_composition::user_harness::assemble_user_harness;
use af_composition::{CompileWorld, IterateTurnTrace, RunRepository, WorkflowDocument};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn workflow(document: Value) -> String {
    assemble_user_harness(&document.to_string())
        .expect("assemble")
        .assembly
        .to_workflow_json()
}

fn tool(id: &str, behavior: &str) -> Value {
    json!({
        "id": id,
        "kind": "tool",
        "component": format!("{id}-comp"),
        "behavior": behavior,
        "version": "1.0.0"
    })
}

fn changed(before: &IterateTurnTrace, after: &IterateTurnTrace) -> bool {
    before != after
}

fn drive_traced(document: Value, run_id: &str) -> (RunRepository, String, Vec<IterateTurnTrace>) {
    let parsed = WorkflowDocument::parse(&workflow(document)).expect("parse");
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .prepare_run(&parsed, &BTreeMap::new(), Some(run_id))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    let mut traces = vec![repo.iterate_turn(&handle.run_id).expect("trace")];
    for _ in 0..48 {
        let before = traces.last().expect("trace").clone();
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        let after = repo.iterate_turn(&handle.run_id).expect("trace");
        let moved = changed(&before, &after);
        traces.push(after);
        if view.terminal.is_some() || !moved || view.turns_driven == 0 {
            break;
        }
    }
    (repo, handle.run_id, traces)
}

fn write_trace(name: &str, traces: &[IterateTurnTrace]) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join(name);
    let body = traces
        .iter()
        .enumerate()
        .map(|(index, trace)| {
            format!(
                "TURN {index} outcome={:?} commands={:?} facts={:?} instances={}",
                trace.workflow_outcome,
                trace.commands,
                trace.consumed_facts,
                trace
                    .instances
                    .iter()
                    .map(|row| format!(
                        "{{occ={} parent={:?} op={} life={} outcome={:?} cancel={} active={:?} next={:?} retired={:?} snapshot={:?} carry={:?} guard={:?} failure={:?}}}",
                        row.occurrence,
                        row.parent,
                        row.opcode,
                        row.lifecycle,
                        row.outcome,
                        row.cancel_requested,
                        row.active,
                        row.next_index,
                        row.retired,
                        row.source_snapshot,
                        row.carry,
                        row.guard_history,
                        row.failure_latched
                    ))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&path, &body).expect("write trace");
    println!("{body}");
}

fn assert_replay(repo: &RunRepository, run_id: &str) {
    let report = repo.report(run_id).expect("report");
    assert!(
        report.recovery_matches,
        "full replay diverged: {:?}",
        report.recovery_error
    );
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    assert!(
        report.tail_replay_verified,
        "checkpoint tail diverged: {:?}",
        report.tail_replay_error
    );
    assert!(report.tail_checkpoints_checked > 0);
    assert_eq!(
        report.tail_checkpoints_checked,
        report.tail_checkpoints_matched
    );
    assert!(report.tail_idempotent);
}

#[test]
fn nested_iterate_turn_trace_reaches_terminal_without_silent_stall() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "trace-nested",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            tool("tool", "echo"),
            {"id": "inner", "kind": "foreach", "items": ["1"], "body": "tool"},
            {"id": "outer", "kind": "foreach", "items": ["a", "b"], "body": "inner"}
        ],
        "edges": [
            {"from": "inner", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let (repo, run_id, traces) = drive_traced(document, "trace-nested");
    write_trace("nested-iterate-turns.txt", &traces);
    let last = traces.last().expect("trace");
    assert_eq!(last.workflow_outcome.as_deref(), Some("succeeded"));
    let retired: Vec<_> = last
        .instances
        .iter()
        .filter(|row| row.opcode == "iterate")
        .flat_map(|row| row.retired.iter().copied())
        .collect();
    assert!(
        !retired.is_empty(),
        "finished iterations must be retired once"
    );
    let report = repo.report(&run_id).expect("report");
    let calls: Vec<_> = report
        .invocations
        .iter()
        .filter_map(|call| call.inputs.get("in").cloned())
        .collect();
    assert_eq!(calls, vec!["1", "1"]);
    assert_replay(&repo, &run_id);
}

#[test]
fn three_level_foreach_keeps_each_item_on_its_own_occurrence() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "three-level",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            tool("tool", "echo"),
            {"id": "inner", "kind": "foreach", "items": ["x"], "body": "tool"},
            {"id": "mid", "kind": "foreach", "items": ["1", "2"], "body": "inner"},
            {"id": "outer", "kind": "foreach", "items": ["a"], "body": "mid"}
        ],
        "edges": [
            {"from": "inner", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let (repo, run_id, traces) = drive_traced(document, "three-level");
    write_trace("three-level-turns.txt", &traces);
    assert_eq!(
        traces
            .last()
            .and_then(|trace| trace.workflow_outcome.as_deref()),
        Some("succeeded")
    );
    let calls: Vec<_> = repo
        .report(&run_id)
        .expect("report")
        .invocations
        .iter()
        .filter_map(|call| call.inputs.get("in").cloned())
        .collect();
    assert_eq!(
        calls,
        vec!["x", "x"],
        "outer and mid items must not replace the inner item"
    );
    assert_replay(&repo, &run_id);
}

#[test]
fn foreach_failure_stops_later_items_and_replays() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "fail-scan",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            tool("tool", "fail"),
            {"id": "scan", "kind": "foreach", "items": ["a", "b", "c"], "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let (repo, run_id, traces) = drive_traced(document, "fail-scan");
    write_trace("fail-scan-turns.txt", &traces);
    assert_eq!(
        traces
            .last()
            .and_then(|trace| trace.workflow_outcome.as_deref()),
        Some("failed")
    );
    let calls = repo.report(&run_id).expect("report").invocations.len();
    assert_eq!(calls, 1, "fail-fast must not start the later items");
    assert_replay(&repo, &run_id);
}

#[test]
fn foreach_cancel_after_one_item_skips_the_rest_and_replays() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "cancel-scan",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            tool("tool", "echo"),
            {"id": "scan", "kind": "foreach", "items": ["a", "b", "c", "d"], "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let parsed = WorkflowDocument::parse(&workflow(document)).expect("parse");
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .prepare_run(&parsed, &BTreeMap::new(), Some("cancel-scan"))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    let mut traces = vec![repo.iterate_turn(&handle.run_id).expect("trace")];
    for _ in 0..48 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        let trace = repo.iterate_turn(&handle.run_id).expect("trace");
        let one_item_done = trace.instances.iter().any(|row| {
            row.opcode == "invoke"
                && row.lifecycle == "terminal"
                && row.outcome == Some("succeeded")
        });
        traces.push(trace);
        if one_item_done || view.terminal.is_some() {
            break;
        }
    }
    let view = repo.cancel_run(&handle.run_id).expect("cancel");
    traces.push(repo.iterate_turn(&handle.run_id).expect("trace"));
    write_trace("cancel-scan-turns.txt", &traces);
    assert_eq!(view.terminal.as_deref(), Some("cancelled"));
    let calls: Vec<_> = repo
        .report(&handle.run_id)
        .expect("report")
        .invocations
        .iter()
        .filter_map(|call| call.inputs.get("in").cloned())
        .collect();
    assert_eq!(
        calls,
        vec!["a"],
        "unstarted items must not run after cancel: {calls:?}"
    );
    assert_replay(&repo, &handle.run_id);
}

#[test]
fn foreach_budget_refusal_is_recorded_and_replays() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "budget-scan",
        "version": "1.0.0",
        "root": "scan",
        "budgets": {"tool_calls": 1},
        "nodes": [
            tool("tool", "echo"),
            {"id": "scan", "kind": "foreach", "items": ["a", "b", "c"], "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let (repo, run_id, traces) = drive_traced(document, "budget-scan");
    write_trace("budget-scan-turns.txt", &traces);
    let report = repo.report(&run_id).expect("report");
    assert!(
        report
            .budget_refusals
            .iter()
            .any(|row| row.budget == "tool_calls"),
        "later items must be refused, got {:?}",
        report.budget_refusals
    );
    assert!(report.invocations.len() <= 1);
    assert_replay(&repo, &run_id);
}
