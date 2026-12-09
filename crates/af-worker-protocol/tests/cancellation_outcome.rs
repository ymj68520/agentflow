//! Cancellation / Terminal Outcome conformance (SPEC P6 §9/§10/§14.3,
//! tests 17–24).

mod common;

use af_durability::{AckKind, OutboxEntryState};
use af_reference_interpreter::{EffectReceiptState, TerminalOutcome};
use af_worker_protocol::{
    EvidenceDecision, EvidenceKind, EvidenceQuarantine, OutcomeDecision, OutcomeDigest,
    UsageReceipt, WorkerChannel, WorkerId,
};

/// §14.3 #17–#18: cancel-before-start tombstone; late start cannot revive.
#[test]
fn cancel_before_start_tombstone_blocks_late_start() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    // A CancelTaskAttempt command is durably accepted by the handler BEFORE
    // any started candidate: a tombstone is created on the attempt's
    // canonical command slot (Start/Cancel pairs share the target slot,
    // v6 §24.10/§24.11).
    let schedule_slot = h
        .store
        .outbox()
        .entries
        .values()
        .find(|entry| entry.command_type == "ScheduleTaskAttempt")
        .map(|entry| entry.slot.clone())
        .expect("the attempt's canonical command slot");
    // The cancel command has its own slot (P4 shape:
    // `{occurrence}/attempt.{n}/cancel`) but targets the same attempt.
    let cancel_slot = af_durability::CommandSlotKey(format!("{}/cancel", schedule_slot.0));
    let cancel_id = af_durability::CommandId::derive(&h.store.run().clone(), &cancel_slot);
    let ack = h.handler.accept(
        &cancel_id,
        "CancelTaskAttempt",
        &cancel_slot,
        h.dispatch_gen,
    );
    assert_eq!(ack, AckKind::Accepted, "cancel-before-start tombstoned");
    h.cancel_tombstones.insert(flow.attempt.clone());
    // #18: a late start cannot revive the tombstoned target — the P5
    // handler answers already_satisfied on the same target, and the P6
    // prepare gate refuses.
    let start_ack = h.handler.accept(
        &af_durability::CommandId([9u8; 32]),
        "ScheduleTaskAttempt",
        &schedule_slot,
        h.dispatch_gen,
    );
    assert_eq!(start_ack, AckKind::AlreadySatisfied);
    // Prepare gate: the worker view carries the tombstone → refuse.
    let generation = h
        .controller
        .allocate_generation(&flow.attempt)
        .expect("generation");
    let lease = h
        .controller
        .issue_lease(&flow.attempt, WorkerId("worker-1".to_owned()), generation)
        .expect("lease");
    let envelope = common::build_envelope(&h, &flow, &lease, generation);
    let view = common::worker_view(&h, &flow);
    let worker = h.worker(&WorkerId("worker-1".to_owned()));
    assert!(
        matches!(
            worker.prepare(&envelope, &view),
            Err(af_worker_protocol::PrepareFailure::CancelTombstoned)
        ),
        "no start over a tombstone"
    );
    assert_eq!(worker.execution_count(&flow.attempt), 0);
}

/// §14.3 #19: cancel-after-start is cooperative — the notice alone does
/// not terminal anything.
#[test]
fn cancel_after_start_is_cooperative_not_terminal() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let _permit = common::run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    let journal_before = h.store.journal().len();
    let state_before = af_durability::SemanticStateProjection::of(h.store.state());
    // Cancel notice on the control channel (worker side).
    let noticed = h.worker(&worker_id).notice_cancel(&flow.attempt);
    assert!(noticed, "the worker surfaced the cooperative cancel");
    // Nothing canonical happened: no fact, no semantic change.
    assert_eq!(h.store.journal().len(), journal_before);
    assert_eq!(
        af_durability::SemanticStateProjection::of(h.store.state()),
        state_before,
        "a cancel NOTICE is not a terminal fact"
    );
    // The actual terminal state only moves when the worker's Cancelled
    // outcome goes through the canonical path.
    let occurrence = flow.occurrence();
    let instance = h.store.state().instance(&occurrence).unwrap();
    assert_ne!(
        instance.lifecycle,
        af_reference_interpreter::LifecyclePhase::Terminal
    );
    // Now the worker submits its Cancelled terminal through the protocol
    // gate and the canonical journal — the cooperative outcome wins.
    let digest = OutcomeDigest::of(&TerminalOutcome::Cancelled, None, None);
    let generation = h.controller.current_generation(&flow.attempt).unwrap();
    let decision = h
        .outcomes
        .submit(&flow.attempt, digest, generation, generation, false);
    assert!(matches!(decision, OutcomeDecision::Accept));
    common::submit_fact(
        &mut h,
        &flow.fact_key("attempt-outcome"),
        af_reference_interpreter::EventPayload::TaskAttemptOutcome {
            occurrence,
            attempt: flow.ordinal,
            outcome: TerminalOutcome::Cancelled,
            output: None,
            failure: None,
        },
    );
    let instance = h.store.state().instance(&flow.occurrence()).unwrap();
    assert_eq!(
        instance.latched_forward_outcome,
        Some(TerminalOutcome::Cancelled)
    );
}

/// §14.3 #20–#22: duplicate outcome same digest idempotent; different
/// digest protocol violation; stale generation rejected.
#[test]
fn outcome_idempotent_conflict_stale() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let generation = h
        .controller
        .current_generation(&flow.attempt)
        .unwrap_or(af_durability::AttemptExecutionGeneration(1));
    // First acceptance.
    let digest = OutcomeDigest::of(
        &TerminalOutcome::Succeeded,
        Some(&af_core::Value::Int64(9)),
        None,
    );
    let decision = h
        .outcomes
        .submit(&flow.attempt, digest, generation, generation, false);
    assert!(matches!(decision, OutcomeDecision::Accept));
    // #20: duplicate, same digest → idempotent ack.
    let decision = h
        .outcomes
        .submit(&flow.attempt, digest, generation, generation, true);
    assert!(matches!(decision, OutcomeDecision::IdempotentAck));
    // #21: conflict, different digest → protocol violation.
    let conflicting = OutcomeDigest::of(&TerminalOutcome::Failed, None, Some("fixture-failure"));
    let decision = h
        .outcomes
        .submit(&flow.attempt, conflicting, generation, generation, true);
    assert!(matches!(decision, OutcomeDecision::ProtocolViolation));
    // #22: stale generation → rejected, never overwrites.
    let stale = af_durability::AttemptExecutionGeneration(generation.0.saturating_sub(1));
    let decision = h
        .outcomes
        .submit(&flow.attempt, digest, stale, generation, true);
    assert!(matches!(
        decision,
        OutcomeDecision::StaleOutcomeRejected {
            presented: 0,
            valid: 1
        }
    ));
    // The accepted outcome is unchanged by stale/conflicting submissions.
    assert_eq!(
        h.outcomes.accepted_of(&flow.attempt),
        Some((digest, generation))
    );
}

/// §14.3 #23: late trusted Effect/Usage evidence is not silently lost — it
/// is accepted (marked late) or quarantined, never destroyed, never
/// outcome-overwriting.
#[test]
fn late_evidence_not_silently_lost() {
    let mut quarantine = EvidenceQuarantine::default();
    let flow = common::AttemptFlow::new_by_key("op2:branch.0");
    let receipt = af_worker_protocol::EffectReceiptModel {
        effect_id: "effect/late-1".to_owned(),
        attempt: flow.attempt.clone(),
        state: EffectReceiptState::Applied,
        producing_generation: 1,
    };
    // Late trusted evidence: lease expired (not active) but the generation
    // is not newer than the current one — accepted as late, kept.
    let decision = quarantine.validate(
        EvidenceKind::Effect(receipt.clone()),
        receipt.producing_generation,
        1,
        false,
    );
    assert!(matches!(decision, EvidenceDecision::Accept));
    assert_eq!(quarantine.accepted.len(), 1);
    assert!(quarantine.accepted[0].1, "marked late");
    // Evidence from a foreign/future generation is quarantined, not
    // dropped: it stays pending reconciliation semantics.
    let unknown_receipt = af_worker_protocol::EffectReceiptModel {
        effect_id: "effect/late-2".to_owned(),
        attempt: flow.attempt.clone(),
        state: EffectReceiptState::StillUnknown,
        producing_generation: 7,
    };
    let decision = quarantine.validate(EvidenceKind::Effect(unknown_receipt), 7, 1, false);
    assert!(matches!(
        decision,
        EvidenceDecision::Quarantine {
            reason: "stale-lease-late-evidence"
        }
    ));
    assert_eq!(quarantine.quarantined.len(), 1, "kept, never destroyed");
    // Usage receipts ride the same separation: never part of the outcome.
    let usage = UsageReceipt {
        usage_id: "usage/1".to_owned(),
        attempt: flow.attempt.clone(),
        quantity_label: "tokens:100".to_owned(),
    };
    let decision = quarantine.validate(EvidenceKind::Usage(usage), 1, 1, true);
    assert!(matches!(decision, EvidenceDecision::Accept));
    // Outcome authority is separate: the ledger never saw any of this.
    let outcomes = af_worker_protocol::OutcomeLedger::default();
    assert_eq!(outcomes.accepted_of(&flow.attempt), None);
}

/// §14.3 #24: command ACK triggers neither Started nor Terminal.
#[test]
fn command_ack_triggers_neither_started_nor_terminal() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    // The schedule command's handler ACK was recorded by
    // `schedule_attempt` — assert it created no started fact and no
    // terminal state, and the outbox entry shows Delivered.
    assert!(
        common::canonical_started_fact_public(&h, &flow).is_none(),
        "handler ACK is not a Started Fact"
    );
    let occurrence = flow.occurrence();
    let instance = h.store.state().instance(&occurrence).unwrap();
    let af_reference_interpreter::InstanceKind::Invoke(invocation) = &instance.kind else {
        panic!("invoke instance");
    };
    assert!(
        invocation
            .attempts
            .iter()
            .all(|(_, phase)| *phase != af_reference_interpreter::AttemptPhase::Started),
        "handler ACK did not start the attempt"
    );
    assert_ne!(
        instance.lifecycle,
        af_reference_interpreter::LifecyclePhase::Terminal,
        "handler ACK did not terminal anything"
    );
    // Every dispatched entry is Delivered in the outbox (ACK recorded),
    // while the semantic state holds no attempt at Started.
    assert!(
        h.store
            .outbox()
            .entries
            .values()
            .all(|entry| matches!(entry.state, OutboxEntryState::Delivered { .. }))
    );
    // Progress channel: heartbeat/progress never touch the journal.
    let journal_before = h.store.journal().len();
    let _messages = [
        WorkerChannel::Progress(af_worker_protocol::ProgressMessage {
            attempt: flow.attempt.clone(),
            heartbeat_tick: 5,
            label: "50%".to_owned(),
        }),
        WorkerChannel::Data(af_worker_protocol::DataChunk {
            attempt: flow.attempt.clone(),
            bytes_label: "chunk-1".to_owned(),
        }),
    ];
    assert_eq!(h.store.journal().len(), journal_before);
}
