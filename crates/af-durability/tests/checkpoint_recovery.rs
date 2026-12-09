//! Checkpoint / Recovery conformance (SPEC P5 §8/§11/§13): committed-turn
//! boundary creation, validation, corruption rejection, unknown-version
//! fallback, K ≤ N selection, full-replay vs checkpoint+tail equivalence,
//! unknown journal event fail closed (never skipped), journal-derived
//! rebuild without checkpoints.

mod common;

use af_durability::{
    CheckpointRejection, DurabilityError, ExecutionEpoch, Failpoint, TurnCommitOutcome,
    build_verified_proposal,
};
use af_ir::ComputationId;
use af_reference_interpreter::{ComputationOccurrence, EventPayload, OccurrenceStep};

fn child(step: OccurrenceStep) -> ComputationOccurrence {
    ComputationOccurrence::root(ComputationId::from_raw(2)).child(step)
}

fn prep(step: OccurrenceStep, name: &str) -> af_durability::ExternalSemanticCandidate {
    common::candidate(
        name,
        EventPayload::InvocationPreparationOutcome {
            occurrence: child(step),
            ready: true,
        },
    )
}

/// Checkpoints may only be created at a committed turn boundary (gate
/// open); inside an unprocessed stimulus they are refused.
#[test]
fn checkpoint_requires_committed_boundary() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep(OccurrenceStep::Branch(0), "prep/op2:branch.0"))
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit closes the gate");
    assert!(
        matches!(
            booted
                .store
                .create_checkpoint(&booted.fence, booted.plan_pin.clone(), 1),
            Err(DurabilityError::CheckpointNotAtTurnBoundary { .. })
        ),
        "no checkpoint inside an unprocessed turn"
    );
    common::build_and_commit_from_admitted(&mut booted, 2);
    let snapshot = booted
        .store
        .create_checkpoint(&booted.fence, booted.plan_pin.clone(), 1)
        .expect("checkpoint at committed boundary");
    assert_eq!(
        snapshot.processed_journal_seq,
        booted.store.journal().len() as u64
    );
    assert_eq!(snapshot.run_id, common::RUN_ID);
    assert_eq!(snapshot.execution_epoch, 0);
}

/// A corrupt checkpoint (torn closure digest) is rejected and recovery
/// falls back gracefully — the journal stays authoritative.
#[test]
fn corrupt_closure_rejected_and_fallback_works() {
    let mut booted = common::boot();
    booted
        .store
        .create_checkpoint(&booted.fence, booted.plan_pin.clone(), 1)
        .expect("good checkpoint at index 0");
    common::admit_process_commit(
        &mut booted,
        2,
        prep(OccurrenceStep::Branch(0), "prep/op2:branch.0"),
    );
    booted
        .store
        .create_checkpoint(&booted.fence, booted.plan_pin.clone(), 1)
        .expect("checkpoint at index 1");
    booted.store.inject_durable_corruption_for_failpoint_tests(
        af_durability::Corruption::CorruptCheckpointClosure { index: 1 },
    );
    let pin = booted.plan_pin.clone();
    let rejection = booted.store.checkpoints()[1]
        .validate(common::RUN_ID, 0, &pin, booted.store.journal())
        .expect_err("corrupt closure must be rejected");
    assert!(matches!(rejection, CheckpointRejection::ClosureMismatch));
    // Recovery still succeeds via the earlier checkpoint (or genesis).
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("recovery equivalent via fallback");
}

/// An unknown checkpoint schema version is a cache-miss style fallback —
/// never a semantic failure; unknown JOURNAL content is the opposite: fail
/// closed, never skipped.
#[test]
fn unknown_checkpoint_version_falls_back_unknown_journal_fails_closed() {
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    // A checkpoint written by an unknown (newer) schema version:
    let mut newer = booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("base checkpoint");
    newer.schema_version = 99;
    let snapshots = vec![newer];
    let selected = af_durability::checkpoint::select_best(
        &snapshots,
        common::RUN_ID,
        0,
        &pin,
        booted.store.journal(),
        booted.store.journal().len() as u64,
    );
    assert_eq!(
        selected, None,
        "unknown version is not verifiable → fallback"
    );
    // The unknown-version rejection is explicit.
    let rejection = snapshots[0]
        .validate(common::RUN_ID, 0, &pin, booted.store.journal())
        .expect_err("unknown schema");
    assert!(matches!(
        rejection,
        CheckpointRejection::UnknownSchemaVersion { version: 99 }
    ));
    // Contrast: unknown journal content is fail closed.
    booted.store.inject_durable_corruption_for_failpoint_tests(
        af_durability::Corruption::UnknownJournalVariant { at_seq: 1 },
    );
    assert!(
        matches!(
            af_durability::recovery::full_replay(&booted.store, &booted.plan),
            Err(DurabilityError::UnknownJournalContent { .. })
        ),
        "unknown journal event must fail closed, never be skipped"
    );
    assert_eq!(
        booted.store.journal().len(),
        1,
        "fail closed does not delete or skip journal content"
    );
}

/// Journal anchor mismatch (checkpoint bound to a journal that no longer
/// matches) is rejected.
#[test]
fn anchor_mismatch_rejected() {
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint");
    // Durable corruption mutates the anchored envelope after the fact.
    booted.store.inject_durable_corruption_for_failpoint_tests(
        af_durability::Corruption::UnknownJournalVariant { at_seq: 1 },
    );
    let rejection = booted.store.checkpoints()[0]
        .validate(common::RUN_ID, 0, &pin, booted.store.journal())
        .expect_err("anchor no longer matches");
    assert!(matches!(rejection, CheckpointRejection::AnchorMismatch));
}

/// Identity/plan mismatches are rejected.
#[test]
fn checkpoint_identity_and_plan_pins_validated() {
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint");
    let snapshot = &booted.store.checkpoints()[0];
    assert!(matches!(
        snapshot.validate("run-OTHER", 0, &pin, booted.store.journal()),
        Err(CheckpointRejection::RunIdentityMismatch)
    ));
    assert!(matches!(
        snapshot.validate(common::RUN_ID, 4, &pin, booted.store.journal()),
        Err(CheckpointRejection::EpochMismatch)
    ));
    let wrong_plan = af_durability::PlanPin {
        ir_digest_hex: format!("{:064}", "b"),
        semantics_version: pin.semantics_version.clone(),
        max_task_attempts: 2,
    };
    assert!(matches!(
        snapshot.validate(common::RUN_ID, 0, &wrong_plan, booted.store.journal()),
        Err(CheckpointRejection::PlanMismatch)
    ));
    let _ = ExecutionEpoch(0);
}

/// Full replay and checkpoint+tail recovery produce the same semantic state
/// over a multi-turn scenario (typed-projection equivalence, no StateDigest
/// claim).
#[test]
fn full_replay_equals_checkpoint_tail_over_multi_turn_scenario() {
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint 1 (boot boundary)");
    common::admit_process_commit(
        &mut booted,
        2,
        prep(OccurrenceStep::Branch(0), "prep/op2:branch.0"),
    );
    common::scheduling_turn(&mut booted, 3);
    booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint 2");
    common::admit_process_commit(
        &mut booted,
        4,
        common::candidate(
            "start/op2:branch.0",
            EventPayload::TaskAttemptStarted {
                occurrence: child(OccurrenceStep::Branch(0)),
                attempt: 1,
            },
        ),
    );
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("equivalent recovery over the multi-turn scenario");
    // The tail replay actually resumed from the latest checkpoint.
    let outcome =
        af_durability::recovery::checkpoint_tail_replay(&booted.store, &booted.plan, &pin)
            .expect("tail recovery");
    assert!(
        outcome.checkpoint_processed_seq.is_some(),
        "tail recovery used a checkpoint"
    );
}

/// A checkpoint taken before a no-fact scheduling turn has no turn cursor.
/// Tail replay must recreate that turn from the committed turn record, without
/// dispatching the commands the live turn already committed.
#[test]
fn checkpoint_before_nofact_scheduling_replays_without_a_second_dispatch() {
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint at the boot boundary");
    let commands_before = booted.store.outbox().entries.len();
    common::admit_process_commit(
        &mut booted,
        2,
        prep(OccurrenceStep::Branch(0), "prep/op2:branch.0"),
    );
    common::scheduling_turn(&mut booted, 3);
    common::admit_process_commit(
        &mut booted,
        4,
        common::candidate(
            "start/op2:branch.0",
            EventPayload::TaskAttemptStarted {
                occurrence: child(OccurrenceStep::Branch(0)),
                attempt: 1,
            },
        ),
    );
    let commands_after = booted.store.outbox().entries.len();
    assert!(
        commands_after >= commands_before,
        "live execution may commit commands; recovery must not add more"
    );
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("tail from the pre-scheduling checkpoint matches full replay");
    let first = af_durability::recovery::checkpoint_tail_replay(&booted.store, &booted.plan, &pin)
        .expect("first tail");
    let second = af_durability::recovery::checkpoint_tail_replay(&booted.store, &booted.plan, &pin)
        .expect("second tail");
    assert_eq!(
        af_durability::SemanticStateProjection::of(&first.state),
        af_durability::SemanticStateProjection::of(&second.state),
        "tail replay is idempotent"
    );
    assert_eq!(
        booted.store.outbox().entries.len(),
        commands_after,
        "recovery must not dispatch or append commands"
    );
    assert_eq!(
        first.checkpoint_processed_seq,
        Some(booted.store.checkpoints()[0].processed_journal_seq)
    );
    write_recovery_observation(&booted);
}

#[test]
fn checkpoints_around_fact_and_nofact_turns_keep_consumed_commands() {
    use af_durability::{AckKind, CommandDispatchGeneration, DispatchOutcome};
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    let before_fact = booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint before the next fact turn");
    common::admit_process_commit(
        &mut booted,
        2,
        prep(OccurrenceStep::Branch(0), "prep/op2:branch.0"),
    );
    let after_fact = booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint after the fact turn and before scheduling");
    common::scheduling_turn(&mut booted, 3);
    let after_nofact = booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint after the no-fact scheduling turn");
    common::admit_process_commit(
        &mut booted,
        4,
        common::candidate(
            "start/op2:branch.0",
            EventPayload::TaskAttemptStarted {
                occurrence: child(OccurrenceStep::Branch(0)),
                attempt: 1,
            },
        ),
    );
    let after_later_fact = booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint after the later fact turn");
    let command_id = *booted
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("boot command");
    let DispatchOutcome::Dispatched(delivery) = booted
        .store
        .dispatch_command(&booted.fence, CommandDispatchGeneration(1), &command_id)
        .expect("dispatch once")
    else {
        panic!("first dispatch must create a delivery");
    };
    booted
        .store
        .ack_delivery(&booted.fence, delivery.delivery_id, AckKind::Accepted)
        .expect("consume the command");
    let deliveries = booted.store.outbox().deliveries.len();
    let entries = booted.store.outbox().entries.len();
    assert!(matches!(
        booted
            .store
            .dispatch_command(&booted.fence, CommandDispatchGeneration(1), &command_id)
            .expect("redispatch"),
        DispatchOutcome::Duplicate {
            ack: AckKind::Accepted
        }
    ));
    assert_eq!(
        booted.store.outbox().deliveries.len(),
        deliveries,
        "a consumed command must not dispatch again"
    );
    let full = af_durability::recovery::full_replay(&booted.store, &booted.plan).expect("full");
    for (label, index, snapshot) in [
        ("before_fact", 0, &before_fact),
        ("after_fact_before_nofact", 1, &after_fact),
        ("after_nofact", 2, &after_nofact),
        ("after_later_fact", 3, &after_later_fact),
    ] {
        let tail =
            af_durability::recovery::replay_checkpoint(&booted.store, &booted.plan, &pin, index)
                .unwrap_or_else(|error| panic!("{label} tail failed: {error}"));
        assert_eq!(
            af_durability::SemanticStateProjection::of(&tail.state),
            af_durability::SemanticStateProjection::of(&full.state),
            "{label} tail must match full replay"
        );
        assert_eq!(
            tail.checkpoint_processed_seq,
            Some(snapshot.processed_journal_seq)
        );
    }
    assert_eq!(booted.store.outbox().entries.len(), entries);
    assert_eq!(booted.store.outbox().deliveries.len(), deliveries);
    write_checkpoint_positions(&booted, deliveries);
}

fn write_checkpoint_positions(booted: &common::Booted, deliveries: usize) {
    use std::fmt::Write as _;
    let mut body = String::from(
        "case=recovery-checkpoints\nruntime=reference_not_production_executor\nreducer_revision=reference-reducer-closure@2\n",
    );
    let _ = writeln!(
        body,
        "plan_semantics_version={}",
        booted.plan_pin.semantics_version
    );
    let labels = [
        "before_fact",
        "after_fact_before_nofact",
        "after_nofact",
        "after_later_fact",
    ];
    for (index, label) in labels.iter().enumerate() {
        let checkpoint = &booted.store.checkpoints()[index];
        let _ = writeln!(
            body,
            "checkpoint {label} processed_seq={} projection={}",
            checkpoint.processed_journal_seq,
            hex_prefix(&checkpoint.state_projection_digest)
        );
    }
    let consumed = booted
        .store
        .outbox()
        .entries
        .values()
        .filter(|entry| {
            matches!(
                entry.state,
                af_durability::OutboxEntryState::Delivered { .. }
            )
        })
        .count();
    assert!(consumed >= 1, "one command must be durably consumed");
    let _ = writeln!(
        body,
        "outbox_entries={}\ndeliveries={deliveries}\nconsumed_commands={consumed}\nredispatch=Duplicate ack=Accepted\noutbox_unchanged_by_recovery=true\npermit_ledger=absent\npermit_command_in_closed_eleven=false\nrecovery_created_permit=false\n",
        booted.store.outbox().entries.len()
    );
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/reducer-closure/cases/recovery-checkpoints.txt");
    std::fs::create_dir_all(path.parent().expect("case dir")).expect("create case dir");
    std::fs::write(&path, &body).expect("write checkpoint positions");
}

fn write_recovery_observation(booted: &common::Booted) {
    use std::fmt::Write as _;
    let mut counts = std::collections::BTreeMap::<u64, u32>::new();
    let mut body = String::from(
        "case=recovery-cursor\nruntime=reference_not_production_executor\nreducer_revision=reference-reducer-closure@2\n",
    );
    let _ = writeln!(
        body,
        "plan_semantics_version={}",
        booted.plan_pin.semantics_version
    );
    for turn in booted.store.turn_records() {
        *counts.entry(turn.processed_seq).or_insert(0) += 1;
        let _ = writeln!(
            body,
            "turn no={} processed_seq={} external_seq={} commands={} projection={}",
            turn.turn.turn_no,
            turn.processed_seq,
            turn.external_seq
                .map_or("none".to_owned(), |seq| seq.to_string()),
            turn.command_ids.len(),
            hex_prefix(&turn.state_projection_digest)
        );
    }
    let repeated = counts.iter().any(|(_, count)| *count > 1);
    assert!(
        repeated,
        "a no-fact scheduling turn must share processed_seq with another turn"
    );
    let outbox_before = booted.store.outbox().entries.len();
    let pin = booted.plan_pin.clone();
    let _ = af_durability::recovery::checkpoint_tail_replay(&booted.store, &booted.plan, &pin)
        .expect("cursor tail");
    assert_eq!(
        booted.store.outbox().entries.len(),
        outbox_before,
        "recovery must not dispatch or append commands"
    );
    let consumed = booted
        .store
        .outbox()
        .entries
        .values()
        .filter(|entry| {
            matches!(
                entry.state,
                af_durability::OutboxEntryState::Delivered { .. }
            )
        })
        .count();
    let _ = writeln!(
        body,
        "same_processed_seq_multiple_turns={repeated}\noutbox_entries={}\noutbox_unchanged_by_recovery=true\nconsumed_or_satisfied_commands={consumed}\npermit_state=not_minted_by_reference_store\npermit_created_by_recovery=false\n",
        booted.store.outbox().entries.len()
    );
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/reducer-closure/cases/recovery-cursor.txt");
    std::fs::create_dir_all(path.parent().expect("case dir")).expect("create case dir");
    std::fs::write(&path, &body).expect("write recovery cursor");
}

fn hex_prefix(bytes: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut hex = String::new();
    for byte in bytes.iter().take(8) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Deleting every checkpoint changes nothing: the journal alone rebuilds
/// the identical semantic state (checkpoint ≠ second truth).
#[test]
fn journal_alone_rebuilds_identically_without_checkpoints() {
    let mut booted = common::boot();
    common::admit_process_commit(
        &mut booted,
        2,
        prep(OccurrenceStep::Branch(0), "prep/op2:branch.0"),
    );
    booted
        .store
        .create_checkpoint(&booted.fence, booted.plan_pin.clone(), 1)
        .expect("checkpoint created");
    let full = af_durability::recovery::full_replay(&booted.store, &booted.plan)
        .expect("journal-only replay");
    let with_checkpoint = af_durability::recovery::checkpoint_tail_replay(
        &booted.store,
        &booted.plan,
        &booted.plan_pin.clone(),
    )
    .expect("checkpoint+tail replay");
    assert_eq!(
        af_durability::SemanticStateProjection::of(&full.state),
        af_durability::SemanticStateProjection::of(&with_checkpoint.state),
        "checkpoint vs journal-only: identical semantic state"
    );
    assert_eq!(
        af_durability::SemanticStateProjection::of(&full.state),
        af_durability::SemanticStateProjection::of(booted.store.state()),
        "the committed pointer equals canonical replay"
    );
}

/// A checkpoint written mid-crash (torn persist) leaves recovery intact.
#[test]
fn checkpoint_persist_crash_falls_back() {
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    booted
        .store
        .arm_failpoint(Failpoint::BeforeCheckpointPersist);
    assert!(matches!(
        booted
            .store
            .create_checkpoint(&booted.fence, pin.clone(), 1),
        Err(DurabilityError::Crashed(Failpoint::BeforeCheckpointPersist))
    ));
    assert_eq!(
        booted.store.checkpoints().len(),
        0,
        "torn checkpoint not visible"
    );
    booted.store.disarm_all();
    // Recovery from genesis works exactly as before.
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("genesis recovery after checkpoint crash");
    // A truncated checkpoint (torn closure) is refused but harmless.
    booted.store.arm_failpoint(Failpoint::CheckpointTruncated);
    booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint persisted (torn)");
    booted.store.disarm_all();
    assert!(matches!(
        booted.store.checkpoints()[0].validate(common::RUN_ID, 0, &pin, booted.store.journal()),
        Err(CheckpointRejection::ClosureMismatch)
    ));
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("recovery falls back to genesis past the torn checkpoint");
}

/// A resubmitted turn after an AfterTurnCommit crash is an idempotent
/// duplicate, and recovery stays equivalent.
#[test]
fn recovery_after_response_lost_crash() {
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    let order = booted
        .store
        .offer_candidate(prep(OccurrenceStep::Branch(0), "prep/op2:branch.0"))
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    booted.store.arm_failpoint(Failpoint::AfterTurnCommit);
    assert!(matches!(
        booted.store.commit_turn(&booted.fence, proposal.clone()),
        Err(DurabilityError::Crashed(Failpoint::AfterTurnCommit))
    ));
    booted.store.disarm_all();
    // The commit DID persist; the resubmission is idempotent.
    assert!(matches!(
        booted.store.commit_turn(&booted.fence, proposal),
        Ok(TurnCommitOutcome::IdempotentDuplicate(_))
    ));
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("equivalent recovery after response-lost crash");
}
