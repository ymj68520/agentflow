//! `@4` is the while-export reducer. Older pins are refused. The while-output
//! plan replays on `@4`. New target. Does not re-run earlier tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::{CompileWorld, LoweredWorkflow, admit_execution};
use af_durability::{
    DurabilityError, DurabilityStore, ExecutionEpoch, RunIdentity, recovery::full_replay,
};
use af_reference_interpreter::{
    REDUCER_CLOSURE_REVISION, plan::ReferencePlanInput, plan::ReferenceProfile,
};
use serde_json::json;

fn while_output_document() -> serde_json::Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-revision",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "tool", "kind": "tool", "component": "rev-tool", "behavior": "prefix", "prefix": "seen", "version": "1.0.0"},
            {"id": "tail", "kind": "tool", "component": "rev-tail", "behavior": "echo", "version": "1.0.0"},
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
    })
}

#[test]
fn old_reducer_pins_are_refused_and_while_output_replays_on_at_4() {
    assert_eq!(
        REDUCER_CLOSURE_REVISION, "reference-reducer-closure@4",
        "the while export must be a new pin, not a silent @3 replay"
    );
    let world = CompileWorld::load().expect("world");
    let assembled =
        af_composition::user_harness::assemble_user_harness(&while_output_document().to_string())
            .expect("assemble");
    let workflow = assembled.assembly.to_workflow_json();
    let parsed = af_composition::WorkflowDocument::parse(&workflow).expect("parse");
    let validated = parsed.composition.validate().expect("validate");
    let lowered = LoweredWorkflow::lower(&validated).expect("lower");
    let admission = admit_execution(&world, &lowered).expect("admit");
    assert_eq!(admission.reducer_revision(), "reference-reducer-closure@4");
    let plan = ReferencePlanInput::new(
        &lowered.document,
        &world.schemas,
        ReferenceProfile {
            semantics_version: admission.semantics_version().to_owned(),
            max_task_attempts: admission.max_task_attempts(),
        },
    )
    .expect("plan");
    let mut refused = Vec::new();
    for revision in [
        "reference-reducer-closure@1",
        "reference-reducer-closure@2",
        "reference-reducer-closure@3",
    ] {
        let store = DurabilityStore::open_historical_revision(
            RunIdentity {
                run_id: format!("old-{revision}"),
                epoch: ExecutionEpoch(0),
            },
            revision,
        );
        let error = full_replay(&store, &plan).expect_err("old pin must not replay");
        assert!(
            matches!(error, DurabilityError::HistoricalReducerRevisionUnbound),
            "{revision} replayed or failed closed for another reason: {error}"
        );
        refused.push(revision);
    }
    let mut repo = af_composition::RunRepository::new(world);
    let handle = repo
        .run_document(&parsed, &BTreeMap::new(), Some("while-revision"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.reducer_revision, "reference-reducer-closure@4");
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
            ("rev-tool", "go", "seen:go"),
            ("rev-tail", "seen:go", "seen:go"),
        ],
        "the export must replay without an extra call: {calls:?}"
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    let record = json!({
        "source": "committed-store",
        "revision": REDUCER_CLOSURE_REVISION,
        "refused": refused,
        "calls": calls,
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
        "tail_verified": report.tail_replay_verified,
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("reducer-revision.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("REDUCER_REVISION {record}");
}
