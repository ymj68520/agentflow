//! The restricted internal turn-proposal builder (SPEC P5 §6.2).
//!
//! The production reducer does not exist yet, so the `AppendTurn`
//! transaction layer accepts *pre-verified* turn proposals through this
//! restricted internal interface. The builder:
//!
//! * computes the turn with the P4 reference reducer (`reducer::step` — the
//!   same decision function live and replay share);
//! * mirrors the durable decision registration **exactly** as the replay
//!   path does (`journal_head_seq` advance + `recorded_decisions` append),
//!   so live-proposed and replay-verified journals stay comparable;
//! * derives deterministic decision EventKeys from authoritative store data
//!   (event name + occurrence key + per-slot ordinal — never timestamps or
//!   randomness).
//!
//! This is NOT a public write-anything API: the builder only turns reducer
//! output into a proposal for the next `AppendTurn` of this Run under the
//! current owner's fence; arbitrary semantic-state or command writes are
//! not expressible. Full production `AppendTurn` activation requires a
//! trusted production reducer, frozen Plan/State schemas and valid writer
//! authority (all still BLOCKED — P3 report, P4 report §12).

use crate::error::DurabilityError;
use crate::fencing::JournalWriterFence;
use crate::store::DurabilityStore;
use crate::turn::{TurnKey, TurnProposal};
use af_reference_interpreter::{
    LiveTurnOutcome, RecordedDecision, ReferenceEvent, ReferenceSemanticState,
    plan::ReferencePlanInput, reducer,
};

/// The turn builder for one Run (owner-side helper).
pub struct TurnBuilder<'a> {
    store: &'a DurabilityStore,
    plan: &'a ReferencePlanInput<'a, 'a>,
}

impl<'a> TurnBuilder<'a> {
    /// Binds the builder to a store and pinned plan.
    #[must_use]
    pub const fn new(store: &'a DurabilityStore, plan: &'a ReferencePlanInput<'a, 'a>) -> Self {
        Self { store, plan }
    }

    /// Builds the proposal for the next `AppendTurn`:
    ///
    /// * `external_seq = Some(seq)` — interpret exactly the accepted fact
    ///   at `seq` (the gate must be closed on it);
    /// * `external_seq = None` — a no-event scheduling turn (gate open).
    ///
    /// Returns the proposal plus the live reducer outcome (its commands
    /// become the outbox draft; its decisions the journal segment draft).
    ///
    /// # Errors
    /// [`DurabilityError::GateClosed`] on a foreign external seq,
    /// [`DurabilityError::TurnStructural`] on reducer fail-closed errors.
    pub fn build(
        &self,
        fence: &JournalWriterFence,
        turn_no: u64,
        external_seq: Option<u64>,
    ) -> Result<(TurnProposal, LiveTurnOutcome), DurabilityError> {
        // The stimulus must be the single unprocessed fact.
        let head = self
            .store
            .journal()
            .last()
            .map_or(0, |event| event.journal_seq);
        let processed = self.store.state().processed_journal_seq;
        match external_seq {
            Some(seq) if seq == head && processed + 1 == head => {}
            Some(seq) => {
                return Err(DurabilityError::TurnStructural(format!(
                    "external_seq {seq} is not the single unprocessed head {head} (processed {processed})"
                )));
            }
            None if head == processed => {}
            None => {
                return Err(DurabilityError::GateClosed { head, processed });
            }
        }
        let mut state = self.store.state().clone();
        let fact = external_seq.map(|seq| {
            let envelope = &self.store.journal()[usize::try_from(seq).unwrap_or(usize::MAX) - 1];
            ReferenceEvent {
                event_key: envelope.event_key.clone(),
                journal_seq: envelope.journal_seq,
                event_type: envelope.event_type,
                payload: envelope.payload.clone(),
            }
        });
        // Live compute (compute → record; the recorded facts are appended
        // durably by the AppendTurn, not silently trusted).
        let outcome = reducer::step(self.plan, &mut state, fact.as_ref()).map_err(|error| {
            DurabilityError::TurnStructural(format!("reducer rejected the turn: {error}"))
        })?;
        // Mirror the replay path's registration exactly: each decision
        // extends the journal head and becomes a recorded decision; the
        // whole turn segment counts as processed at quiescence.
        let mut decisions = Vec::with_capacity(outcome.decisions.len());
        for proposal in &outcome.decisions {
            state.journal_head_seq += 1;
            let seq = state.journal_head_seq;
            let key = self.decision_key(proposal.journal_event_name, &proposal.payload, &decisions);
            state.recorded_decisions.push(RecordedDecision {
                event_key: key.clone(),
                journal_seq: seq,
                payload: proposal.payload.clone(),
            });
            decisions.push((key, proposal.payload.clone()));
        }
        state.processed_journal_seq = state.journal_head_seq;
        let commands = outcome
            .commands
            .iter()
            .map(|intent| {
                (
                    crate::outbox::CommandSlotKey(intent.command_slot_key.clone()),
                    intent.payload.clone(),
                )
            })
            .collect();
        let processed_seq_after = state.journal_head_seq;
        let proposal = TurnProposal {
            turn: TurnKey {
                run_id: self.store.run().run_id.clone(),
                epoch: self.store.run().epoch.0,
                turn_no,
            },
            base_version: self.store.version(),
            fence_generation: fence.owner_generation,
            external_seq,
            decisions,
            state_after: state,
            processed_seq_after,
            commands,
        };
        Ok((proposal, outcome))
    }

    /// Deterministic decision EventKey:
    /// `"{event_name}/{occurrence-key}/{ordinal}"` where the ordinal counts
    /// the previously accepted keys with the same prefix in the committed
    /// journal plus earlier decisions staged in this same turn (authoritative
    /// deterministic order only — no clocks, no randomness).
    fn decision_key(
        &self,
        event_name: &str,
        payload: &af_reference_interpreter::EventPayload,
        staged: &[(String, af_reference_interpreter::EventPayload)],
    ) -> String {
        let occurrence = match payload {
            af_reference_interpreter::EventPayload::SelectCaseChosen { occurrence, .. }
            | af_reference_interpreter::EventPayload::RaceWinnerChosen { occurrence, .. }
            | af_reference_interpreter::EventPayload::IterationGuardDecision {
                occurrence, ..
            }
            | af_reference_interpreter::EventPayload::RetryDecision { occurrence, .. }
            | af_reference_interpreter::EventPayload::AttemptRetryDecision { occurrence, .. } => {
                occurrence.key()
            }
            _ => String::new(),
        };
        let prefix = format!("{event_name}/{occurrence}/");
        let ordinal = self
            .store
            .journal()
            .iter()
            .filter(|envelope| envelope.event_key.starts_with(&prefix))
            .count()
            + staged
                .iter()
                .filter(|(key, _)| key.starts_with(&prefix))
                .count()
            + 1;
        format!("{prefix}{ordinal}")
    }
}

/// Provenance wrapper for a proposal built and independently replay-verified
/// by `build_verified_proposal`. Legacy negative tests may mutate it; the real
/// authorization boundary is the subsequent opaque stage/install/publication
/// pipeline, which revalidates identity, fence, base and committed material.
#[derive(Debug, Clone)]
pub struct VerifiedProposal(TurnProposal);

impl VerifiedProposal {
    pub(crate) fn into_proposal(self) -> TurnProposal {
        self.0
    }
}

impl std::ops::Deref for VerifiedProposal {
    type Target = TurnProposal;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for VerifiedProposal {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Convenience: builds and immediately verifies the proposal against the
/// replay path (compute → register → verify is the same function live and
/// replay share), then returns it ready for [`crate::store::DurabilityStore::commit_turn`].
///
/// # Errors
/// See [`TurnBuilder::build`].
pub fn build_verified_proposal(
    store: &DurabilityStore,
    plan: &ReferencePlanInput<'_, '_>,
    fence: &JournalWriterFence,
    turn_no: u64,
    external_seq: Option<u64>,
) -> Result<(VerifiedProposal, LiveTurnOutcome), DurabilityError> {
    let (proposal, outcome) = TurnBuilder::new(store, plan).build(fence, turn_no, external_seq)?;
    // Independent cross-check: replay the same segment through the shared
    // replay path against the proposal's own state; any divergence between
    // the live decision function and the recorded segment fails closed.
    let mut replay_state: ReferenceSemanticState = store.state().clone();
    let fact = external_seq.map(|seq| {
        let envelope = &store.journal()[usize::try_from(seq).unwrap_or(usize::MAX) - 1];
        ReferenceEvent {
            event_key: envelope.event_key.clone(),
            journal_seq: envelope.journal_seq,
            event_type: envelope.event_type,
            payload: envelope.payload.clone(),
        }
    });
    if let Some(fact) = &fact {
        let recorded: Vec<ReferenceEvent> = proposal
            .decisions
            .iter()
            .enumerate()
            .map(|(index, (key, payload))| ReferenceEvent {
                event_key: key.clone(),
                journal_seq: store.journal().last().map_or(0, |event| event.journal_seq)
                    + index as u64
                    + 1,
                event_type: payload.event_type(),
                payload: payload.clone(),
            })
            .collect();
        af_reference_interpreter::replay::replay_turn(plan, &mut replay_state, fact, &recorded)
            .map_err(|error| {
                DurabilityError::TurnStructural(format!(
                    "proposal failed independent replay verification: {error}"
                ))
            })?;
        // The replay reaches the same segment-end bookkeeping as the live
        // builder (segment processed to quiescence through its last fact).
        replay_state.processed_journal_seq = proposal.processed_seq_after;
        let replay_projection = crate::projection::SemanticStateProjection::of(&replay_state);
        let live_projection = crate::projection::SemanticStateProjection::of(&proposal.state_after);
        if replay_projection != live_projection {
            return Err(DurabilityError::TurnStructural(
                "live and replay states diverged for the same proposal".to_owned(),
            ));
        }
    }
    Ok((VerifiedProposal(proposal), outcome))
}
