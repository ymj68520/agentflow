//! Loop-local carry. The reducer evaluates the initial and each next value.
//! The local does not escape the body and is not a post-loop value join.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{WorkflowDocument, run_document};

fn load(name: &str) -> WorkflowDocument {
    let text = fs::read_to_string(format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("workflow");
    WorkflowDocument::parse(&text).expect("parse")
}

fn record(name: &str, input: &str, report: &af_composition::RunReport) {
    let calls = report
        .invocations
        .iter()
        .map(|call| format!("{}:{}:a{}", call.component, call.outcome, call.attempt))
        .collect::<Vec<_>>()
        .join(",");
    let outputs = report
        .outputs
        .iter()
        .map(|output| format!("{}:{}={}", output.node_id, output.occurrence, output.value))
        .collect::<Vec<_>>()
        .join(",");
    let body = format!(
        "case={name}\nruntime=reference_not_production_executor\ninput={input}\nplan_digest={}\nir_digest={}\nreducer_revision={}\njournal={}\nhandler_calls={}\ncalls={calls}\nterminal={}\noutputs={outputs}\nloop_local_exported=false\nrecovery_matches={}\nlive_projection={}\nreplay_projection={}\nrelease=RELEASE_BLOCKED\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.ir_digest_hex,
        report.reducer_revision,
        report.journal_events.join(","),
        report.invocations.len(),
        report.workflow_outcome.as_deref().unwrap_or("none"),
        report.recovery_matches,
        report.live_projection_hex,
        report.replay_projection_hex,
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/user-workflow/cases")
        .join(format!("{name}.txt"));
    fs::create_dir_all(path.parent().expect("dir")).expect("create");
    fs::write(&path, &body).expect("write");
    assert_eq!(fs::read_to_string(&path).expect("reread"), body);
}

fn pair_values(report: &af_composition::RunReport) -> Vec<String> {
    let mut values = report
        .outputs
        .iter()
        .filter(|output| output.node_id == "pair")
        .map(|output| output.value.clone())
        .collect::<Vec<_>>();
    values.sort();
    values
}

#[test]
fn carried_local_is_updated_by_the_reducer_and_replays() {
    let document = load("loop-local");
    let world = af_composition::CompileWorld::load().expect("world");
    let report = run_document(&world, &document, &BTreeMap::new()).expect("run");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.invocations.len(), 3);
    assert_eq!(
        pair_values(&report),
        vec!["tide|alpha".to_owned(), "tide|alpha|beta".to_owned()]
    );
    assert!(report.outputs.iter().all(|output| output.node_id != "scan"));
    record(
        "loop-local-success",
        "topic omitted default=tide items=alpha,beta",
        &report,
    );

    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "bay".to_owned());
    let explicit = run_document(&world, &document, &inputs).expect("explicit");
    assert_eq!(
        pair_values(&explicit),
        vec!["bay|alpha".to_owned(), "bay|alpha|beta".to_owned()]
    );
    assert_eq!(explicit.plan_digest_hex, report.plan_digest_hex);
    assert_eq!(explicit.live_projection_hex, explicit.replay_projection_hex);
    assert_ne!(explicit.live_projection_hex, report.live_projection_hex);
    record(
        "loop-local-explicit",
        "topic=bay items=alpha,beta",
        &explicit,
    );
}

#[test]
fn a_loop_local_cannot_escape_the_body() {
    let document = load("loop-local-escape");
    let error = document.composition.validate().expect_err("local escape");
    assert_eq!(error.code(), "loop_local_escape");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/user-workflow/cases/loop-local-escape.txt");
    let body = "case=loop-local-escape\nruntime=not_executed\nerror=loop_local_escape\nhandler_calls=0\nplan_digest=none\nrecovery_matches=false\nrelease=RELEASE_BLOCKED\nnote=local used outside the loop body is rejected before admission\n";
    fs::write(&path, body).expect("write");
    assert_eq!(fs::read_to_string(&path).expect("reread"), body);
}
