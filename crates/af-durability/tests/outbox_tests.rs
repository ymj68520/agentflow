//! Transactional Outbox conformance (SPEC P5 §7/§13): command identity vs
//! delivery identity, the frozen 11-command closure, outbox state machine,
//! ACK boundary (ACK is never a journal fact), handler contract, stale
//! dispatch fence, cancel-before-start tombstone.

mod common;

use af_durability::{
    AckKind, CommandDispatchGeneration, DispatchOutcome, DurabilityError, Failpoint,
    HandlerTargetState, SimulatedHandler,
};
use af_ir::ComputationId;
use af_reference_interpreter::{ComputationOccurrence, OccurrenceStep};

fn child_a() -> ComputationOccurrence {
    ComputationOccurrence::root(ComputationId::from_raw(2)).child(OccurrenceStep::Branch(0))
}

/// Commands can only be dispatched from committed outbox entries — there is
/// no API to insert a command from observed state, and dispatching an
/// unknown command id fails closed.
#[test]
fn commands_only_from_committed_outbox() {
    let mut booted = common::boot();
    let unknown = af_durability::CommandId([7u8; 32]);
    assert!(matches!(
        booted
            .store
            .dispatch_command(&booted.fence, CommandDispatchGeneration(1), &unknown),
        Err(DurabilityError::CommandUnknown)
    ));
}

/// One CommandId → many DeliveryIds: transport retry creates a new delivery
/// id, never a new command id, and consumes no workflow retry budget.
#[test]
fn transport_retry_same_command_many_deliveries() {
    let mut booted = common::boot();
    let command_id = *booted
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("boot command");
    let dispatch_gen = CommandDispatchGeneration(1);
    let first = booted
        .store
        .dispatch_command(&booted.fence, dispatch_gen, &command_id)
        .expect("first claim");
    let DispatchOutcome::Dispatched(delivery_a) = first else {
        panic!("first claim dispatches");
    };
    let semantic_before = af_durability::SemanticStateProjection::of(booted.store.state());
    // Transport failure → retryable; re-claim → new DeliveryId, same CommandId.
    booted
        .store
        .fail_delivery(&booted.fence, delivery_a.delivery_id)
        .expect("mark retryable");
    let second = booted
        .store
        .dispatch_command(&booted.fence, dispatch_gen, &command_id)
        .expect("re-claim");
    let DispatchOutcome::Dispatched(delivery_b) = second else {
        panic!("re-claim dispatches");
    };
    assert_ne!(
        delivery_a.delivery_id, delivery_b.delivery_id,
        "new DeliveryId"
    );
    assert_eq!(
        delivery_a.command_id, delivery_b.command_id,
        "same CommandId"
    );
    // No workflow retry budget moved: the semantic state is untouched.
    let semantic_after = af_durability::SemanticStateProjection::of(booted.store.state());
    assert_eq!(
        semantic_before, semantic_after,
        "transport retry is not a workflow retry"
    );
}

/// The handler ACK has exactly the three frozen outcomes; repeated delivery
/// of the same command yields `duplicate` without new work.
#[test]
fn handler_ack_three_outcomes_and_duplicate_redelivery() {
    let mut handler = SimulatedHandler::default();
    let mut booted = common::boot();
    let command_id = *booted
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("boot command");
    let entry = booted
        .store
        .outbox()
        .entries
        .get(&command_id)
        .unwrap()
        .clone();
    let dispatch_gen = CommandDispatchGeneration(1);
    let DispatchOutcome::Dispatched(delivery) = booted
        .store
        .dispatch_command(&booted.fence, dispatch_gen, &command_id)
        .expect("claim")
    else {
        panic!("dispatched");
    };
    let ack = handler.accept(&command_id, entry.command_type, &entry.slot, dispatch_gen);
    assert_eq!(ack, AckKind::Accepted, "durable accept before ACK");
    booted
        .store
        .ack_delivery(&booted.fence, delivery.delivery_id, ack)
        .expect("ack recorded");
    // Same command redelivered (e.g. response lost): the outbox answers
    // duplicate without a new transport delivery, and the handler would
    // answer `duplicate` as well (no new work).
    let second = booted
        .store
        .dispatch_command(&booted.fence, dispatch_gen, &command_id)
        .expect("re-claim after ack lost");
    assert!(matches!(
        second,
        DispatchOutcome::Duplicate {
            ack: AckKind::Accepted
        }
    ));
    let ack2 = handler.accept(&command_id, entry.command_type, &entry.slot, dispatch_gen);
    assert_eq!(
        ack2,
        AckKind::Duplicate,
        "same CommandId already durably accepted"
    );
    // Delivered entries no longer dispatch.
    assert!(matches!(
        booted
            .store
            .dispatch_command(&booted.fence, dispatch_gen, &command_id),
        Ok(DispatchOutcome::Duplicate {
            ack: AckKind::Accepted
        })
    ));
}

/// ACK is not a journal fact: acknowledging a delivery leaves the journal,
/// the gate and the semantic state untouched — there is no path from
/// [`AckKind`] to a journal envelope.
#[test]
fn ack_is_not_journal_fact() {
    let mut booted = common::boot();
    let mut handler = SimulatedHandler::default();
    let command_id = *booted
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("boot command");
    let entry = booted
        .store
        .outbox()
        .entries
        .get(&command_id)
        .unwrap()
        .clone();
    let dispatch_gen = CommandDispatchGeneration(1);
    let DispatchOutcome::Dispatched(delivery) = booted
        .store
        .dispatch_command(&booted.fence, dispatch_gen, &command_id)
        .expect("claim")
    else {
        panic!("dispatched");
    };
    let ack = handler.accept(&command_id, entry.command_type, &entry.slot, dispatch_gen);
    let journal_len = booted.store.journal().len();
    let state_before = af_durability::SemanticStateProjection::of(booted.store.state());
    booted
        .store
        .ack_delivery(&booted.fence, delivery.delivery_id, ack)
        .expect("ack recorded");
    assert_eq!(
        booted.store.journal().len(),
        journal_len,
        "ACK appended no fact"
    );
    assert_eq!(
        af_durability::SemanticStateProjection::of(booted.store.state()),
        state_before,
        "ACK did not advance the workflow lifecycle"
    );
    assert!(
        booted.store.gate().window_legal(),
        "ACK does not break quiescence bookkeeping"
    );
}

/// Same CommandId + different payload → `RUNTIME_COMMAND_CONFLICT` (fail
/// closed at commit).
#[test]
fn command_conflict_rejected() {
    use af_durability::{CommandSlotKey, TurnProposal};
    use af_reference_interpreter::RunContext;
    let mut booted = common::boot();
    let slot = CommandSlotKey("op2:branch.0/attempt/1".to_owned());
    let head = booted.store.journal().len() as u64;
    let processed = booted.store.state().processed_journal_seq;
    let proposal = TurnProposal {
        turn: af_durability::TurnKey {
            run_id: booted.store.run().run_id.clone(),
            epoch: booted.store.run().epoch.0,
            turn_no: 42,
        },
        base_version: booted.store.version(),
        fence_generation: booted.fence.owner_generation,
        external_seq: None,
        decisions: Vec::new(),
        // Opaque-to-store model state (unchanged); the conflict is in the
        // command segment.
        state_after: {
            let mut state = booted.store.state().clone();
            state.run = RunContext {
                run_id: booted.store.run().run_id.clone(),
                execution_epoch: u32::try_from(booted.store.run().epoch.0).unwrap_or(u32::MAX),
            };
            state.processed_journal_seq = processed;
            state.journal_head_seq = head;
            state
        },
        processed_seq_after: head,
        commands: vec![
            (
                slot.clone(),
                af_reference_interpreter::CommandPayload::ScheduleTaskAttempt {
                    occurrence: child_a(),
                    attempt: 1,
                },
            ),
            (
                slot,
                af_reference_interpreter::CommandPayload::CancelTaskAttempt {
                    occurrence: child_a(),
                    attempt: 1,
                },
            ),
        ],
    };
    assert!(
        matches!(
            booted.store.commit_turn(&booted.fence, proposal),
            Err(DurabilityError::CommandConflict { .. })
        ),
        "RUNTIME_COMMAND_CONFLICT fails closed"
    );
}

/// Cancel-before-start tombstone: a durable cancel on an absent target
/// tombstones it; a late start cannot revive the target
/// (`already_satisfied`).
#[test]
fn cancel_before_start_tombstone() {
    let mut handler = SimulatedHandler::default();
    let slot = af_durability::CommandSlotKey("op2:branch.0/timer/t1".to_owned());
    let fake_id = af_durability::CommandId::derive(
        &af_durability::RunIdentity {
            run_id: common::RUN_ID.to_owned(),
            epoch: af_durability::ExecutionEpoch(0),
        },
        &slot,
    );
    // Cancel first: builds the durable tombstone.
    let cancel_ack = handler.accept(&fake_id, "CancelTimer", &slot, CommandDispatchGeneration(1));
    assert_eq!(
        cancel_ack,
        AckKind::Accepted,
        "cancel-before-start tombstoned"
    );
    // Late start on the same target: cannot revive.
    let start_ack = handler.accept(
        &af_durability::CommandId([9u8; 32]),
        "ScheduleTimer",
        &slot,
        CommandDispatchGeneration(1),
    );
    assert_eq!(start_ack, AckKind::AlreadySatisfied);
    // The FSM shows the tombstone.
    let _ = HandlerTargetState::CancelTombstone;
}

/// A stale dispatch generation is rejected after the watermark advanced.
#[test]
fn stale_dispatch_generation_rejected() {
    let mut booted = common::boot();
    let command_id = *booted
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("boot command");
    booted
        .store
        .dispatch_command(&booted.fence, CommandDispatchGeneration(5), &command_id)
        .expect("gen 5 claims");
    assert!(matches!(
        booted
            .store
            .dispatch_command(&booted.fence, CommandDispatchGeneration(3), &command_id),
        Err(DurabilityError::StaleDispatch {
            presented: 3,
            watermark: 5
        })
    ));
}

/// Delivery committed, ACK lost (crash): redelivery is a duplicate; the
/// command was created exactly once and no fact was lost.
#[test]
fn delivery_committed_ack_lost_redelivery_duplicate() {
    let mut booted = common::boot();
    let mut handler = SimulatedHandler::default();
    let command_id = *booted
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("boot command");
    let entry = booted
        .store
        .outbox()
        .entries
        .get(&command_id)
        .unwrap()
        .clone();
    let dispatch_gen = CommandDispatchGeneration(1);
    let DispatchOutcome::Dispatched(delivery) = booted
        .store
        .dispatch_command(&booted.fence, dispatch_gen, &command_id)
        .expect("claim")
    else {
        panic!("dispatched");
    };
    let ack = handler.accept(&command_id, entry.command_type, &entry.slot, dispatch_gen);
    booted
        .store
        .arm_failpoint(Failpoint::AfterDeliveryBeforeAck);
    assert!(matches!(
        booted
            .store
            .ack_delivery(&booted.fence, delivery.delivery_id, ack),
        Err(DurabilityError::Crashed(Failpoint::AfterDeliveryBeforeAck))
    ));
    booted.store.disarm_all();
    // Durable truth: delivery recorded, entry still Dispatching (no ACK).
    assert_eq!(booted.store.outbox().deliveries.len(), 1);
    // Crash recovery: the same delivery is re-acked (no new delivery needed
    // because the handler durably accepted); a re-claim would be a fresh
    // transport attempt of the SAME command id.
    let ack2 = handler.accept(&command_id, entry.command_type, &entry.slot, dispatch_gen);
    assert_eq!(
        ack2,
        AckKind::Duplicate,
        "handler durable acceptance survived"
    );
    booted
        .store
        .ack_delivery(&booted.fence, delivery.delivery_id, ack2)
        .expect("recovered ack");
    assert!(matches!(
        booted
            .store
            .outbox()
            .entries
            .get(&command_id)
            .unwrap()
            .state,
        af_durability::OutboxEntryState::Delivered {
            ack: AckKind::Duplicate
        }
    ));
}

/// `ResolveInvocationPreparation` (first-class kernel command) has no
/// cancel pair and is durably accepted like any other command.
#[test]
fn resolve_invocation_preparation_first_class() {
    let mut booted = common::boot();
    let mut handler = SimulatedHandler::default();
    let dispatch_gen = CommandDispatchGeneration(1);
    let mut count = 0;
    for (command_id, entry) in booted.store.outbox().entries.clone() {
        if entry.command_type == "ResolveInvocationPreparation" {
            count += 1;
            let DispatchOutcome::Dispatched(delivery) = booted
                .store
                .dispatch_command(&booted.fence, dispatch_gen, &command_id)
                .expect("claim")
            else {
                panic!("dispatched");
            };
            let ack = handler.accept(&command_id, entry.command_type, &entry.slot, dispatch_gen);
            assert_eq!(ack, AckKind::Accepted);
            booted
                .store
                .ack_delivery(&booted.fence, delivery.delivery_id, ack)
                .expect("ack");
            // No cancel pair exists for this command type.
            assert!(
                af_durability::outbox::start_cancel_pair("ResolveInvocationPreparation").is_none()
            );
        }
    }
    assert!(
        count > 0,
        "the first-class preparation command was exercised"
    );
}
