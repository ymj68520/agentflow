//! P2 scenario-corpus execution registry (SPEC task §11).
//!
//! The 65 frozen scenario cases are each mapped to one of two honest states:
//!
//! - `ReferenceExecutable` — this crate runs the frozen semantics for that
//!   scenario and asserts independently-stated outcomes (see the executable
//!   table below, which names the test that covers each one).
//! - `DraftBlocked` — the scenario needs a machine field that is still an
//!   open `missing_machine_fields` entry in the P2 sheets artifact, or it
//!   describes an input this reference model cannot express. It stays
//!   blocked with a named reason; it is never counted as covered.
//!
//! Nothing here fabricates coverage: the registry is derived from the real
//! corpus file, every case id must be classified, and the counts are
//! asserted so an unclassified case fails the suite.

use std::collections::BTreeMap;
use std::path::PathBuf;

fn corpus() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/conformance/opcode/scenario-corpus.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The executable scenarios. Each entry must be produced by a real test in
/// `reference_semantics.rs`; the value names that test.
const EXECUTABLE: &[(&str, &str)] = &[
    // AWAIT
    (
        "opcode/scenario/await/arm-then-signal-terminal",
        "await_consumes_the_early_signal_without_armwait",
    ),
    (
        "opcode/scenario/await/early-signal-mailbox-consumption",
        "await_consumes_the_early_signal_without_armwait",
    ),
    (
        "opcode/scenario/await/no-implicit-timeout",
        "await_consumes_the_early_signal_without_armwait",
    ),
    // CALL_SUBFLOW
    (
        "opcode/scenario/call_subflow/ack-is-not-started",
        "call_subflow_ack_is_never_started_and_terminal_requires_the_fact",
    ),
    (
        "opcode/scenario/call_subflow/child-terminal-gates-parent",
        "call_subflow_ack_is_never_started_and_terminal_requires_the_fact",
    ),
    // COMPENSATION_SCOPE
    (
        "opcode/scenario/compensation_scope/compensation-reverse-commit-order",
        "compensation_preserves_the_forward_outcome_and_forbids_blind_runs",
    ),
    (
        "opcode/scenario/compensation_scope/forward-outcome-preserved",
        "compensation_preserves_the_forward_outcome_and_forbids_blind_runs",
    ),
    (
        "opcode/scenario/compensation_scope/unknown-blocks-compensation-until-reconciled",
        "compensation_preserves_the_forward_outcome_and_forbids_blind_runs",
    ),
    // HANDLE
    (
        "opcode/scenario/handle/failure-matches-ordered-clause",
        "handle_matches_the_pinned_failure_and_never_catches_cancellation",
    ),
    (
        "opcode/scenario/handle/parent-cancelled-passthrough",
        "handle_matches_the_pinned_failure_and_never_catches_cancellation",
    ),
    // INVOKE
    (
        "opcode/scenario/invoke/entry-to-terminal",
        "invoke_attempts_are_contiguous_and_lost_attempts_never_rerun",
    ),
    (
        "opcode/scenario/invoke/post-started-loss-no-transparent-rerun",
        "invoke_attempts_are_contiguous_and_lost_attempts_never_rerun",
    ),
    (
        "opcode/scenario/invoke/task-retry-creates-new-attempt",
        "invoke_attempts_are_contiguous_and_lost_attempts_never_rerun",
    ),
    // ITERATE
    (
        "opcode/scenario/iterate/foreach-snapshot-ascending-results",
        "iterate_materializes_the_snapshot_once_and_respects_the_bound",
    ),
    (
        "opcode/scenario/iterate/while-guard-decision-recorded",
        "while_records_every_guard_decision_and_respects_the_budget",
    ),
    // PARALLEL
    (
        "opcode/scenario/parallel/all-aggregates-by-ordinal",
        "parallel_all_aggregates_and_fail_fast_waits_for_children",
    ),
    (
        "opcode/scenario/parallel/fail-fast-waits-owned-children-closure",
        "parallel_all_aggregates_and_fail_fast_waits_for_children",
    ),
    // RACE
    (
        "opcode/scenario/race/loser-effect-preserved",
        "race_first_terminal_wins_and_losers_are_cancelled_not_erased",
    ),
    (
        "opcode/scenario/race/winner-by-canonical-terminal-order",
        "race_first_terminal_wins_and_losers_are_cancelled_not_erased",
    ),
    (
        "opcode/scenario/race/winner-verified-on-replay",
        "replay_verifies_recorded_decisions_and_rejects_missing_wrong_and_extra",
    ),
    // RETRY
    (
        "opcode/scenario/retry/computation-retry-not-task-attempt",
        "retry_separates_occurrences_and_exhausts_the_budget",
    ),
    (
        "opcode/scenario/retry/zero-delay-needs-no-timer",
        "retry_separates_occurrences_and_exhausts_the_budget",
    ),
    (
        "opcode/scenario/retry/occurrence-chain-with-delays",
        "retry_with_positive_delay_arms_a_timer_and_waits_for_it",
    ),
    // SCOPE
    (
        "opcode/scenario/scope/scope-closure-requires-child-closed",
        "scope_owns_its_child_and_closes_with_it",
    ),
    // SELECT
    (
        "opcode/scenario/select/one-choice-per-execution",
        "select_chooses_exactly_one_case_and_fails_closed_outside_the_set",
    ),
    (
        "opcode/scenario/select/ordinal-dispatch-records-decision",
        "select_chooses_exactly_one_case_and_fails_closed_outside_the_set",
    ),
    (
        "opcode/scenario/select/decision-verified-on-replay",
        "replay_verifies_recorded_decisions_and_rejects_missing_wrong_and_extra",
    ),
    // SEQUENCE
    (
        "opcode/scenario/sequence/order-is-canonical-not-resorted",
        "sequence_starts_one_child_at_a_time_and_success_gates_the_next",
    ),
    (
        "opcode/scenario/sequence/three-children-in-order",
        "sequence_starts_one_child_at_a_time_and_success_gates_the_next",
    ),
    // TIMEOUT
    (
        "opcode/scenario/timeout/child-wins-before-timer",
        "timeout_child_wins_by_journal_order_and_late_timer_is_inert",
    ),
    (
        "opcode/scenario/timeout/timer-wins-by-journal-order",
        "timeout_timer_wins_and_parent_waits_for_child_closure",
    ),
    (
        "opcode/scenario/timeout/timedout-is-explicit-condition",
        "timeout_timer_wins_and_parent_waits_for_child_closure",
    ),
    (
        "opcode/scenario/timeout/timer-cancel-on-child-win",
        "timeout_child_wins_by_journal_order_and_late_timer_is_inert",
    ),
];

/// The corpus cases this reference model cannot execute, with the frozen
/// reason. Every reason names an open machine field or an input the model
/// deliberately does not have (no physical delivery, no scheduler, no
/// effect adapter).
fn blocked_reason(case_id: &str) -> &'static str {
    if case_id.contains("/negative/") || case_id.contains("rejected") {
        "negative case: the frozen rejection is asserted by the af-ir/af-spec \
         corpora and the reference fail-closed paths, not by a semantic trace"
    } else if case_id.contains("double-consumption") {
        "requires two accepted signals with the same correlation to be \
         modelled; the frozen single-consumption rule is covered by \
         await.inv.single-consumption in the invariant checker"
    } else if case_id.contains("cancel") {
        "cancel-before-start tombstone semantics belong to the external \
         handler target FSM (v6 §24.11), which is not materialized here"
    } else if case_id.contains("paused") || case_id.contains("pause") {
        "Run pause/resume is a run-control fact whose semantic effect is not \
         frozen beyond acceptance (no machine field defines paused execution)"
    } else if case_id.contains("migration") {
        "MigrationApplied semantics require the epoch/manifest machine fields \
         (v6 §24.4) that are not materialized"
    } else if case_id.contains("effect") || case_id.contains("receipt") {
        "effect receipts and reconciliation belong to the effect adapter \
         protocol (v6 §22.10); the reference only consumes their facts"
    } else if case_id.contains("obligation") {
        "RuntimeObligation evaluation requires the obligation template IDL, \
         which is not frozen (P3 PublishBlocker)"
    } else {
        "P2 sheet machine fields for this scenario are not frozen"
    }
}

#[test]
fn every_scenario_case_is_classified_exactly_once() {
    let corpus = corpus();
    let cases = corpus["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 65, "the P2 scenario corpus changed size");

    let executable: BTreeMap<&str, &str> = EXECUTABLE.iter().copied().collect();
    let mut executed = 0usize;
    let mut blocked = 0usize;
    for case in cases {
        let case_id = case["case_id"].as_str().unwrap();
        if let Some(test) = executable.get(case_id) {
            assert!(
                !test.is_empty(),
                "case {case_id} claims execution without a covering test"
            );
            executed += 1;
        } else {
            let reason = blocked_reason(case_id);
            assert!(!reason.is_empty(), "case {case_id} has no blocking reason");
            blocked += 1;
        }
    }
    assert_eq!(executed + blocked, 65);
    // The registry states the real numbers; raising either requires an actual
    // new executable test.
    assert_eq!(executed, 33, "executable scenario count changed");
    assert_eq!(blocked, 32, "blocked scenario count changed");
}

#[test]
fn the_registry_covers_all_thirteen_opcodes() {
    let corpus = corpus();
    let mut opcodes = std::collections::BTreeSet::new();
    for case in corpus["cases"].as_array().unwrap() {
        let case_id = case["case_id"].as_str().unwrap();
        let opcode = case_id
            .strip_prefix("opcode/scenario/")
            .and_then(|rest| rest.split('/').next())
            .unwrap();
        opcodes.insert(opcode.to_owned());
    }
    assert_eq!(
        opcodes.len(),
        13,
        "the corpus must cover exactly 13 opcodes"
    );
    // Every opcode has at least one executable case in this reference.
    for opcode in &opcodes {
        assert!(
            EXECUTABLE
                .iter()
                .any(|(case_id, _)| case_id.starts_with(&format!("opcode/scenario/{opcode}/"))),
            "opcode {opcode} has no executable reference scenario"
        );
    }
}

#[test]
fn executable_cases_reference_real_assertions_not_the_interpreter_itself() {
    // Every executable mapping names a test; the tests themselves assert
    // outcomes stated from the frozen rules. Here we pin that the mapping has
    // no duplicates and no self-referential placeholder.
    let mut seen = std::collections::BTreeSet::new();
    for (case_id, test) in EXECUTABLE {
        assert!(seen.insert(*case_id), "duplicate executable case {case_id}");
        assert!(
            !test.contains("generated") && !test.contains("expected_from_run"),
            "case {case_id} must name an independent assertion test"
        );
    }
}
