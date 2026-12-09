//! PARALLEL control join from a user file. Branch outputs stay separate.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{WorkflowDocument, run_document};

#[test]
fn parallel_file_joins_control_and_does_not_merge_values() {
    let text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/parallel-control-join.workflow.json"
    ))
    .expect("parallel workflow");
    let document = WorkflowDocument::parse(&text).expect("parse");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "shared".to_owned());
    let report = run_document(&world, &document, &inputs).expect("run");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(report.binding_verified);
    assert_eq!(report.invocations.len(), 2);
    let mut values = report
        .outputs
        .iter()
        .map(|output| output.value.as_str())
        .collect::<Vec<_>>();
    values.sort_unstable();
    assert_eq!(values, vec!["left:shared", "right:shared"]);
    assert!(!values.iter().any(|value| value.contains('|')));
    let calls = report
        .invocations
        .iter()
        .map(|call| format!("{}:{}:a{}", call.component, call.outcome, call.attempt))
        .collect::<Vec<_>>()
        .join(",");
    let body = format!(
        "case=parallel-control-join\nruntime=reference_not_production_executor\ninput=topic=shared\nplan_digest={}\nir_digest={}\nlock_graph={}\nreducer_revision={}\njournal={}\nhandler_calls={}\ncalls={calls}\nterminal=succeeded\noutputs={}\nrecovery_matches=true\nlive_projection={}\nreplay_projection={}\ntail_projection={}\ntail_scope={}\nvalue_join=not_applied\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.ir_digest_hex,
        report.lock_graph_digest_hex,
        report.reducer_revision,
        report.journal_events.join(","),
        report.invocations.len(),
        report
            .outputs
            .iter()
            .map(|output| format!("{}={}", output.node_id, output.value))
            .collect::<Vec<_>>()
            .join(","),
        report.live_projection_hex,
        report.replay_projection_hex,
        report.tail_projection_hex,
        report.tail_scope,
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/user-workflow/cases/parallel-control-join.txt");
    fs::create_dir_all(path.parent().expect("dir")).expect("create");
    fs::write(&path, &body).expect("write");
    assert_eq!(fs::read_to_string(&path).expect("reread"), body);
}
