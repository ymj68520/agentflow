//! Outer foreach handles each item on its own occurrence. The inner while is
//! one Model→Tool round. The tool observation becomes the carry, stops the
//! next guard, and is what the following node reads. New target. Does not
//! re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::CompileWorld;
use serde_json::json;

fn first_item(occurrence: &str) -> &str {
    occurrence
        .split("iter.")
        .nth(1)
        .and_then(|rest| rest.split(['/', ':']).next())
        .unwrap_or("")
}

#[test]
fn foreach_item_runs_one_model_tool_round_then_stops() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "item-reason",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "ctx", "kind": "context", "component": "item-ctx", "behavior": "join", "prefix": "ctx", "version": "1.0.0"},
            {"id": "model", "kind": "model", "component": "item-model", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "parser", "kind": "parser", "component": "item-parser", "behavior": "react_parser", "version": "1.0.0"},
            {"id": "tool", "kind": "tool", "component": "item-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "1.0.0"},
            {"id": "unknown", "kind": "tool", "component": "item-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/BadAction", "version": "1.0.0"},
            {"id": "action", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "tool"},
                {"ordinal": 3, "child": "unknown"}
            ]},
            {"id": "round", "kind": "sequence", "children": ["ctx", "model", "parser", "action"]},
            {
                "id": "inner",
                "kind": "bounded_while",
                "body": "round",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go"
            },
            {"id": "tail", "kind": "tool", "component": "item-tail", "behavior": "echo", "version": "1.0.0"},
            {"id": "step", "kind": "sequence", "children": ["inner", "tail"]},
            {"id": "outer", "kind": "foreach", "items": ["alpha", "beta"], "body": "step"}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "model", "to_port": "in"},
            {"from": "inner", "from_port": "local", "to": "ctx", "to_port": "in"},
            {"from": "ctx", "from_port": "out", "to": "model", "to_port": "context"},
            {"from": "model", "from_port": "out", "to": "parser", "to_port": "in"},
            {"from": "parser", "from_port": "code", "to": "action", "to_port": "selector"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "unknown", "to_port": "in"},
            {"from": "inner", "from_port": "out", "to": "tail", "to_port": "in"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 16, "invocations": 20}
    });
    let assembled = af_composition::user_harness::assemble_user_harness(&document.to_string())
        .expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        workflow.contains("while"),
        "the inner loop must stay on IterateBody::While"
    );
    assert!(
        workflow.contains("\"kind\":\"loop\""),
        "foreach must export as the existing loop kind, not a new opcode"
    );
    assert!(!workflow.contains("bounded_unrolling"));
    let parsed = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let mut repo = af_composition::RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&parsed, &BTreeMap::new(), Some("item-reason"))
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
                call.inputs.get("context").map(String::as_str).unwrap_or(""),
                call.handler_output.as_deref().unwrap_or(""),
            )
        })
        .collect();
    assert!(
        report
            .invocations
            .iter()
            .all(|call| call.component != "item-unknown"),
        "the unselected branch must not run"
    );
    let alpha: Vec<_> = calls
        .iter()
        .filter(|call| first_item(call.1) == "0")
        .cloned()
        .collect();
    let beta: Vec<_> = calls
        .iter()
        .filter(|call| first_item(call.1) == "1")
        .cloned()
        .collect();
    assert_eq!(
        alpha.len() + beta.len(),
        calls.len(),
        "every call must belong to one item occurrence: {calls:?}"
    );
    assert!(
        alpha
            .iter()
            .any(|call| call.0 == "item-model" && call.2 == "alpha"),
        "alpha's model must see only alpha: {alpha:?}"
    );
    assert!(
        alpha
            .iter()
            .any(|call| call.0 == "item-tool" && call.4 == "obs=search:alpha"),
        "alpha's tool observation must be produced on alpha's occurrence: {alpha:?}"
    );
    assert!(
        alpha
            .iter()
            .any(|call| call.0 == "item-tail" && call.2 == "obs=search:alpha"),
        "the observation must update the node after the while: {alpha:?}"
    );
    assert!(
        beta.iter()
            .any(|call| call.0 == "item-model" && call.2 == "beta"),
        "beta's model must see only beta: {beta:?}"
    );
    assert!(
        beta.iter()
            .any(|call| call.0 == "item-tool" && call.4 == "obs=search:beta"),
        "beta must not reuse alpha's observation: {beta:?}"
    );
    assert!(
        beta.iter()
            .any(|call| call.0 == "item-tail" && call.2 == "obs=search:beta"),
        "beta's following node must read beta's observation: {beta:?}"
    );
    assert_eq!(
        report
            .invocations
            .iter()
            .filter(|call| call.component == "item-model" || call.component == "item-tool")
            .count(),
        4,
        "each item is one model and one tool, then stop: {calls:?}"
    );
    let turn = repo.iterate_turn(&handle.run_id).expect("cursor");
    let whiles: Vec<_> = turn
        .instances
        .iter()
        .filter(|row| row.opcode == "iterate" && !row.guard_history.is_empty())
        .collect();
    assert_eq!(
        whiles.len(),
        2,
        "each item needs its own while frame: {whiles:?}"
    );
    assert_ne!(
        whiles[0].occurrence, whiles[1].occurrence,
        "item occurrences must stay independent"
    );
    for frame in &whiles {
        assert_eq!(
            frame.guard_history,
            vec!["0:true".to_owned(), "1:false".to_owned()],
            "the observation must stop the next guard: {}",
            frame.occurrence
        );
    }
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    let record = json!({
        "source": "committed-store",
        "lowering": "foreach+IterateBody::While",
        "terminal": report.workflow_outcome,
        "occurrences": whiles.iter().map(|frame| {
            json!({
                "occurrence": frame.occurrence,
                "guards": frame.guard_history,
                "carry": frame.carry,
            })
        }).collect::<Vec<_>>(),
        "calls": calls,
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("foreach-while-reason.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("FOREACH_WHILE_REASON {record}");
}
