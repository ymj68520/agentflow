//! Two observation rounds of one bounded while. The first tool observation
//! updates the carry while the next guard stays true. The second observation
//! writes the stop token, so the following guard is false and no further call
//! runs. New target. Does not re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::CompileWorld;
use serde_json::json;

#[test]
fn while_two_observations_keep_then_clear_the_guard() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-rounds",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": "ctx", "kind": "context", "component": "round-ctx", "behavior": "join", "prefix": "ctx", "version": "1.0.0"},
            {"id": "model", "kind": "model", "component": "round-model", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "parser", "kind": "parser", "component": "round-parser", "behavior": "react_parser", "version": "1.0.0"},
            {"id": "tool", "kind": "tool", "component": "round-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "1.0.0"},
            {"id": "halt", "kind": "tool", "component": "round-halt", "behavior": "prompt", "prefix": "stop", "version": "1.0.0"},
            {"id": "unknown", "kind": "tool", "component": "round-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/BadAction", "version": "1.0.0"},
            {"id": "action", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "tool"},
                {"ordinal": 2, "child": "halt"},
                {"ordinal": 3, "child": "unknown"}
            ]},
            {"id": "round", "kind": "sequence", "children": ["ctx", "model", "parser", "action"]},
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "round",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go",
                "stop_token": "stop"
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "ctx", "to_port": "in"},
            {"from": "loop", "from_port": "local", "to": "model", "to_port": "in"},
            {"from": "ctx", "from_port": "out", "to": "model", "to_port": "context"},
            {"from": "model", "from_port": "out", "to": "parser", "to_port": "in"},
            {"from": "parser", "from_port": "code", "to": "action", "to_port": "selector"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "halt", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "unknown", "to_port": "in"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 12, "invocations": 16}
    });
    let assembled = af_composition::user_harness::assemble_user_harness(&document.to_string())
        .expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        workflow.contains("while"),
        "the rounds must stay on IterateBody::While"
    );
    assert!(
        !workflow.contains("bounded_unrolling"),
        "compile-time unrolling is not these rounds"
    );
    let parsed = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let mut repo = af_composition::RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&parsed, &BTreeMap::new(), Some("while-rounds"))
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
                call.role,
                call.inputs.get("in").map(String::as_str).unwrap_or(""),
                call.inputs.get("context").map(String::as_str).unwrap_or(""),
                call.handler_output.as_deref().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        calls,
        vec![
            ("round-ctx", "tool", "go", "", "ctx:|go"),
            (
                "round-model",
                "agent",
                "go",
                "ctx:|go",
                "action=tool&tool=search&args=go",
            ),
            (
                "round-parser",
                "tool",
                "action=tool&tool=search&args=go",
                "",
                "1",
            ),
            (
                "round-tool",
                "tool",
                "action=tool&tool=search&args=go",
                "",
                "obs=search:go",
            ),
            (
                "round-ctx",
                "tool",
                "obs=search:go",
                "",
                "ctx:|obs=search:go",
            ),
            (
                "round-model",
                "agent",
                "obs=search:go",
                "ctx:|obs=search:go",
                "action=final&answer=search:go",
            ),
            (
                "round-parser",
                "tool",
                "action=final&answer=search:go",
                "",
                "2",
            ),
            (
                "round-halt",
                "tool",
                "action=final&answer=search:go",
                "",
                "stop",
            ),
        ],
        "first observation must update carry and leave the next guard true; second observation must stop with zero extra calls: {calls:?}"
    );
    assert!(
        report
            .invocations
            .iter()
            .all(|call| call.component != "round-unknown"),
        "the unselected branch must not run"
    );
    let turn = repo.iterate_turn(&handle.run_id).expect("cursor");
    let frame = turn
        .instances
        .iter()
        .find(|row| row.opcode == "iterate")
        .expect("while frame");
    assert_eq!(
        frame.guard_history,
        vec![
            "0:true".to_owned(),
            "1:true".to_owned(),
            "2:false".to_owned()
        ]
    );
    let carry_slot = frame
        .carry
        .iter()
        .find(|slot| slot.starts_with("1="))
        .map(String::as_str)
        .unwrap_or("");
    assert!(
        carry_slot.contains("stop"),
        "the second observation must be the guard carry slot: {:?}",
        frame.carry
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    let record = json!({
        "source": "committed-store",
        "lowering": "IterateBody::While",
        "guard": "carry != stop",
        "terminal": report.workflow_outcome,
        "guards": frame.guard_history,
        "carry": frame.carry,
        "calls": calls,
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("while-rounds.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("WHILE_ROUNDS {record}");
}
