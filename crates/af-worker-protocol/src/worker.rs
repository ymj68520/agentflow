//! `FakeWorker` (SPEC P6 §6/§7/§12): receive envelope → prepare → submit
//! Started **Candidate** → receive verified `StartPermit` → only then
//! effect-capable execution.
//!
//! §7.4 enforcement lives at the execution entry: the observed simulation
//! execution counter increments **only** inside
//! [`FakeWorker::begin_effect_capable_execution`], which is typed to take a
//! verified [`ExecutionHandle`] that can only be produced from a valid
//! [`StartPermit`]. There is no unchecked execution path — every failure
//! injection must (and is tested to) leave the counter at zero.

use crate::barrier::StartPermit;
use crate::envelope::{AttemptEnvelope, PrepareFailure, prepare_validate};
use crate::evidence::FakeEffectAdapter;
use crate::identity::{AttemptId, WorkerId};
use crate::ticket::SchedulingTicket;

/// A started candidate (worker output; NOT a fact — it becomes canonical
/// only through the P5 gate/journal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedCandidate {
    /// The candidate's EventKey (dedupe identity at the gate).
    pub event_key: String,
    /// The worker that submitted it.
    pub worker: WorkerId,
    /// The generation this candidate claims.
    pub generation: af_durability::AttemptExecutionGeneration,
}

/// The permit-verified execution handle: the *only* key to
/// effect-capable execution. Constructible solely from a validated
/// permit + envelope match, inside this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionHandle {
    pub(crate) permit: StartPermit,
    pub(crate) occurrence_key: String,
}

/// Why a permit could not be turned into an execution handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermitCheckFailure {
    /// The permit does not match the envelope's scope (run/epoch/attempt/
    /// generation/lease — permits are not reusable).
    PermitScopeMismatch,
    /// The permit was already consumed (single use).
    PermitAlreadyConsumed,
}

/// The fake worker: protocol-side lifecycle only — never journal writes,
/// never semantic state mutation, never workflow retry decisions, never
/// runtime command creation, never run-owner authority (SPEC P6 §3.2).
#[derive(Debug, Clone)]
pub struct FakeWorker {
    pub id: WorkerId,
    /// Observable simulation execution counter per attempt (§7.4). Zero
    /// until a valid permit opens the execution entry.
    pub execution_counter: std::collections::BTreeMap<AttemptId, u64>,
    /// Consumed permit ids (single use).
    consumed_permits: std::collections::BTreeSet<String>,
    /// The worker's owned ticket handle (traceability; the worker does not
    /// decide scheduling).
    pub tickets: std::collections::BTreeMap<AttemptId, SchedulingTicket>,
    /// The fake effect adapter this worker executes against.
    pub effects: FakeEffectAdapter,
}

impl FakeWorker {
    /// A worker with its own fake effect adapter.
    #[must_use]
    pub fn new(id: WorkerId) -> Self {
        Self {
            id,
            execution_counter: std::collections::BTreeMap::new(),
            consumed_permits: std::collections::BTreeSet::new(),
            tickets: std::collections::BTreeMap::new(),
            effects: FakeEffectAdapter::default(),
        }
    }

    /// Records the scheduling ticket this worker was placed for (the worker
    /// holds the ticket reference; it does not create tickets).
    pub fn record_ticket(&mut self, ticket: SchedulingTicket) {
        self.tickets.insert(ticket.binding.attempt.clone(), ticket);
    }

    /// Prepare gate (SPEC P6 §6.1): the eight checks in order. Failure
    /// forbids any business execution.
    ///
    /// # Errors
    /// The first failing [`PrepareFailure`].
    pub fn prepare(
        &self,
        envelope: &AttemptEnvelope,
        view: &crate::envelope::WorkerView,
    ) -> Result<Vec<crate::envelope::PrepareCheck>, PrepareFailure> {
        prepare_validate(envelope, view)
    }

    /// Submits the `TaskAttemptStarted` **candidate** (never a fact; the
    /// canonical journal decides, SPEC P6 §7.1). Submission is idempotent
    /// at the gate level: the P5 EventKey dedupe collapses duplicates.
    #[must_use]
    pub fn submit_started_candidate(&self, envelope: &AttemptEnvelope) -> StartedCandidate {
        StartedCandidate {
            event_key: format!(
                "attempt-started/{}/{}",
                envelope.binding.invocation.0, envelope.attempt_ordinal
            ),
            worker: self.id.clone(),
            generation: envelope.lease.generation,
        }
    }

    /// Turns a verified permit into an execution handle. The permit must
    /// match the envelope scope exactly and must not be consumed already.
    ///
    /// # Errors
    /// [`PermitCheckFailure::PermitScopeMismatch`] /
    /// [`PermitCheckFailure::PermitAlreadyConsumed`].
    pub fn verify_permit(
        &mut self,
        permit: &StartPermit,
        envelope: &AttemptEnvelope,
    ) -> Result<ExecutionHandle, PermitCheckFailure> {
        let matches = permit.verifies_against(
            &envelope.run,
            envelope.invocation(),
            &envelope.binding.attempt,
            envelope.lease.generation,
            &envelope.lease.lease_id,
        );
        if !matches {
            return Err(PermitCheckFailure::PermitScopeMismatch);
        }
        if self.consumed_permits.contains(&permit.permit_id.0) {
            return Err(PermitCheckFailure::PermitAlreadyConsumed);
        }
        Ok(ExecutionHandle {
            permit: permit.clone(),
            occurrence_key: envelope.occurrence_key.clone(),
        })
    }

    /// The effect-capable execution entry (SPEC P6 §7 step 6). Typed to
    /// require a permit-verified [`ExecutionHandle`]; increments the
    /// observable execution counter and runs the fake effect exactly once
    /// per call.
    pub fn begin_effect_capable_execution(
        &mut self,
        handle: &ExecutionHandle,
        attempt: &AttemptId,
        effect_id: &str,
    ) -> crate::evidence::EffectReceiptModel {
        // Single use: consuming the handle marks the permit consumed.
        self.consumed_permits
            .insert(handle.permit.permit_id.0.clone());
        let counter = self.execution_counter.entry(attempt.clone()).or_insert(0);
        *counter += 1;
        self.effects
            .execute_effect(&handle.occurrence_key, effect_id, attempt)
    }

    /// The observed execution count of one attempt (§7.4 observability).
    #[must_use]
    pub fn execution_count(&self, attempt: &AttemptId) -> u64 {
        self.execution_counter.get(attempt).copied().unwrap_or(0)
    }

    /// A control-channel cancel notice (cooperative; §9.2). Noticing a
    /// cancel does NOT terminal the attempt — only actual facts do. The
    /// notice is surfaced to the (simulated) execution loop, which stops
    /// before the next effect.
    pub fn notice_cancel(&mut self, attempt: &AttemptId) -> bool {
        self.effects.request_cancel(attempt);
        self.effects.surface_cancel(attempt);
        self.effects.cancel_noticed(attempt)
    }
}
