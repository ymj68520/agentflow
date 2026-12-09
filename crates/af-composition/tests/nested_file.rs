//! Nested SELECT over RETRY/HANDLE, with an unselected FOREACH.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{WorkflowDocument, run_document};

#[test]
fn nested_file_runs_only_the_selected_retry_handle() {
    let text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/nested-select-retry-handle.workflow.json"
    ))
    .expect("nested workflow");
    let document = WorkflowDocument::parse(&text).expect("parse");
    let world = af_composition::CompileWorld::load().expect("world");
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let report = run_document(&world, &document, &inputs).expect("run");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(report.binding_verified);
    let calls = report
        .invocations
        .iter()
        .map(|call| format!("{}:{}", call.component, call.outcome))
        .collect::<Vec<_>>();
    assert_eq!(
        calls,
        vec![
            "flaky-tool:failed",
            "flaky-tool:failed",
            "recovery-agent:succeeded"
        ]
    );
    assert!(!calls.iter().any(|call| call.contains("echo-tool")));
    assert!(!calls.iter().any(|call| call.contains("decoy-tool")));
    let body = format!(
        "case=nested-select-retry-handle\nruntime=reference_not_production_executor\ninput=topic=storm selector=1\nplan_digest={}\nir_digest={}\nreducer_revision={}\njournal={}\nhandler_calls={}\ncalls={}\nterminal=succeeded\noutputs={}\nrecovery_matches=true\nlive_projection={}\nreplay_projection={}\ntail_scope={}\nunselected=echo-tool not called\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.ir_digest_hex,
        report.reducer_revision,
        report.journal_events.join(","),
        report.invocations.len(),
        calls.join(","),
        report
            .outputs
            .iter()
            .map(|output| format!("{}={}", output.node_id, output.value))
            .collect::<Vec<_>>()
            .join(","),
        report.live_projection_hex,
        report.replay_projection_hex,
        report.tail_scope,
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/user-workflow/cases/nested-select-retry-handle.txt");
    fs::create_dir_all(path.parent().expect("dir")).expect("create");
    fs::write(&path, &body).expect("write");
    assert_eq!(fs::read_to_string(&path).expect("reread"), body);
}
