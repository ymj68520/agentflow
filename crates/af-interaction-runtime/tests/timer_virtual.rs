//! P7 Timer tests (SPEC P7 §12.B, directions 11–20): ACK ≠ fired, gate
//! boundary, duplicate/late fires, cancel-before-schedule tombstone,
//! JournalSeq competition, COMPLETING until child cleanup, stale fencing,
//! explicit virtual time determinism.

mod common;

use af_durability::{
    AckKind, CommandDispatchGeneration, CommandId, CommandSlotKey, DurabilityError,
};
use af_interaction_runtime::{TimerPhase, TimerServiceError, VirtualTime};
use af_reference_interpreter::{InstanceKind, LifecyclePhase, TerminalOutcome};
use common::*;

fn timeout_instance(h: &Harness) -> &af_reference_interpreter::ComputationInstanceState {
    let root =
        af_reference_interpreter::ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    h.store.state().instance(&root).expect("timeout root")
}

fn timer_won(h: &Harness) -> bool {
    matches!(
        &timeout_instance(h).kind,
        InstanceKind::Timeout(timeout) if timeout.timer_won
    )
}

fn dispatch_boot(h: &mut Harness) {
    dispatch_and_sync(h, &[]);
}

fn fire_timer(h: &mut Harness) -> u64 {
    let fires = h.timer.advance(VirtualTime(100));
    assert_eq!(fires.len(), 1, "one timer due at vt100");
    h.submit_candidate(fires.into_iter().next().unwrap().candidate)
}

/// Direction 11: ScheduleTimer ACK is not a TimerFired.
#[test]
fn schedule_ack_is_not_fired() {
    let mut h = boot(Scenario::Timeout);
    dispatch_boot(&mut h);
    assert_eq!(
        h.timer.phase_of(TIMEOUT_TIMER_SLOT),
        Some(TimerPhase::Active)
    );
    assert_eq!(h.timer.registrations, 1);
    assert_eq!(h.timer.fire_candidates_produced, 0);
    assert!(
        !h.store
            .journal()
            .iter()
            .any(|event| event.event_type == "TimerFired"),
        "no TimerFired fact exists after ACK"
    );
    assert!(!timer_won(&h));
    assert_eq!(
        timeout_instance(&h).lifecycle,
        LifecyclePhase::Active,
        "ACK cannot move the timeout"
    );
}

/// Direction 12: a fire candidate sitting in pending ingress is not a fact;
/// only gate admission makes TimerFired canonical.
#[test]
fn timer_fired_only_through_gate() {
    let mut h = boot(Scenario::Timeout);
    dispatch_boot(&mut h);
    let fires = h.timer.advance(VirtualTime(100));
    let order = h.offer_only(fires.into_iter().next().unwrap().candidate);
    assert!(
        !h.store
            .journal()
            .iter()
            .any(|event| event.event_type == "TimerFired"),
        "offered candidate is not a journal fact"
    );
    assert!(!timer_won(&h));
    // Admit: canonical now; the child (no started attempt) is semantically
    // cancelled in the same turn and the timeout latches TimedOut.
    let seq = h.admit(order);
    assert!(seq >= 2);
    assert!(timer_won(&h));
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::TimedOut)
    );
    h.assert_recovery_equivalence();
}

/// Direction 13: duplicate TimerFired (same EventKey + dedupe) is classified
/// Duplicate and triggers nothing twice.
#[test]
fn duplicate_timer_fired_no_double_trigger() {
    let mut h = boot(Scenario::Timeout);
    dispatch_boot(&mut h);
    let seq = fire_timer(&mut h);
    let fired_facts = h
        .store
        .journal()
        .iter()
        .filter(|event| event.event_type == "TimerFired")
        .count();
    assert_eq!(fired_facts, 1);
    // Exact redelivery from the same service.
    let redelivered = h
        .timer
        .fire_candidate_for(TIMEOUT_TIMER_SLOT)
        .expect("candidate rebuilt");
    let order = h.offer_only(redelivered.candidate);
    let outcome = h.store.admit_candidate(&h.fence, order).expect("dedupe");
    assert!(
        matches!(outcome, af_durability::AppendOutcome::Duplicate { journal_seq } if journal_seq == seq)
    );
    assert_eq!(
        h.store
            .journal()
            .iter()
            .filter(|event| event.event_type == "TimerFired")
            .count(),
        1
    );
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::TimedOut)
    );
}

/// Direction 14: cancel-before-schedule builds a tombstone; a late schedule
/// is AlreadySatisfied at the handler and refused by the timer service.
#[test]
fn cancel_before_schedule_tombstone() {
    let mut h = boot(Scenario::Timeout);
    // No ScheduleTimer delivered yet; cancel arrives first (out-of-order
    // physical delivery, exact v6 §24.11 ordering).
    let cancel_id = CommandId([1u8; 32]);
    let cancel_ack = h.handler.accept(
        &cancel_id,
        "CancelTimer",
        &CommandSlotKey(TIMEOUT_TIMER_SLOT.to_owned()),
        h.dispatch_gen,
    );
    assert_eq!(cancel_ack, AckKind::Accepted);
    let outcome = h.timer.cancel(TIMEOUT_TIMER_SLOT, h.dispatch_gen);
    assert_eq!(
        outcome,
        af_interaction_runtime::TimerCancelOutcome::TombstoneRecorded
    );
    // Late schedule for the same target cannot revive it.
    let late_schedule = CommandId([2u8; 32]);
    let schedule_ack = h.handler.accept(
        &late_schedule,
        "ScheduleTimer",
        &CommandSlotKey(TIMEOUT_TIMER_SLOT.to_owned()),
        h.dispatch_gen,
    );
    assert_eq!(schedule_ack, AckKind::AlreadySatisfied);
    let error = h
        .timer
        .register(TIMEOUT_TIMER_SLOT, VirtualTime(100), h.dispatch_gen)
        .expect_err("tombstoned timer cannot be armed");
    assert!(matches!(error, TimerServiceError::Tombstoned { .. }));
    assert!(h.timer.due_slots(VirtualTime(1_000_000)).is_empty());
}

/// Direction 15: child wins; the CancelTimer ACK closes the timer and a late
/// TimerFired cannot rewrite the latched Succeeded.
#[test]
fn late_timer_fired_is_inert_after_child_terminal() {
    let mut h = boot(Scenario::Timeout);
    dispatch_boot(&mut h);
    run_attempt_success(&mut h, TIMEOUT_CHILD_KEY);
    // Success turn emitted CancelTimer; deliver it and sync the service.
    dispatch_and_sync(&mut h, &[]);
    let cancel_acks: Vec<_> = h
        .store
        .outbox()
        .entries
        .values()
        .filter(|entry| entry.command_type == "CancelTimer")
        .collect();
    assert!(!cancel_acks.is_empty());
    assert_eq!(
        h.timer.phase_of(TIMEOUT_TIMER_SLOT),
        Some(TimerPhase::Closed)
    );
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    // Late fire (handler-side redelivery): admitted but semantically inert.
    let late = h
        .timer
        .fire_candidate_for(TIMEOUT_TIMER_SLOT)
        .expect("candidate");
    h.submit_candidate(late.candidate);
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    assert!(!timer_won(&h));
    h.assert_recovery_equivalence();
}

/// Direction 16: identical virtual-time inputs; admission order alone picks
/// the winner (JournalSeq, never wall clock).
#[test]
fn journal_seq_decides_simultaneous_timer_and_child() {
    // Order A: timer admitted first → TimedOut.
    let mut timer_first = boot(Scenario::Timeout);
    dispatch_boot(&mut timer_first);
    let fire_a = timer_first
        .timer
        .advance(VirtualTime(100))
        .into_iter()
        .next()
        .unwrap()
        .candidate;
    timer_first.submit_candidate(fire_a);
    assert_eq!(
        timer_first.store.state().workflow_outcome,
        Some(TerminalOutcome::TimedOut)
    );

    // Order B: child terminal first, timer admitted later → Succeeded.
    let mut child_first = boot(Scenario::Timeout);
    dispatch_boot(&mut child_first);
    let fire_b = child_first
        .timer
        .advance(VirtualTime(100))
        .into_iter()
        .next()
        .unwrap()
        .candidate;
    run_attempt_success(&mut child_first, TIMEOUT_CHILD_KEY);
    child_first.dispatch(&[]);
    child_first.submit_candidate(fire_b);
    assert_eq!(
        child_first.store.state().workflow_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    assert!(!timer_won(&child_first));
}

/// Direction 17/18 (race): timer wins while the child has a live started
/// attempt: parent latches TimedOut and stays COMPLETING; only after the
/// cancelled attempt's terminal fact arrives does the parent terminal.
#[test]
fn timer_win_keeps_parent_completing_until_child_cleanup() {
    let mut h = boot(Scenario::Timeout);
    dispatch_boot(&mut h);
    let flow = schedule_attempt(&mut h, TIMEOUT_CHILD_KEY);
    let (worker_id, envelope) = place_and_prepare(&mut h, &flow);
    let permit = run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    execute_once(&mut h, &flow, &worker_id, &permit, &envelope);
    assert_eq!(h.worker(&worker_id).execution_count(&flow.attempt), 1);

    // Timer wins canonically while the child is mid-execution.
    fire_timer(&mut h);
    let root = timeout_instance(&h);
    assert_eq!(
        root.latched_forward_outcome,
        Some(TerminalOutcome::TimedOut)
    );
    assert_eq!(
        root.lifecycle,
        LifecyclePhase::Completing,
        "forward latched != lifecycle terminal (v6 §22.4)"
    );
    assert_ne!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::TimedOut)
    );
    // Cooperative cancellation of the live child is requested.
    let cancel = h.dispatch(&[]);
    assert!(
        cancel
            .iter()
            .any(|record| record.command_type == "CancelTaskAttempt")
    );
    assert_eq!(
        h.worker(&worker_id).execution_count(&flow.attempt),
        1,
        "no blind retry"
    );

    // Child cleanup (Cancelled) closes the timeout.
    complete_attempt(&mut h, &flow, TerminalOutcome::Cancelled, None, None);
    assert_eq!(timeout_instance(&h).lifecycle, LifecyclePhase::Terminal);
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::TimedOut)
    );
    assert_eq!(h.worker(&worker_id).execution_count(&flow.attempt), 1);
    h.assert_recovery_equivalence();
}

/// Direction 20: virtual-time advancement is explicit and repeatable; the
/// same inputs yield the same ordered candidates (determinism).
#[test]
fn virtual_time_is_deterministic() {
    let mut h = boot(Scenario::Timeout);
    dispatch_boot(&mut h);
    h.timer
        .register("z:/timer", VirtualTime(100), h.dispatch_gen)
        .unwrap();
    h.timer
        .register("a:/timer", VirtualTime(50), h.dispatch_gen)
        .unwrap();
    let mut twin = h.timer.clone();
    let due_a = h.timer.due_slots(VirtualTime(100));
    let due_b = twin.due_slots(VirtualTime(100));
    assert_eq!(due_a, due_b);
    assert_eq!(due_a, vec!["a:/timer", "op1:/timer", "z:/timer"]);
    let fired_a = h.timer.advance(VirtualTime(100));
    let fired_b = twin.advance(VirtualTime(100));
    let keys = |list: Vec<af_interaction_runtime::TimerFireCandidate>| {
        list.into_iter()
            .map(|fire| fire.candidate.event_key)
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(fired_a), keys(fired_b));
    // Explicit time inputs, no implicit progression.
    assert!(h.timer.due_slots(VirtualTime(49)).is_empty());
}

/// Direction 19: stale dispatch generations cannot claim commands, and a
/// stale generation cannot (re)arm a timer.
#[test]
fn stale_generation_rejected() {
    let mut h = boot(Scenario::Timeout);
    let pending: Vec<_> = h
        .store
        .outbox()
        .entries
        .values()
        .filter(|entry| matches!(entry.state, af_durability::OutboxEntryState::Pending))
        .map(|entry| (entry.command_id, entry.slot.0.clone()))
        .collect();
    assert!(pending.len() >= 2);
    // First claim at generation 5 raises the dispatch watermark.
    let _outcome = h
        .store
        .dispatch_command(&h.fence, CommandDispatchGeneration(5), &pending[0].0)
        .expect("fresh generation claims");
    // A stale dispatcher cannot claim another command.
    let error = h
        .store
        .dispatch_command(&h.fence, CommandDispatchGeneration(1), &pending[1].0)
        .expect_err("stale dispatch rejected");
    assert!(
        matches!(error, DurabilityError::StaleDispatch { .. }),
        "{error:?}"
    );
    // Timer side fencing.
    h.timer
        .register(
            "other:/timer",
            VirtualTime(10),
            CommandDispatchGeneration(5),
        )
        .unwrap();
    let error = h
        .timer
        .register(
            "other:/timer",
            VirtualTime(10),
            CommandDispatchGeneration(3),
        )
        .expect_err("stale generation");
    assert!(matches!(
        error,
        TimerServiceError::StaleGeneration {
            presented: 3,
            recorded: 5
        }
    ));
}

/// Cancel ACK while the child is still active changes no semantic state.
#[test]
fn cancel_timer_ack_while_active_is_not_a_fact() {
    let mut h = boot(Scenario::Timeout);
    dispatch_boot(&mut h);
    let outcome = h.timer.cancel(TIMEOUT_TIMER_SLOT, h.dispatch_gen);
    assert_eq!(outcome, af_interaction_runtime::TimerCancelOutcome::Closed);
    assert!(
        !h.store
            .journal()
            .iter()
            .any(|event| event.event_type == "CancelTimer" || event.event_type == "TimerFired"),
        "neither ACK nor cancel is a journal fact"
    );
    assert_eq!(timeout_instance(&h).lifecycle, LifecyclePhase::Active);
    assert_eq!(h.store.state().workflow_outcome, None);
    // Child then completes successfully: reducer emits the canonical cancel
    // and the timeout closes Succeeded.
    run_attempt_success(&mut h, TIMEOUT_CHILD_KEY);
    h.dispatch(&[]);
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::Succeeded)
    );
}
