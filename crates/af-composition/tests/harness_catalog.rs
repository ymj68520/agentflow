//! Harness minimal-componentization: the closed ten-component directory and
//! budget observations derived from committed reducer state. No new opcode and
//! no provider: every model/tool call is the local deterministic simulator.

use std::collections::BTreeMap;

use af_composition::{
    HARNESS_CATALOG, RunRepository, SupportStatus, WorkflowDocument, harness_catalog_document,
    observe_budget,
};

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("workflow file");
    WorkflowDocument::parse(&text).expect("parse")
}

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

const EXPECTED_COMPONENTS: &[&str] = &[
    "input_output",
    "model_invocation",
    "tool_invocation",
    "prompt_context_assembly",
    "structured_parse",
    "decision",
    "bounded_loop",
    "retry_recovery",
    "context_window",
    "stop_condition",
];

#[test]
fn catalog_has_exactly_the_ten_harness_components_with_real_realizations() {
    let names = HARNESS_CATALOG
        .iter()
        .map(|entry| entry.name)
        .collect::<Vec<_>>();
    assert_eq!(names, EXPECTED_COMPONENTS);
    for entry in HARNESS_CATALOG {
        // Every component is realized; nothing is a blocked placeholder.
        assert_ne!(entry.support, SupportStatus::Blocked);
        assert!(!entry.realized_as.is_empty());
        assert!(!entry.limit.is_empty());
    }
    // context_window is honestly partial: no eviction or persistent window.
    let context = af_composition::harness_component("context_window").expect("context row");
    assert_eq!(context.support, SupportStatus::Partial);
    assert!(af_composition::harness_component("model_invocation").is_some());
    assert!(af_composition::harness_component("not_a_component").is_none());
    let document = harness_catalog_document();
    assert!(document.starts_with("schema\tharness-catalog-v1"));
    assert_eq!(document.lines().count(), 1 + EXPECTED_COMPONENTS.len());
}

fn budget_for(
    example: &str,
    run_inputs: &BTreeMap<String, String>,
) -> af_composition::HarnessBudget {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(&load(example), run_inputs, Some(example))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    let instances = repo.instances(&handle.run_id).expect("instances");
    let attempts = repo.attempts(&handle.run_id).expect("attempts");
    let snapshot = repo.admission_snapshot(&handle.run_id).expect("snapshot");
    let budget = observe_budget(snapshot.max_task_attempts, report, &instances);
    assert!(budget.violations(&instances, &attempts).is_empty());
    // The role partition must account for every completed handler call.
    assert_eq!(
        budget.model_calls + budget.tool_calls,
        report.invocations.len()
    );
    budget
}

#[test]
fn research_workflow_budgets_two_model_calls_and_one_tool_call() {
    let budget = budget_for(
        "research-tool-writer",
        &inputs(&[("topic", "tide"), ("brief", "note")]),
    );
    assert_eq!(budget.model_calls, 2);
    assert_eq!(budget.tool_calls, 1);
    assert_eq!(budget.loop_iterations, 0);
    assert_eq!(budget.retry_attempts, 0);
    assert_eq!(budget.stop, "succeeded");
}

#[test]
fn foreach_workflow_counts_iterations_and_only_tool_calls() {
    let budget = budget_for("dynamic-foreach", &inputs(&[("topic", "alpha,beta")]));
    assert_eq!(budget.model_calls, 0);
    assert_eq!(budget.tool_calls, 3);
    assert_eq!(budget.loop_iterations, 2);
    assert_eq!(budget.retry_attempts, 0);
    assert_eq!(budget.stop, "succeeded");
}

#[test]
fn retry_workflow_counts_one_extra_retry_occurrence() {
    let budget = budget_for("retry-handle-exhaust", &inputs(&[("topic", "tide")]));
    assert_eq!(budget.retry_attempts, 1);
    assert_eq!(budget.loop_iterations, 0);
    // Recovery closes the run successfully inside the declared budget.
    assert_eq!(budget.stop, "succeeded");
    assert_eq!(budget.max_task_attempts, 2);
}

#[test]
fn cancelled_run_consumes_no_budget() {
    let budget = budget_for("cancel-before-start", &BTreeMap::new());
    assert_eq!(budget.model_calls, 0);
    assert_eq!(budget.tool_calls, 0);
    assert_eq!(budget.loop_iterations, 0);
    assert_eq!(budget.retry_attempts, 0);
    assert_eq!(budget.stop, "cancelled");
}
