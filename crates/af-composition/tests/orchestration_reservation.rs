//! Reservation lifecycle and shared-budget transaction closure (goal §6).
//!
//! These are *new targeted tests* for the steppable orchestration ledger:
//! unique reservation identities, the Reserved→Bound→Settled/Released
//! lifecycle, idempotent settlement, cross-run rejection and the rule that
//! failed handler-entered calls are charged while never-started refusals are
//! not. Every test drives the real [`af_composition::BudgetLedger`] contract;
//! the end-to-end engine counterparts live in `steppable_orchestration.rs`.

use af_composition::ReservationPhase;
use af_composition::orchestration::{BudgetLedger, OrchestrationBudget};

fn budget(model_calls: u64, tool_calls: u64) -> OrchestrationBudget {
    OrchestrationBudget {
        max_delegations: 16,
        max_depth: 4,
        max_tasks: 32,
        max_turns_per_run: 8,
        model_calls,
        tool_calls,
    }
}

#[test]
fn reservation_lifecycle_reserved_bound_settled_is_explicit() {
    let mut ledger = BudgetLedger::new(budget(4, 4));
    ledger.reserve(1).expect("delegation");
    let (model_reserve, tool_reserve) = ledger
        .reserve_allowance("inst:t:a1:s1", Some(2), Some(2))
        .expect("reserve");
    assert_eq!((model_reserve, tool_reserve), (2, 2));
    let view = ledger.view();
    let row = view
        .reservations
        .iter()
        .find(|row| row.id == "inst:t:a1:s1")
        .expect("row");
    assert_eq!(row.phase, ReservationPhase::Reserved);
    assert!(row.run_id.is_none());

    ledger
        .bind_reservation("inst:t:a1:s1", "run-1")
        .expect("bind");
    // A reservation binds exactly one child run; a second bind is rejected
    // (already bound → phase violation before any cross-run use).
    let error = ledger
        .bind_reservation("inst:t:a1:s1", "run-2")
        .unwrap_err();
    assert!(
        error.code() == "orchestration_reservation_phase"
            || error.code() == "orchestration_reservation_cross_run",
        "got {}",
        error.code()
    );

    let (model_used, tool_used) = ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 1, 2)
        .expect("settle");
    assert_eq!((model_used, tool_used), (1, 2));
    let view = ledger.view();
    let row = view
        .reservations
        .iter()
        .find(|row| row.id == "inst:t:a1:s1")
        .expect("row");
    assert_eq!(row.phase, ReservationPhase::Settled);
    assert_eq!(ledger.view().model_calls_observed, 1);
    assert_eq!(ledger.view().tool_calls_observed, 2);
    // Unused reserved allowance returned to the envelope.
    assert_eq!(ledger.view().model_calls_reserved, 0);
    assert_eq!(ledger.view().tool_calls_reserved, 0);
    assert_eq!(ledger.view().model_remaining(), 3);
}

#[test]
fn settlement_is_idempotent_on_identical_facts_but_conflicting_facts_are_rejected_round11_4() {
    let mut ledger = BudgetLedger::new(budget(4, 4));
    ledger.reserve(1).expect("delegation");
    ledger
        .reserve_allowance("inst:t:a1:s1", Some(3), Some(3))
        .expect("reserve");
    ledger
        .bind_reservation("inst:t:a1:s1", "run-1")
        .expect("bind");
    let first = ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 2, 1)
        .expect("first settle");
    // Round11: a replay with the *same* run identity and the *same* facts is
    // the only idempotent settlement and returns the recorded counts.
    let replay = ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 2, 1)
        .expect("identical replay is idempotent");
    assert_eq!(first, replay);
    assert_eq!(ledger.view().model_calls_observed, 2);
    assert_eq!(ledger.view().tool_calls_observed, 1);

    // The same run presenting different consumption facts is rejected and the
    // original record is retained: counts are neither doubled nor replaced.
    let conflict = ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 9, 9)
        .expect_err("conflicting facts must be rejected");
    assert_eq!(conflict.code(), "orchestration_settlement_conflict");
    assert_eq!(ledger.view().model_calls_observed, 2);
    assert_eq!(ledger.view().tool_calls_observed, 1);
}

#[test]
fn over_reservation_records_actual_facts_and_latches_integrity_violation_round11_4() {
    let mut ledger = BudgetLedger::new(budget(8, 8));
    ledger.reserve(1).expect("delegation");
    ledger
        .reserve_allowance("inst:t:a1:s1", Some(2), Some(2))
        .expect("reserve");
    ledger
        .bind_reservation("inst:t:a1:s1", "run-1")
        .expect("bind");
    // Actual committed consumption exceeds the reserved slice. The facts are
    // never clamped away: the violation is explicit and the ledger latches.
    let error = ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 3, 5)
        .expect_err("over-reservation must surface as a violation");
    assert_eq!(error.code(), "orchestration_budget_integrity_violation");
    let view = ledger.view();
    assert_eq!(view.integrity, af_composition::LedgerIntegrity::Violated);
    assert_eq!(view.integrity_violations.len(), 2);
    assert!(
        view.integrity_violations
            .iter()
            .any(|v| v.dimension == "model" && v.reserved == 2 && v.actual == 3)
    );
    assert!(
        view.integrity_violations
            .iter()
            .any(|v| v.dimension == "tool" && v.reserved == 2 && v.actual == 5)
    );
    // Truthful observed counts, not truncated values.
    assert_eq!(view.model_calls_observed, 3);
    assert_eq!(view.tool_calls_observed, 5);
    let row = view
        .reservations
        .iter()
        .find(|row| row.id == "inst:t:a1:s1")
        .expect("row");
    assert_eq!(row.settled_model, Some(3));
    assert_eq!(row.settled_tool, Some(5));
    assert!(row.violations.contains(&"model".to_owned()));
    assert!(row.violations.contains(&"tool".to_owned()));

    // A violated ledger refuses every further admission and allowance.
    let admission = ledger.reserve(2).unwrap_err();
    assert_eq!(admission.code(), "orchestration_budget_integrity_violation");
    let allowance = ledger
        .reserve_allowance("inst:t:a2:s2", Some(1), Some(1))
        .unwrap_err();
    assert_eq!(allowance.code(), "orchestration_budget_integrity_violation");
}

#[test]
fn one_run_cannot_bind_two_reservations_round11_4() {
    let mut ledger = BudgetLedger::new(budget(8, 8));
    ledger.reserve(1).expect("first admission");
    ledger
        .reserve_allowance("inst:t:a1:s1", Some(1), Some(1))
        .expect("first reservation");
    ledger
        .bind_reservation("inst:t:a1:s1", "run-1")
        .expect("first bind");
    ledger.reserve(2).expect("second admission");
    ledger
        .reserve_allowance("inst:t:a1:s2", Some(1), Some(1))
        .expect("second reservation");
    // Run→Reservation reverse uniqueness: the same run cannot take a second
    // reservation even through a fresh reservation id.
    let error = ledger
        .bind_reservation("inst:t:a1:s2", "run-1")
        .expect_err("double reservation for one run rejected");
    assert_eq!(error.code(), "orchestration_run_double_reservation");
    // The second reservation stays unbound and can be released safely.
    ledger
        .release_reservation("inst:t:a1:s2")
        .expect("unbound release");
}

#[test]
fn refused_admission_does_not_consume_a_real_start_slot_round11_4() {
    let mut ledger = BudgetLedger::new(budget(1, 4));
    // First child takes the only model allowance and starts for real.
    ledger.reserve(1).expect("first admission");
    ledger
        .reserve_allowance("inst:t1:a1:s1", Some(1), Some(1))
        .expect("first reservation");
    ledger
        .bind_reservation("inst:t1:a1:s1", "run-1")
        .expect("bind");
    ledger.commit_start(1);
    ledger
        .settle_reservation("inst:t1:a1:s1", "run-1", 1, 1)
        .expect("settle");

    // A second admission is refused on the empty model envelope, but the
    // refusal must not consume a delegation/task slot: attempts and real
    // starts are distinct counters.
    ledger.reserve(2).expect("second admission attempt allowed");
    let error = ledger
        .reserve_allowance("inst:t2:a1:s2", Some(1), Some(1))
        .unwrap_err();
    assert_eq!(error.code(), "orchestration_budget_exhausted");
    let view = ledger.view();
    assert_eq!(view.delegations_used, 1);
    assert_eq!(view.tasks_started, 1);
    assert!(view.admission_attempts >= 2);
    assert!(view.admission_refusals >= 1);
}

#[test]
fn settlement_under_a_foreign_run_is_rejected_goal_6_d() {
    let mut ledger = BudgetLedger::new(budget(4, 4));
    ledger.reserve(1).expect("delegation");
    ledger
        .reserve_allowance("inst:t:a1:s1", Some(2), Some(2))
        .expect("reserve");
    ledger
        .bind_reservation("inst:t:a1:s1", "run-1")
        .expect("bind");
    let error = ledger
        .settle_reservation("inst:t:a1:s1", "run-other", 1, 1)
        .unwrap_err();
    assert_eq!(error.code(), "orchestration_reservation_cross_run");
    // Nothing was charged after the rejected settlement.
    assert_eq!(ledger.view().model_calls_observed, 0);
    assert_eq!(ledger.view().tool_calls_observed, 0);
}

#[test]
fn two_runs_competing_for_the_last_allowance_only_one_admits_goal_6_c() {
    let mut ledger = BudgetLedger::new(budget(1, 4));
    ledger.reserve(1).expect("first delegation");
    // The first unbounded child fail-closes over the whole remaining model
    // allowance.
    let (model_reserve, _) = ledger
        .reserve_allowance("inst:t1:a1:s1", None, Some(2))
        .expect("first reservation");
    assert_eq!(model_reserve, 1);
    ledger.reserve(2).expect("second delegation slot");
    let error = ledger
        .reserve_allowance("inst:t2:a1:s2", None, Some(2))
        .unwrap_err();
    assert_eq!(error.code(), "orchestration_budget_exhausted");
    // The refused child holds no reservation and prepared no run.
    assert!(
        ledger
            .view()
            .reservations
            .iter()
            .all(|row| row.id != "inst:t2:a1:s2")
    );
    assert_eq!(ledger.view().model_calls_reserved, 1);

    // Releasing the still-unbound first reservation safely returns the cap.
    ledger
        .release_reservation("inst:t1:a1:s1")
        .expect("unbound release");
    assert_eq!(ledger.view().model_calls_reserved, 0);
    assert_eq!(ledger.view().model_remaining(), 1);
    // A bound reservation cannot be released unbound: it must settle.
    ledger
        .reserve_allowance("inst:t3:a1:s3", Some(1), Some(1))
        .expect("reserve");
    ledger
        .bind_reservation("inst:t3:a1:s3", "run-3")
        .expect("bind");
    let error = ledger.release_reservation("inst:t3:a1:s3").unwrap_err();
    assert_eq!(error.code(), "orchestration_reservation_phase");
}

#[test]
fn failed_handler_call_consumes_the_last_allowance_and_recovery_is_refused_goal_6_a() {
    let mut ledger = BudgetLedger::new(budget(1, 4));
    ledger.reserve(1).expect("delegation");
    ledger
        .reserve_allowance("inst:worker:a1:s1", Some(1), Some(2))
        .expect("reserve");
    ledger
        .bind_reservation("inst:worker:a1:s1", "run-1")
        .expect("bind");
    // The one model call was handler-entered but failed: it still settles.
    ledger
        .settle_reservation("inst:worker:a1:s1", "run-1", 1, 1)
        .expect("failed call charged");
    assert_eq!(ledger.view().model_calls_observed, 1);
    assert_eq!(ledger.view().model_remaining(), 0);

    // A bounded recovery needs a fresh reservation and is refused first.
    ledger.reserve(2).expect("recovery delegation slot");
    let error = ledger
        .reserve_allowance("inst:worker:a2:s2", Some(1), Some(2))
        .unwrap_err();
    assert_eq!(error.code(), "orchestration_budget_exhausted");
}

#[test]
fn partial_preparation_failure_releases_every_unbound_reservation_goal_6_e() {
    let mut ledger = BudgetLedger::new(budget(2, 4));
    ledger.reserve(1).expect("delegation");
    ledger
        .reserve_allowance("inst:fan:a1:s1", Some(1), Some(1))
        .expect("first child");
    ledger.reserve(2).expect("delegation");
    ledger
        .reserve_allowance("inst:fan:a2:s2", Some(1), Some(1))
        .expect("second child");
    // Simulate the second child's runtime submission failing before bind.
    let released = ledger.release_unbound();
    assert_eq!(released.len(), 2);
    assert_eq!(ledger.view().model_calls_reserved, 0);
    assert_eq!(ledger.view().model_remaining(), 2);
    // Releasing again is a stable no-op.
    assert!(ledger.release_unbound().is_empty());
}

#[test]
fn a_model_free_task_is_not_blocked_by_an_exhausted_model_envelope_goal_6_g() {
    let mut ledger = BudgetLedger::new(budget(0, 4));
    ledger.reserve(1).expect("delegation");
    // The child document admits zero model invocations (tool-only workflow):
    // the model dimension neither reserves nor gates, the tool dimension does.
    let (model_reserve, tool_reserve) = ledger
        .reserve_allowance("inst:toolonly:a1:s1", Some(0), Some(2))
        .expect("tool-only reservation");
    assert_eq!(model_reserve, 0);
    assert_eq!(tool_reserve, 2);
    // An unbounded child still fail-closes on the zero model envelope.
    ledger.reserve(2).expect("delegation");
    let error = ledger
        .reserve_allowance("inst:unbounded:a1:s2", None, Some(2))
        .unwrap_err();
    assert_eq!(error.code(), "orchestration_budget_exhausted");
}

#[test]
fn reservation_ids_are_unique_and_dimensions_stay_within_the_envelope() {
    let mut ledger = BudgetLedger::new(budget(3, 3));
    ledger.reserve(1).expect("delegation");
    ledger
        .reserve_allowance("inst:t:a1:s1", Some(2), Some(2))
        .expect("first");
    let error = ledger
        .reserve_allowance("inst:t:a1:s1", Some(1), Some(1))
        .unwrap_err();
    assert_eq!(error.code(), "orchestration_reservation_duplicate");
    // observed + reserved can never exceed the configured cap on either axis.
    ledger
        .bind_reservation("inst:t:a1:s1", "run-1")
        .expect("bind");
    ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 2, 1)
        .expect("settle");
    assert!(ledger.view().model_calls_observed + ledger.view().model_calls_reserved <= 3);
    assert!(ledger.view().tool_calls_observed + ledger.view().tool_calls_reserved <= 3);
}
