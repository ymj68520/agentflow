//! AgentFlow P6 worker protocol internal model: TaskInvocation / TaskAttempt
//! lifecycle, SchedulingTicket, AttemptController, ExecutionGeneration
//! fencing, AttemptExecutionLease, AttemptEnvelope prepare gate, the Worker
//! Started Barrier with a bound StartPermit, pre-start re-placement vs
//! post-start Lost, cancellation tombstones, the Terminal Outcome protocol
//! and Effect/Usage evidence separation.
//!
//! # Status: INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED
//!
//! This crate is the **verifiable internal implementation of the Worker
//! Protocol**, not a production worker service (SPEC P6 §0/§15). Explicit
//! non-claims:
//!
//! * **No worker wire ABI.** The `AttemptEnvelope` / `StartPermit` /
//!   Lease field-level AFIDL modules are not frozen; every protocol object
//!   here is a typed internal model and never a cross-language wire schema.
//! * **No real external effects.** All effects run through
//!   [`evidence::FakeEffectAdapter`] with observable start counters,
//!   injectable APPLIED/UNKNOWN/PARTIAL results and controlled crash
//!   points. No real `EffectGrant`, no real `CredentialLease`, no provider
//!   I/O.
//! * **The Worker does not own the Run.** A worker holds one physical
//!   attempt's execution lease only; it never writes the canonical journal,
//!   never mutates semantic state, never decides workflow retry and never
//!   creates runtime commands. Results reach the runtime only through
//!   `ExternalSemanticCandidate → Pending Fact → Canonical Acceptance`
//!   (the P5 durability model).
//! * **Started Barrier is binding.** No canonical accepted
//!   `TaskAttemptStarted` fact → no `StartPermit`; no valid `StartPermit`
//!   → no effect-capable execution; the enforcement lives at the execution
//!   entry ([`worker::FakeWorker::begin_effect_capable_execution`]), proven
//!   by observable execution counters that stay zero on every rejected path.
//! * **No new truth.** No second journal, reducer, hash function, opcode,
//!   command or decision vocabulary: frozen vocabularies are consumed from
//!   `af-spec`; canonical truth is consumed from the P5 durability model.
//! * **No cross-process durability claims.** The P5 persistence backend is
//!   BLOCKED, so lease/ticket durability is modeled semantics only
//!   (simulated durable acceptance), never real durable recovery.
//!
//! Module map (v6 §11, §22.9, §24.9, §24.12, §24.13):
//!
//! | module | content |
//! |---|---|
//! | [`identity`] | six isolated identity kinds under the frozen P1 categories |
//! | [`ticket`] | `SchedulingTicket` created from committed outbox commands only |
//! | [`controller`] | `AttemptController`: generation allocation, lease issuance, pre/post-start fencing |
//! | [`scheduler`] | `FakeScheduler` placement with deterministic races and failures |
//! | [`envelope`] | typed internal `AttemptEnvelope` + prepare-gate checks |
//! | [`worker`] | `FakeWorker`: prepare → started candidate → permit-gated execution |
//! | [`barrier`] | `StartPermit` issuance bound to the canonical started fact |
//! | [`outcome`] | Terminal Outcome protocol: idempotent / conflict / stale |
//! | [`evidence`] | Effect/Usage evidence flow, late quarantine, channels, fake adapter |

pub mod barrier;
pub mod controller;
pub mod envelope;
pub mod evidence;
pub mod identity;
pub mod outcome;
pub mod scheduler;
pub mod ticket;
pub mod worker;

pub use af_durability::AckKind;
pub use barrier::{PermitIssuer, PermitRejection, PermitRequest, StartPermit, StartedFactRef};
pub use controller::{AttemptController, AttemptExecutionLease, ControllerError, LeaseState};
pub use envelope::{
    AttemptEnvelope, DeadlineHeartbeatPolicy, PrepareCheck, PrepareFailure, RecoveryClass,
    TaskContractRef, WorkerView,
};
pub use evidence::{
    ControlMessage, DataChunk, EffectCrashPoint, EffectReceiptModel, EvidenceDecision,
    EvidenceKind, EvidenceQuarantine, FakeEffectAdapter, ProgressMessage, ProviderDispatchRecord,
    UsageReceipt, WorkerChannel,
};
pub use identity::{AttemptBinding, AttemptId, InvocationId, LeaseId, StartPermitId, WorkerId};
pub use outcome::{OutcomeDecision, OutcomeDigest, OutcomeLedger};
pub use scheduler::{FakeScheduler, Placement, PlacementFailure, PlacementPolicy};
pub use ticket::{SchedulingTicket, TicketState};
pub use worker::{ExecutionHandle, FakeWorker, PermitCheckFailure, StartedCandidate};
