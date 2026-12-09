//! Recovery: canonical full replay vs checkpoint+tail recovery and their
//! semantic equivalence (v6 §6.6/§6.7, §22.8, §24.19; SPEC P5 §8/§11).
//!
//! Authority discipline: the journal is the only workflow semantic truth.
//! Recovery always validates the journal first (`verify_integrity` —
//! unknown content fails closed, never skipped), then selects the highest
//! verifiable checkpoint K ≤ N (checkpoint failure degrades gracefully to
//! an earlier checkpoint or to `RunStarted` genesis), then replays the
//! canonical tail through the shared replay path of the P4 reference
//! interpreter (`replay_turn` — the same decision function as live mode,
//! recorded decisions verified exactly).
//!
//! Equivalence is asserted over the typed semantic projection (SPEC P5
//! §11.1) — the frozen `StateDigest` rule does not exist, so no StateDigest
//! claim is made here.

use crate::checkpoint::{CheckpointRejection, PlanPin, select_best};
use crate::error::DurabilityError;
use crate::journal::JournalEventEnvelope;
use crate::projection::SemanticStateProjection;
use crate::store::DurabilityStore;
use crate::turn::TurnKey;
use af_reference_interpreter::{
    ReferenceEvent, ReferenceSemanticState, plan::ReferencePlanInput, reducer, replay,
};

/// Result of a recovery run.
#[derive(Debug)]
pub struct RecoveryOutcome {
    /// The recovered state (from full replay or checkpoint + tail).
    pub state: ReferenceSemanticState,
    /// The checkpoint (if any) recovery was based on (internal snapshot
    /// identity: its position + processed seq).
    pub checkpoint_processed_seq: Option<u64>,
    /// Canonical seqs durably accepted but NOT processed at the committed
    /// pointer (the pending stimulus the recovered owner must interpret
    /// next; the gate is closed on them).
    pub unprocessed: Vec<u64>,
}

/// Full canonical replay from `RunStarted` genesis (Recovery Replay, v6
/// §6.7): every committed, processed fact is re-interpreted through the
/// shared replay path, recorded decisions verified exactly. Facts beyond
/// the committed processed pointer are the pending stimulus (crash point 3:
/// fact committed, turn not yet executed).
///
/// # Errors
/// [`DurabilityError::UnknownJournalContent`] / seq violations on corrupted
/// journal content (fail closed — never skip), and any replay mismatch.
pub fn full_replay(
    store: &DurabilityStore,
    plan: &ReferencePlanInput<'_, '_>,
) -> Result<RecoveryOutcome, DurabilityError> {
    require_bound_revision(store)?;
    let journal = store.journal();
    store.committed_journal_integrity()?;
    let mut state = fresh_state(store);
    let processed_limit = store.state().processed_journal_seq;
    let turns: Vec<_> = store.turn_records().collect();
    replay_journal_into(plan, &mut state, journal, &turns, 0, processed_limit)?;
    Ok(RecoveryOutcome {
        state,
        checkpoint_processed_seq: None,
        unprocessed: unprocessed_seqs(journal, processed_limit),
    })
}

/// Canonical seqs accepted beyond the committed processed pointer.
fn unprocessed_seqs(journal: &[JournalEventEnvelope], processed_limit: u64) -> Vec<u64> {
    journal
        .iter()
        .map(|envelope| envelope.journal_seq)
        .filter(|seq| *seq > processed_limit)
        .collect()
}

/// Checkpoint + tail recovery: select the highest verifiable checkpoint,
/// validate it, then replay only the canonical tail after it. Checkpoint
/// failure (corrupt / stale / unknown version) falls back to an earlier
/// checkpoint or to genesis — unknown journal content never does.
///
/// # Errors
/// Journal integrity errors (fail closed) or replay mismatch.
pub fn checkpoint_tail_replay(
    store: &DurabilityStore,
    plan: &ReferencePlanInput<'_, '_>,
    plan_pin: &PlanPin,
) -> Result<RecoveryOutcome, DurabilityError> {
    let journal = store.journal();
    store.committed_journal_integrity()?;
    let head = journal.last().map_or(0, |event| event.journal_seq);
    let run = store.run();
    let selected = select_best(
        store.checkpoints(),
        &run.run_id,
        run.epoch.0,
        plan_pin,
        journal,
        head,
    );
    let Some(index) = selected else {
        // No verifiable checkpoint: genesis replay is the fallback.
        return full_replay(store, plan);
    };
    replay_checkpoint(store, plan, plan_pin, index)
}

/// Replays from one already-selected checkpoint.
///
/// The snapshot has no turn cursor. A no-fact scheduling turn does not advance
/// `processed_journal_seq`, so a fact walk after the snapshot can miss a child
/// created by `reducer::step(None)`. The cursor is the latest committed turn
/// whose projection digest equals the checkpoint closure at that processed
/// seq. A digest that leaves and returns at the same seq is ambiguous and
/// fails closed. This does not add a checkpoint field, a journal event, or a
/// command dispatch.
///
/// # Errors
/// Journal integrity errors, an unverifiable snapshot, an unresolved cursor,
/// or a replay mismatch.
pub fn replay_checkpoint(
    store: &DurabilityStore,
    plan: &ReferencePlanInput<'_, '_>,
    plan_pin: &PlanPin,
    index: usize,
) -> Result<RecoveryOutcome, DurabilityError> {
    require_bound_revision(store)?;
    let journal = store.journal();
    store.committed_journal_integrity()?;
    let checkpoint = store.checkpoints().get(index).ok_or_else(|| {
        DurabilityError::RecoveryMismatch(format!("checkpoint index {index} is absent"))
    })?;
    if let Err(rejection) =
        checkpoint.validate(&store.run().run_id, store.run().epoch.0, plan_pin, journal)
    {
        return Err(recovery_rejection(&rejection));
    }
    let mut state = checkpoint.state.clone();
    let tail_from = checkpoint.processed_journal_seq;
    let processed_limit = store.state().processed_journal_seq;
    let turns: Vec<_> = store.turn_records().collect();
    let cursor = resolve_checkpoint_cursor(checkpoint, &turns)?;
    replay_tail_after_cursor(
        plan,
        &mut state,
        journal,
        &turns,
        cursor,
        tail_from,
        processed_limit,
    )?;
    Ok(RecoveryOutcome {
        state,
        checkpoint_processed_seq: Some(tail_from),
        unprocessed: unprocessed_seqs(journal, processed_limit),
    })
}

/// Refuses a journal that has no explicit reducer-revision binding.
///
/// The bytes are not inspected. Journal shape is not a version, and this
/// function does not select historical or corrected semantics by guessing.
pub fn recover_unbound_journal(journal: &[u8]) -> Result<RecoveryOutcome, DurabilityError> {
    let _ = journal;
    Err(DurabilityError::HistoricalReducerRevisionUnbound)
}

fn require_bound_revision(store: &DurabilityStore) -> Result<(), DurabilityError> {
    if store.reducer_revision() == af_reference_interpreter::REDUCER_CLOSURE_REVISION {
        Ok(())
    } else {
        Err(DurabilityError::HistoricalReducerRevisionUnbound)
    }
}

fn resolve_checkpoint_cursor(
    checkpoint: &crate::checkpoint::CheckpointStateSnapshot,
    turns: &[&crate::turn::CommittedTurn],
) -> Result<u64, DurabilityError> {
    let processed = checkpoint.processed_journal_seq;
    let digest = checkpoint.state_projection_digest;
    let mut at_seq: Vec<_> = turns
        .iter()
        .copied()
        .filter(|turn| turn.processed_seq == processed)
        .collect();
    at_seq.sort_by_key(|turn| turn.turn.turn_no);
    if at_seq.is_empty() {
        return Err(DurabilityError::RecoveryMismatch(
            "checkpoint cursor unresolved: no committed turn shares the checkpoint processed seq"
                .to_owned(),
        ));
    }
    let mut seen_match = false;
    let mut left_match = false;
    let mut cursor = None;
    for turn in at_seq {
        let matches = turn.state_projection_digest == digest;
        if matches && left_match {
            return Err(DurabilityError::RecoveryMismatch(
                "checkpoint cursor ambiguous: projection returned to the checkpoint digest after diverging at the same processed seq"
                    .to_owned(),
            ));
        }
        if matches {
            seen_match = true;
            cursor = Some(turn.turn.turn_no);
        } else if seen_match {
            left_match = true;
        }
    }
    cursor.ok_or_else(|| {
        DurabilityError::RecoveryMismatch(
            "checkpoint cursor unresolved: no turn projection matches the checkpoint closure"
                .to_owned(),
        )
    })
}

fn replay_tail_after_cursor(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    journal: &[JournalEventEnvelope],
    turns: &[&crate::turn::CommittedTurn],
    cursor: u64,
    skip: u64,
    processed_limit: u64,
) -> Result<(), DurabilityError> {
    let mut ordered = turns.to_vec();
    ordered.sort_by_key(|turn| turn.turn.turn_no);
    let mut claimed = std::collections::BTreeSet::new();
    let decision_seqs: std::collections::BTreeSet<u64> = turns
        .iter()
        .flat_map(|turn| turn.decision_events.iter().map(|(seq, _)| *seq))
        .collect();
    for turn in ordered {
        if turn.processed_seq > processed_limit {
            return Err(DurabilityError::RecoveryMismatch(format!(
                "turn {} is past the committed processed pointer",
                turn.turn.label()
            )));
        }
        if turn.turn.turn_no <= cursor {
            if let Some(seq) = turn.external_seq {
                if seq > skip {
                    return Err(DurabilityError::RecoveryMismatch(format!(
                        "turn {} is inside the checkpoint cursor but names fact {seq} after seq {skip}",
                        turn.turn.label()
                    )));
                }
                claimed.insert(seq);
            }
            continue;
        }
        match turn.external_seq {
            Some(seq) if seq > processed_limit => {}
            Some(seq) if seq <= skip => {
                return Err(DurabilityError::RecoveryMismatch(format!(
                    "turn {} follows the checkpoint cursor but names fact {seq} at or before seq {skip}",
                    turn.turn.label()
                )));
            }
            Some(seq) => {
                claimed.insert(seq);
                replay_fact_turn(plan, state, journal, turn, seq)?;
            }
            None => replay_scheduling_turn(plan, state, journal, turn)?,
        }
    }
    for envelope in journal
        .iter()
        .filter(|envelope| envelope.journal_seq > skip && envelope.journal_seq <= processed_limit)
        .filter(|envelope| !decision_seqs.contains(&envelope.journal_seq))
        .filter(|envelope| !claimed.contains(&envelope.journal_seq))
    {
        if envelope.event_type != envelope.payload.event_type() {
            return Err(DurabilityError::UnknownJournalContent {
                detail: format!(
                    "seq {}: event type {:?} does not match payload",
                    envelope.journal_seq, envelope.event_type
                ),
            });
        }
        let fact = ReferenceEvent {
            event_key: envelope.event_key.clone(),
            journal_seq: envelope.journal_seq,
            event_type: envelope.event_type,
            payload: envelope.payload.clone(),
        };
        reducer::step(plan, state, Some(&fact)).map_err(|error| replay_error(&error))?;
    }
    Ok(())
}

/// Full-replay vs checkpoint+tail semantic equivalence (SPEC P5 §11.1):
/// same `Plan + Pinned Baseline + Canonical Journal` must produce the same
/// semantic state under both recovery strategies.
///
/// # Errors
/// [`DurabilityError::RecoveryMismatch`] when the projections differ, or
/// any recovery error.
pub fn verify_recovery_equivalence(
    store: &DurabilityStore,
    plan: &ReferencePlanInput<'_, '_>,
    plan_pin: &PlanPin,
) -> Result<(), DurabilityError> {
    let full = full_replay(store, plan)?;
    let tailed = checkpoint_tail_replay(store, plan, plan_pin)?;
    let full_projection = SemanticStateProjection::of(&full.state);
    let tail_projection = SemanticStateProjection::of(&tailed.state);
    if full_projection != tail_projection {
        return Err(DurabilityError::RecoveryMismatch(format!(
            "full replay and checkpoint+tail disagree (digests {:?} vs {:?})",
            hex::encode(full_projection.digest()),
            hex::encode(tail_projection.digest())
        )));
    }
    // The committed store pointer must agree with canonical replay too:
    // the owner's local memory is never the truth.
    let committed_projection = SemanticStateProjection::of(store.state());
    if committed_projection != full_projection {
        return Err(DurabilityError::RecoveryMismatch(
            "committed state pointer disagrees with canonical full replay".to_owned(),
        ));
    }
    Ok(())
}

/// Rebuilds the pre-journal fresh state for one run.
fn fresh_state(store: &DurabilityStore) -> ReferenceSemanticState {
    ReferenceSemanticState::new(af_reference_interpreter::RunContext {
        run_id: store.run().run_id.clone(),
        execution_epoch: u32::try_from(store.run().epoch.0).unwrap_or(u32::MAX),
    })
}

/// Replays `journal[skip..processed_limit]` into `state` through the shared
/// replay path. External facts are applied with [`replay::replay_turn`]; the
/// internal decision events of each turn are the recorded side verified
/// exactly (missing / extra / different → fail closed). Facts at or beyond
/// `processed_limit` are the pending stimulus and are not applied.
fn replay_journal_into(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    journal: &[JournalEventEnvelope],
    turns: &[&crate::turn::CommittedTurn],
    skip: u64,
    processed_limit: u64,
) -> Result<(), DurabilityError> {
    // A no-fact scheduling turn is a committed deterministic reducer step.
    // Full replay must re-execute it; the journal does not contain the child
    // creation, and copying `state_after` would trust owner memory. Checkpoint
    // tail keeps the fact walk: the snapshot already includes earlier
    // scheduling turns, and it does not record a turn cursor.
    if skip == 0 && turns.iter().any(|turn| turn.external_seq.is_none()) {
        return replay_with_scheduling_turns(plan, state, journal, turns, processed_limit);
    }
    // Decision envelopes are consumed through their turn records (replay
    // registration) — never re-applied as external facts.
    let decision_seqs: std::collections::BTreeSet<u64> = turns
        .iter()
        .flat_map(|turn| turn.decision_events.iter().map(|(seq, _)| *seq))
        .collect();
    for envelope in journal
        .iter()
        .skip(usize::try_from(skip).unwrap_or(usize::MAX))
        .take_while(|envelope| envelope.journal_seq <= processed_limit)
        .filter(|envelope| !decision_seqs.contains(&envelope.journal_seq))
    {
        // Envelope-level integrity was verified for the whole journal; the
        // per-fact type is still re-checked here (defense in depth).
        if envelope.event_type != envelope.payload.event_type() {
            return Err(DurabilityError::UnknownJournalContent {
                detail: format!(
                    "seq {}: event type {:?} does not match payload",
                    envelope.journal_seq, envelope.event_type
                ),
            });
        }
        let turn = turns
            .iter()
            .find(|turn| turn.external_seq == Some(envelope.journal_seq));
        let fact = ReferenceEvent {
            event_key: envelope.event_key.clone(),
            journal_seq: envelope.journal_seq,
            event_type: envelope.event_type,
            payload: envelope.payload.clone(),
        };
        match turn {
            Some(turn) => {
                let decisions: Vec<ReferenceEvent> = turn
                    .decision_events
                    .iter()
                    .map(|(seq, key)| {
                        let decision_envelope = journal
                            .iter()
                            .find(|event| event.journal_seq == *seq)
                            .ok_or_else(|| DurabilityError::UnknownJournalContent {
                                detail: format!(
                                    "decision seq {seq} of turn {} missing from journal",
                                    turn.turn.label()
                                ),
                            })?;
                        Ok(ReferenceEvent {
                            event_key: key.clone(),
                            journal_seq: *seq,
                            event_type: decision_envelope.event_type,
                            payload: decision_envelope.payload.clone(),
                        })
                    })
                    .collect::<Result<Vec<_>, DurabilityError>>()?;
                replay::replay_turn(plan, state, &fact, &decisions)
                    .map_err(|error| replay_error(&error))?;
                // The turn segment is processed to quiescence through its
                // last decision (mirrors the live builder bookkeeping).
                state.processed_journal_seq = turn.processed_seq;
            }
            None => {
                // A fact with no turn record (e.g. RunStarted processing is
                // a turn; duplicates never reach the journal) is replayed
                // with no recorded decisions — any computed decision then
                // fails the exact comparison.
                af_reference_interpreter::reducer::step(plan, state, Some(&fact))
                    .map_err(|error| replay_error(&error))?;
            }
        }
    }
    Ok(())
}

/// Replays committed turns in `turn_no` order, including no-fact scheduling
/// turns. Fact turns keep exact decision verification. Scheduling turns call
/// the same `reducer::step(None)` the live builder used and do not dispatch
/// commands, so an invoke, permit, or handler is not repeated.
fn replay_with_scheduling_turns(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    journal: &[JournalEventEnvelope],
    turns: &[&crate::turn::CommittedTurn],
    processed_limit: u64,
) -> Result<(), DurabilityError> {
    let mut ordered = turns.to_vec();
    ordered.sort_by_key(|turn| turn.turn.turn_no);
    let mut claimed = std::collections::BTreeSet::new();
    let decision_seqs: std::collections::BTreeSet<u64> = turns
        .iter()
        .flat_map(|turn| turn.decision_events.iter().map(|(seq, _)| *seq))
        .collect();
    for turn in ordered {
        match turn.external_seq {
            Some(seq) if seq > processed_limit => {}
            Some(seq) => {
                claimed.insert(seq);
                replay_fact_turn(plan, state, journal, turn, seq)?;
            }
            None => replay_scheduling_turn(plan, state, journal, turn)?,
        }
    }
    for envelope in journal
        .iter()
        .filter(|envelope| envelope.journal_seq <= processed_limit)
        .filter(|envelope| !decision_seqs.contains(&envelope.journal_seq))
        .filter(|envelope| !claimed.contains(&envelope.journal_seq))
    {
        if envelope.event_type != envelope.payload.event_type() {
            return Err(DurabilityError::UnknownJournalContent {
                detail: format!(
                    "seq {}: event type {:?} does not match payload",
                    envelope.journal_seq, envelope.event_type
                ),
            });
        }
        let fact = ReferenceEvent {
            event_key: envelope.event_key.clone(),
            journal_seq: envelope.journal_seq,
            event_type: envelope.event_type,
            payload: envelope.payload.clone(),
        };
        reducer::step(plan, state, Some(&fact)).map_err(|error| replay_error(&error))?;
    }
    Ok(())
}

fn replay_fact_turn(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    journal: &[JournalEventEnvelope],
    turn: &crate::turn::CommittedTurn,
    seq: u64,
) -> Result<(), DurabilityError> {
    let envelope = journal
        .iter()
        .find(|event| event.journal_seq == seq)
        .ok_or_else(|| DurabilityError::UnknownJournalContent {
            detail: format!("external seq {seq} missing from journal"),
        })?;
    if envelope.event_type != envelope.payload.event_type() {
        return Err(DurabilityError::UnknownJournalContent {
            detail: format!(
                "seq {seq}: event type {:?} does not match payload",
                envelope.event_type
            ),
        });
    }
    let fact = ReferenceEvent {
        event_key: envelope.event_key.clone(),
        journal_seq: envelope.journal_seq,
        event_type: envelope.event_type,
        payload: envelope.payload.clone(),
    };
    let decisions = recorded_decisions(journal, turn)?;
    replay::replay_turn(plan, state, &fact, &decisions).map_err(|error| replay_error(&error))?;
    state.processed_journal_seq = turn.processed_seq;
    Ok(())
}

fn replay_scheduling_turn(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    journal: &[JournalEventEnvelope],
    turn: &crate::turn::CommittedTurn,
) -> Result<(), DurabilityError> {
    let outcome = reducer::step(plan, state, None).map_err(|error| replay_error(&error))?;
    let decisions = recorded_decisions(journal, turn)?;
    for decision in &decisions {
        state.journal_head_seq += 1;
        state
            .recorded_decisions
            .push(af_reference_interpreter::RecordedDecision {
                event_key: decision.event_key.clone(),
                journal_seq: state.journal_head_seq,
                payload: decision.payload.clone(),
            });
    }
    replay::verify(outcome.decisions.as_slice(), &decisions)
        .map_err(|error| replay_error(&error))?;
    state.processed_journal_seq = turn.processed_seq;
    Ok(())
}

fn recorded_decisions(
    journal: &[JournalEventEnvelope],
    turn: &crate::turn::CommittedTurn,
) -> Result<Vec<ReferenceEvent>, DurabilityError> {
    turn.decision_events
        .iter()
        .map(|(seq, key)| {
            let decision_envelope = journal
                .iter()
                .find(|event| event.journal_seq == *seq)
                .ok_or_else(|| DurabilityError::UnknownJournalContent {
                    detail: format!(
                        "decision seq {seq} of turn {} missing from journal",
                        turn.turn.label()
                    ),
                })?;
            Ok(ReferenceEvent {
                event_key: key.clone(),
                journal_seq: *seq,
                event_type: decision_envelope.event_type,
                payload: decision_envelope.payload.clone(),
            })
        })
        .collect()
}

fn replay_error(error: &af_reference_interpreter::ReducerError) -> DurabilityError {
    DurabilityError::RecoveryMismatch(format!("replay diverged: {error}"))
}

fn recovery_rejection(rejection: &CheckpointRejection) -> DurabilityError {
    DurabilityError::RecoveryMismatch(format!("checkpoint rejected: {rejection:?}"))
}

/// The internal turn key of the next turn (monotonic per run).
#[must_use]
pub fn next_turn_key(store: &DurabilityStore, turn_no: u64) -> TurnKey {
    TurnKey {
        run_id: store.run().run_id.clone(),
        epoch: store.run().epoch.0,
        turn_no,
    }
}
