//! `af-reference-interpreter` — the single-threaded pure deterministic
//! reference interpreter over the 13 frozen opcodes (TODO-ARTIFACT-003
//! reference implementation, SPEC task §4).
//!
//! Purpose: an **independent implementation** of the frozen control
//! semantics, for cross-validation of the future production reducer. It is
//! explicitly reference/test-only:
//!
//! - single-process, single-threaded, pure deterministic transitions;
//! - no network, no real worker, no real effect, no database, no scheduler,
//!   no policy server, no secret store, no wall clock, no randomness —
//!   external facts and virtual time are explicit test inputs;
//! - the core transition logic never calls a production reducer (none
//!   exists) and never produces a durable wire ABI;
//! - the P3 `PlanCore::publishable()` gate is untouched: the plan input
//!   here is an explicit reference/test-only adapter over already-statically-
//!   validated IR ([`plan::ReferencePlanInput`]), never a published plan.
//!
//! Semantics implemented per opcode come from v6 §22.4/§22.7/§22.8,
//! §24.7–§24.12 and the P2 normative sheets. Conditions whose machine
//! predicates are not frozen are implemented as marked
//! `REFERENCE-INTERPRETATION` transitions or fail closed; the P2
//! `missing_machine_fields` stay BLOCKED.
//!
//! Identity: runtime occurrences classify as
//! [`af_core::identity::RuntimeOccurrence`] under the P1
//! [`af_core::identity::IdentityCategory`] system; occurrence paths use
//! only the frozen deterministic ordinals (branch/iteration/occurrence).

pub mod eval;
pub mod invariants;
pub mod plan;
pub mod reducer;
pub mod replay;
pub mod state;

pub use invariants::{InvariantViolation, check as check_invariants};
pub use plan::{ReferencePlanInput, ReferenceProfile};
pub use reducer::{REDUCER_CLOSURE_REVISION, step};
pub use replay::{replay_turn, verify};
pub use state::{
    AttemptPhase, AwaitState, CallSubflowState, ChildPhase, CommandPayload, CompensationEntry,
    CompensationPhase, CompensationState, ComputationInstanceState, ComputationOccurrence,
    EffectLedgerEntry, EffectReceiptState, EventPayload, HandleState, InstanceKind,
    InternalDecisionProposal, InvocationPhase, InvocationState, IterateState, LifecyclePhase,
    LiveTurnOutcome, MailboxSignal, OccurrencePath, OccurrenceStep, ParallelState, RaceState,
    RecordedDecision, ReducerError, ReferenceEvent, ReferenceSemanticState, RunContext,
    RuntimeCommandIntent, SelectState, SequenceState, TerminalOutcome, TimeoutState,
};
