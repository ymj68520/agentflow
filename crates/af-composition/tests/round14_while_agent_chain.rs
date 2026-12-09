//! Native while body is Context, Model, Action, then Tool.
//! The tool observation updates carry. The next guard stops the loop.
//! Final runs once after that stop. The while local cannot cross the body
//! boundary (`iterate_local_outside`), so Final reads the run input, not the
//! carry. New target. Does not re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::CompileWorld;
use serde_json::json;

#[test]
fn while_context_model_action_tool_then_final_stops() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-agent-chain",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "ctx", "kind": "context", "component": "chain-ctx", "behavior": "join", "prefix": "ctx", "version": "1.0.0"},
            {"id": "model", "kind": "model", "component": "chain-model", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "parser", "kind": "parser", "component": "chain-parser", "behavior": "react_parser", "version": "1.0.0"},
            {"id": "tool", "kind": "tool", "component": "chain-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "1.0.0"},
            {"id": "inner-final", "kind": "tool", "component": "chain-inner-final", "behavior": "echo", "version": "1.0.0"},
            {"id": "unknown", "kind": "tool", "component": "chain-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/BadAction", "version": "1.0.0"},
            {"id": "action", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "tool"},
                {"ordinal": 2, "child": "inner-final"},
                {"ordinal": 3, "child": "unknown"}
            ]},
            {"id": "round", "kind": "sequence", "children": ["ctx", "model", "parser", "action"]},
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "round",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go"
            },
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "final", "kind": "tool", "component": "chain-final", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["loop", "final"]}
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "ctx", "to_port": "in"},
            {"from": "loop", "from_port": "local", "to": "model", "to_port": "in"},
            {"from": "ctx", "from_port": "out", "to": "model", "to_port": "context"},
            {"from": "model", "from_port": "out", "to": "parser", "to_port": "in"},
            {"from": "parser", "from_port": "code", "to": "action", "to_port": "selector"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "inner-final", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "unknown", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "final", "to_port": "in"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 8, "invocations": 8}
    });
    let assembled = af_composition::user_harness::assemble_user_harness(&document.to_string())
        .expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        workflow.contains("while"),
        "the chain must lower to IterateBody::While"
    );
    assert!(
        !workflow.contains("bounded_unrolling"),
        "compile-time unrolling is not this chain"
    );
    let parsed = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let mut repo = af_composition::RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(
            &parsed,
            &BTreeMap::from([("task".to_owned(), "done".to_owned())]),
            Some("while-agent-chain"),
        )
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
            ("chain-ctx", "tool", "go", "", "ctx:|go"),
            (
                "chain-model",
                "agent",
                "go",
                "ctx:|go",
                "action=tool&tool=search&args=go",
            ),
            (
                "chain-parser",
                "tool",
                "action=tool&tool=search&args=go",
                "",
                "1",
            ),
            (
                "chain-tool",
                "tool",
                "action=tool&tool=search&args=go",
                "",
                "obs=search:go",
            ),
            ("chain-final", "tool", "done", "", "done"),
        ],
        "model action must select the tool, the observation must become the next carry, and final must be the last call: {calls:?}"
    );
    assert!(
        report
            .invocations
            .iter()
            .all(|call| call.component != "chain-inner-final" && call.component != "chain-unknown"),
        "unselected action branches must not run"
    );
    let turn = repo.iterate_turn(&handle.run_id).expect("cursor");
    let frame = turn
        .instances
        .iter()
        .find(|row| row.opcode == "iterate")
        .expect("while frame");
    assert_eq!(
        frame.guard_history,
        vec!["0:true".to_owned(), "1:false".to_owned()]
    );
    let carry = frame.carry.join(",");
    assert!(
        carry.contains("obs=search:go"),
        "tool observation must be the committed carry: {carry}"
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
    assert_eq!(report.budget_limits.model_calls, Some(2));
    assert_eq!(report.budget_limits.tool_calls, Some(8));
    let record = json!({
        "source": "committed-store",
        "lowering": "IterateBody::While",
        "terminal": report.workflow_outcome,
        "occurrence": frame.occurrence,
        "level": frame.occurrence.matches("iter.").count() + 1,
        "guards": frame.guard_history,
        "carry": frame.carry,
        "calls": calls,
        "budget": report.budget_limits.to_json(),
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("while-agent-chain.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("WHILE_AGENT_CHAIN {record}");
}
