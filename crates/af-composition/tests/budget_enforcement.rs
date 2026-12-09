//! Pre-dispatch budget enforcement and bounded run control.
//!
//! These tests exercise the contract-correct preparation gate: an
//! over-budget INVOKE is refused through the existing
//! `InvocationPreparationOutcome { ready: false }` reducer path, so no
//! `TaskAttemptStarted` is fabricated, no permit is consumed and no handler
//! runs. They also cover bounded advancing, mid-run cancellation, illegal
//! lifecycle transitions and per-run budget isolation.

use std::collections::BTreeMap;

use af_composition::{RunRepository, WorkflowDocument};

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// One tool node fed by one input; the smallest call-bearing workflow.
fn single_tool_document(budgets: &str) -> WorkflowDocument {
    let text = format!(
        r#"{{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "single-tool-budget",
  "root": "echo",
  "nodes": [
    {{"id": "topic", "kind": "input", "name": "topic"}},
    {{"id": "echo", "kind": "tool", "component": "echo-tool"}},
    {{"id": "summary", "kind": "output", "name": "summary"}}
  ],
  "edges": [
    {{"from": "topic", "from_port": "out", "to": "echo", "to_port": "in"}},
    {{"from": "echo", "from_port": "out", "to": "summary", "to_port": "in"}}
  ],
  "components": [
    {{
      "name": "echo-tool", "version": "sim-1", "role": "tool",
      "behavior": "echo", "assembly_pin": "experimental-sim/echo-tool@sim-1",
      "support": "simulated"
    }}
  ],
  "budgets": {budgets}
}}"#
    );
    WorkflowDocument::parse(&text).expect("document")
}

/// Two sequential tools so a run has more than one business turn. The
/// sequence is the root: no workflow output is declared across the control
/// boundary, which the scoped dataflow analysis would reject.
fn two_tool_document(budgets: &str) -> WorkflowDocument {
    let text = format!(
        r#"{{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "two-tool-budget",
  "root": "chain",
  "nodes": [
    {{"id": "topic", "kind": "input", "name": "topic"}},
    {{"id": "chain", "kind": "sequence", "children": ["alpha", "beta"]}},
    {{"id": "alpha", "kind": "tool", "component": "alpha-tool"}},
    {{"id": "beta", "kind": "tool", "component": "beta-tool"}}
  ],
  "edges": [
    {{"from": "topic", "from_port": "out", "to": "alpha", "to_port": "in"}},
    {{"from": "alpha", "from_port": "out", "to": "beta", "to_port": "in"}}
  ],
  "components": [
    {{
      "name": "alpha-tool", "version": "sim-1", "role": "tool",
      "behavior": "prefix", "prefix": "alpha",
      "assembly_pin": "experimental-sim/alpha-tool@sim-1", "support": "simulated"
    }},
    {{
      "name": "beta-tool", "version": "sim-1", "role": "tool",
      "behavior": "prefix", "prefix": "beta",
      "assembly_pin": "experimental-sim/beta-tool@sim-1", "support": "simulated"
    }}
  ],
  "budgets": {budgets}
}}"#
    );
    WorkflowDocument::parse(&text).expect("document")
}

#[test]
fn zero_tool_budget_refuses_before_started_without_a_handler_call() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = single_tool_document(r#"{"tool_calls": 0}"#);
    let handle = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-b0"))
        .expect("run");
    assert_eq!(handle.status, "terminal");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    // The handler never ran and no attempt was ever started.
    assert!(report.invocations.is_empty(), "no handler calls");
    assert!(
        !report
            .journal_events
            .iter()
            .any(|event| event == "TaskAttemptStarted"),
        "no fabricated TaskAttemptStarted: {:?}",
        report.journal_events
    );
    // The preparation refusal is recorded on the worker ledger.
    assert_eq!(report.budget_refusals.len(), 1);
    let refusal = &report.budget_refusals[0];
    assert_eq!(refusal.budget, "tool_calls");
    assert_eq!(refusal.stage, "pre_dispatch");
    assert_eq!(refusal.limit, 0);
    assert_eq!(refusal.component, "echo-tool");
    // The preparation outcome itself is the existing frozen event.
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "InvocationPreparationOutcome"),
        "preparation outcome must be journaled: {:?}",
        report.journal_events
    );
}

#[test]
fn boundary_budget_of_one_admits_exactly_one_tool_call() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = single_tool_document(r#"{"tool_calls": 1}"#);
    let handle = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-b1"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(report.invocations.len(), 1);
    assert!(report.budget_refusals.is_empty());
}

#[test]
fn total_invocation_budget_blocks_the_second_tool() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = two_tool_document(r#"{"invocations": 1}"#);
    let handle = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-i1"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(report.invocations.len(), 1, "only alpha runs");
    assert_eq!(report.invocations[0].component, "alpha-tool");
    assert_eq!(report.budget_refusals.len(), 1);
    assert_eq!(report.budget_refusals[0].budget, "invocations");
    assert_eq!(report.budget_refusals[0].component, "beta-tool");
}

#[test]
fn output_byte_cap_refuses_oversized_output_before_the_journal() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    // The echo output is the four-byte string "tide".
    let document = single_tool_document(r#"{"output_bytes": 3}"#);
    let handle = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-o1"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(report.budget_refusals.len(), 1);
    assert_eq!(report.budget_refusals[0].budget, "output_bytes");
    assert_eq!(report.budget_refusals[0].stage, "pre_journal");
    assert_eq!(report.budget_refusals[0].observed, 4);
}

#[test]
fn context_byte_cap_refuses_large_inputs_at_preparation() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = single_tool_document(r#"{"context_bytes": 2}"#);
    let handle = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-c1"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(report.invocations.is_empty());
    assert_eq!(report.budget_refusals[0].budget, "context_bytes");
    assert_eq!(report.budget_refusals[0].stage, "pre_dispatch");
}

#[test]
fn bounded_advance_exposes_a_running_run_and_turn_cap() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = two_tool_document(r#"{"advance_turns": 3}"#);
    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("run-step"))
        .expect("prepare");
    let started = repo.start_driver(&prepared.run_id).expect("start driver");
    assert_eq!(started.status, "running");
    // One reducer turn per advance call; the run must remain observable.
    let first = repo.advance_run(&prepared.run_id, 1).expect("advance 1");
    assert_eq!(first.turns_driven, 1);
    assert_eq!(first.status, "running");
    assert_eq!(repo.status_of(&prepared.run_id).expect("status"), "running");
    // Mid-run journal and instance queries work against the live store.
    let journal = repo
        .journal_all(&prepared.run_id)
        .expect("journal while running");
    assert!(!journal.is_empty());
    let instances = repo.instances(&prepared.run_id).expect("instances");
    assert!(!instances.is_empty());
    // Two more turns hit the declared turn budget; the run stays non-terminal.
    let second = repo.advance_run(&prepared.run_id, 1).expect("advance 2");
    assert_eq!(second.status, "running");
    let third = repo.advance_run(&prepared.run_id, 1).expect("advance 3");
    assert!(third.turn_cap_reached);
    assert_eq!(third.turns_driven, 0);
    assert_eq!(third.status, "running");
    // Cancellation is the honest terminal for a turn-capped run.
    let cancelled = repo.cancel_run(&prepared.run_id).expect("cancel");
    assert_eq!(cancelled.status, "terminal");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));
    let view = repo
        .cancellation(&prepared.run_id)
        .expect("cancellation view");
    assert!(view.terminal_cancelled);
    assert!(view.cancel_event_in_journal);
}

#[test]
fn mid_run_cancel_admits_no_business_handler_call() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = two_tool_document("{}");
    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("run-cancel"))
        .expect("prepare");
    repo.start_driver(&prepared.run_id).expect("start driver");
    let view = repo.cancel_run(&prepared.run_id).expect("cancel");
    assert_eq!(view.terminal.as_deref(), Some("cancelled"));
    let report = repo.report(&prepared.run_id).expect("report");
    assert!(
        report.invocations.is_empty(),
        "cancel lands before any handler: {:?}",
        report.invocations
    );
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "RunCancelRequested")
    );
}

#[test]
fn illegal_lifecycle_transitions_are_rejected_with_stable_codes() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = single_tool_document("{}");
    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("run-ill"))
        .expect("prepare");
    // Advancing or cancelling a prepared run is rejected.
    assert_eq!(
        repo.advance_run(&prepared.run_id, 1)
            .expect_err("advance prepared")
            .code(),
        "run_not_running"
    );
    assert_eq!(
        repo.cancel_run(&prepared.run_id)
            .expect_err("cancel prepared")
            .code(),
        "run_not_running"
    );
    // Terminal queries are rejected while prepared/running.
    assert_eq!(
        repo.replay_recorded(&prepared.run_id)
            .expect_err("replay prepared")
            .code(),
        "run_not_started"
    );
    assert_eq!(
        repo.outputs(&prepared.run_id)
            .expect_err("outputs prepared")
            .code(),
        "run_not_started"
    );
    // A second start after the run is terminal is rejected.
    repo.start_run(&prepared.run_id).expect("start to terminal");
    assert_eq!(
        repo.start_driver(&prepared.run_id)
            .expect_err("restart terminal")
            .code(),
        "run_already_started"
    );
    assert_eq!(
        repo.advance_run(&prepared.run_id, 1)
            .expect_err("advance terminal")
            .code(),
        "run_not_running"
    );
    // Unknown and duplicate identities.
    assert_eq!(
        repo.status_of("run-missing").expect_err("unknown").code(),
        "unknown_run"
    );
    let duplicate = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("run-ill"))
        .expect_err("duplicate id");
    assert_eq!(duplicate.code(), "duplicate_run");
    let empty = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("  "))
        .expect_err("empty id");
    assert_eq!(empty.code(), "run_id_rejected");
}

#[test]
fn shutdown_releases_stores_and_refuses_new_runs() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    assert!(!repo.is_closed());
    repo.shutdown();
    assert!(repo.is_closed());
    let document = single_tool_document("{}");
    let error = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), None)
        .expect_err("closed");
    assert_eq!(error.code(), "repository_closed");
}

#[test]
fn budgets_are_isolated_between_concurrent_runs() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = single_tool_document(r#"{"tool_calls": 1}"#);
    let first = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-iso-a"))
        .expect("first run");
    let second = repo
        .run_document(&document, &inputs(&[("topic", "reef")]), Some("run-iso-b"))
        .expect("second run");
    for run_id in [&first.run_id, &second.run_id] {
        let report = repo.report(run_id).expect("report");
        assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
        assert_eq!(report.invocations.len(), 1);
        assert!(report.budget_refusals.is_empty());
    }
    // The two runs keep distinct inputs and journals.
    assert_ne!(
        repo.inputs_of(&first.run_id).expect("inputs"),
        repo.inputs_of(&second.run_id).expect("inputs")
    );
    let first_journal = repo.journal_all(&first.run_id).expect("journal");
    let second_journal = repo.journal_all(&second.run_id).expect("journal");
    assert_eq!(first_journal.len(), second_journal.len());
    assert_ne!(first_journal[0].event_id, second_journal[0].event_id);
}

#[test]
fn unknown_budget_dimensions_and_bad_types_are_rejected() {
    let malformed = r#"{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "bad-budget",
  "root": "echo",
  "nodes": [
    {"id": "topic", "kind": "input", "name": "topic"},
    {"id": "echo", "kind": "tool", "component": "echo-tool"},
    {"id": "summary", "kind": "output", "name": "summary"}
  ],
  "edges": [
    {"from": "topic", "from_port": "out", "to": "echo", "to_port": "in"},
    {"from": "echo", "from_port": "out", "to": "summary", "to_port": "in"}
  ],
  "components": [
    {"name": "echo-tool", "version": "sim-1", "role": "tool",
     "behavior": "echo", "assembly_pin": "experimental-sim/echo-tool@sim-1",
     "support": "simulated"}
  ],
  "budgets": {"model_calls": "many"}
}"#;
    let error = WorkflowDocument::parse(malformed).expect_err("bad budget type");
    assert_eq!(error.code(), "budget_rejected");
    let unknown = malformed.replace("\"model_calls\": \"many\"", "\"time_travel\": 1");
    let error = WorkflowDocument::parse(&unknown).expect_err("unknown dimension");
    assert_eq!(error.code(), "budget_rejected");
}

#[test]
fn budget_round_trips_through_document_export() {
    let document = single_tool_document(r#"{"tool_calls": 2, "context_bytes": 64}"#);
    let exported = document.export();
    let reparsed = WorkflowDocument::parse(&exported).expect("reparse");
    assert_eq!(reparsed.budgets, document.budgets);
    assert_eq!(reparsed.budgets.tool_calls, Some(2));
    assert_eq!(reparsed.budgets.context_bytes, Some(64));
}

#[test]
fn run_record_export_carries_the_refusal_ledger() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = single_tool_document(r#"{"tool_calls": 0}"#);
    let handle = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-export"))
        .expect("run");
    let record = repo.export_run_record(&handle.run_id).expect("export");
    let value: serde_json::Value = serde_json::from_str(&record).expect("json");
    assert_eq!(value["cross_process_restore"], serde_json::json!(false));
    let refusals = value["budget_refusals"].as_array().expect("refusals");
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0]["budget"], serde_json::json!("tool_calls"));
    assert_eq!(value["budget_limits"]["tool_calls"], serde_json::json!(0));
}

fn example_with_budgets(name: &str, budgets: serde_json::Value) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    value["budgets"] = budgets;
    WorkflowDocument::parse(&value.to_string()).expect("parse")
}

#[test]
fn loop_iteration_budget_refuses_beyond_the_materialized_snapshot() {
    // dynamic-foreach materializes three items (alpha,beta,gamma); a cap of
    // one iteration refuses the echo call inside the second iteration.
    let document =
        example_with_budgets("dynamic-foreach", serde_json::json!({"loop_iterations": 1}));
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &document,
            &inputs(&[("topic", "alpha,beta,gamma")]),
            Some("run-loop"),
        )
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    let refusal = report
        .budget_refusals
        .iter()
        .find(|refusal| refusal.budget == "loop_iterations")
        .expect("loop budget refusal");
    assert_eq!(refusal.stage, "pre_dispatch");
    assert_eq!(refusal.limit, 1);
    assert_eq!(refusal.observed, 2);
}

#[test]
fn retry_occurrence_budget_refuses_the_extra_retry_path() {
    // retry-handle-exhaust retries once, materializing an occ.2 occurrence.
    let document = example_with_budgets(
        "retry-handle-exhaust",
        serde_json::json!({"retry_occurrences": 0}),
    );
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-retry"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert!(
        report
            .budget_refusals
            .iter()
            .any(|refusal| refusal.budget == "retry_occurrences"),
        "retry refusal expected: {:?}",
        report.budget_refusals
    );
}

#[test]
fn advance_turn_budget_keeps_a_run_observable_and_cancel_still_terminates() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = example_with_budgets("dynamic-foreach", serde_json::json!({"advance_turns": 2}));
    let prepared = repo
        .prepare_run(
            &document,
            &inputs(&[("topic", "alpha,beta,gamma")]),
            Some("run-turn-cap"),
        )
        .expect("prepare");
    repo.start_driver(&prepared.run_id).expect("driver");
    let view = repo.advance_run(&prepared.run_id, 64).expect("advance");
    assert!(view.turn_cap_reached);
    assert_eq!(
        view.status, "running",
        "the cap pauses the run; it does not finalize it"
    );
    // The live journal stays queryable while the run is paused.
    let head = repo
        .journal_page(
            &prepared.run_id,
            af_composition::JournalCursor {
                after_seq: 0,
                max_items: 4,
            },
        )
        .expect("journal");
    assert!(head.head_seq >= 1);
    // Cancellation bypasses the business-turn cap and closes the run.
    let cancelled = repo.cancel_run(&prepared.run_id).expect("cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));
}

#[test]
fn dimension_stage_contract_covers_every_budget_once_and_keeps_honest_stages() {
    use af_composition::budget::{
        DIMENSION_STAGE_CONTRACT, STAGE_IN_FLIGHT_LIMIT, STAGE_POST_HOC_OBSERVATION,
        STAGE_PRE_ADMISSION, STAGE_RESERVATION, STAGE_RESULT_ACCEPTANCE,
    };

    let fields = [
        "model_calls",
        "tool_calls",
        "invocations",
        "loop_iterations",
        "retry_occurrences",
        "advance_turns",
        "context_bytes",
        "output_bytes",
    ];
    let stages = [
        STAGE_PRE_ADMISSION,
        STAGE_RESERVATION,
        STAGE_IN_FLIGHT_LIMIT,
        STAGE_RESULT_ACCEPTANCE,
        STAGE_POST_HOC_OBSERVATION,
    ];
    assert_eq!(DIMENSION_STAGE_CONTRACT.len(), fields.len());
    let mapped: Vec<&str> = DIMENSION_STAGE_CONTRACT
        .iter()
        .map(|(f, _, _)| *f)
        .collect();
    for field in fields {
        assert_eq!(
            mapped
                .iter()
                .filter(|candidate| **candidate == field)
                .count(),
            1
        );
    }
    for (_, stage, detail) in DIMENSION_STAGE_CONTRACT {
        assert!(stages.contains(stage), "unknown stage {stage}");
        assert!(!detail.is_empty());
    }
    let stage_of = |field: &str| {
        DIMENSION_STAGE_CONTRACT
            .iter()
            .find(|(candidate, _, _)| *candidate == field)
            .map(|(_, stage, _)| *stage)
            .expect("field covered")
    };
    // Output size cannot be measured before the call: it must stay a result
    // acceptance refusal, never a pre-admission claim.
    assert_eq!(stage_of("output_bytes"), STAGE_RESULT_ACCEPTANCE);
    // The turn cap pauses an in-flight run; the six call/count dimensions
    // refuse at preparation, before any Started event or handler call.
    assert_eq!(stage_of("advance_turns"), STAGE_IN_FLIGHT_LIMIT);
    for field in fields
        .into_iter()
        .filter(|field| !matches!(*field, "advance_turns" | "output_bytes"))
    {
        assert_eq!(stage_of(field), STAGE_PRE_ADMISSION, "{field}");
    }
    // RESERVATION is reducer-owned: no worker dimension claims a permit
    // ledger the reference model does not have.
    assert!(
        DIMENSION_STAGE_CONTRACT
            .iter()
            .all(|(_, stage, _)| *stage != STAGE_RESERVATION)
    );
}
