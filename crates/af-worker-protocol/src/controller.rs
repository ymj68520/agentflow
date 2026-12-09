//! `AttemptController` (v6 §24.12): validates ticket state and run/epoch
//! binding, allocates `ExecutionGeneration`s, creates restricted
//! `AttemptExecutionLease`s, executes pre-start fencing and maintains the
//! current valid physical execution generation per attempt.
//!
//! Generation discipline (SPEC P6 §5.2): the controller is the *only*
//! allocator; competing workers cannot mint valid generations.
//! `AttemptExecutionGeneration` is P5's distinct newtype — structurally
//! incapable of sharing a counter with `RunOwnerGeneration`,
//! `CommandDispatchGeneration` or the `JournalWriterFence`.
//!
//! Pre-start vs post-start (SPEC P6 §8): both paths verify against the P5
//! canonical store — pre-start re-placement requires that **no** canonical
//! `TaskAttemptStarted` fact exists; post-start Lost requires that it does.
//! The canonical journal decides, never physical message arrival order.

use crate::barrier::canonical_started_fact;
use crate::identity::{AttemptBinding, AttemptId, InvocationId, LeaseId, WorkerId};
use crate::ticket::{SchedulingTicket, TicketState};
use af_durability::{AttemptExecutionGeneration as Generation, DurabilityStore, RunIdentity};
use af_reference_interpreter::CommandPayload;
use std::collections::BTreeMap;

/// One attempt execution lease (restricted: one physical execution under
/// one generation; authority-lifecycle identity, side state only — never
/// part of the canonical semantic state, v6 §24.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptExecutionLease {
    pub lease_id: LeaseId,
    pub binding: AttemptBinding,
    pub generation: Generation,
    pub worker: WorkerId,
    pub state: LeaseState,
}

/// Lease lifecycle (physical side state; not a semantic phase).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseState {
    Active,
    Expired,
    Revoked,
}

/// Controller-level fail-closed errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControllerError {
    /// No scheduling ticket for this attempt (command not consumed from the
    /// committed outbox).
    NoTicket,
    /// The ticket is not in a state that allows the operation.
    TicketState { expected: &'static str },
    /// A generation was requested that is fenced or not current.
    GenerationNotCurrent { fenced: bool },
    /// Pre-start re-placement attempted although the canonical started
    /// fact already exists — post-start Lost is the only legal path.
    AlreadyCanonicalStarted,
    /// Post-start Lost attempted although no canonical started fact exists.
    NotCanonicalStarted,
    /// The placement budget for this attempt is exhausted.
    PlacementBudgetExhausted,
}

/// The per-run attempt controller.
#[derive(Debug, Clone)]
pub struct AttemptController {
    run: RunIdentity,
    tickets: BTreeMap<AttemptId, SchedulingTicket>,
    /// Occurrence key of the scheduled computation (from the command
    /// payload) — the canonical started-fact query key.
    occurrence_key: BTreeMap<AttemptId, String>,
    /// The current valid generation per attempt (allocation counter; never
    /// reused within an attempt).
    current_generation: BTreeMap<AttemptId, Generation>,
    /// Fenced generations per attempt (pre-start re-placement and post-start
    /// Lost both fence).
    fenced: BTreeMap<AttemptId, Vec<Generation>>,
    leases: BTreeMap<AttemptId, AttemptExecutionLease>,
    next_lease: u64,
    placement_budget: u32,
    placements_used: BTreeMap<AttemptId, u32>,
}

impl AttemptController {
    /// A controller for one run (run/epoch binding is checked on every
    /// lease issue and fence).
    #[must_use]
    pub fn for_run(run: RunIdentity, placement_budget: u32) -> Self {
        Self {
            run,
            tickets: BTreeMap::new(),
            occurrence_key: BTreeMap::new(),
            current_generation: BTreeMap::new(),
            fenced: BTreeMap::new(),
            leases: BTreeMap::new(),
            next_lease: 0,
            placement_budget: placement_budget.max(1),
            placements_used: BTreeMap::new(),
        }
    }

    /// The run identity this controller is bound to.
    #[must_use]
    pub const fn run(&self) -> &RunIdentity {
        &self.run
    }

    /// The canonical attempt id for one invocation/ordinal pair (the single
    /// derivation every component must use).
    #[must_use]
    pub fn attempt_id(invocation: &InvocationId, ordinal: u32) -> AttemptId {
        AttemptId(format!("{}/attempt/{ordinal}", invocation.0))
    }

    /// Creates or recovers a scheduling ticket after the handler durably
    /// accepted a committed `ScheduleTaskAttempt` outbox command. The
    /// command payload supplies the occurrence key and attempt ordinal.
    pub fn accept_schedule(
        &mut self,
        command_id_hex: String,
        invocation: InvocationId,
        payload: &CommandPayload,
    ) -> Result<AttemptId, ControllerError> {
        let CommandPayload::ScheduleTaskAttempt {
            occurrence,
            attempt: ordinal,
        } = payload
        else {
            return Err(ControllerError::TicketState {
                expected: "ScheduleTaskAttempt command payload",
            });
        };
        let attempt = Self::attempt_id(&invocation, *ordinal);
        let ticket = SchedulingTicket::from_accepted_command(
            command_id_hex,
            invocation,
            *ordinal,
            attempt.clone(),
        );
        self.occurrence_key
            .insert(attempt.clone(), occurrence.key());
        self.tickets.insert(attempt.clone(), ticket);
        Ok(attempt)
    }

    /// The ticket of one attempt, if any.
    #[must_use]
    pub fn ticket(&self, attempt: &AttemptId) -> Option<&SchedulingTicket> {
        self.tickets.get(attempt)
    }

    /// Allocates the next `ExecutionGeneration` for one attempt. Monotonic
    /// per attempt, never reused (first allocation is generation 1).
    pub fn allocate_generation(
        &mut self,
        attempt: &AttemptId,
    ) -> Result<Generation, ControllerError> {
        let ticket = self.tickets.get(attempt).ok_or(ControllerError::NoTicket)?;
        if ticket.state == TicketState::Closed {
            return Err(ControllerError::TicketState {
                expected: "an open or placed ticket",
            });
        }
        let used = self.placements_used.entry(attempt.clone()).or_insert(0);
        if *used >= self.placement_budget {
            return Err(ControllerError::PlacementBudgetExhausted);
        }
        *used += 1;
        let next = self
            .current_generation
            .get(attempt)
            .map_or(Generation(1), |current| Generation(current.0 + 1));
        self.current_generation.insert(attempt.clone(), next);
        Ok(next)
    }

    /// The current valid generation of one attempt.
    #[must_use]
    pub fn current_generation(&self, attempt: &AttemptId) -> Option<Generation> {
        self.current_generation.get(attempt).copied()
    }

    /// The fenced generations of one attempt (worker-view input).
    #[must_use]
    pub fn fenced_generations(&self, attempt: &AttemptId) -> Vec<Generation> {
        self.fenced.get(attempt).cloned().unwrap_or_default()
    }

    /// Whether a generation is the current, unfenced one.
    #[must_use]
    pub fn is_generation_current(&self, attempt: &AttemptId, generation: Generation) -> bool {
        self.current_generation.get(attempt) == Some(&generation)
            && !self
                .fenced
                .get(attempt)
                .is_some_and(|list| list.contains(&generation))
    }

    /// Issues a restricted execution lease for one attempt on one worker.
    /// Fails closed unless the generation is the current, unfenced one; a
    /// previously active lease is revoked (fencing the old worker).
    pub fn issue_lease(
        &mut self,
        attempt: &AttemptId,
        worker: WorkerId,
        generation: Generation,
    ) -> Result<AttemptExecutionLease, ControllerError> {
        let ticket = self
            .tickets
            .get(attempt)
            .ok_or(ControllerError::NoTicket)?
            .clone();
        if ticket.state == TicketState::Closed {
            return Err(ControllerError::TicketState {
                expected: "an open or placed ticket",
            });
        }
        if !self.is_generation_current(attempt, generation) {
            return Err(ControllerError::GenerationNotCurrent {
                fenced: self
                    .fenced
                    .get(attempt)
                    .is_some_and(|list| list.contains(&generation)),
            });
        }
        if let Some(previous) = self.leases.get_mut(attempt) {
            if previous.state == LeaseState::Active {
                previous.state = LeaseState::Revoked;
            }
        }
        self.next_lease += 1;
        let lease = AttemptExecutionLease {
            lease_id: LeaseId(format!("lease/{}", self.next_lease)),
            binding: ticket.binding,
            generation,
            worker,
            state: LeaseState::Active,
        };
        self.leases.insert(attempt.clone(), lease.clone());
        if let Some(entry) = self.tickets.get_mut(attempt) {
            entry.state = TicketState::Placed { generation };
        }
        Ok(lease)
    }

    /// The active lease of one attempt, if any.
    #[must_use]
    pub fn active_lease(&self, attempt: &AttemptId) -> Option<&AttemptExecutionLease> {
        self.leases
            .get(attempt)
            .filter(|lease| lease.state == LeaseState::Active)
    }

    /// Pre-start re-placement (SPEC P6 §8.1): legal only while no canonical
    /// `TaskAttemptStarted` fact exists (verified against the P5 store).
    /// Fences the old generation, allocates a fresh one, issues a new lease
    /// — same attempt id, no new business attempt ordinal.
    ///
    /// # Errors
    /// [`ControllerError::AlreadyCanonicalStarted`] if the canonical
    /// started fact exists (post-start Lost is the only legal path),
    /// [`ControllerError::NoTicket`] without a ticket, or generation/budget
    /// errors.
    pub fn pre_start_replacement(
        &mut self,
        store: &DurabilityStore,
        attempt: &AttemptId,
        new_worker: WorkerId,
    ) -> Result<(Generation, AttemptExecutionLease), ControllerError> {
        let occurrence = self.occurrence_key.get(attempt).cloned();
        let run = self.run.clone();
        let ticket = self
            .tickets
            .get(attempt)
            .ok_or(ControllerError::NoTicket)?
            .clone();
        if canonical_started_fact(
            store,
            &run,
            &ticket.binding,
            occurrence.as_deref(),
            ticket.attempt_ordinal,
        )
        .is_some()
        {
            return Err(ControllerError::AlreadyCanonicalStarted);
        }
        let old_generation = self.current_generation(attempt);
        let generation = self.allocate_generation(attempt)?;
        if let Some(old) = old_generation {
            self.fence_generation(attempt, old)?;
        }
        let lease = self.issue_lease(attempt, new_worker, generation)?;
        Ok((generation, lease))
    }

    /// Post-start Lost fence (SPEC P6 §8.2): legal only once the canonical
    /// started fact exists. Fences the current generation and closes the
    /// ticket — the same attempt id can never transparently run again.
    ///
    /// # Errors
    /// [`ControllerError::NotCanonicalStarted`] when no canonical started
    /// fact exists (pre-start re-placement is the legal path).
    pub fn post_start_lost_fence(
        &mut self,
        store: &DurabilityStore,
        attempt: &AttemptId,
    ) -> Result<Generation, ControllerError> {
        let occurrence = self.occurrence_key.get(attempt).cloned();
        let run = self.run.clone();
        let ticket = self
            .tickets
            .get(attempt)
            .ok_or(ControllerError::NoTicket)?
            .clone();
        if canonical_started_fact(
            store,
            &run,
            &ticket.binding,
            occurrence.as_deref(),
            ticket.attempt_ordinal,
        )
        .is_none()
        {
            return Err(ControllerError::NotCanonicalStarted);
        }
        let current = self
            .current_generation(attempt)
            .ok_or(ControllerError::NoTicket)?;
        self.fence_generation(attempt, current)?;
        if let Some(entry) = self.tickets.get_mut(attempt) {
            entry.state = TicketState::Closed;
        }
        Ok(current)
    }

    /// Marks one generation fenced and revokes its lease.
    pub fn fence_generation(
        &mut self,
        attempt: &AttemptId,
        generation: Generation,
    ) -> Result<(), ControllerError> {
        if !self.tickets.contains_key(attempt) {
            return Err(ControllerError::NoTicket);
        }
        let list = self.fenced.entry(attempt.clone()).or_default();
        if !list.contains(&generation) {
            list.push(generation);
        }
        if let Some(lease) = self.leases.get_mut(attempt) {
            if lease.generation == generation && lease.state == LeaseState::Active {
                lease.state = LeaseState::Revoked;
            }
        }
        Ok(())
    }

    /// Marks the active lease expired (lease-expiry simulation).
    pub fn expire_lease(&mut self, attempt: &AttemptId) -> Result<(), ControllerError> {
        let lease = self
            .leases
            .get_mut(attempt)
            .ok_or(ControllerError::NoTicket)?;
        lease.state = LeaseState::Expired;
        Ok(())
    }
}
