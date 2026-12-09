//! DFIR-01 router branch control path.
//!
//! Proves the existing condition(1/2) -> branch(ordinal) vocabulary turns the
//! acceptance gate's bare verdict scalar into an explicit publish/block leaf
//! using the frozen opcode surface (no new opcodes and no adapters required).
#![forbid(unsafe_code)]

use serde_json::json;
use std::collections::BTreeMap;

fn harness() -> serde_json::Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "format_version": 1,
        "id": "dfir-router-harness",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {
                "id": "g-cond", "kind": "tool", "component": "dfir-cond",
                "behavior": "condition",
                "prefix": "op=eq;type=string;literal=ACCEPTED",
                "version": "1.0.0",
            },
            {
                "id": "gate", "kind": "branch", "selector": 0,
                "cases": [
                    {"ordinal": 1, "child": "accept-leaf"},
                    {"ordinal": 2, "child": "block-leaf"}
                ],
            },
            {
                "id": "accept-leaf", "kind": "tool", "component": "dfir-accept-leaf",
                "behavior": "prefix", "prefix": "PUBLISH_ACCEPTED", "version": "1.0.0",
            },
            {
                "id": "block-leaf", "kind": "tool", "component": "dfir-block-leaf",
                "behavior": "prefix", "prefix": "BLOCK_REJECTED", "version": "1.0.0",
            },
            {"id": "main", "kind": "sequence", "children": ["g-cond", "gate"]},
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "g-cond", "to_port": "in"},
            {"from": "g-cond", "from_port": "code", "to": "gate", "to_port": "selector"},
            {"from": "task", "from_port": "out", "to": "accept-leaf", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "block-leaf", "to_port": "in"},
        ],
        "components": [],
    })
}

fn run(document: &serde_json::Value, input: &str) -> af_composition::RunReport {
    let document = serde_json::to_string(document).expect("harness json");
    let assembled = af_composition::user_harness::assemble_user_harness(&document)
        .expect("harness must assemble");
    let workflow_json = assembled.assembly.to_workflow_json();
    let workflow =
        af_composition::WorkflowDocument::parse(&workflow_json).expect("workflow parses");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = af_composition::RunRepository::new(world);
    let mut inputs = BTreeMap::new();
    inputs.insert("task".to_owned(), input.to_owned());
    let handle = repo
        .run_document(&workflow, &inputs, Some(input))
        .unwrap_or_else(|error| panic!("run failed: {error}"));
    repo.report(&handle.run_id).expect("report").clone()
}

fn leaf_output(report: &af_composition::RunReport, leaf: &str) -> String {
    report
        .invocations
        .iter()
        .find(|call| call.node_id == leaf)
        .map(|call| call.handler_output.clone().unwrap_or_default())
        .unwrap_or_else(|| panic!("leaf {leaf} did not run"))
}

#[test]
fn accepted_verdict_selects_publish_leaf() {
    let report = run(&harness(), "ACCEPTED");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(leaf_output(&report, "accept-leaf").contains("PUBLISH_ACCEPTED"));
    // The blocked leaf must never execute on the accepted branch.
    assert!(
        report.invocations.iter().all(|call| call.node_id != "block-leaf"),
        "block leaf unexpectedly executed: {report:?}"
    );
}

#[test]
fn rejected_and_unknown_verdicts_select_block_leaf() {
    for verdict in ["REJECTED", "INCOMPLETE", "REVIEW_REQUIRED", "anything-else"] {
        let report = run(&harness(), verdict);
        assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
        assert!(leaf_output(&report, "block-leaf").contains("BLOCK_REJECTED"));
        assert!(
            report.invocations.iter().all(|call| call.node_id != "accept-leaf"),
            "accept leaf unexpectedly executed for {verdict}"
        );
    }
}
