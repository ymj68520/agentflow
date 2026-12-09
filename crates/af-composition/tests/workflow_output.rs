//! WorkflowOutputDecl is evaluated from reducer state after the run.
//! A node output is not copied into the result when that node did not complete.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{WorkflowDocument, run_document};

fn load(name: &str) -> WorkflowDocument {
    let text = fs::read_to_string(format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect(name);
    WorkflowDocument::parse(&text).expect(name)
}

fn topic(value: &str) -> BTreeMap<String, String> {
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), value.to_owned());
    inputs
}

fn record(name: &str, input: &str, report: &af_composition::RunReport) {
    let results = report
        .workflow_results
        .iter()
        .map(|result| {
            format!(
                "{} value={} error={} replay={}",
                result.name,
                result.value.as_deref().unwrap_or("none"),
                result.error.as_deref().unwrap_or("none"),
                result.replay_value.as_deref().unwrap_or("none")
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let body = format!(
        "case={name}\nruntime=reference_not_production_executor\ninput={input}\nplan_digest={}\nir_digest={}\nreducer_revision={}\njournal={}\nhandler_calls={}\nterminal={}\nnode_outputs={}\nworkflow_results={}\nrecovery_matches={}\nlive_projection={}\nreplay_projection={}\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.ir_digest_hex,
        report.reducer_revision,
        report.journal_events.join(","),
        report.invocations.len(),
        report.workflow_outcome.as_deref().unwrap_or("none"),
        if report.outputs.is_empty() {
            "none".to_owned()
        } else {
            report
                .outputs
                .iter()
                .map(|output| format!("{}={}", output.node_id, output.value))
                .collect::<Vec<_>>()
                .join(",")
        },
        if results.is_empty() { "none" } else { &results },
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

#[test]
fn declared_output_follows_the_reducer_bound_value() {
    let document = load("workflow-output");
    let world = af_composition::CompileWorld::load().expect("world");
    let tide = run_document(&world, &document, &topic("tide")).expect("tide");
    assert_eq!(tide.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(tide.recovery_matches, "{:?}", tide.recovery_error);
    assert_eq!(tide.workflow_results.len(), 1);
    let result = &tide.workflow_results[0];
    assert_eq!(result.name, "summary");
    assert_eq!(result.value.as_deref(), Some("tide"));
    assert_eq!(result.replay_value.as_deref(), Some("tide"));
    assert!(result.error.is_none());
    record("workflow-output-success", "topic=tide", &tide);

    let other = run_document(&world, &document, &topic("other")).expect("other");
    assert_eq!(
        other.workflow_results[0].value.as_deref(),
        Some("other"),
        "the result must follow the runtime value, not a lowered constant"
    );
}

#[test]
fn an_output_from_an_unselected_branch_is_rejected_before_execution() {
    let document = load("workflow-output-unwired");
    let error = run_document(
        &af_composition::CompileWorld::load().expect("world"),
        &document,
        &topic("storm"),
    )
    .expect_err("cross-branch output");
    assert_eq!(error.code(), "plan_blocked");
    assert!(
        error.message().contains("value_not_available"),
        "{}",
        error.message()
    );
    assert!(error.message().contains("outside_owner_boundary"));
}

#[test]
fn a_failed_producer_leaves_the_declared_output_unbound() {
    let document = load("workflow-output-failed");
    let report = run_document(
        &af_composition::CompileWorld::load().expect("world"),
        &document,
        &topic("storm"),
    )
    .expect("failed producer still runs");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(report.outputs.is_empty());
    assert_eq!(report.workflow_results.len(), 1);
    let result = &report.workflow_results[0];
    assert!(result.value.is_none());
    assert!(result.replay_value.is_none());
    assert!(
        result
            .error
            .as_deref()
            .is_some_and(|error| error.contains("not bound")),
        "{:?}",
        result.error
    );
    record("workflow-output-failed", "topic=storm", &report);
}

#[test]
fn a_graph_without_an_output_decl_does_not_invent_a_workflow_result() {
    let text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/research-tool-writer.workflow.json"
    ))
    .expect("research");
    let document = WorkflowDocument::parse(&text).expect("parse");
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "tide-pools".to_owned());
    inputs.insert("brief".to_owned(), "field-notes".to_owned());
    let report = run_document(
        &af_composition::CompileWorld::load().expect("world"),
        &document,
        &inputs,
    )
    .expect("run");
    assert!(!report.outputs.is_empty());
    assert!(report.workflow_results.is_empty());
}
