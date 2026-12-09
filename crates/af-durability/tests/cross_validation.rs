//! P4 reference-interpreter cross-validation (SPEC P5 §11): the storage
//! side reuses `reducer::step`, `ReferenceSemanticState`, `replay::verify`
//! and `invariants::check` only for conformance, recovery semantic
//! equivalence, transaction-proposal verification and negative mismatch
//! detection. The state is never mutated through the storage side — every
//! transition goes through the shared reducer/replay functions.

mod common;

use af_durability::{DurabilityError, SemanticStateProjection, build_verified_proposal};
use af_ir::ComputationId;
use af_reference_interpreter::{ComputationOccurrence, EventPayload, OccurrenceStep};

fn child(step: OccurrenceStep) -> ComputationOccurrence {
    ComputationOccurrence::root(ComputationId::from_raw(2)).child(step)
}

fn prep(name: &str) -> af_durability::ExternalSemanticCandidate {
    common::candidate(
        name,
        EventPayload::InvocationPreparationOutcome {
            occurrence: child(OccurrenceStep::Branch(0)),
            ready: true,
        },
    )
}

/// Same `Plan + Pinned Baseline + Canonical Journal` yields the identical
/// semantic state under full replay and checkpoint+tail recovery, and both
/// equal the committed pointer.
#[test]
fn same_plan_baseline_journal_rebuilds_identically() {
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint at boot boundary");
    common::admit_process_commit(&mut booted, 2, prep("prep/op2:branch.0"));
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
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("full replay == checkpoint+tail == committed pointer");
}

/// The transaction proposal is independently verified through the shared
/// replay path before commit (compute → record → verify, never trust), and
/// a real decision scenario carries the decision through commit + recovery
/// exactly.
#[test]
fn turn_proposal_independently_verified_with_real_decision() {
    let booted = common::boot_select();
    let pin = booted.plan_pin.clone();
    // The bootstrap turn computed and recorded one real internal decision
    // (SelectCaseChosen ordinal 2 — the selector constant).
    let decisions: Vec<_> = booted
        .store
        .journal()
        .iter()
        .filter(|envelope| envelope.payload.is_internal_decision())
        .collect();
    assert_eq!(decisions.len(), 1, "the SELECT bootstrap turn decided once");
    // Recovery verifies the recorded decision exactly.
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("recorded decision replays exactly");
}

/// Negative mismatch detection: a tampered decision segment (same
/// arithmetic, different decision content) commits structurally but the
/// independent recovery replay fails closed — tampering cannot rewrite
/// semantic truth (live/replay share the decision function; recorded
/// decisions are never instructions).
#[test]
fn tampered_decision_fails_recovery_replay() {
    let booted = common::boot_select();
    // Layer 1: on a fresh store with the same base semantics, the tampered
    // proposal (same arithmetic, decision content flipped) has a different
    // commit digest than the honest proposal — a resubmission under the
    // same TurnId would be a determinism violation.
    let mut fresh = af_durability::DurabilityStore::new(af_durability::RunIdentity {
        run_id: common::RUN_ID.to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
    });
    fresh.initialize_run().expect("init");
    fresh.acquire_ownership("owner-1").expect("owner");
    let fence = fresh.current_fence().unwrap();
    let (honest, _) =
        build_verified_proposal(&fresh, &booted.plan, &fence, 1, Some(1)).expect("honest proposal");
    assert_eq!(honest.decisions.len(), 1);
    let mut tampered = honest.clone();
    tampered.decisions[0].1 = EventPayload::SelectCaseChosen {
        occurrence: child(OccurrenceStep::Branch(1)),
        ordinal: 1,
    };
    assert_ne!(
        tampered.commit_digest(),
        honest.commit_digest(),
        "tampering changes the commit digest"
    );
    // Layer 2: committing the tampered proposal (structurally valid), then
    // replaying, fails closed — the shared decision function recomputes
    // ordinal 2 and the recorded ordinal 1 diverges.
    fresh
        .commit_turn(&fence, tampered)
        .expect("structurally valid: the tampered proposal commits");
    let result = af_durability::recovery::full_replay(&fresh, &booted.plan);
    assert!(
        matches!(result, Err(DurabilityError::RecoveryMismatch(_))),
        "recovery must fail closed on a diverging recorded decision, got {result:?}"
    );
    // The honest store, by contrast, verifies exactly.
    af_durability::recovery::full_replay(&booted.store, &booted.plan)
        .expect("honest journal replays exactly");
}

/// The reducer/storage boundary: the transaction layer never decides
/// semantics. Commands come only from committed outbox entries; ACKs never
/// reach the reducer's inputs; P4 invariants hold after every turn.
#[test]
fn reducer_storage_boundary() {
    let mut booted = common::boot();
    let command_ids: Vec<_> = booted.store.outbox().entries.keys().copied().collect();
    assert!(!command_ids.is_empty());
    common::scheduling_turn(&mut booted, 2);
    let before = SemanticStateProjection::of(booted.store.state());
    let mut handler = af_durability::SimulatedHandler::default();
    let dispatch_gen = af_durability::CommandDispatchGeneration(1);
    for command_id in &command_ids {
        let entry = booted
            .store
            .outbox()
            .entries
            .get(command_id)
            .unwrap()
            .clone();
        if let Ok(af_durability::DispatchOutcome::Dispatched(delivery)) = booted
            .store
            .dispatch_command(&booted.fence, dispatch_gen, command_id)
        {
            let ack = handler.accept(command_id, entry.command_type, &entry.slot, dispatch_gen);
            booted
                .store
                .ack_delivery(&booted.fence, delivery.delivery_id, ack)
                .expect("ack");
        }
    }
    assert_eq!(
        SemanticStateProjection::of(booted.store.state()),
        before,
        "ACKs never advance the semantic state"
    );
    af_reference_interpreter::check_invariants(booted.store.state())
        .expect("semantic state invariants hold");
}
