//! P7 Signal/Await tests (SPEC P7 §12.A, directions 1–10): early mailbox,
//! single-consumer at-most-once, correlation isolation, CancelWait ≠
//! DeleteSignal, ACK ≠ match, no implicit timeout, JournalSeq order.

mod common;

use af_core::Value;
use af_durability::{
    AppendOutcome, CommandId, CommandSlotKey, DedupeInput, DurabilityError, ExecutionEpoch,
    ExternalSemanticCandidate,
};
use af_interaction_runtime::{IngressRejection, MailboxView, SignalEnvelope, SignalIngress};
use af_ir::ComputationId;
use af_reference_interpreter::{
    ComputationOccurrence, EventPayload, InstanceKind, LifecyclePhase, TerminalOutcome,
};
use common::*;

fn root_await_occurrence() -> ComputationOccurrence {
    ComputationOccurrence::root(ComputationId::from_raw(1))
}

fn armed_wait(h: &Harness) -> bool {
    h.store
        .state()
        .instance(&root_await_occurrence())
        .is_some_and(|instance| matches!(&instance.kind, InstanceKind::Await(wait) if wait.armed))
}

/// Direction 1 (E2E §11.1 core): signal before the AWAIT exists is held in
/// the canonical mailbox and consumed directly at AWAIT entry — no ArmWait.
#[test]
fn early_signal_consumed_without_armwait() {
    let mut h = boot(Scenario::SequenceInvokeAwait);
    dispatch_and_sync(&mut h, &[]);
    let candidate = ingest(
        &h,
        signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
    )
    .expect("ingress accepts");
    h.submit_candidate(candidate);
    assert_eq!(MailboxView::of(h.store.state()).pending().count(), 1);

    run_attempt_success(&mut h, "op2:branch.0");

    let await_occ = occurrence_of_key("op3:branch.1");
    let instance = h.store.state().instance(&await_occ).expect("await exists");
    assert_eq!(instance.lifecycle, LifecyclePhase::Terminal);
    assert_eq!(
        instance.latched_forward_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    assert!(
        !h.store
            .outbox()
            .entries
            .values()
            .any(|entry| entry.command_type == "ArmWait"),
        "a matching early signal must skip arming"
    );
    let view = MailboxView::of(h.store.state());
    assert_eq!(view.consumed_count(), 1);
    assert_eq!(view.pending().count(), 0);
    h.assert_recovery_equivalence();
}

/// Direction 2: signal arriving after the wait armed wakes it normally.
#[test]
fn late_signal_wakes_armed_wait() {
    let mut h = boot(Scenario::AwaitRoot);
    let acked = h.dispatch(&[]);
    assert!(
        acked.iter().any(|record| record.command_type == "ArmWait"),
        "entering AWAIT with an empty mailbox arms the wait"
    );
    assert!(armed_wait(&h), "wait is ARMED in semantic state");
    assert_eq!(
        h.instance_lifecycle(&root_await_occurrence()),
        Some(LifecyclePhase::Active),
        "armed wait is suspended, not terminal"
    );

    let candidate = ingest(
        &h,
        signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
    )
    .unwrap();
    h.submit_candidate(candidate);

    let instance = h.store.state().instance(&root_await_occurrence()).unwrap();
    assert_eq!(instance.lifecycle, LifecyclePhase::Terminal);
    assert_eq!(
        instance.latched_forward_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    assert_eq!(MailboxView::of(h.store.state()).consumed_count(), 1);
    h.assert_recovery_equivalence();
}

/// Direction 3: the same signal redelivered is deduped (same EventKey +
/// dedupe digest) and the mailbox consumes it at most once.
#[test]
fn duplicate_signal_consumed_once() {
    let mut h = boot(Scenario::AwaitRoot);
    h.dispatch(&[]);
    let envelope = signal_envelope("interaction-1", Value::String("wake".into()), "scope/root");
    // Both candidates are produced while the run is still active; the second
    // is the exact redelivery (same EventKey + dedupe digest).
    let first = ingest(&h, envelope.clone()).unwrap();
    let redelivered = ingest(&h, envelope).unwrap();
    let seq = h.submit_candidate(first);
    let order = h.offer_only(redelivered);
    let outcome = h
        .store
        .admit_candidate(&h.fence, order)
        .expect("dedupe classification");
    assert!(
        matches!(outcome, AppendOutcome::Duplicate { journal_seq } if journal_seq == seq),
        "redelivery is the same fact, not a new one: {outcome:?}"
    );
    let view = MailboxView::of(h.store.state());
    assert_eq!(view.entries().count(), 1);
    assert_eq!(view.consumed_count(), 1);
    // Replay never double-consumes.
    h.assert_recovery_equivalence();
}

/// Direction 4: two distinct signals with the SAME correlation — the
/// earliest JournalSeq is consumed, the other remains pending (one consumer).
#[test]
fn same_correlation_two_signals_first_journal_seq_wins() {
    let mut h = boot(Scenario::AwaitRoot);
    h.dispatch(&[]);
    let first = ingest(
        &h,
        signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
    )
    .unwrap();
    let second = ingest(
        &h,
        signal_envelope("interaction-2", Value::String("wake".into()), "scope/root"),
    )
    .unwrap();
    let seq1 = h.submit_candidate(first);
    h.submit_candidate(second);

    let view = MailboxView::of(h.store.state());
    let consumed: Vec<_> = view.entries().filter(|signal| signal.consumed).collect();
    assert_eq!(consumed.len(), 1);
    assert_eq!(consumed[0].journal_seq, seq1);
    assert_eq!(view.pending().count(), 1);
}

/// Direction 4 (conflict): same EventKey with an incompatible dedupe digest
/// fails closed — never last-write-wins.
#[test]
fn same_event_key_different_dedupe_conflicts() {
    let mut h = boot(Scenario::AwaitRoot);
    h.dispatch(&[]);
    let first = ExternalSemanticCandidate {
        run_id: RUN_ID.to_owned(),
        source: "test".to_owned(),
        target: String::new(),
        execution_epoch: ExecutionEpoch(0),
        event_key: "signal/conflicting".to_owned(),
        payload: EventPayload::SignalAccepted {
            correlation: Value::String("wake".into()),
        },
        dedupe: DedupeInput("digest/a".to_owned()),
    };
    let _seq = h.submit_candidate(first);
    let conflicting = ExternalSemanticCandidate {
        run_id: RUN_ID.to_owned(),
        source: "test".to_owned(),
        target: String::new(),
        execution_epoch: ExecutionEpoch(0),
        event_key: "signal/conflicting".to_owned(),
        payload: EventPayload::SignalAccepted {
            correlation: Value::String("wake-different".into()),
        },
        dedupe: DedupeInput("digest/b".to_owned()),
    };
    let order = h.offer_only(conflicting);
    let error = h
        .store
        .admit_candidate(&h.fence, order)
        .expect_err("same key + different digest must conflict");
    assert!(
        matches!(error, DurabilityError::EventKeyConflict { .. }),
        "{error:?}"
    );
}

/// Direction 5: unauthenticated signals, wrong run, wrong epoch, bad
/// correlation/type/target are all rejected before ingress.
#[test]
fn untrusted_or_misrouted_signals_rejected() {
    let mut h = boot(Scenario::AwaitRoot);
    h.dispatch(&[]);
    let mut untrusted_auth = af_interaction_runtime::FakeAuthenticator::new();
    untrusted_auth.trust(&af_interaction_runtime::InteractionId(
        "someone-else".to_owned(),
    ));
    let mut ingress = SignalIngress::new();
    let envelope = signal_envelope("interaction-1", Value::String("wake".into()), "scope/root");
    let error = ingress
        .ingest(&h.store, &untrusted_auth, &h.validator, envelope.clone())
        .expect_err("unauthenticated");
    assert!(matches!(error, IngressRejection::Unauthenticated { .. }));

    let mut wrong_run = envelope.clone();
    wrong_run.run_id = "run-OTHER".to_owned();
    assert!(matches!(
        ingest(&h, wrong_run),
        Err(IngressRejection::UnknownRun { .. })
    ));

    let mut wrong_epoch = envelope.clone();
    wrong_epoch.epoch = ExecutionEpoch(1);
    assert!(matches!(
        ingest(&h, wrong_epoch),
        Err(IngressRejection::EpochMismatch { .. })
    ));

    let mut bad_type = envelope.clone();
    bad_type.signal_type = "not.registered".to_owned();
    assert!(matches!(
        ingest(&h, bad_type),
        Err(IngressRejection::SignalTypeNotAllowed { .. })
    ));

    let mut empty_target = envelope.clone();
    empty_target.logical_target = String::new();
    assert!(matches!(
        ingest(&h, empty_target),
        Err(IngressRejection::EmptyLogicalTarget)
    ));

    let bad_payload = SignalEnvelope {
        payload_ref: String::new(),
        ..envelope
    };
    assert!(matches!(
        ingest(&h, bad_payload),
        Err(IngressRejection::PayloadSchemaRejected)
    ));
    // Nothing reached the journal or mailbox.
    assert_eq!(h.store.journal().len(), 1);
    assert_eq!(MailboxView::of(h.store.state()).entries().count(), 0);
}

/// Direction 6: CancelWait does not delete an accepted signal, and the wait
/// handler target carries a durable cancel tombstone.
#[test]
fn cancel_wait_keeps_signal_and_tombstones_target() {
    let mut h = boot(Scenario::AwaitRoot);
    h.dispatch(&[]);
    // A signal that does NOT match this wait's correlation.
    let other = ingest(
        &h,
        signal_envelope("interaction-2", Value::String("other".into()), "scope/root"),
    )
    .unwrap();
    h.submit_candidate(other);
    // Cancel the whole run: the sweep emits CancelWait for the armed wait.
    h.submit_fact("run-cancel", EventPayload::RunCancelRequested);
    let acked = h.dispatch(&[]);
    assert!(
        acked
            .iter()
            .any(|record| record.command_type == "CancelWait"),
        "CancelWait command dispatched"
    );
    let instance = h.store.state().instance(&root_await_occurrence()).unwrap();
    assert!(
        instance.cancel_requested,
        "cancel request is cooperative state"
    );
    // The accepted signal is still in the mailbox (CancelWait ≠ DeleteSignal).
    let view = MailboxView::of(h.store.state());
    assert_eq!(view.entries().count(), 1);
    assert_eq!(view.pending().count(), 1);
    // The wait target is tombstoned: a late ArmWait with a fresh (redelivery
    // generation) command id but the SAME target slot is AlreadySatisfied
    // and cannot revive it.
    let late_id = CommandId([42u8; 32]);
    let ack = h.handler.accept(
        &late_id,
        "ArmWait",
        &CommandSlotKey("op1:/wait".to_owned()),
        h.dispatch_gen,
    );
    assert_eq!(ack, af_durability::AckKind::AlreadySatisfied);
    h.assert_recovery_equivalence();
}

/// Direction 7: an ArmWait ACK proves acceptance only — not a match and not
/// completion.
#[test]
fn wait_ack_is_not_a_match() {
    let mut h = boot(Scenario::AwaitRoot);
    let acked = h.dispatch(&[]);
    assert!(
        acked.iter().any(|record| record.command_type == "ArmWait"
            && record.ack == af_durability::AckKind::Accepted)
    );
    assert_eq!(
        h.instance_lifecycle(&root_await_occurrence()),
        Some(LifecyclePhase::Active)
    );
    assert_eq!(h.store.state().workflow_outcome, None);
}

/// Direction 8: AWAIT has no implicit timeout — advancing virtual time
/// changes nothing and no ScheduleTimer command exists for a bare wait.
#[test]
fn await_has_no_implicit_timeout() {
    let mut h = boot(Scenario::AwaitRoot);
    h.dispatch(&[]);
    assert!(
        h.timer
            .due_slots(af_interaction_runtime::VirtualTime(10_000_000_000))
            .is_empty(),
        "no timer exists for an AWAIT"
    );
    assert!(
        !h.store
            .outbox()
            .entries
            .values()
            .any(|entry| entry.command_type == "ScheduleTimer"),
        "AWAIT emits no timer"
    );
    assert_eq!(
        h.instance_lifecycle(&root_await_occurrence()),
        Some(LifecyclePhase::Active)
    );
}

/// Direction 9: mailbox consumption follows JournalSeq, not arrival order —
/// both signals accepted before the AWAIT; the earliest seq is consumed.
#[test]
fn mailbox_consumes_in_journal_seq_order() {
    let mut h = boot(Scenario::SequenceInvokeAwait);
    dispatch_and_sync(&mut h, &[]);
    let one = ingest(
        &h,
        signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
    )
    .unwrap();
    let two = ingest(
        &h,
        signal_envelope("interaction-2", Value::String("wake".into()), "scope/root"),
    )
    .unwrap();
    let seq_one = h.submit_candidate(one);
    h.submit_candidate(two);
    run_attempt_success(&mut h, "op2:branch.0");
    let view = MailboxView::of(h.store.state());
    let consumed: Vec<_> = view.entries().filter(|signal| signal.consumed).collect();
    assert_eq!(consumed.len(), 1);
    assert_eq!(consumed[0].journal_seq, seq_one);
    let pending: Vec<_> = view.pending().collect();
    assert_eq!(pending.len(), 1);
    assert!(view.is_canonically_ordered());
    h.assert_recovery_equivalence();
}

/// Direction 10: replay and checkpoint recovery do not re-consume a signal.
#[test]
fn recovery_does_not_reconsume_signal() {
    let mut h = boot(Scenario::SequenceInvokeAwait);
    dispatch_and_sync(&mut h, &[]);
    let one = ingest(
        &h,
        signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
    )
    .unwrap();
    h.submit_candidate(one);
    h.checkpoint();
    run_attempt_success(&mut h, "op2:branch.0");
    let view = MailboxView::of(h.store.state());
    assert_eq!(view.consumed_count(), 1);
    assert_eq!(view.pending().count(), 0);
    h.assert_recovery_equivalence();
    let full = af_durability::recovery::full_replay(&h.store, &h.plan).expect("full replay");
    let replay_view = MailboxView::of(&full.state);
    assert_eq!(
        replay_view.consumed_count(),
        1,
        "replay consumes at most once"
    );
}
