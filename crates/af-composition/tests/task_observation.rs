//! Unified fact-derived lifecycle observation (goal §9).
//!
//! These tests pin the closed seven-token vocabulary to existing repository
//! facts: status, terminal outcome, cooperative cancel, the committed-turn cap
//! and pre-dispatch refusals. The observation layer adds no executor and no
//! journal event, so every assertion here is a derived read of facts produced
//! by the sealed reducer path.

use std::collections::BTreeMap;

use af_composition::{
    CompileWorld, LC_BUDGET_BLOCKED, LC_CANCELLED, LC_FAILED, LC_PREPARED, LC_RUNNING,
    LC_SUCCEEDED, LC_WAITING_TURN_BUDGET, RunRepository, WorkflowDocument, lifecycle_vocabulary,
    observe_all, observe_run,
};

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
  "name": "single-tool-observe",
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

/// Two sequential tools so bounded advances leave the run non-terminal.
fn two_tool_document(budgets: &str) -> WorkflowDocument {
    let text = format!(
        r#"{{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "two-tool-observe",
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

fn example(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    WorkflowDocument::parse(&std::fs::read_to_string(path).expect("workflow file")).expect("parse")
}

#[test]
fn prepared_run_observes_as_prepared_with_zero_counters() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let prepared = repo
        .prepare_run(
            &single_tool_document("{}"),
            &inputs(&[("topic", "tide")]),
            Some("obs-prepared"),
        )
        .expect("prepare");

    let observation = observe_run(&repo, &prepared.run_id).expect("observation");
    assert_eq!(observation.lifecycle, LC_PREPARED);
    assert_eq!(observation.status, "prepared");
    assert!(observation.terminal.is_none());
    assert_eq!(observation.invocations, 0);
    assert_eq!(observation.occurrences, 0);
    assert_eq!(observation.attempts, 0);
    assert_eq!(observation.refusal_count, 0);
    assert_eq!(observation.journal_head_seq, 0);
    assert_eq!(
        observation.to_json()["lifecycle"].as_str(),
        Some(LC_PREPARED)
    );
}

#[test]
fn bounded_advance_moves_running_into_waiting_turn_budget() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = two_tool_document(r#"{"advance_turns": 3}"#);
    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("obs-turn"))
        .expect("prepare");
    repo.start_driver(&prepared.run_id).expect("driver");

    repo.advance_run(&prepared.run_id, 1).expect("advance 1");
    let running = observe_run(&repo, &prepared.run_id).expect("observation");
    assert_eq!(running.lifecycle, LC_RUNNING);
    assert!(!running.turn_cap_reached);
    assert!(running.occurrences > 0, "running run commits occurrences");
    assert!(running.journal_head_seq > 0);

    repo.advance_run(&prepared.run_id, 1).expect("advance 2");
    let capped = repo.advance_run(&prepared.run_id, 1).expect("advance 3");
    assert!(capped.turn_cap_reached);
    let waiting = observe_run(&repo, &prepared.run_id).expect("observation");
    assert_eq!(waiting.lifecycle, LC_WAITING_TURN_BUDGET);
    assert!(waiting.turn_cap_reached);
    // A turn cap is not an input wait and not a cancel.
    assert!(!waiting.cancel.requested);
    assert!(!waiting.cancel.terminal_cancelled);
}

#[test]
fn successful_run_observes_succeeded_with_committed_counts() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &example("workflow-output"),
            &inputs(&[("topic", "tide")]),
            Some("obs-ok"),
        )
        .expect("run");

    let observation = observe_run(&repo, &handle.run_id).expect("observation");
    assert_eq!(observation.lifecycle, LC_SUCCEEDED);
    assert_eq!(observation.status, "terminal");
    assert_eq!(observation.terminal.as_deref(), Some("succeeded"));
    assert_eq!(observation.tool_calls, 1);
    assert_eq!(observation.invocations, 1);
    assert!(observation.attempts >= 1);
    assert_eq!(observation.refusal_count, 0);
    assert_eq!(observation.failed_attempts, 0);
}

#[test]
fn zero_budget_run_observes_budget_blocked_not_plain_failed() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &single_tool_document(r#"{"tool_calls": 0}"#),
            &inputs(&[("topic", "tide")]),
            Some("obs-budget"),
        )
        .expect("run");
    assert_eq!(handle.status, "terminal");

    let observation = observe_run(&repo, &handle.run_id).expect("observation");
    assert_eq!(observation.lifecycle, LC_BUDGET_BLOCKED);
    assert_eq!(observation.terminal.as_deref(), Some("failed"));
    assert_eq!(observation.refusal_count, 1);
    assert_eq!(observation.failed_attempts, 0, "no handler attempt ran");
    let refusal = observation.latest_refusal.as_ref().expect("refusal row");
    assert_eq!(refusal.budget, "tool_calls");
    assert_eq!(refusal.stage, "pre_dispatch");
    assert_eq!(refusal.component, "echo-tool");
    assert_eq!(refusal.node_id, "echo");
}

#[test]
fn genuine_handler_failure_observes_failed_with_failed_attempts() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &example("workflow-output-failed"),
            &inputs(&[("topic", "storm")]),
            Some("obs-fail"),
        )
        .expect("run");

    let observation = observe_run(&repo, &handle.run_id).expect("observation");
    assert_eq!(observation.lifecycle, LC_FAILED);
    assert_eq!(observation.terminal.as_deref(), Some("failed"));
    assert_eq!(observation.refusal_count, 0);
    assert!(
        observation.failed_attempts >= 1,
        "a real handler attempt must have failed: {observation:?}"
    );
}

#[test]
fn cancelled_run_observes_cancelled_with_cancel_facts() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let prepared = repo
        .prepare_run(
            &two_tool_document("{}"),
            &inputs(&[("topic", "tide")]),
            Some("obs-cancel"),
        )
        .expect("prepare");
    repo.start_driver(&prepared.run_id).expect("driver");
    let cancelled = repo.cancel_run(&prepared.run_id).expect("cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));

    let observation = observe_run(&repo, &prepared.run_id).expect("observation");
    assert_eq!(observation.lifecycle, LC_CANCELLED);
    assert!(observation.cancel.terminal_cancelled);
    assert!(observation.cancel.event_in_journal);
}

#[test]
fn observe_all_keeps_multi_run_lifecycle_isolation() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);

    let prepared = repo
        .prepare_run(
            &single_tool_document("{}"),
            &inputs(&[("topic", "a")]),
            Some("iso-prepared"),
        )
        .expect("prepare")
        .run_id;
    let succeeded = repo
        .run_document(
            &example("workflow-output"),
            &inputs(&[("topic", "b")]),
            Some("iso-ok"),
        )
        .expect("run")
        .run_id;
    let blocked = repo
        .run_document(
            &single_tool_document(r#"{"tool_calls": 0}"#),
            &inputs(&[("topic", "c")]),
            Some("iso-blocked"),
        )
        .expect("run")
        .run_id;

    let rows = observe_all(&repo);
    assert_eq!(rows.len(), 3);
    let token_of = |id: &str| {
        rows.iter()
            .find(|row| row.run_id == id)
            .map(|row| row.lifecycle)
            .expect("row")
    };
    assert_eq!(token_of(&prepared), LC_PREPARED);
    assert_eq!(token_of(&succeeded), LC_SUCCEEDED);
    assert_eq!(token_of(&blocked), LC_BUDGET_BLOCKED);
}

#[test]
fn unknown_run_fails_closed_and_vocabulary_is_complete() {
    let world = CompileWorld::load().expect("world");
    let repo = RunRepository::new(world);
    let error = observe_run(&repo, "missing-run").expect_err("unknown run");
    assert_eq!(error.code(), "unknown_run");

    let vocabulary = lifecycle_vocabulary();
    for token in [
        LC_PREPARED,
        LC_RUNNING,
        LC_WAITING_TURN_BUDGET,
        LC_BUDGET_BLOCKED,
        LC_SUCCEEDED,
        LC_FAILED,
        LC_CANCELLED,
    ] {
        assert!(
            vocabulary.get(token).is_some(),
            "vocabulary must document {token}"
        );
    }
    assert_eq!(
        vocabulary["waiting_for_input"].as_str(),
        Some("BLOCKED_USE_FOLLOWUP_RUN")
    );
    assert_eq!(
        vocabulary["paused"].as_str(),
        Some("UNSUPPORTED_USE_COOPERATIVE_CANCEL")
    );
}
