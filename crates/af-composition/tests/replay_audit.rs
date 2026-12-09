//! Replay correctness audit for plans lowered from reusable modules and
//! generated harness templates: live/full replay projection equality,
//! handler-free recorded replay, checkpoint-tail scope and the unchanged
//! cross-process semantic-replay boundary.

use af_composition::{HarnessConfig, RunRepository, WorkflowDocument, react, verify_bundle};
use std::collections::BTreeMap;

fn repo() -> RunRepository {
    RunRepository::new(af_composition::CompileWorld::load().expect("world"))
}

fn run_and_replay(
    document: &WorkflowDocument,
    inputs: &[(&str, &str)],
    run_id: &str,
) -> (
    af_composition::RunReport,
    af_composition::runrepo::RecordedReplay,
) {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = inputs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<BTreeMap<_, _>>();
    let handle = repo
        .run_document(document, &map, Some(run_id))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report").clone();
    let replay = repo
        .replay_recorded(&handle.run_id)
        .expect("recorded replay");
    (report, replay)
}

#[test]
fn module_workflow_replays_with_zero_handlers_and_matching_projection() {
    let path = format!(
        "{}/examples/module-research-writer.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let document =
        WorkflowDocument::parse(&std::fs::read_to_string(path).expect("read")).expect("parse");
    let (report, replay) = run_and_replay(&document, &[("task", "tides")], "replay-module-1");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches);
    assert_eq!(replay.handler_calls, 0);
    assert!(replay.matches);
    assert_eq!(replay.live_projection_hex, replay.replay_projection_hex);
    assert_eq!(report.tail_scope, "in_process_store_model");
}

#[test]
fn generated_react_harness_replays_identically() {
    let assembly = react(&HarnessConfig::bounded("audit-react", 2)).expect("assembly");
    let document = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("parse");
    let (report, replay) =
        run_and_replay(&document, &[("task", "research tides")], "replay-harness-1");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(replay.handler_calls, 0);
    assert!(replay.matches);
    assert_eq!(replay.live_projection_hex, replay.replay_projection_hex);
}

#[test]
fn module_plan_identity_is_stable_across_parse_and_expansion() {
    let path = format!(
        "{}/examples/module-research-writer.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("read");
    let first = WorkflowDocument::parse(&text).expect("first");
    let second = WorkflowDocument::parse(&text).expect("second");
    assert_eq!(first.composition, second.composition);
    assert_eq!(first.module_binding_digest, second.module_binding_digest);
    let world = af_composition::CompileWorld::load().expect("world");
    let admission_one = af_composition::inspect_document(&world, &first).expect("admit 1");
    let admission_two = af_composition::inspect_document(&world, &second).expect("admit 2");
    assert_eq!(
        admission_one.plan_digest_hex(),
        admission_two.plan_digest_hex()
    );
    assert_eq!(admission_one.ir_digest_hex(), admission_two.ir_digest_hex());
}

#[test]
fn replay_bundle_for_a_module_run_verifies_without_dispatch_or_permits() {
    let path = format!(
        "{}/examples/module-research-writer.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let document =
        WorkflowDocument::parse(&std::fs::read_to_string(path).expect("read")).expect("parse");
    let export_path = std::env::temp_dir().join(format!(
        "af-module-bundle-{}.json",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let bundle = {
        let mut repo = repo();
        let handle = repo
            .run_document(
                &document,
                &BTreeMap::from([("task".to_owned(), "tides".to_owned())]),
                Some("module-bundle-1"),
            )
            .expect("run");
        repo.export_replay_bundle(&handle.run_id)
            .expect("bundle export")
    };
    std::fs::write(&export_path, &bundle).expect("write bundle");
    let world = af_composition::CompileWorld::load().expect("world");
    let verification = verify_bundle(&world, &bundle).expect("verify");
    assert_eq!(verification.handler_calls, 0);
    assert!(verification.all_checks_pass());
    assert!(verification.events > 0);
    std::fs::remove_file(&export_path).expect("cleanup");
    // The cross-process semantic replay boundary remains honestly marked:
    // no fact-export/reducer re-run contract is claimed.
    assert_eq!(
        af_composition::bundle::SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED,
        "SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED"
    );
}
