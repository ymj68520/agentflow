//! Transactional Command Outbox (v6 §22.6, §24.10, §24.11).
//!
//! * Commands exist only as committed `AppendTurn` outbox entries; a
//!   dispatcher consumes the durable outbox, never the semantic state.
//! * `CommandId = derive(RunId, ExecutionEpoch, CommandSlotKey)` —
//!   deliberately excludes TurnId, JournalSeq, region, dispatcher,
//!   DeliveryId and wall clock (internal restricted representation of the
//!   frozen formula; no public digest domain).
//! * One `CommandId` → many `DeliveryId`s: transport retry reuses the same
//!   logical command and payload, consumes no workflow retry budget and
//!   creates no new attempt.
//! * `same CommandId + same payload → duplicate`;
//!   `same CommandId + different payload → RUNTIME_COMMAND_CONFLICT`.
//! * Handler ACK is one of exactly three frozen outcomes
//!   (`accepted` / `duplicate` / `already_satisfied`); ACK proves durable
//!   acceptance only. An [`AckKind`] cannot become a journal event and never
//!   advances the workflow lifecycle.
//! * All five Start/Cancel pairs (Attempt, Timer, Wait, Child,
//!   RuntimeObligation) support cancel-before-start tombstones;
//!   `ResolveInvocationPreparation` has no cancel pair (stale generations
//!   go stale through preparation-generation and state validation).

use crate::fencing::{AttemptExecutionGeneration, CommandDispatchGeneration, RunIdentity};
use crate::journal::internal_sha2;
use af_reference_interpreter::CommandPayload;
use af_spec::opcodes::RUNTIME_COMMANDS;

/// Logical command identity (internal SHA-256 representation of the frozen
/// derivation formula). Excludes turn, seq, region, dispatcher, delivery
/// and clock by construction of its inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub [u8; 32]);

impl CommandId {
    /// Derives the command id for one slot (internal representation).
    #[must_use]
    pub fn derive(run: &RunIdentity, slot: &CommandSlotKey) -> Self {
        let material = format!(
            "command-id\x1f{}\x1f{}\x1f{}",
            run.run_id, run.epoch.0, slot.0
        );
        Self(internal_sha2(material.as_bytes()))
    }

    #[must_use]
    pub fn hex(&self) -> String {
        hex::encode(self.0)
    }
}

/// The stable command slot key (deterministic per logical action, e.g.
/// `"<occurrence key>/attempt/1"`). INTERNAL representation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandSlotKey(pub String);

/// Transport delivery identity: many per command, none of them part of the
/// command identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeliveryId(pub u64);

/// The frozen three-outcome handler ACK (v6 §24.11). This type cannot be
/// converted into a journal fact — there is no path from an ACK to a
/// [`crate::journal::JournalEventEnvelope`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AckKind {
    /// The handler durably accepted the command and can recover it.
    Accepted,
    /// The same command was already durably accepted before.
    Duplicate,
    /// A durable tombstone or satisfied state makes the command moot.
    AlreadySatisfied,
}

/// Durable outbox entry state (internal model; the frozen persisted enum is
/// not defined, so this is explicitly an implementation vocabulary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxEntryState {
    /// Committed, not yet claimed by a dispatcher.
    Pending,
    /// Claimed by a dispatcher; delivery in flight.
    Dispatching,
    /// Delivered and durably accepted by the handler.
    Delivered { ack: AckKind },
    /// Transport failed retryably (same CommandId will be re-delivered).
    RetryableTransport,
    /// Terminal transport condition (no further delivery of this command).
    TransportTerminal,
}

/// One outbox command (created only inside an `AppendTurn` commit).
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxEntry {
    pub command_id: CommandId,
    /// Frozen command name (11-command closure).
    pub command_type: &'static str,
    pub slot: CommandSlotKey,
    /// Closed command payload (reference vocabulary).
    pub payload: CommandPayload,
    pub payload_digest: [u8; 32],
    pub state: OutboxEntryState,
}

/// One transport delivery attempt of one command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delivery {
    pub delivery_id: DeliveryId,
    pub command_id: CommandId,
    pub dispatch_generation: CommandDispatchGeneration,
}

/// Result of a dispatch attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// A new delivery was created (entry now `Dispatching`).
    Dispatched(Delivery),
    /// The entry already finished durably; re-dispatch is a no-op duplicate
    /// (transport retry never recreates the command).
    Duplicate { ack: AckKind },
}

/// The outbox of one Run (part of the committed durable state).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OutboxState {
    pub entries: std::collections::BTreeMap<CommandId, OutboxEntry>,
    pub deliveries: Vec<Delivery>,
    next_delivery_id: u64,
}

impl OutboxState {
    /// Rebuilds the execution-recovery outbox from complete verified entries.
    /// The composition R31 path never used formal transport deliveries, so any
    /// claimed/delivered legacy state is rejected rather than guessed.
    pub(crate) fn from_verified_entries(
        run: &RunIdentity,
        entries: Vec<OutboxEntry>,
    ) -> Result<Self, crate::error::DurabilityError> {
        let mut recovered = Self::default();
        for entry in entries {
            if entry.command_id != CommandId::derive(run, &entry.slot)
                || entry.payload_digest != internal_sha2(format!("{:?}", entry.payload).as_bytes())
                || !matches!(entry.state, OutboxEntryState::Pending)
                || !RUNTIME_COMMANDS.contains(&entry.payload.command())
            {
                return Err(crate::error::DurabilityError::CommandConflict {
                    detail: format!(
                        "recovered command {} has invalid identity/payload/state",
                        entry.command_id.hex()
                    ),
                });
            }
            if recovered.entries.insert(entry.command_id, entry).is_some() {
                return Err(crate::error::DurabilityError::CommandConflict {
                    detail: "duplicate recovered CommandId".to_owned(),
                });
            }
        }
        Ok(recovered)
    }

    /// Creates entries for one turn's commands. Duplicate `CommandId`s with
    /// identical payloads are collapsed (no second entry); conflicting
    /// payloads fail closed.
    ///
    /// # Errors
    /// [`crate::error::DurabilityError::CommandConflict`] on
    /// same-CommandId/different-payload;
    /// [`crate::error::DurabilityError::TurnStructural`] for a command
    /// outside the frozen 11-command closure.
    pub fn create_for_turn(
        &mut self,
        run: &RunIdentity,
        commands: &[(CommandSlotKey, CommandPayload)],
    ) -> Result<Vec<CommandId>, crate::error::DurabilityError> {
        use crate::error::DurabilityError;
        let mut ids = Vec::with_capacity(commands.len());
        for (slot, payload) in commands {
            let command_type = payload.command();
            if !RUNTIME_COMMANDS.contains(&command_type) {
                return Err(DurabilityError::TurnStructural(format!(
                    "command {command_type:?} is outside the frozen 11-command closure"
                )));
            }
            let command_id = CommandId::derive(run, slot);
            let payload_digest = internal_sha2(format!("{payload:?}").as_bytes());
            if let Some(existing) = self.entries.get(&command_id) {
                if existing.payload_digest != payload_digest {
                    return Err(DurabilityError::CommandConflict {
                        detail: format!(
                            "CommandId {} already exists with a different payload",
                            command_id.hex()
                        ),
                    });
                }
                // Same CommandId + same payload → duplicate: no new entry.
                ids.push(command_id);
                continue;
            }
            self.entries.insert(
                command_id,
                OutboxEntry {
                    command_id,
                    command_type,
                    slot: slot.clone(),
                    payload: payload.clone(),
                    payload_digest,
                    state: OutboxEntryState::Pending,
                },
            );
            ids.push(command_id);
        }
        Ok(ids)
    }

    /// Claims a pending command for delivery (staged; linearized by the
    /// store's CAS).
    ///
    /// # Errors
    /// [`crate::error::DurabilityError::CommandUnknown`] when the command is
    /// not a committed outbox entry.
    pub fn claim(
        &mut self,
        dispatch_generation: CommandDispatchGeneration,
        command_id: &CommandId,
    ) -> Result<DispatchOutcome, crate::error::DurabilityError> {
        use crate::error::DurabilityError;
        let Some(entry) = self.entries.get_mut(command_id) else {
            return Err(DurabilityError::CommandUnknown);
        };
        match entry.state {
            OutboxEntryState::Delivered { ack } => {
                return Ok(DispatchOutcome::Duplicate { ack });
            }
            OutboxEntryState::TransportTerminal => {
                return Err(crate::error::DurabilityError::TransportTerminal {
                    command: command_id.hex(),
                });
            }
            OutboxEntryState::Pending
            | OutboxEntryState::RetryableTransport
            | OutboxEntryState::Dispatching => {}
        }
        self.next_delivery_id += 1;
        let delivery = Delivery {
            delivery_id: DeliveryId(self.next_delivery_id),
            command_id: *command_id,
            dispatch_generation,
        };
        self.deliveries.push(delivery);
        entry.state = OutboxEntryState::Dispatching;
        Ok(DispatchOutcome::Dispatched(delivery))
    }

    /// Records a handler ACK for one delivery. The ACK stays an outbox
    /// bookkeeping transition — it is never a journal fact.
    ///
    /// # Errors
    /// [`crate::error::DurabilityError::CommandUnknown`] when the delivery
    /// does not exist.
    pub fn acknowledge(
        &mut self,
        delivery_id: DeliveryId,
        ack: AckKind,
    ) -> Result<CommandId, crate::error::DurabilityError> {
        use crate::error::DurabilityError;
        let delivery = self
            .deliveries
            .iter()
            .find(|delivery| delivery.delivery_id == delivery_id)
            .ok_or(DurabilityError::CommandUnknown)?;
        let command_id = delivery.command_id;
        if let Some(entry) = self.entries.get_mut(&command_id) {
            entry.state = OutboxEntryState::Delivered { ack };
        }
        Ok(command_id)
    }

    /// Marks a claimed delivery transport-retryable (same CommandId will be
    /// re-delivered; no workflow retry budget is consumed).
    ///
    /// # Errors
    /// [`crate::error::DurabilityError::CommandUnknown`] when unknown.
    pub fn mark_retryable(
        &mut self,
        delivery_id: DeliveryId,
    ) -> Result<CommandId, crate::error::DurabilityError> {
        use crate::error::DurabilityError;
        let delivery = self
            .deliveries
            .iter()
            .find(|delivery| delivery.delivery_id == delivery_id)
            .ok_or(DurabilityError::CommandUnknown)?;
        let command_id = delivery.command_id;
        if let Some(entry) = self.entries.get_mut(&command_id) {
            entry.state = OutboxEntryState::RetryableTransport;
        }
        Ok(command_id)
    }
}

/// External handler target FSM (v6 §24.11): `ABSENT / ACTIVE /
/// CANCEL_TOMBSTONE / TERMINAL`. The simulated handler keeps its own
/// durable acceptance state — it survives modeled process crashes, exactly
/// the property that makes ACK meaningful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HandlerTargetState {
    #[default]
    Absent,
    Active,
    CancelTombstone,
    Terminal,
}

/// Which Start/Cancel pair a slot belongs to (Attempt, Timer, Wait, Child,
/// RuntimeObligation). `ResolveInvocationPreparation` has no cancel pair —
/// stale generations go stale through preparation-generation and state
/// validation, so it (like any unknown command) maps to `None`.
#[must_use]
pub fn start_cancel_pair(command_type: &str) -> Option<(&'static str, bool)> {
    match command_type {
        "ScheduleTaskAttempt" => Some(("attempt", true)),
        "CancelTaskAttempt" => Some(("attempt", false)),
        "ScheduleTimer" => Some(("timer", true)),
        "CancelTimer" => Some(("timer", false)),
        "ArmWait" => Some(("wait", true)),
        "CancelWait" => Some(("wait", false)),
        "StartChildExecution" => Some(("child", true)),
        "CancelChildExecution" => Some(("child", false)),
        "EvaluateRuntimeObligation" => Some(("obligation", true)),
        "CancelRuntimeObligation" => Some(("obligation", false)),
        _ => None,
    }
}

/// A simulated external handler implementing durable-accept-before-ACK with
/// cancel-before-start tombstones. Owned by tests (it is "outside" the
/// modeled process), its acceptance map is the handler's own durable state.
#[derive(Debug, Clone, Default)]
pub struct SimulatedHandler {
    targets: std::collections::BTreeMap<String, HandlerTargetState>,
    accepted: std::collections::BTreeMap<[u8; 32], AckKind>,
    /// The dispatch generation durably recorded at first acceptance
    /// (stale-fence validation input).
    pub last_accepted_generation: Option<CommandDispatchGeneration>,
    /// Attempt-side side state: the pre-start generation recorded per
    /// attempt slot (kept out of the canonical semantic state by design).
    pub attempt_generations: std::collections::BTreeMap<String, AttemptExecutionGeneration>,
}

impl SimulatedHandler {
    /// Durable acceptance of one delivered command. First acceptance
    /// validates the presented dispatch fence: a dispatcher older than the
    /// last durably recorded generation may not create new work (its
    /// deliveries degenerate to `Duplicate`). Repeated deliveries of the
    /// same command return `Duplicate`; a command whose target sits behind
    /// a durable cancel tombstone cannot revive the target and returns
    /// `AlreadySatisfied`.
    pub fn accept(
        &mut self,
        command_id: &CommandId,
        command_type: &str,
        slot: &CommandSlotKey,
        dispatch_generation: CommandDispatchGeneration,
    ) -> AckKind {
        if self.accepted.contains_key(&command_id.0) {
            // The command was already durably accepted: any repeat delivery
            // is a `duplicate` ACK and creates no new work (v6 §24.11).
            return AckKind::Duplicate;
        }
        // First acceptance validates the presented dispatch fence: stale
        // (older) dispatchers may not create new work.
        if let Some(recorded) = self.last_accepted_generation {
            if dispatch_generation < recorded {
                return AckKind::Duplicate;
            }
        }
        let pair = start_cancel_pair(command_type);
        if let Some((pair_name, is_start)) = pair {
            // The Start/Cancel pair shares one handler *target* (the thing
            // being started/cancelled): P4's cancel slots carry a trailing
            // `/cancel` marker on the same attempt identity, so the target
            // key normalizes it away (v6 §24.10/§24.11).
            let normalized = slot.0.trim_end_matches("/cancel");
            // P7 minimal adaptation: StartChildExecution uses the occurrence
            // key as its slot (e.g. "op1:"), while CancelChildExecution
            // carries "<occurrence>/child/cancel"; normalize both to the
            // single child target so cancel-before-start tombstones link
            // (v6 §24.10/§24.11).
            let normalized = if pair_name == "child" {
                normalized.trim_end_matches("/child")
            } else {
                normalized
            };
            let target_key = format!("{pair_name}/{normalized}");
            let target = self
                .targets
                .get(&target_key)
                .copied()
                .unwrap_or(HandlerTargetState::Absent);
            let ack = match (is_start, target) {
                (true, HandlerTargetState::CancelTombstone | HandlerTargetState::Terminal) => {
                    // Late start after tombstone: cannot revive the target.
                    AckKind::AlreadySatisfied
                }
                (true, _) => {
                    self.targets
                        .insert(target_key.clone(), HandlerTargetState::Active);
                    AckKind::Accepted
                }
                (false, HandlerTargetState::Absent | HandlerTargetState::Active) => {
                    // Cancel-before-start builds a durable tombstone.
                    self.targets
                        .insert(target_key.clone(), HandlerTargetState::CancelTombstone);
                    AckKind::Accepted
                }
                (false, HandlerTargetState::CancelTombstone | HandlerTargetState::Terminal) => {
                    AckKind::AlreadySatisfied
                }
            };
            if matches!(ack, AckKind::Accepted) {
                self.last_accepted_generation = Some(dispatch_generation);
                if let Some(("attempt", true)) = pair {
                    self.attempt_generations.insert(
                        slot.0.clone(),
                        AttemptExecutionGeneration(dispatch_generation.0),
                    );
                }
            }
            self.accepted.insert(command_id.0, ack);
            return ack;
        }
        // ResolveInvocationPreparation and any other command: plain durable
        // acceptance.
        self.last_accepted_generation = Some(dispatch_generation);
        self.accepted.insert(command_id.0, AckKind::Accepted);
        AckKind::Accepted
    }
}
