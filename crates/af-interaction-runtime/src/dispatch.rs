//! Internal outbox dispatch driver (SPEC P7 §3 reuse, §10): claims pending
//! committed commands through the P5 store, runs the P5 `SimulatedHandler`
//! durable-acceptance FSM and records the three-valued handler ACK. One
//! shared driver for Timer/Wait/Child/Attempt pairs — every interaction uses
//! the same CommandId/dedupe/tombstone mechanism, never a bespoke one.

use af_durability::{
    AckKind, CommandDispatchGeneration, CommandId, DeliveryId, DispatchOutcome, DurabilityStore,
    JournalWriterFence, SimulatedHandler,
};

/// One observed dispatch (command type + slot + ACK; test evidence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AckRecord {
    pub command_id: CommandId,
    pub delivery_id: DeliveryId,
    pub command_type: &'static str,
    pub slot: String,
    pub ack: AckKind,
}

/// Which pending commands one dispatch pass should deliver.
#[derive(Debug, Clone, Copy)]
pub enum OutboxDispatchFilter {
    /// Every pending command.
    All,
    /// Only commands whose frozen type is listed.
    Kinds(&'static [&'static str]),
}

impl OutboxDispatchFilter {
    fn matches(&self, command_type: &str) -> bool {
        match self {
            Self::All => true,
            Self::Kinds(kinds) => kinds.contains(&command_type),
        }
    }
}

/// Dispatches all pending (or retryable) matching commands, in deterministic
/// CommandId order, through the handler and records each ACK. Entries already
/// `Delivered` surface as transport-level duplicates without new work.
///
/// # Panics
/// Test/simulation helper: panics if the P5 store rejects a claim or ACK
/// (those are harness bugs, not scenario branches — scenarios assert the
/// rejection explicitly through the store API).
#[must_use]
pub fn dispatch_pending(
    store: &mut DurabilityStore,
    fence: &JournalWriterFence,
    generation: CommandDispatchGeneration,
    handler: &mut SimulatedHandler,
    filter: OutboxDispatchFilter,
) -> Vec<AckRecord> {
    let pending: Vec<(CommandId, af_durability::OutboxEntry)> = store
        .outbox()
        .entries
        .values()
        .filter(|entry| {
            filter.matches(entry.command_type)
                && matches!(
                    entry.state,
                    af_durability::OutboxEntryState::Pending
                        | af_durability::OutboxEntryState::RetryableTransport
                )
        })
        .map(|entry| (entry.command_id, entry.clone()))
        .collect();
    let mut records = Vec::new();
    for (command_id, entry) in pending {
        let outcome = store
            .dispatch_command(fence, generation, &command_id)
            .expect("dispatch claim");
        let delivery = match outcome {
            DispatchOutcome::Dispatched(delivery) => delivery,
            DispatchOutcome::Duplicate { .. } => continue,
        };
        let ack = handler.accept(&command_id, entry.command_type, &entry.slot, generation);
        store
            .ack_delivery(fence, delivery.delivery_id, ack)
            .expect("ack recorded");
        records.push(AckRecord {
            command_id,
            delivery_id: delivery.delivery_id,
            command_type: entry.command_type,
            slot: entry.slot.0,
            ack,
        });
    }
    records
}

/// Simulates a transport failure followed by redelivery of the same
/// CommandId: a new DeliveryId is used, the handler answers `duplicate`,
/// and zero new semantic facts exist (v6 §24.10: redelivery creates no new
/// work and consumes no retry budget).
///
/// # Panics
/// On unknown command/delivery (harness bug).
pub fn fail_and_redeliver(
    store: &mut DurabilityStore,
    fence: &JournalWriterFence,
    generation: CommandDispatchGeneration,
    handler: &mut SimulatedHandler,
    command_id: &CommandId,
) -> (DeliveryId, AckKind) {
    // Find the prior delivery of this command.
    let delivery_id = store
        .outbox()
        .deliveries
        .iter()
        .rev()
        .find(|delivery| delivery.command_id == *command_id)
        .map(|delivery| delivery.delivery_id)
        .expect("a prior delivery exists");
    store
        .fail_delivery(fence, delivery_id)
        .expect("delivery marked retryable");
    let outcome = store
        .dispatch_command(fence, generation, command_id)
        .expect("redelivery claim");
    let delivery = match outcome {
        DispatchOutcome::Dispatched(delivery) => delivery,
        DispatchOutcome::Duplicate { ack } => return (DeliveryId(0), ack),
    };
    let entry = store
        .outbox()
        .entries
        .get(command_id)
        .expect("entry exists")
        .clone();
    let ack = handler.accept(command_id, entry.command_type, &entry.slot, generation);
    store
        .ack_delivery(fence, delivery.delivery_id, ack)
        .expect("redelivery ack");
    (delivery.delivery_id, ack)
}
