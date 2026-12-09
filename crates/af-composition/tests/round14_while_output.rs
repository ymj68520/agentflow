//! The final while carry is committed as an Iterate output. A node after the
//! loop reads that port. The carry slot itself stays inside the body. New
//! target. Does not re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::CompileWorld;
use serde_json::json;

#[test]
fn while_final_carry_is_the_iterate_output_read_after_stop() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-output",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "out-tool", "behavior": "prefix", "prefix": "seen", "version": "1.0.0"},
            {"id": "tail", "kind": "tool", "component": "out-tail", "behavior": "echo", "version": "1.0.0"},
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "tool",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go"
            },
            {"id": "main", "kind": "sequence", "children": ["loop", "tail"]}
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "tool", "to_port": "in"},
            {"from": "loop", "from_port": "out", "to": "tail", "to_port": "in"}
        ]
    });
    let assembled = af_composition::user_harness::assemble_user_harness(&document.to_string())
        .expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        workflow.contains("while"),
        "the loop must stay on IterateBody::While"
    );
    assert!(!workflow.contains("bounded_unrolling"));
    let parsed = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let mut repo = af_composition::RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&parsed, &BTreeMap::new(), Some("while-output"))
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
    assert_eq!(
        calls,
        vec![
            ("out-tool", "go", "seen:go"),
            ("out-tail", "seen:go", "seen:go"),
        ],
        "the node after the loop must read the final carry, then stop with no extra call: {calls:?}"
    );
    let turn = repo.iterate_turn(&handle.run_id).expect("cursor");
    let frame = turn
        .instances
        .iter()
        .find(|row| row.opcode == "iterate")
        .expect("while");
    assert_eq!(
        frame.guard_history,
        vec!["0:true".to_owned(), "1:false".to_owned()]
    );
    assert!(
        frame.carry.iter().any(|slot| slot.contains("seen:go")),
        "the committed carry is the iterate export the tail read: {:?}",
        frame.carry
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    let record = json!({
        "source": "committed-store",
        "lowering": "IterateBody::While",
        "export": "iterate-output",
        "terminal": report.workflow_outcome,
        "guards": frame.guard_history,
        "carry": frame.carry,
        "calls": calls,
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("while-output.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("WHILE_OUTPUT {record}");
}
