//! RETRY exhaustion then HANDLE recovery, started from an experimental user file.
//! The fixture failure pin is injected from the compiler world, not invented.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{CompileWorld, WorkflowDocument, run_document};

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
        .map(|output| format!("{}={}", output.node_id, output.value))
        .collect::<Vec<_>>()
        .join(",");
    let body = format!(
        "case={name}\nruntime=reference_not_production_executor\ninput={input}\nplan_digest={}\nir_digest={}\nlock_graph={}\nreducer_revision={}\njournal={}\nhandler_calls={}\ncalls={}\nterminal={}\noutputs={}\nrecovery_matches={}\nlive_projection={}\nreplay_projection={}\ntail_projection={}\ntail_verified={}\ntail_scope={}\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.ir_digest_hex,
        report.lock_graph_digest_hex,
        report.reducer_revision,
        report.journal_events.join(","),
        report.invocations.len(),
        if calls.is_empty() { "none" } else { &calls },
        report.workflow_outcome.as_deref().unwrap_or("none"),
        if outputs.is_empty() { "none" } else { &outputs },
        report.recovery_matches,
        report.live_projection_hex,
        report.replay_projection_hex,
        report.tail_projection_hex,
        report.tail_replay_verified,
        report.tail_scope,
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/user-workflow/cases")
        .join(format!("{name}.txt"));
    fs::create_dir_all(path.parent().expect("case dir")).expect("create case dir");
    fs::write(&path, &body).expect("write case");
    assert_eq!(fs::read_to_string(&path).expect("reread"), body);
}

fn workflow(type_name: &str, digest: &str, failing_name: &str) -> String {
    format!(
        r#"{{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "retry-handle-exhaust",
  "root": "guarded",
  "nodes": [
    {{"id": "topic", "kind": "input", "name": "topic"}},
    {{"id": "guarded", "kind": "handle", "child": "again", "handler": "recovery", "failure": {{"specification_id": "agentflow.test.semantic@1", "type_name": "{type_name}", "digest_hex": "{digest}"}}}},
    {{"id": "again", "kind": "retry", "child": "flaky"}},
    {{"id": "flaky", "kind": "tool", "component": "flaky-tool"}},
    {{"id": "recovery", "kind": "agent", "component": "recovery-agent"}}
  ],
  "edges": [
    {{"from": "topic", "from_port": "out", "to": "flaky", "to_port": "in"}},
    {{"from": "topic", "from_port": "out", "to": "recovery", "to_port": "in"}},
    {{"from": "topic", "from_port": "out", "to": "recovery", "to_port": "context"}}
  ],
  "components": [
    {{
      "name": "flaky-tool",
      "version": "sim-1",
      "role": "tool",
      "behavior": "fail",
      "failure": "agentflow.test.semantic@1/{failing_name}",
      "assembly_pin": "experimental-sim/flaky-tool@sim-1",
      "support": "simulated"
    }},
    {{
      "name": "recovery-agent",
      "version": "sim-1",
      "role": "agent",
      "behavior": "prefix",
      "prefix": "recovered",
      "assembly_pin": "experimental-sim/recovery-agent@sim-1",
      "support": "simulated"
    }}
  ]
}}"#
    )
}

#[test]
fn retry_exhaustion_handle_recovers_once_and_a_mismatched_pin_does_not() {
    let world = CompileWorld::load().expect("world");
    let pin = world.fixture_user_pin().expect("fixture pin");
    let matched = workflow(&pin.type_name, &pin.digest_hex, &pin.type_name);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/retry-handle-exhaust.workflow.json");
    fs::write(&path, &matched).expect("write example");
    let document = WorkflowDocument::parse(&matched).expect("parse matched");
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let report = run_document(&world, &document, &inputs).expect("matched run");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(report.binding_verified);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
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
    assert!(
        report
            .outputs
            .iter()
            .any(|output| output.node_id == "recovery" && output.value == "recovered:storm:storm")
    );
    record("retry-handle-exhaust", "topic=storm", &report);

    let metrics = world
        .schemas
        .get("agentflow.test.semantic@1/Metrics")
        .expect("metrics schema");
    let metrics = metrics.reference();
    let mismatched = workflow(
        &metrics.type_name,
        &metrics.schema_digest.hex,
        &pin.type_name,
    );
    let document = WorkflowDocument::parse(&mismatched).expect("parse mismatch");
    let report = run_document(&world, &document, &inputs).expect("mismatch run");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    let calls = report
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect::<Vec<_>>();
    assert_eq!(calls, vec!["flaky-tool", "flaky-tool"]);
    record(
        "retry-handle-mismatch",
        "topic=storm handle=Metrics tool=User",
        &report,
    );
}
