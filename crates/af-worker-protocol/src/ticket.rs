//! `SchedulingTicket` (v6 §24.12): created or recovered by the
//! `ScheduleTaskAttempt` handler after durable acceptance. The ticket is
//! the handler-side scheduling state — it is **not** the attempt itself and
//! carries no workflow truth.
//!
//! Acceptance rule (SPEC P6 §5.1): a ticket can only be created from a
//! command that exists in the P5 committed outbox; the constructor requires
//! the command's `CommandId` hex as traceability and the caller attests the
//! three-valued handler ACK. Command ACK means accepted responsibility in
//! this simulated-durability model — never worker started, never business
//! success.

use crate::identity::{AttemptBinding, InvocationId};
use af_durability::AttemptExecutionGeneration;

/// Ticket lifecycle (handler-side scheduling state; distinct from the
/// attempt's semantic phases, which live in the reference semantic state).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TicketState {
    /// Durable acceptance recorded; no placement yet.
    Open,
    /// Placed on a worker under one execution generation.
    Placed {
        generation: AttemptExecutionGeneration,
    },
    /// Every placement generation has been fenced (lost / revoked) and the
    /// scheduling budget is exhausted; only runtime recovery can reopen.
    Exhausted,
    /// Closed because the attempt reached a terminal semantic state.
    Closed,
}

/// One `ScheduleTaskAttempt` scheduling ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulingTicket {
    /// The committed outbox `CommandId` this ticket was created from
    /// (traceability to the P5 outbox; tickets cannot be created without
    /// it).
    pub command_id_hex: String,
    pub binding: AttemptBinding,
    /// The pinned attempt ordinal this ticket schedules (consistency check
    /// against the runtime's attempt bookkeeping).
    pub attempt_ordinal: u32,
    pub state: TicketState,
}

impl SchedulingTicket {
    /// Creates a ticket after handler durable acceptance of a committed
    /// outbox command (simulated durable acceptance — the P5 backend is
    /// BLOCKED; this is explicitly not real durability).
    #[must_use]
    pub const fn from_accepted_command(
        command_id_hex: String,
        invocation: InvocationId,
        attempt_ordinal: u32,
        attempt: crate::identity::AttemptId,
    ) -> Self {
        Self {
            command_id_hex,
            binding: AttemptBinding::new(invocation, attempt),
            attempt_ordinal,
            state: TicketState::Open,
        }
    }
}
