//! A bounded while body is an existing module. The module output becomes the
//! next carry and stops the guard. New target. Does not re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::CompileWorld;
use serde_json::json;

#[test]
fn while_body_module_output_updates_carry_and_guard() {
    let module = json!({
        "format": "agentflow.module.experimental",
        "format_version": 1,
        "id": "carry-mod",
        "version": "1.0.0",
        "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
        "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
        "params": [],
        "capabilities": ["echo-tool"],
        "body": {
            "root": "echo",
            "nodes": [
                {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                {"id": "echo", "kind": "tool", "component": "echo-tool"},
                {"id": "out-result", "kind": "output", "name": "result"}
            ],
            "edges": [
                {"from": "in-task", "from_port": "out", "to": "echo", "to_port": "in"},
                {"from": "echo", "from_port": "out", "to": "out-result", "to_port": "in"}
            ]
        }
    });
    let digest = af_composition::parse_module(&module.to_string())
        .expect("module")
        .digest_hex();
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-module",
        "version": "1.0.0",
        "root": "loop",
        "modules": [module],
        "components": [{
            "name": "echo-tool", "version": "1.0.0", "role": "tool", "behavior": "prefix", "prefix": "mod"
        }],
        "nodes": [
            {"id": "box", "kind": "module", "module": "carry-mod", "version": "1.0.0", "digest": digest},
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "box",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go"
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "box", "to_port": "task"}
        ]
    });
    let assembled = af_composition::user_harness::assemble_user_harness(&document.to_string())
        .expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    assert!(
        workflow.contains("while"),
        "the body must stay on IterateBody::While"
    );
    assert!(!workflow.contains("bounded_unrolling"));
    let parsed = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let mut repo = af_composition::RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&parsed, &BTreeMap::new(), Some("while-module"))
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
                call.inputs.get("in").map(String::as_str).unwrap_or(""),
                call.handler_output.as_deref().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        calls,
        vec![("go", "mod:go")],
        "module output must be the only call, then the next guard must stop: {calls:?}"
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
        frame.carry.iter().any(|slot| slot.contains("mod:go")),
        "module output must be the next carry: {:?}",
        frame.carry
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    let record = json!({
        "source": "committed-store",
        "module": "carry-mod@1.0.0",
        "digest": digest,
        "calls": calls,
        "guards": frame.guard_history,
        "carry": frame.carry,
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("while-module.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("WHILE_MODULE {record}");
}
