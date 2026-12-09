//! AgentFlow P7 durable interaction model: Durable Await/Wait, Signal
//! ingress with correlation + early-signal mailbox, the FakeTimerService on
//! explicit virtual time, ChildExecution lifecycle with Start/Cancel handler
//! tombstones, deterministic Signal/Timer/Child canonical competition and
//! owned-child closure.
//!
//! # Status: INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED
//!
//! This crate contains **internal, verifiable interaction models only**
//! (SPEC P7 §0). It verifies the durable-interaction semantics of the frozen
//! 13 opcodes / 22 journal events / 11 runtime commands as single-process
//! simulations over the P5 in-memory transaction store. It does **not**
//! implement production Signal/Timer/Child services, so cross-process durable
//! interaction guarantees are NOT verified.
//!
//! Explicit non-claims:
//!
//! * **No HTTP/webhook ingress, no production timer scheduler, no production
//!   child run service** (SPEC P7 §14). Authenticator and schema validator are
//!   explicit fakes marked `TEST`; their decisions are not production
//!   PolicyDecisions and never become a frozen permission rule.
//! * **No worker wire ABI / no interaction wire ABI.** None of the 18 audited
//!   objects (WaitState, CorrelationHandle, InteractionId, SignalEnvelope,
//!   TimerState/TimerId, ChildExecution/ChildRunBinding, …) has a frozen
//!   field-level AFIDL; the types here are internal restricted
//!   representations. Field-level schemas and the cross-epoch correlation
//!   rule remain BLOCKED.
//! * **No new workflow truth plane.** The three services are pure candidate
//!   producers: they construct [`af_durability::ExternalSemanticCandidate`]
//!   values and never call admission, turn commit or journal append. Only
//!   the run owner's P5 gate admits a candidate; the P4 reducer remains the
//!   only interpreter of admitted facts.
//! * **No new digest domain.** Internal derivations reuse the P5 plain
//!   SHA-256 helper ([`af_durability::journal::internal_sha2`]); no
//!   [`af_core::DigestDomain`], no HashV1, no serde.
//! * **Command ACK is not a semantic fact.** ArmWait/ScheduleTimer/
//!   StartChildExecution ACKs stay P5 outbox bookkeeping; only canonical
//!   `SignalAccepted` / `TimerFired` / `ChildStarted` / `ChildTerminal`
//!   facts (frozen 22-family names consumed from `af-spec`/P4 vocabulary)
//!   move semantic state.
//! * **Await allocates no worker and holds no lease.** Await is a passive
//!   durable suspension; its ARMED state lives in the P4 semantic state and
//!   the module never touches the P6 controller/lease/permit surface.
//! * **Virtual time is explicit input.** The timer service is driven by
//!   [`timer::VirtualTime`] only; the crate source contains no wall-clock,
//!   sleep or thread wait.
//! * **No detached child.** Every simulated child is owned by exactly one
//!   parent scope; terminal owner ⇒ no active owned child is enforced.
//!
//! Module map (v6 §4.4, §22.4, §22.7, §24.7–§24.11, §24.19–§24.22):
//!
//! | module | content |
//! |---|---|
//! | [`identity`] | InteractionId/CorrelationHandle/TimerId/ChildExecutionId typed internal identities (P1 categories) |
//! | [`signal`] | FakeAuthenticator/FakeSignalValidator + SignalIngress → candidate (never a writer) |
//! | [`mailbox`] | derived mailbox views: JournalSeq order, single-consumer matching, journal-only reconstruction |
//! | [`timer`] | FakeTimerService: explicit virtual time, active/fired/closed side state, fire candidates |
//! | [`child`] | FakeChildRuntime: child phases, Start/Cancel, ownership registry, terminal candidates |
//! | [`dispatch`] | internal outbox driver: claims pending commands, runs the P5 SimulatedHandler, records ACKs |
//! | [`invariants`] | P7 interaction state invariants over the P4 semantic state (mailbox order, latch/closure rules) |

pub mod child;
pub mod dispatch;
pub mod identity;
pub mod invariants;
pub mod mailbox;
pub mod signal;
pub mod timer;

pub use child::{
    ChildCancelOutcome, ChildCandidate, ChildRuntimeError, ChildSidePhase, FakeChildRuntime,
    OwnershipError,
};
pub use dispatch::{AckRecord, OutboxDispatchFilter, dispatch_pending, fail_and_redeliver};
pub use identity::{ChildExecutionId, CorrelationHandle, InteractionId, TimerId};
pub use invariants::{InteractionViolation, check_all, check_interaction_invariants};
pub use mailbox::{MailboxView, reconstruct_mailbox_from_journal};
pub use signal::{
    FakeAuthenticator, FakeSignalValidator, IngressRejection, SignalEnvelope, SignalIngress,
};
pub use timer::{
    FakeTimerService, TimerCancelOutcome, TimerFireCandidate, TimerPhase, TimerServiceError,
    VirtualTime,
};
