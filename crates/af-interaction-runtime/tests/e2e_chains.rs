//! P7 end-to-end chains across P4/P5/P6/P7 (SPEC P7 §11):
//! 1. Early Signal → Await success (11 steps).
//! 2. Timer → TIMEOUT → live-attempt child closure (14 steps).
//! 3. CALL_SUBFLOW → ChildExecution lifecycle (12 steps).
//! 4. Safe-block failure chain: tombstone, stale fence, ACK loss.
//!
//! Every canonical movement goes through the P5 gate; services emit
//! candidates only. Each chain ends with full-replay == checkpoint+tail ==
//! committed pointer.

mod common;

use af_core::Value;
use af_durability::{AckKind, CommandDispatchGeneration};
use af_interaction_runtime::MailboxView;
use af_reference_interpreter::{InstanceKind, LifecyclePhase, TerminalOutcome};
use common::*;

/// §11.1 Early Signal → Await.
#[test]
fn chain_1_early_signal_await() {
    let mut h = boot(Scenario::SequenceInvokeAwait);

    // 1. Legal run (RunStarted at seq 1).
    assert_eq!(h.store.journal().first().unwrap().event_type, "RunStarted");
    // 2. Handler accepts the preparation command; no await exists yet.
    dispatch_and_sync(&mut h, &[]);
    // 3. External signal through the trusted ingress (auth → validate →
    // normalize → candidate).
    let candidate = ingest(
        &h,
        signal_envelope("interaction-1", Value::String("wake".into()), "scope/root"),
    )
    .expect("trusted signal");
    // 4–5. Canonical acceptance as SignalAccepted (AWAIT not yet expanded).
    let seq = h.submit_candidate(candidate);
    assert!(seq >= 2);
    assert_eq!(MailboxView::of(h.store.state()).pending().count(), 1);
    h.checkpoint();

    // 6–8. INVOKE A runs through the full P6 Started Barrier and completes;
    // the sequence expands AWAIT, which consumes the mailbox signal
    // directly — no ArmWait command is ever created.
    run_attempt_success(&mut h, "op2:branch.0");
    assert!(
        !h.store
            .outbox()
            .entries
            .values()
            .any(|entry| entry.command_type == "ArmWait"),
        "an early signal must be consumed without ArmWait"
    );

    // 9. Workflow advances to the next computation (sequence closes).
    let await_occ = occurrence_of_key("op3:branch.1");
    let instance = h.store.state().instance(&await_occ).unwrap();
    assert_eq!(instance.lifecycle, LifecyclePhase::Terminal);
    assert_eq!(
        instance.latched_forward_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    // 10. Single consumption.
    assert_eq!(MailboxView::of(h.store.state()).consumed_count(), 1);
    // 11. Full replay == checkpoint+tail == committed pointer.
    h.assert_recovery_equivalence();
    af_interaction_runtime::check_all(&h.store).expect("all invariants");
}

/// §11.2 Timer wins TIMEOUT against a live started child; parent stays
/// COMPLETING until child cleanup, then terminals TimedOut.
#[test]
fn chain_2_timer_wins_timeout_child_closure() {
    let mut h = boot(Scenario::Timeout);

    // 1–3. ScheduleTimer committed and durably accepted; timer active.
    dispatch_and_sync(&mut h, &[]);
    assert_eq!(
        h.timer.phase_of(TIMEOUT_TIMER_SLOT),
        Some(af_interaction_runtime::TimerPhase::Active)
    );
    // 4–5. Child prepare + start via the P6 barrier; exactly one execution.
    let flow = schedule_attempt(&mut h, TIMEOUT_CHILD_KEY);
    let (worker_id, envelope) = place_and_prepare(&mut h, &flow);
    let permit = run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    execute_once(&mut h, &flow, &worker_id, &permit, &envelope);
    assert_eq!(h.worker(&worker_id).execution_count(&flow.attempt), 1);
    h.checkpoint();

    // 6–7. TimerFired candidate admitted canonically while child active.
    let fires = h.timer.advance(af_interaction_runtime::VirtualTime(100));
    assert_eq!(fires.len(), 1);
    h.submit_candidate(fires.into_iter().next().unwrap().candidate);

    // 8. Forward outcome latched TimedOut; parent still COMPLETING.
    let root =
        af_reference_interpreter::ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    let root_instance = h.store.state().instance(&root).unwrap();
    assert_eq!(
        root_instance.latched_forward_outcome,
        Some(TerminalOutcome::TimedOut)
    );
    assert_eq!(root_instance.lifecycle, LifecyclePhase::Completing);
    assert_eq!(h.store.state().workflow_outcome, None);

    // 9–11. Cooperative CancelTaskAttempt; ACK is not terminal.
    let acks = h.dispatch(&[]);
    assert!(
        acks.iter()
            .any(|record| record.command_type == "CancelTaskAttempt"
                && record.ack == AckKind::Accepted),
        "{acks:?}"
    );
    assert_eq!(h.store.state().workflow_outcome, None);
    assert_eq!(
        h.worker(&worker_id).execution_count(&flow.attempt),
        1,
        "no retry"
    );

    // 12–13. Child terminal Cancelled → closure → parent terminal TimedOut.
    complete_attempt(&mut h, &flow, TerminalOutcome::Cancelled, None, None);
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::TimedOut)
    );
    assert_eq!(h.worker(&worker_id).execution_count(&flow.attempt), 1);
    h.checkpoint();

    // 14. Deterministic recovery.
    h.assert_recovery_equivalence();
    af_interaction_runtime::check_all(&h.store).expect("all invariants");
}

/// §11.3 CALL_SUBFLOW owned child boundary.
#[test]
fn chain_3_call_subflow_lifecycle() {
    let mut h = boot(Scenario::Subflow);

    // 1–3. StartChildExecution committed and ACKed — parent does NOT believe
    // the child runs.
    let acks = h.dispatch(&[]);
    sync_services(&mut h, &acks);
    assert!(
        acks.iter()
            .any(|record| record.command_type == "StartChildExecution")
    );
    assert!(
        !h.store
            .journal()
            .iter()
            .any(|event| event.event_type == "ChildStarted")
    );
    let root =
        af_reference_interpreter::ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    let before = h.store.state().instance(&root).unwrap();
    assert_eq!(before.lifecycle, LifecyclePhase::Active);

    // 4–6. ChildStarted canonical fact → started.
    let seq = submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    assert!(seq >= 2);
    let InstanceKind::CallSubflow(state) = &h.store.state().instance(&root).unwrap().kind else {
        panic!("call_subflow kind");
    };
    assert_eq!(state.phase, af_reference_interpreter::ChildPhase::Started);

    // 7–10. Child terminal Succeeded → parent receives result and closes.
    submit_child_terminal(&mut h, SUBFLOW_CHILD_RUN, TerminalOutcome::Succeeded, None);
    assert_eq!(
        h.store.state().instance(&root).unwrap().lifecycle,
        LifecyclePhase::Terminal
    );
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    assert_eq!(
        h.children
            .active_owned_children(&h.run(), SUBFLOW_CHILD_RUN),
        0,
        "owned-child closure"
    );

    // 11–12. Recovery equivalence + invariants.
    h.checkpoint();
    h.assert_recovery_equivalence();
    af_interaction_runtime::check_all(&h.store).expect("all invariants");
}

/// Failure chain: cancel-before-start tombstone blocks a late child start;
/// stale dispatch fence rejected; ACK loss redelivery is a duplicate with
/// zero extra semantic facts; foreign signal rejected.
#[test]
fn chain_4_failure_tombstone_stale_redelivery() {
    let mut h = boot(Scenario::Subflow);

    // Cancel lands before StartChildExecution is delivered.
    let cancel_slot = af_durability::CommandSlotKey(format!("{SUBFLOW_CHILD_RUN}/child/cancel"));
    let cancel_id = af_durability::CommandId::derive(&h.run(), &cancel_slot);
    let cancel_ack = h.handler.accept(
        &cancel_id,
        "CancelChildExecution",
        &cancel_slot,
        h.dispatch_gen,
    );
    assert_eq!(cancel_ack, AckKind::Accepted);
    h.children
        .record_cancel_tombstone(&h.run(), SUBFLOW_CHILD_RUN, SUBFLOW_CHILD_RUN);

    // Late start delivery through a gen-9 dispatcher: AlreadySatisfied; no
    // child start candidate can be produced.
    let schedule_id = h
        .store
        .outbox()
        .entries
        .values()
        .find(|entry| entry.command_type == "StartChildExecution")
        .expect("start entry")
        .command_id;
    let entry = h.store.outbox().entries.get(&schedule_id).unwrap().clone();
    let delivery = match h
        .store
        .dispatch_command(&h.fence, CommandDispatchGeneration(9), &schedule_id)
        .expect("gen 9 claims")
    {
        af_durability::DispatchOutcome::Dispatched(delivery) => delivery,
        af_durability::DispatchOutcome::Duplicate { .. } => panic!("first delivery"),
    };
    let ack = h.handler.accept(
        &schedule_id,
        entry.command_type,
        &entry.slot,
        CommandDispatchGeneration(9),
    );
    assert_eq!(
        ack,
        AckKind::AlreadySatisfied,
        "late start behind tombstone"
    );
    h.store
        .ack_delivery(&h.fence, delivery.delivery_id, ack)
        .expect("ack");
    let error = h
        .children
        .started_candidate(&h.run(), SUBFLOW_CHILD_RUN)
        .expect_err("tombstone blocks the late start");
    assert!(matches!(
        error,
        af_interaction_runtime::ChildRuntimeError::Tombstoned { .. }
    ));

    // A stale gen-8 dispatcher is rejected by the gen-9 watermark.
    let stale = h
        .store
        .dispatch_command(&h.fence, CommandDispatchGeneration(8), &schedule_id)
        .expect_err("stale fence rejected");
    assert!(matches!(
        stale,
        af_durability::DurabilityError::StaleDispatch {
            presented: 8,
            watermark: 9
        }
    ));

    // ACK loss after durable handler acceptance: redelivery answers
    // `duplicate` and creates no new work.
    let (_delivery, ack) = af_interaction_runtime::fail_and_redeliver(
        &mut h.store,
        &h.fence,
        CommandDispatchGeneration(9),
        &mut h.handler,
        &schedule_id,
    );
    assert_eq!(ack, AckKind::Duplicate);

    // Zero ChildStarted facts exist anywhere.
    assert!(
        !h.store
            .journal()
            .iter()
            .any(|event| event.event_type == "ChildStarted")
    );
    assert_eq!(h.store.state().workflow_outcome, None);

    // Foreign signal cannot enter.
    let foreign = signal_envelope("interaction-1", Value::String("wake".into()), "scope/root");
    let mut foreign = foreign;
    foreign.run_id = "run-OTHER".to_owned();
    let mut ingress = af_interaction_runtime::SignalIngress::new();
    assert!(
        ingress
            .ingest(&h.store, &h.auth, &h.validator, foreign)
            .is_err()
    );
    af_interaction_runtime::check_all(&h.store).expect("invariants hold on the safe block");
}
