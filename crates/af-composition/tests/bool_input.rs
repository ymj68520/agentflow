//! Bool run parameters. The default applies only when the run omits the
//! parameter. A mistyped encoding never reaches the handler.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{WorkflowDocument, run_document};

fn document() -> WorkflowDocument {
    let text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/bool-input.workflow.json"
    ))
    .expect("bool input workflow");
    WorkflowDocument::parse(&text).expect("parse")
}

fn record(name: &str, input: &str, report: &af_composition::RunReport) {
    let calls = report
        .invocations
        .iter()
        .map(|call| format!("{}:{}:a{}", call.component, call.outcome, call.attempt))
        .collect::<Vec<_>>()
        .join(",");
    let body = format!(
        "case={name}\nruntime=reference_not_production_executor\ninput={input}\nplan_digest={}\nir_digest={}\nreducer_revision={}\njournal={}\nhandler_calls={}\ncalls={calls}\nterminal={}\noutputs={}\nrecovery_matches={}\nlive_projection={}\nreplay_projection={}\nrelease=RELEASE_BLOCKED\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.ir_digest_hex,
        report.reducer_revision,
        report.journal_events.join(","),
        report.invocations.len(),
        report.workflow_outcome.as_deref().unwrap_or("none"),
        report
            .outputs
            .iter()
            .map(|output| format!("{}={}", output.node_id, output.value))
            .collect::<Vec<_>>()
            .join(","),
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
fn omitted_bool_uses_the_default_and_an_explicit_value_overrides_it() {
    let document = document();
    let world = af_composition::CompileWorld::load().expect("world");
    let omitted = run_document(&world, &document, &BTreeMap::new()).expect("default");
    assert_eq!(omitted.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(omitted.recovery_matches, "{:?}", omitted.recovery_error);
    assert_eq!(omitted.invocations.len(), 1);
    assert_eq!(omitted.outputs[0].value, "true");
    record(
        "bool-input-default",
        "flag omitted default=true topic omitted default=tide",
        &omitted,
    );

    let mut inputs = BTreeMap::new();
    inputs.insert("flag".to_owned(), "false".to_owned());
    let explicit = run_document(&world, &document, &inputs).expect("explicit");
    assert_eq!(explicit.outputs[0].value, "false");
    assert_eq!(explicit.invocations.len(), 1);
    assert_eq!(explicit.plan_digest_hex, omitted.plan_digest_hex);
    assert_eq!(explicit.live_projection_hex, explicit.replay_projection_hex);
    assert_ne!(explicit.live_projection_hex, omitted.live_projection_hex);
    record("bool-input-explicit", "flag=false", &explicit);
}

#[test]
fn a_mistyped_bool_is_rejected_before_the_handler() {
    let document = document();
    let world = af_composition::CompileWorld::load().expect("world");
    for raw in ["nope", "1", "TRUE"] {
        let mut inputs = BTreeMap::new();
        inputs.insert("flag".to_owned(), raw.to_owned());
        let error = run_document(&world, &document, &inputs).expect_err("mistyped");
        assert_eq!(error.code(), "input_type_mismatch", "{raw}");
    }
}

#[test]
fn a_string_port_cannot_consume_a_bool_input() {
    let mut text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/bool-input.workflow.json"
    ))
    .expect("file");
    text = text.replace("\"to_port\": \"flag\"", "\"to_port\": \"in\"");
    let document = WorkflowDocument::parse(&text).expect("parse");
    let error = document.composition.validate().expect_err("type mismatch");
    assert_eq!(error.code(), "port_type_mismatch");
}
