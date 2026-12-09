//! The Worker Started Barrier (v6 §11.5, §24.12; SPEC P6 §7 — highest
//! priority).
//!
//! ```text
//! Envelope Received
//! → Prepare Validated
//! → TaskAttemptStarted Candidate Submitted     (candidate, NOT a fact)
//! → Canonical Journal Accepts TaskAttemptStarted   (the only Started Fact)
//! → StartPermit Verified
//! → Effect-capable Component Execution
//! ```
//!
//! Invariants (SPEC P6 §7.1): no canonical accepted `TaskAttemptStarted` →
//! no valid `StartPermit`; no valid `StartPermit` → no effect-capable
//! execution. Candidate submitted / enqueued, handler ACK, lease accepted
//! and mid-journal-write states are all **not** Started Facts.
//!
//! A permit is never a bare boolean: it binds run, epoch, invocation,
//! attempt, execution generation, the verifiable identity of the canonical
//! started fact (event id + journal seq + payload digest) and the lease
//! conditions (SPEC P6 §7.2). Issuance verifies the fact against the P5
//! canonical store's *committed, processed* journal — a candidate sitting
//! in pending ingress or an unprocessed appended fact is not enough.

use crate::controller::AttemptExecutionLease;
use crate::identity::{AttemptId, InvocationId, LeaseId, StartPermitId};
use af_durability::{DurabilityStore, RunIdentity};
use af_reference_interpreter::EventPayload;
use af_spec::opcodes::JOURNAL_EVENT_FAMILY;

/// The verifiable identity of the canonical started fact a permit is bound
/// to (event id + journal seq + payload digest; SPEC P6 §7.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedFactRef {
    pub event_id: String,
    pub journal_seq: u64,
    pub payload_digest_hex: String,
}

/// Why a permit could not be issued (fail closed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermitRejection {
    /// No committed `TaskAttemptStarted` fact for this attempt: candidate
    /// submitted, enqueued, ACKed or lost mid-write does not count.
    NoCanonicalStartedFact,
    /// The started fact exists but is not yet processed into the committed
    /// state pointer (appended, turn not committed).
    StartedFactNotProcessed { journal_seq: u64 },
    /// The requesting execution generation is not the current valid one.
    StaleGeneration { presented: u64 },
    /// The lease presented is not the active lease of this attempt.
    LeaseNotActive,
    /// Run/epoch mismatch.
    RunBindingMismatch,
}

/// Queries the canonical store for a committed `TaskAttemptStarted` fact of
/// one attempt. Matching is by run identity, epoch, family name, occurrence
/// key and attempt ordinal; the fact must also be within the committed
/// processed pointer to count as accepted-and-interpreted.
#[must_use]
pub fn canonical_started_fact(
    store: &DurabilityStore,
    run: &RunIdentity,
    binding: &crate::identity::AttemptBinding,
    occurrence_key: Option<&str>,
    attempt_ordinal: u32,
) -> Option<(StartedFactRef, u64)> {
    let processed = store.state().processed_journal_seq;
    for envelope in store.journal() {
        if envelope.journal_seq > processed {
            // Appended but not yet interpreted: not a Started Fact for
            // barrier purposes (SPEC P6 §7.1).
            continue;
        }
        if envelope.event_type != "TaskAttemptStarted"
            || !JOURNAL_EVENT_FAMILY.contains(&envelope.event_type)
        {
            continue;
        }
        if envelope.run_id != run.run_id || envelope.execution_epoch != run.epoch.0 {
            continue;
        }
        let EventPayload::TaskAttemptStarted {
            occurrence,
            attempt,
        } = &envelope.payload
        else {
            continue;
        };
        if *attempt != attempt_ordinal {
            continue;
        }
        if let Some(key) = occurrence_key {
            if occurrence.key() != key {
                continue;
            }
        }
        let _ = binding;
        return Some((
            StartedFactRef {
                event_id: envelope.event_id.clone(),
                journal_seq: envelope.journal_seq,
                payload_digest_hex: hex::encode(envelope.payload_digest),
            },
            envelope.journal_seq,
        ));
    }
    None
}

/// One permit issuance request (everything the barrier verifies). A bag of
/// shared references, so passing it by value is cheap and copying is fine.
#[derive(Debug, Clone, Copy)]
pub struct PermitRequest<'a> {
    pub store: &'a DurabilityStore,
    pub run: &'a RunIdentity,
    pub invocation: &'a InvocationId,
    pub attempt: &'a AttemptId,
    pub occurrence_key: Option<&'a str>,
    pub attempt_ordinal: u32,
    pub generation: af_durability::AttemptExecutionGeneration,
    pub lease: &'a AttemptExecutionLease,
}

/// The owner-side permit issuer. It verifies the canonical started fact in
/// the P5 store and the current execution generation/lease before binding
/// a permit.
#[derive(Debug, Clone, Default)]
pub struct PermitIssuer {
    permits_issued: u64,
}

impl PermitIssuer {
    /// Issues a `StartPermit` for one attempt under one active lease.
    ///
    /// # Errors
    /// Every [`PermitRejection`] variant — the barrier is fail closed.
    pub fn issue(&mut self, request: PermitRequest<'_>) -> Result<StartPermit, PermitRejection> {
        let PermitRequest {
            store,
            run,
            invocation,
            attempt,
            occurrence_key,
            attempt_ordinal,
            generation,
            lease,
        } = request;
        // Canonical truth first: the started fact must exist, be committed
        // and be processed.
        let Some((fact, seq)) = canonical_started_fact(
            store,
            run,
            &crate::identity::AttemptBinding::new(invocation.clone(), attempt.clone()),
            occurrence_key,
            attempt_ordinal,
        ) else {
            return Err(PermitRejection::NoCanonicalStartedFact);
        };
        let processed = store.state().processed_journal_seq;
        if seq > processed {
            return Err(PermitRejection::StartedFactNotProcessed { journal_seq: seq });
        }
        // Fencing: the requesting generation must be the current one.
        if lease.generation != generation {
            return Err(PermitRejection::StaleGeneration {
                presented: generation.0,
            });
        }
        // Lease conditions.
        if lease.state != crate::controller::LeaseState::Active {
            return Err(PermitRejection::LeaseNotActive);
        }
        // Run/epoch binding between permit and lease.
        if lease.binding.invocation != *invocation || lease.binding.attempt != *attempt {
            return Err(PermitRejection::RunBindingMismatch);
        }
        if lease.binding.invocation.0.is_empty() {
            return Err(PermitRejection::RunBindingMismatch);
        }
        self.permits_issued += 1;
        Ok(StartPermit {
            permit_id: StartPermitId(format!("permit/{}", self.permits_issued)),
            run_id: run.run_id.clone(),
            epoch: run.epoch.0,
            invocation: invocation.clone(),
            attempt: attempt.clone(),
            generation,
            started_fact: fact,
            lease_id: lease.lease_id.clone(),
        })
    }
}

/// A bound start permit (internal restricted type; the wire schema is not
/// frozen). Holding one is the *only* way to enter effect-capable
/// execution — [`crate::worker::FakeWorker::begin_effect_capable_execution`]
/// consumes it at the execution entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPermit {
    pub permit_id: StartPermitId,
    pub run_id: String,
    pub epoch: u64,
    pub invocation: InvocationId,
    pub attempt: AttemptId,
    pub generation: af_durability::AttemptExecutionGeneration,
    pub started_fact: StartedFactRef,
    pub lease_id: LeaseId,
}

impl StartPermit {
    /// Verifies a permit against a claimed scope: any mismatch (run,
    /// epoch, attempt, generation, lease) invalidates the permit — permits
    /// are not reusable across runs/epochs/attempts (SPEC P6 §14.4 #30).
    #[must_use]
    pub fn verifies_against(
        &self,
        run: &RunIdentity,
        invocation: &InvocationId,
        attempt: &AttemptId,
        generation: af_durability::AttemptExecutionGeneration,
        lease_id: &LeaseId,
    ) -> bool {
        self.run_id == run.run_id
            && self.epoch == run.epoch.0
            && &self.invocation == invocation
            && &self.attempt == attempt
            && self.generation == generation
            && &self.lease_id == lease_id
    }
}

/// The started-fact identity type P5 exposes for query reuse (alias kept
/// local so the barrier module owns its vocabulary).
pub type StartedFactIdentity = StartedFactRef;
