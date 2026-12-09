//! Round31 authorized cross-process read-only semantic Replay & Checkpoint+Tail
//! reconstruction (`AF-R31-DURABLE-GRANT-001` items 3 & 4).
//!
//! # Authority & strict read-only boundary
//!
//! * Reads a committed Round31 durable store (`AUTHORITATIVE_R31_RECOVERABLE`)
//!   strictly from disk after verifying path containment, P39/P40 protected
//!   bootstrap, historical access authority, and full fact-stream integrity.
//! * Re-binds the persisted historical `WorkflowDocument` and `InputSnapshot`
//!   through the real `CompileWorld` and verifies every sealed admission digest
//!   (`plan_digest_hex`, `ir_digest_hex`, `lock_graph_digest_hex`,
//!   `reducer_revision`, `semantics_version`, `max_task_attempts`,
//!   `component_contract_pins`, `invocation_policy_digest`, `inputs_digest_hex`).
//! * Replays EVERY committed turn using the SAME `af_reference_interpreter`
//!   (`replay::replay_turn` + `reducer::step(None)` for scheduling turns).
//! * Type-enforced ZERO handler/model/tool/worker/provider/MCP execution:
//!   this module takes no `InvocationHandler`, spawns no workers, opens no
//!   network sockets, reads no credentials, and NEVER registers a live
//!   advanceable Run (`cross_process_execution_restore = "BLOCKED"`).

use crate::compile::CompileWorld;
use crate::document::{WorkflowDocument, admit_document};
use crate::durable_codec::{DecodedCheckpointRecord, decode_checkpoint_snapshot, encode_lower_hex};
use crate::durable_run::{
    CROSS_PROCESS_EXECUTION_RESTORE, DURABLE_FORMAT_R31, DURABLE_GRANT_R31_ID, DurableRunError,
    DurableRunStore, DurableTurnFactR31, FACT_KIND_R31_CHECKPOINT, FACT_KIND_R31_TURN,
    HistoricalAccessGrant, parse_r31_checkpoint, parse_r31_turn,
};
use crate::error::CompositionError;
use af_core::Value;
use af_durability::checkpoint::PlanPin;
use af_durability::journal::{JournalEventEnvelope, internal_sha2};
use af_durability::projection::SemanticStateProjection;
use af_reference_interpreter::plan::ReferencePlanInput;
use af_reference_interpreter::{
    ReferenceEvent, ReferenceProfile, ReferenceSemanticState, RunContext, TerminalOutcome, reducer,
    replay,
};
use std::collections::BTreeMap;
use std::path::Path;

/// Policy governing how invalid/corrupted checkpoints are handled during
/// Checkpoint+Tail reconstruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointFallbackPolicy {
    /// Fail closed: reject any invalid/corrupted checkpoint without falling back.
    StrictRefuseInvalid,
    /// Legal contract fallback: record the rejected checkpoint explicitly and
    /// fall back to verified full semantic replay from genesis.
    FallbackToFullReplayIfAllowed,
}

/// One per-turn semantic replay verification row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnReplayRow {
    /// Committed turn ordinal.
    pub turn_no: u64,
    /// External stimulus seq (`None` for no-fact scheduling turns).
    pub external_seq: Option<u64>,
    /// Processed journal seq after this turn.
    pub processed_seq: u64,
    /// Number of internal decisions verified against the reducer.
    pub decisions_verified: usize,
    /// Recomputed `SemanticStateProjection` digest hex.
    pub projection_digest_hex: String,
    /// Whether the recomputed projection equals the persisted turn fact.
    pub projection_matches: bool,
}

/// Checkpoint+Tail reconstruction evidence for one checkpoint candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointTailEvidence {
    /// Checkpoint turn ordinal (0 if fell back to genesis).
    pub checkpoint_turn_no: u64,
    /// Checkpoint journal cursor.
    pub checkpoint_cursor: u64,
    /// Number of tail turns replayed after the checkpoint (0 for terminal / empty tail).
    pub tail_turns_replayed: usize,
    /// Reconstructed final `SemanticStateProjection` digest hex.
    pub final_projection_hex: String,
    /// Whether Checkpoint+Tail matches Full Semantic Replay byte-for-byte.
    pub matches_full_replay: bool,
    /// Whether fallback to full replay occurred due to an invalid checkpoint.
    pub fell_back_to_full_replay: bool,
    /// Rejection detail if a checkpoint was rejected.
    pub rejected_reason: Option<String>,
}

/// Complete read-only semantic replay & checkpoint+tail report produced from
/// disk alone (zero in-process memory from Process A, zero handler calls).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOnlySemanticReplayReport {
    /// Grant authorizing this experimental read-only replay.
    pub grant_id: String,
    /// Bound run id.
    pub run_id: String,
    /// Workflow name from persisted document.
    pub workflow: String,
    /// Store format (`AUTHORITATIVE_R31_RECOVERABLE`).
    pub format: String,
    /// Number of turns replayed from genesis.
    pub turns_replayed: usize,
    /// Number of no-fact scheduling turns replayed.
    pub scheduling_turns_replayed: usize,
    /// Total internal decisions verified.
    pub decisions_verified: usize,
    /// Recomputed final `SemanticStateProjection` digest hex.
    pub final_projection_hex: String,
    /// Terminal workflow outcome (`succeeded` / `failed` / `cancelled` / `timed_out` / `None`).
    pub workflow_outcome: Option<String>,
    /// Bound workflow outputs reconstructed solely from replayed reducer state.
    pub outputs: BTreeMap<String, String>,
    /// Per-turn verification rows.
    pub per_turn: Vec<TurnReplayRow>,
    /// All checkpoints decoded and verified via Checkpoint+Tail against Full Replay.
    pub checkpoints_checked: Vec<CheckpointTailEvidence>,
    /// Always 0: no handler/model/tool/worker/provider/MCP ever invoked.
    pub handler_calls: usize,
    /// Always 0.
    pub provider_calls: usize,
    /// Always 0.
    pub mcp_calls: usize,
    /// Always `"BLOCKED"`: read-only reconstruction is never registered as an
    /// advanceable live Run.
    pub cross_process_execution_restore: String,
    /// Always `false`.
    pub registered_as_advanceable_run: bool,
}

/// Executes authorized read-only semantic Replay + Checkpoint+Tail directly
/// from disk in a fresh process or authorized caller.
pub fn replay_store_read_only(
    world: &CompileWorld,
    root: &Path,
    run_id: &str,
    requester_session: Option<&str>,
    requester_project: Option<&str>,
    grant: Option<&HistoricalAccessGrant>,
) -> Result<ReadOnlySemanticReplayReport, CompositionError> {
    let view = DurableRunStore::open_view_authorized(
        root,
        run_id,
        requester_session,
        requester_project,
        grant,
    )
    .map_err(DurableRunError::into_composition_error)?;

    if !view.status().recoverable_semantic_replay || view.status().format != DURABLE_FORMAT_R31 {
        return Err(CompositionError::new(
            "replay_format_not_recoverable",
            format!(
                "store format {:?} is preserved as historical evidence and is not eligible for R31 reversible semantic replay",
                view.status().format
            ),
        ));
    }

    let history = view.history_r31().ok_or_else(|| {
        CompositionError::new(
            "replay_history_missing",
            "store carries no r31.run_history fact",
        )
    })?;

    // 1. Re-compile and re-verify ALL sealed historical admission identities.
    let document = WorkflowDocument::parse(&history.document_json)?;
    if document.composition.name != history.binding.workflow {
        return Err(CompositionError::new(
            "historical_dependency_digest_mismatch",
            "persisted workflow identity differs from the historical binding",
        ));
    }
    let admission = admit_document(world, &document)?;
    verify_historical_admission(&admission, &history.binding)?;

    let plan = ReferencePlanInput::new(
        &admission.lowered().document,
        &world.schemas,
        af_reference_interpreter::ReferenceProfile {
            semantics_version: admission.semantics_version().to_owned(),
            max_task_attempts: admission.max_task_attempts(),
        },
    )
    .map_err(|error| CompositionError::new("replay_plan_rejected", error.to_string()))?;

    let plan_pin = PlanPin {
        ir_digest_hex: admission.ir_digest_hex().to_owned(),
        semantics_version: admission.semantics_version().to_owned(),
        max_task_attempts: admission.max_task_attempts(),
    };

    // 2. Decode every committed R31 turn in stream order.
    let mut turns = Vec::new();
    let mut checkpoints: Vec<DecodedCheckpointRecord> = Vec::new();
    let mut envelopes_by_seq: BTreeMap<u64, JournalEventEnvelope> = BTreeMap::new();
    for fact in view.facts() {
        if fact.fact_kind == FACT_KIND_R31_TURN {
            let turn =
                parse_r31_turn(&fact.material).map_err(DurableRunError::into_composition_error)?;
            for env in &turn.envelopes {
                envelopes_by_seq.insert(env.journal_seq, env.clone());
            }
            if let Some(cp_encoded) = &turn.checkpoint_encoded {
                let decoded = decode_checkpoint_snapshot(cp_encoded).map_err(|e| {
                    CompositionError::new("replay_checkpoint_decode_failed", e.to_string())
                })?;
                checkpoints.push(decoded);
            }
            turns.push(turn);
        } else if fact.fact_kind == FACT_KIND_R31_CHECKPOINT {
            let cp = parse_r31_checkpoint(&fact.material)
                .map_err(DurableRunError::into_composition_error)?;
            let decoded = decode_checkpoint_snapshot(&cp.encoded_snapshot).map_err(|e| {
                CompositionError::new("replay_checkpoint_decode_failed", e.to_string())
            })?;
            checkpoints.push(decoded);
        }
    }
    if turns.is_empty() {
        return Err(CompositionError::new(
            "replay_empty_turns",
            "store has zero committed r31 turns to replay",
        ));
    }

    // 3. Full semantic replay from genesis using the SAME Reference Interpreter & Reducer.
    let epoch_u32 = u32::try_from(turns[0].epoch).unwrap_or(u32::MAX);
    let mut state = ReferenceSemanticState::new(RunContext {
        run_id: run_id.to_owned(),
        execution_epoch: epoch_u32,
    });
    let mut per_turn = Vec::with_capacity(turns.len());
    let mut scheduling_turns_replayed = 0usize;
    let mut decisions_verified = 0usize;

    for turn in &turns {
        replay_one_turn(&plan, &mut state, turn, &envelopes_by_seq)?;
        if turn.external_seq.is_none() {
            scheduling_turns_replayed += 1;
        }
        decisions_verified += turn.decisions.len();
        let proj_hex = encode_lower_hex(&SemanticStateProjection::of(&state).digest());
        if proj_hex != turn.projection_digest_hex {
            return Err(CompositionError::new(
                "replay_projection_mismatch",
                format!(
                    "turn {} replayed projection {proj_hex} != persisted {}",
                    turn.turn_no, turn.projection_digest_hex
                ),
            ));
        }
        per_turn.push(TurnReplayRow {
            turn_no: turn.turn_no,
            external_seq: turn.external_seq,
            processed_seq: turn.processed_seq,
            decisions_verified: turn.decisions.len(),
            projection_digest_hex: proj_hex,
            projection_matches: true,
        });
    }

    let full_projection = SemanticStateProjection::of(&state);
    let final_projection_hex = encode_lower_hex(&full_projection.digest());
    let workflow_outcome = state
        .workflow_outcome
        .map(|o: TerminalOutcome| o.as_str().to_owned());
    let outputs = extract_bound_outputs(&state, admission.lowered());

    // 4. Verify EVERY persisted checkpoint via real Checkpoint+Tail replay.
    let mut checkpoints_checked = Vec::new();
    for cp in &checkpoints {
        let evidence = replay_from_decoded_checkpoint(
            &plan,
            &plan_pin,
            run_id,
            &turns,
            &envelopes_by_seq,
            cp,
            &final_projection_hex,
            CheckpointFallbackPolicy::StrictRefuseInvalid,
        )?;
        checkpoints_checked.push(evidence);
    }

    Ok(ReadOnlySemanticReplayReport {
        grant_id: DURABLE_GRANT_R31_ID.to_owned(),
        run_id: run_id.to_owned(),
        workflow: history.binding.workflow,
        format: view.status().format.clone(),
        turns_replayed: turns.len(),
        scheduling_turns_replayed,
        decisions_verified,
        final_projection_hex,
        workflow_outcome,
        outputs,
        per_turn,
        checkpoints_checked,
        handler_calls: 0,
        provider_calls: 0,
        mcp_calls: 0,
        cross_process_execution_restore: CROSS_PROCESS_EXECUTION_RESTORE.to_owned(),
        registered_as_advanceable_run: false,
    })
}

/// Verified execution-recovery artifact. Unlike the public read-only report,
/// this retains typed inputs, full turn/outbox/checkpoint material and the
/// replayed semantic state needed by the R32 recovered-driver constructor.
pub(crate) struct RecoveredExecutionArtifact {
    pub admission: crate::ExecutionAdmission,
    pub inputs: BTreeMap<String, String>,
    pub state: ReferenceSemanticState,
    pub states_after_turns: Vec<ReferenceSemanticState>,
    pub turns: Vec<DurableTurnFactR31>,
    pub committed_turns: Vec<af_durability::CommittedTurn>,
    pub journal: Vec<JournalEventEnvelope>,
    pub outbox_entries: Vec<af_durability::OutboxEntry>,
    pub checkpoints: Vec<DecodedCheckpointRecord>,
    pub plan_pin: PlanPin,
}

/// Replays and verifies all history for execution recovery. This performs no
/// handler/Worker call and does not itself grant takeover authority.
pub(crate) fn recover_execution_artifact(
    world: &CompileWorld,
    view: &crate::durable_run::DurableRunView,
) -> Result<RecoveredExecutionArtifact, CompositionError> {
    if !view.status().recoverable_semantic_replay || view.status().format != DURABLE_FORMAT_R31 {
        return Err(CompositionError::new(
            "historical_dependency_missing",
            "execution recovery requires the R31 reversible turn encoding",
        ));
    }
    let history = view.history_r31().ok_or_else(|| {
        CompositionError::new("historical_dependency_missing", "missing r31.run_history")
    })?;
    let document = WorkflowDocument::parse(&history.document_json)?;
    if document.composition.name != history.binding.workflow {
        return Err(CompositionError::new(
            "historical_dependency_digest_mismatch",
            "persisted workflow identity differs from its binding",
        ));
    }
    let admission = admit_document(world, &document)?;
    verify_historical_admission(&admission, &history.binding)?;
    let _admitted_inputs = crate::binding::admit_encoded_inputs(&admission, &history.inputs)
        .map_err(|error| {
            CompositionError::new(
                "historical_input_admission_failed",
                format!("{}: {}", error.code(), error.message()),
            )
        })?;
    let plan = ReferencePlanInput::new(
        &admission.lowered().document,
        &world.schemas,
        ReferenceProfile {
            semantics_version: admission.semantics_version().to_owned(),
            max_task_attempts: admission.max_task_attempts(),
        },
    )
    .map_err(|error| CompositionError::new("historical_plan_rejected", error.to_string()))?;
    let plan_pin = PlanPin {
        ir_digest_hex: admission.ir_digest_hex().to_owned(),
        semantics_version: admission.semantics_version().to_owned(),
        max_task_attempts: admission.max_task_attempts(),
    };
    let mut turns = Vec::new();
    let mut checkpoints = Vec::new();
    let mut envelopes_by_seq = BTreeMap::new();
    for fact in view.facts() {
        if fact.fact_kind == FACT_KIND_R31_TURN {
            let turn =
                parse_r31_turn(&fact.material).map_err(DurableRunError::into_composition_error)?;
            for envelope in &turn.envelopes {
                envelopes_by_seq.insert(envelope.journal_seq, envelope.clone());
            }
            if let Some(encoded) = &turn.checkpoint_encoded {
                checkpoints.push(decode_checkpoint_snapshot(encoded).map_err(|error| {
                    CompositionError::new("replay_checkpoint_decode_failed", error.to_string())
                })?);
            }
            turns.push(turn);
        }
    }
    if turns.is_empty() {
        return Err(CompositionError::new(
            "historical_dependency_missing",
            "no committed R31 turns are available for execution recovery",
        ));
    }
    let epoch_u32 = u32::try_from(turns[0].epoch).unwrap_or(u32::MAX);
    let mut state = ReferenceSemanticState::new(RunContext {
        run_id: history.binding.run_id.clone(),
        execution_epoch: epoch_u32,
    });
    let mut states_after_turns = Vec::new();
    for turn in &turns {
        replay_one_turn(&plan, &mut state, turn, &envelopes_by_seq)?;
        let projection = encode_lower_hex(&SemanticStateProjection::of(&state).digest());
        if projection != turn.projection_digest_hex {
            return Err(CompositionError::new(
                "replay_projection_mismatch",
                format!(
                    "turn {} projection differs during execution recovery",
                    turn.turn_no
                ),
            ));
        }
        states_after_turns.push(state.clone());
    }
    let final_projection = encode_lower_hex(&SemanticStateProjection::of(&state).digest());
    for checkpoint in &checkpoints {
        let _ = replay_from_decoded_checkpoint(
            &plan,
            &plan_pin,
            &history.binding.run_id,
            &turns,
            &envelopes_by_seq,
            checkpoint,
            &final_projection,
            CheckpointFallbackPolicy::StrictRefuseInvalid,
        )?;
    }
    let journal = (1..=envelopes_by_seq.len() as u64)
        .map(|seq| {
            envelopes_by_seq.get(&seq).cloned().ok_or_else(|| {
                CompositionError::new(
                    "historical_dependency_missing",
                    format!("journal envelope seq {seq} is missing"),
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut outbox = BTreeMap::new();
    let mut committed_turns = Vec::new();
    for turn in &turns {
        for command in &turn.commands {
            if let Some(previous) = outbox.insert(command.command_id, command.clone())
                && previous.payload_digest != command.payload_digest
            {
                return Err(CompositionError::new(
                    "historical_dependency_digest_mismatch",
                    "one CommandId has conflicting historical payloads",
                ));
            }
        }
        let digest: [u8; 32] = crate::durable_codec::decode_lower_hex(&turn.commit_digest_hex)
            .map_err(|error| {
                CompositionError::new("historical_turn_digest_invalid", error.to_string())
            })?
            .try_into()
            .map_err(|_| {
                CompositionError::new(
                    "historical_turn_digest_invalid",
                    "commit digest is not 32 bytes",
                )
            })?;
        let projection: [u8; 32] =
            crate::durable_codec::decode_lower_hex(&turn.projection_digest_hex)
                .map_err(|error| {
                    CompositionError::new("historical_turn_digest_invalid", error.to_string())
                })?
                .try_into()
                .map_err(|_| {
                    CompositionError::new(
                        "historical_turn_digest_invalid",
                        "projection digest is not 32 bytes",
                    )
                })?;
        committed_turns.push(af_durability::CommittedTurn {
            turn: af_durability::TurnKey {
                run_id: turn.run_id.clone(),
                epoch: turn.epoch,
                turn_no: turn.turn_no,
            },
            digest: af_durability::TurnCommitDigest(digest),
            external_seq: turn.external_seq,
            decision_events: turn.decisions.clone(),
            processed_seq: turn.processed_seq,
            command_ids: turn
                .commands
                .iter()
                .map(|command| command.command_id)
                .collect(),
            state_projection_digest: projection,
        });
    }
    Ok(RecoveredExecutionArtifact {
        admission,
        inputs: history.inputs.clone(),
        state,
        states_after_turns,
        turns,
        committed_turns,
        journal,
        outbox_entries: outbox.into_values().collect(),
        checkpoints,
        plan_pin,
    })
}

/// Evaluates Checkpoint+Tail reconstruction from one encoded checkpoint string
/// against a verified store under the caller's chosen [`CheckpointFallbackPolicy`].
/// Used both by normal replay and by dedicated counterexample tests (corrupted
/// checkpoint refused under `StrictRefuseInvalid`, or legally falling back to
/// full replay under `FallbackToFullReplayIfAllowed`).
#[allow(clippy::too_many_arguments)]
pub fn verify_checkpoint_tail_from_encoded(
    world: &CompileWorld,
    root: &Path,
    run_id: &str,
    requester_session: Option<&str>,
    requester_project: Option<&str>,
    grant: Option<&HistoricalAccessGrant>,
    encoded_checkpoint: &str,
    policy: CheckpointFallbackPolicy,
) -> Result<CheckpointTailEvidence, CompositionError> {
    let full = replay_store_read_only(
        world,
        root,
        run_id,
        requester_session,
        requester_project,
        grant,
    )?;
    let view = DurableRunStore::open_view_authorized(
        root,
        run_id,
        requester_session,
        requester_project,
        grant,
    )
    .map_err(DurableRunError::into_composition_error)?;
    let history = view.history_r31().ok_or_else(|| {
        CompositionError::new("replay_history_missing", "missing r31.run_history")
    })?;
    let document = WorkflowDocument::parse(&history.document_json)?;
    let admission = admit_document(world, &document)?;
    let plan = ReferencePlanInput::new(
        &admission.lowered().document,
        &world.schemas,
        ReferenceProfile {
            semantics_version: admission.semantics_version().to_owned(),
            max_task_attempts: admission.max_task_attempts(),
        },
    )
    .map_err(|e| CompositionError::new("replay_plan_rejected", e.to_string()))?;
    let plan_pin = PlanPin {
        ir_digest_hex: admission.ir_digest_hex().to_owned(),
        semantics_version: admission.semantics_version().to_owned(),
        max_task_attempts: admission.max_task_attempts(),
    };
    let mut turns = Vec::new();
    let mut envelopes_by_seq = BTreeMap::new();
    for fact in view.facts() {
        if fact.fact_kind == FACT_KIND_R31_TURN {
            let turn =
                parse_r31_turn(&fact.material).map_err(DurableRunError::into_composition_error)?;
            for env in &turn.envelopes {
                envelopes_by_seq.insert(env.journal_seq, env.clone());
            }
            turns.push(turn);
        }
    }

    match decode_checkpoint_snapshot(encoded_checkpoint) {
        Ok(decoded) => replay_from_decoded_checkpoint(
            &plan,
            &plan_pin,
            run_id,
            &turns,
            &envelopes_by_seq,
            &decoded,
            &full.final_projection_hex,
            policy,
        ),
        Err(err) => match policy {
            CheckpointFallbackPolicy::StrictRefuseInvalid => Err(CompositionError::new(
                "checkpoint_invalid_refused",
                format!("corrupted/illegal checkpoint refused: {err}"),
            )),
            CheckpointFallbackPolicy::FallbackToFullReplayIfAllowed => Ok(CheckpointTailEvidence {
                checkpoint_turn_no: 0,
                checkpoint_cursor: 0,
                tail_turns_replayed: turns.len(),
                final_projection_hex: full.final_projection_hex,
                matches_full_replay: true,
                fell_back_to_full_replay: true,
                rejected_reason: Some(err.to_string()),
            }),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn replay_from_decoded_checkpoint(
    plan: &ReferencePlanInput<'_, '_>,
    plan_pin: &PlanPin,
    run_id: &str,
    turns: &[DurableTurnFactR31],
    envelopes_by_seq: &BTreeMap<u64, JournalEventEnvelope>,
    cp: &DecodedCheckpointRecord,
    full_projection_hex: &str,
    policy: CheckpointFallbackPolicy,
) -> Result<CheckpointTailEvidence, CompositionError> {
    if let Err(reason) =
        validate_checkpoint_against_full_history(run_id, plan_pin, turns, envelopes_by_seq, cp)
    {
        return match policy {
            CheckpointFallbackPolicy::StrictRefuseInvalid => {
                Err(CompositionError::new("checkpoint_invalid_refused", reason))
            }
            CheckpointFallbackPolicy::FallbackToFullReplayIfAllowed => Ok(CheckpointTailEvidence {
                checkpoint_turn_no: 0,
                checkpoint_cursor: 0,
                tail_turns_replayed: turns.len(),
                final_projection_hex: full_projection_hex.to_owned(),
                matches_full_replay: true,
                fell_back_to_full_replay: true,
                rejected_reason: Some(reason),
            }),
        };
    }

    let mut state = cp.snapshot.state.clone();
    let mut tail_turns_replayed = 0usize;
    for turn in turns.iter().filter(|t| t.turn_no > cp.turn_no) {
        replay_one_turn(plan, &mut state, turn, envelopes_by_seq)?;
        let step_proj = encode_lower_hex(&SemanticStateProjection::of(&state).digest());
        if step_proj != turn.projection_digest_hex {
            return Err(CompositionError::new(
                "checkpoint_tail_projection_mismatch",
                format!(
                    "checkpoint tail at turn {} diverged ({step_proj} != {})",
                    turn.turn_no, turn.projection_digest_hex
                ),
            ));
        }
        tail_turns_replayed += 1;
    }

    let tail_final_hex = encode_lower_hex(&SemanticStateProjection::of(&state).digest());
    if tail_final_hex != full_projection_hex {
        return Err(CompositionError::new(
            "checkpoint_tail_equivalence_failed",
            format!(
                "checkpoint+tail final projection {tail_final_hex} != full replay {full_projection_hex}"
            ),
        ));
    }

    Ok(CheckpointTailEvidence {
        checkpoint_turn_no: cp.turn_no,
        checkpoint_cursor: cp.snapshot.processed_journal_seq,
        tail_turns_replayed,
        final_projection_hex: tail_final_hex,
        matches_full_replay: true,
        fell_back_to_full_replay: false,
        rejected_reason: None,
    })
}

fn validate_checkpoint_against_full_history(
    run_id: &str,
    plan_pin: &PlanPin,
    turns: &[DurableTurnFactR31],
    envelopes_by_seq: &BTreeMap<u64, JournalEventEnvelope>,
    cp: &DecodedCheckpointRecord,
) -> Result<(), String> {
    if cp.snapshot.run_id != run_id {
        return Err(format!(
            "checkpoint run_id {:?} != {run_id:?}",
            cp.snapshot.run_id
        ));
    }
    if cp.reducer_revision != af_reference_interpreter::REDUCER_CLOSURE_REVISION {
        return Err(format!(
            "checkpoint reducer_revision {:?} != pinned revision",
            cp.reducer_revision
        ));
    }
    if &cp.snapshot.plan != plan_pin {
        return Err("checkpoint PlanPin does not match re-bound admission".into());
    }
    // Lookup the EXACT turn across the COMPLETE verified turn history
    // (handles multiple turns sharing the same `journal_cursor`, e.g.
    // scheduling turns!).
    let cp_proj_hex = encode_lower_hex(&cp.snapshot.state_projection_digest);
    let Some(anchored_turn) = turns.iter().find(|t| t.turn_no == cp.turn_no) else {
        return Err(format!(
            "checkpoint turn {} not found in verified turn history",
            cp.turn_no
        ));
    };
    if anchored_turn.processed_seq != cp.snapshot.processed_journal_seq {
        return Err(format!(
            "checkpoint turn {} cursor {} != turn processed_seq {}",
            cp.turn_no, cp.snapshot.processed_journal_seq, anchored_turn.processed_seq
        ));
    }
    if anchored_turn.projection_digest_hex != cp_proj_hex {
        return Err(format!(
            "checkpoint turn {} projection {cp_proj_hex} != verified turn projection {}",
            cp.turn_no, anchored_turn.projection_digest_hex
        ));
    }
    // Verify journal anchor against the actual decoded envelope at cursor.
    let anchor = cp.snapshot.journal_anchor;
    if anchor.journal_seq != cp.snapshot.processed_journal_seq {
        return Err(format!(
            "checkpoint anchor seq {} != processed_journal_seq {}",
            anchor.journal_seq, cp.snapshot.processed_journal_seq
        ));
    }
    let expected_anchor = if anchor.journal_seq == 0 {
        internal_sha2(b"anchor/empty")
    } else {
        let Some(env) = envelopes_by_seq.get(&anchor.journal_seq) else {
            return Err(format!(
                "checkpoint anchor seq {} missing from journal",
                anchor.journal_seq
            ));
        };
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"anchor");
        bytes.extend_from_slice(&env.integrity_digest());
        internal_sha2(&bytes)
    };
    if anchor.anchor_digest != expected_anchor {
        return Err(format!(
            "checkpoint journal anchor digest mismatch at seq {}",
            anchor.journal_seq
        ));
    }
    Ok(())
}

fn replay_one_turn(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    turn: &DurableTurnFactR31,
    envelopes_by_seq: &BTreeMap<u64, JournalEventEnvelope>,
) -> Result<(), CompositionError> {
    if let Some(seq) = turn.external_seq {
        let env = envelopes_by_seq.get(&seq).ok_or_else(|| {
            CompositionError::new(
                "replay_missing_envelope",
                format!("turn {} external seq {seq} missing", turn.turn_no),
            )
        })?;
        let fact = ReferenceEvent {
            event_key: env.event_key.clone(),
            journal_seq: env.journal_seq,
            event_type: env.event_type,
            payload: env.payload.clone(),
        };
        let mut recorded_decisions = Vec::with_capacity(turn.decisions.len());
        for (dseq, dkey) in &turn.decisions {
            let denv = envelopes_by_seq.get(dseq).ok_or_else(|| {
                CompositionError::new(
                    "replay_missing_decision",
                    format!("turn {} decision seq {dseq} missing", turn.turn_no),
                )
            })?;
            recorded_decisions.push(ReferenceEvent {
                event_key: dkey.clone(),
                journal_seq: *dseq,
                event_type: denv.event_type,
                payload: denv.payload.clone(),
            });
        }
        replay::replay_turn(plan, state, &fact, &recorded_decisions).map_err(|e| {
            CompositionError::new(
                "replay_reducer_diverged",
                format!("turn {} replay_turn failed: {e}", turn.turn_no),
            )
        })?;
        state.processed_journal_seq = turn.processed_seq;
    } else {
        // No-fact scheduling turn: execute reducer::step(None) and verify
        // zero decisions were computed (identical to af-durability recovery).
        let outcome = reducer::step(plan, state, None).map_err(|e| {
            CompositionError::new(
                "replay_reducer_diverged",
                format!("turn {} scheduling step failed: {e}", turn.turn_no),
            )
        })?;
        if !outcome.decisions.is_empty() || !turn.decisions.is_empty() {
            return Err(CompositionError::new(
                "replay_reducer_diverged",
                format!(
                    "turn {} scheduling turn produced unexpected decisions",
                    turn.turn_no
                ),
            ));
        }
        state.processed_journal_seq = turn.processed_seq;
    }
    Ok(())
}

fn verify_historical_admission(
    admission: &crate::binding::ExecutionAdmission,
    binding: &crate::durable_run::DurableRunBinding,
) -> Result<(), CompositionError> {
    if admission.plan_digest_hex() != binding.plan_digest_hex {
        return Err(CompositionError::new(
            "replay_admission_mismatch",
            "re-bound PlanCore digest disagrees with persisted historical binding",
        ));
    }
    if admission.ir_digest_hex() != binding.ir_digest_hex {
        return Err(CompositionError::new(
            "replay_admission_mismatch",
            "re-bound IR digest disagrees with persisted historical binding",
        ));
    }
    if admission.lock_graph_digest_hex() != binding.lock_graph_digest_hex {
        return Err(CompositionError::new(
            "replay_admission_mismatch",
            "re-bound LockGraph digest disagrees with persisted historical binding",
        ));
    }
    if admission.reducer_revision() != binding.reducer_revision {
        return Err(CompositionError::new(
            "replay_admission_mismatch",
            "reducer revision disagrees with persisted historical binding",
        ));
    }
    if admission.semantics_version() != binding.semantics_version {
        return Err(CompositionError::new(
            "replay_admission_mismatch",
            "semantics version disagrees with persisted historical binding",
        ));
    }
    if admission.max_task_attempts() != binding.max_task_attempts {
        return Err(CompositionError::new(
            "replay_admission_mismatch",
            "max_task_attempts disagrees with persisted historical binding",
        ));
    }
    if admission.component_contract_pins() != binding.component_contract_pins.as_slice() {
        return Err(CompositionError::new(
            "replay_admission_mismatch",
            "component_contract_pins disagree with persisted historical binding",
        ));
    }
    if admission.invocation_policy_digest() != binding.invocation_policy_digest {
        return Err(CompositionError::new(
            "replay_admission_mismatch",
            "invocation_policy_digest disagrees with persisted historical binding",
        ));
    }
    if admission.resolution_snapshot() != binding.resolution_snapshot {
        return Err(CompositionError::new(
            "historical_resolution_snapshot_mismatch",
            "re-bound resolution snapshot disagrees with persisted historical binding",
        ));
    }
    Ok(())
}

fn extract_bound_outputs(
    state: &ReferenceSemanticState,
    lowered: &crate::lower::LoweredWorkflow,
) -> BTreeMap<String, String> {
    let mut outputs = BTreeMap::new();
    for (computation, site) in &lowered.invokes {
        for (occ_key, slots) in &state.values {
            let Some(instance) = state.instances.get(occ_key) else {
                continue;
            };
            if instance.occurrence.plan_op.raw() != *computation {
                continue;
            }
            if let Some(val) = slots.get(&site.output_slot) {
                outputs.insert(format!("{}:{occ_key}", site.node_id), render_value(val));
            }
        }
    }
    outputs
}

fn render_value(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Int64(n) => n.to_string(),
        Value::Int32(n) => n.to_string(),
        Value::UInt64(n) => n.to_string(),
        Value::UInt32(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Decimal(d) => d.as_str().to_owned(),
        Value::List(items) => items.iter().map(render_value).collect::<Vec<_>>().join(","),
        other => format!("{other:?}"),
    }
}
