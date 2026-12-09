//! Live/Replay shared-decision verification (v6 §24.6).
//!
//! Live and replay run the SAME reducer decision function: live mode
//! `compute → emit proposal`; replay mode `compute → exact-compare against
//! the recorded decision facts`. Recorded decisions are never semantic
//! instructions, and missing, extra or different decisions are the frozen
//! `REDUCER_DECISION_*` incident family — the reducer never continues on
//! either side's authority.

use crate::reducer;
use crate::state::{
    EventPayload, LiveTurnOutcome, ReducerError, ReferenceEvent, ReferenceSemanticState,
};

/// The frozen incident names (v6 §24.6 `REDUCER_DECISION_*`).
pub mod incident {
    pub const MISSING: &str = "REDUCER_DECISION_MISSING";
    pub const EXTRA: &str = "REDUCER_DECISION_EXTRA";
    pub const DIFFERENT: &str = "REDUCER_DECISION_DIFFERENT";
    pub const OUT_OF_ORDER: &str = "REDUCER_DECISION_OUT_OF_ORDER";
}

/// Replays one accepted external stimulus against its recorded decision
/// facts and verifies the independently computed decisions.
///
/// # Errors
/// [`ReducerError::ReducerDecisionMismatch`] when the computed decisions
/// for this turn are missing, extra, different or reordered relative to the
/// recorded facts.
pub fn replay_turn(
    plan: &crate::plan::ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    external_event: &ReferenceEvent,
    recorded_decisions: &[ReferenceEvent],
) -> Result<LiveTurnOutcome, ReducerError> {
    for decision in recorded_decisions {
        if !decision.payload.is_internal_decision() {
            return Err(ReducerError::ReducerDecisionMismatch(format!(
                "{}: recorded event {} is not an internal decision",
                incident::DIFFERENT,
                decision.event_key
            )));
        }
    }
    // Compute first — the recorded facts are not inputs to the computation.
    let outcome = reducer::step(plan, state, Some(external_event))?;
    // Register the recorded facts after the computation, then compare in
    // journal order.
    for decision in recorded_decisions {
        state.journal_head_seq += 1;
        // Decision facts extend the same turn's journal segment.
        state
            .recorded_decisions
            .push(crate::state::RecordedDecision {
                event_key: decision.event_key.clone(),
                journal_seq: state.journal_head_seq,
                payload: decision.payload.clone(),
            });
    }
    verify(outcome.decisions.as_slice(), recorded_decisions)?;
    Ok(outcome)
}

/// Exact comparison of computed proposals against recorded decisions:
/// existence, type, payload, and order (v6 §24.6).
///
/// # Errors
/// [`ReducerError::ReducerDecisionMismatch`] on any difference.
pub fn verify(
    computed: &[crate::state::InternalDecisionProposal],
    recorded: &[ReferenceEvent],
) -> Result<(), ReducerError> {
    if computed.len() > recorded.len() {
        return Err(ReducerError::ReducerDecisionMismatch(format!(
            "{}: turn computed {} decision(s) but only {} are recorded",
            incident::MISSING,
            computed.len(),
            recorded.len()
        )));
    }
    if computed.len() < recorded.len() {
        return Err(ReducerError::ReducerDecisionMismatch(format!(
            "{}: turn computed {} decision(s) but {} are recorded",
            incident::EXTRA,
            computed.len(),
            recorded.len()
        )));
    }
    for (index, (proposal, fact)) in computed.iter().zip(recorded.iter()).enumerate() {
        if proposal.journal_event_name != fact.payload.event_type() {
            return Err(ReducerError::ReducerDecisionMismatch(format!(
                "{}: position {index} computed {} but recorded {}",
                incident::DIFFERENT,
                proposal.journal_event_name,
                fact.payload.event_type()
            )));
        }
        if proposal.payload != fact.payload {
            return Err(ReducerError::ReducerDecisionMismatch(format!(
                "{}: position {index} payload differs from the recorded decision",
                incident::DIFFERENT
            )));
        }
    }
    let _ = incident::OUT_OF_ORDER;
    Ok(())
}

/// Whether a payload is one of the five decision payloads (re-exported
/// convenience for tests).
#[must_use]
pub const fn is_decision(payload: &EventPayload) -> bool {
    payload.is_internal_decision()
}

// `verify` compares owned payloads by value; the reference above already
// borrows them, so the comparison uses the derived PartialEq directly.
