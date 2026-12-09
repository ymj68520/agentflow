//! P7 recovery and consistency tests (SPEC P7 §12.D, directions 33–40):
//! deterministic history equivalence, full replay == checkpoint+tail,
//! redelivery idempotency, writer takeover, handler crash, unknown-journal
//! fail-closed, invariants across phases, competition independent of time.

mod common;

use af_core::Value;
use af_durability::{AckKind, Corruption, SemanticStateProjection, recovery};
use af_interaction_runtime::MailboxView;
use common::*;

/// Direction 33: identical canonical histories produce identical state.
#[test]
fn same_history_twice_is_identical() {
    fn drive() -> SemanticStateProjection {
        let mut h = boot(Scenario::AwaitRoot);
        h.dispatch(&[]);
        let candidate = ingest(
            &h,
            signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
        )
        .unwrap();
        h.submit_candidate(candidate);
        SemanticStateProjection::of(h.store.state())
    }
    assert_eq!(drive(), drive());
}

/// Direction 34: full replay == checkpoint+tail == committed pointer after a
/// mixed signal/await history with mid-run checkpoints.
#[test]
fn replay_equals_checkpoint_tail() {
    let mut h = boot(Scenario::SequenceInvokeAwait);
    dispatch_and_sync(&mut h, &[]);
    let candidate = ingest(
        &h,
        signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
    )
    .unwrap();
    h.submit_candidate(candidate);
    h.checkpoint();
    run_attempt_success(&mut h, "op2:branch.0");
    h.checkpoint();
    assert_eq!(MailboxView::of(h.store.state()).consumed_count(), 1);
    h.assert_recovery_equivalence();
    let full = recovery::full_replay(&h.store, &h.plan).unwrap();
    let tailed = recovery::checkpoint_tail_replay(&h.store, &h.plan, &h.plan_pin).unwrap();
    assert_eq!(
        SemanticStateProjection::of(&full.state),
        SemanticStateProjection::of(&tailed.state)
    );
    // Recovery consumed the signal exactly once.
    assert_eq!(MailboxView::of(&full.state).consumed_count(), 1);
}

/// Direction 35: command redelivery creates no extra journal fact and no
/// semantic movement.
#[test]
fn command_redelivery_creates_no_new_fact() {
    let mut h = boot(Scenario::Timeout);
    dispatch_and_sync(&mut h, &[]);
    let schedule = h
        .store
        .outbox()
        .entries
        .values()
        .find(|entry| entry.command_type == "ScheduleTimer")
        .expect("timer command")
        .command_id;
    let journal_before = h.store.journal().len();
    let projection_before = SemanticStateProjection::of(h.store.state());
    let (_delivery, ack) = af_interaction_runtime::fail_and_redeliver(
        &mut h.store,
        &h.fence,
        h.dispatch_gen,
        &mut h.handler,
        &schedule,
    );
    assert_eq!(ack, AckKind::Duplicate);
    assert_eq!(h.store.journal().len(), journal_before);
    assert_eq!(
        SemanticStateProjection::of(h.store.state()),
        projection_before
    );
}

/// Direction 36: writer takeover — the old fence is rejected.
#[test]
fn writer_takeover_rejects_stale_fence() {
    let mut h = boot(Scenario::AwaitRoot);
    let old_fence = h.fence.clone();
    let generation = h
        .store
        .acquire_ownership("owner-2")
        .expect("linearized takeover");
    assert_eq!(generation.0, 2);
    h.fence = h.store.current_fence().expect("new fence");
    let candidate = ingest(
        &h,
        signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
    )
    .unwrap();
    let order = h.offer_only(candidate);
    let error = h
        .store
        .admit_candidate(&old_fence, order)
        .expect_err("old owner fence rejected");
    assert!(matches!(error, af_durability::DurabilityError::StaleOwner));
    // The new owner still admits it.
    let seq = h.admit(order);
    assert!(seq >= 2);
}

/// Direction 37: handler process crash after durable acceptance — the
/// acceptance map survives (simulated handler-owned durable state), the
/// volatile timer table is rebuilt, ACK loss becomes a duplicate, and no
/// outcome is ever derived from an ACK.
#[test]
fn handler_crash_ack_is_never_outcome() {
    let mut h = boot(Scenario::Timeout);
    dispatch_and_sync(&mut h, &[]);
    let schedule = h
        .store
        .outbox()
        .entries
        .values()
        .find(|entry| entry.command_type == "ScheduleTimer")
        .expect("timer command")
        .command_id;
    // Volatile side state lost.
    h.timer.crash_reset();
    assert_eq!(h.timer.phase_of(TIMEOUT_TIMER_SLOT), None);
    // Handler durable acceptance survives: redelivery is a duplicate.
    let (_delivery, ack) = af_interaction_runtime::fail_and_redeliver(
        &mut h.store,
        &h.fence,
        h.dispatch_gen,
        &mut h.handler,
        &schedule,
    );
    assert_eq!(ack, AckKind::Duplicate);
    // Rebuild the volatile table (idempotent re-registration).
    h.timer
        .register(
            TIMEOUT_TIMER_SLOT,
            af_interaction_runtime::VirtualTime(100),
            h.dispatch_gen,
        )
        .expect("timer re-armed after recovery");
    // No TimerFired fact exists anywhere; ACK never moved semantics.
    assert!(
        !h.store
            .journal()
            .iter()
            .any(|event| event.event_type == "TimerFired")
    );
    assert_eq!(h.store.state().workflow_outcome, None);
}

/// Direction 38: invariants hold at every phase of a live timeout chain.
#[test]
fn invariants_hold_throughout_timeout_chain() {
    let mut h = boot(Scenario::Timeout);
    dispatch_and_sync(&mut h, &[]);
    af_interaction_runtime::check_all(&h.store).expect("armed");
    let flow = schedule_attempt(&mut h, TIMEOUT_CHILD_KEY);
    let (worker, envelope) = place_and_prepare(&mut h, &flow);
    let permit = run_started_barrier(&mut h, &flow, &worker, &envelope);
    execute_once(&mut h, &flow, &worker, &permit, &envelope);
    af_interaction_runtime::check_all(&h.store).expect("child executing");
    let fires = h.timer.advance(af_interaction_runtime::VirtualTime(100));
    h.submit_candidate(fires.into_iter().next().unwrap().candidate);
    // Timer win / COMPLETING is a legal intermediate state.
    af_interaction_runtime::check_all(&h.store).expect("completing");
    h.dispatch(&[]);
    complete_attempt(
        &mut h,
        &flow,
        af_reference_interpreter::TerminalOutcome::Cancelled,
        None,
        None,
    );
    af_interaction_runtime::check_all(&h.store).expect("closed");
}

/// Direction 39: unknown journal content fails closed during recovery.
#[test]
fn unknown_journal_event_fails_closed() {
    let mut h = boot(Scenario::Timeout);
    dispatch_and_sync(&mut h, &[]);
    let fires = h.timer.advance(af_interaction_runtime::VirtualTime(100));
    h.submit_candidate(fires.into_iter().next().unwrap().candidate);
    h.store
        .inject_durable_corruption_for_failpoint_tests(Corruption::UnknownJournalVariant {
            at_seq: 2,
        });
    let error =
        recovery::full_replay(&h.store, &h.plan).expect_err("unknown variant never skipped");
    assert!(format!("{error}").contains("unknown") || format!("{error}").contains("Unknown"));
}

/// Direction 40: competition carries no wall-clock input — the same explicit
/// VirtualTime produces identical candidates; only JournalSeq differentiates
/// the two winning orders.
#[test]
fn competition_does_not_depend_on_wall_clock() {
    let mut a = boot(Scenario::Timeout);
    let mut b = boot(Scenario::Timeout);
    dispatch_and_sync(&mut a, &[]);
    dispatch_and_sync(&mut b, &[]);
    let fire_a = a
        .timer
        .advance(af_interaction_runtime::VirtualTime(100))
        .into_iter()
        .next()
        .unwrap();
    let fire_b = b
        .timer
        .advance(af_interaction_runtime::VirtualTime(100))
        .into_iter()
        .next()
        .unwrap();
    // Same logical inputs → same candidate (no timestamp/clock field).
    assert_eq!(fire_a.candidate, fire_b.candidate);
    // Timer first.
    a.submit_candidate(fire_a.candidate);
    assert_eq!(
        a.store.state().workflow_outcome,
        Some(af_reference_interpreter::TerminalOutcome::TimedOut)
    );
    // Child first (same virtual fire time, later admission).
    run_attempt_success(&mut b, TIMEOUT_CHILD_KEY);
    b.dispatch(&[]);
    b.submit_candidate(fire_b.candidate);
    assert_eq!(
        b.store.state().workflow_outcome,
        Some(af_reference_interpreter::TerminalOutcome::Succeeded)
    );
}
