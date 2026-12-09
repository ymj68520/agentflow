//! Writer fencing conformance (SPEC P5 §10/§13): five distinct generation
//! kinds, monotonic never-reused ownership generations, takeover
//! linearization, stale-owner rejection, no split-brain history.

mod common;

use af_durability::{
    CommandDispatchGeneration, DurabilityError, ExecutionEpoch, JournalWriterFence,
    RunOwnerGeneration, build_verified_proposal,
};
use af_ir::ComputationId;
use af_reference_interpreter::{ComputationOccurrence, EventPayload, OccurrenceStep};

fn child_a() -> ComputationOccurrence {
    ComputationOccurrence::root(ComputationId::from_raw(2)).child(OccurrenceStep::Branch(0))
}

fn prep_candidate() -> af_durability::ExternalSemanticCandidate {
    common::candidate(
        "prep/op2:branch.0",
        EventPayload::InvocationPreparationOutcome {
            occurrence: child_a(),
            ready: true,
        },
    )
}

fn stale_fence_of(fence: &JournalWriterFence) -> JournalWriterFence {
    JournalWriterFence {
        run_id: fence.run_id.clone(),
        epoch: fence.epoch,
        owner_generation: RunOwnerGeneration(fence.owner_generation.0.saturating_sub(1)),
    }
}

/// The five generation kinds are distinct types with distinct counters:
/// advancing one never moves another, and no generic shared counter exists.
#[test]
fn five_generation_kinds_are_distinct() {
    let mut booted = common::boot();
    let ownership_before = booted.store.ownership().last_owner_generation;
    // Dispatch generations advance independently of ownership.
    let command_id = *booted.store.outbox().entries.keys().next().unwrap();
    booted
        .store
        .dispatch_command(&booted.fence, CommandDispatchGeneration(9), &command_id)
        .expect("dispatch gen 9");
    assert_eq!(
        booted.store.ownership().last_owner_generation,
        ownership_before,
        "dispatch generation does not move ownership generation"
    );
    // Type-level distinction: these are separate newtypes (compile-checked).
    let epoch: ExecutionEpoch = ExecutionEpoch(7);
    let owner: RunOwnerGeneration = RunOwnerGeneration(7);
    let dispatch: CommandDispatchGeneration = CommandDispatchGeneration(7);
    assert_ne!(format!("{owner:?}"), format!("{dispatch:?}"));
    assert_ne!(format!("{epoch:?}"), format!("{owner:?}"));
    // Equality never crosses kinds (different types are not comparable, and
    // their Debug forms name their kinds).
    assert_ne!(format!("{epoch:?}"), format!("{dispatch:?}"));
}

/// Ownership generations are monotonic and never reused.
#[test]
fn ownership_generations_monotonic_never_reused() {
    let mut booted = common::boot();
    assert_eq!(
        booted.store.ownership().last_owner_generation,
        RunOwnerGeneration(1)
    );
    let gen2 = booted
        .store
        .acquire_ownership("owner-2")
        .expect("takeover 2");
    assert_eq!(gen2, RunOwnerGeneration(2));
    let gen3 = booted
        .store
        .acquire_ownership("owner-3")
        .expect("takeover 3");
    assert_eq!(gen3, RunOwnerGeneration(3));
    assert_eq!(booted.store.ownership().holder.as_deref(), Some("owner-3"));
    // No path re-issues generation 1 or 2.
    assert_ne!(
        booted.store.ownership().last_owner_generation,
        RunOwnerGeneration(1)
    );
}

/// The old writer's pre-takeover commits are visible to the new owner; its
/// post-takeover writes are rejected `STALE_OWNER` — exactly two outcomes,
/// no split brain.
#[test]
fn old_writer_before_takeover_visible_after_takeover_rejected() {
    let mut booted = common::boot();
    let old_fence = booted.fence.clone();
    // Pre-takeover commit by the old owner.
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&old_fence, order)
        .expect("old owner admits");
    let head = booted.store.journal().len() as u64;
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &old_fence, 2, Some(head))
            .expect("proposal");
    booted
        .store
        .commit_turn(&old_fence, proposal)
        .expect("old owner commits BEFORE takeover");
    let journal_len = booted.store.journal().len();
    // Takeover: new owner generation.
    booted.store.acquire_ownership("owner-2").expect("takeover");
    let new_fence = booted.store.current_fence().expect("new fence");
    // The new owner sees the old writer's committed history.
    assert_eq!(booted.store.journal().len(), journal_len);
    assert_eq!(
        booted.store.state().processed_journal_seq,
        booted.store.journal().len() as u64,
        "new owner sees the old writer's committed turn"
    );
    // Post-takeover writes by the old writer are rejected.
    let order2 = booted
        .store
        .offer_candidate(common::candidate(
            "timer/late",
            EventPayload::TimerFired {
                timer_slot: "late".to_owned(),
            },
        ))
        .expect("ingress");
    assert!(
        matches!(
            booted.store.admit_candidate(&old_fence, order2),
            Err(DurabilityError::StaleOwner)
        ),
        "stale admission rejected"
    );
    // The new owner admits and processes the same fact.
    booted
        .store
        .admit_candidate(&new_fence, order2)
        .expect("new owner admits");
    let head2 = booted.store.journal().len() as u64;
    let (proposal2, _) =
        build_verified_proposal(&booted.store, &booted.plan, &new_fence, 3, Some(head2))
            .expect("proposal under new fence");
    let mut stale_proposal = proposal2.clone();
    stale_proposal.fence_generation = old_fence.owner_generation;
    assert!(
        matches!(
            booted.store.commit_turn(&new_fence, stale_proposal),
            Err(DurabilityError::StaleOwner)
        ),
        "stale AppendTurn rejected"
    );
    // The new owner proceeds normally.
    booted
        .store
        .commit_turn(&new_fence, proposal2)
        .expect("new owner commits");
}

/// Concurrent ownership acquires staged from the same base: exactly one
/// wins (CAS linearization).
#[test]
fn concurrent_ownership_acquire_linearized() {
    let mut booted = common::boot();
    let staged_a = booted
        .store
        .stage_ownership_acquire("owner-a")
        .expect("stage a");
    let staged_b = booted
        .store
        .stage_ownership_acquire("owner-b")
        .expect("stage b");
    booted.store.install_staged(staged_a).expect("a wins");
    assert!(
        matches!(
            booted.store.install_staged(staged_b),
            Err(DurabilityError::StaleBase { .. })
        ),
        "b cannot split the ownership"
    );
    assert_eq!(booted.store.ownership().holder.as_deref(), Some("owner-a"));
    assert_eq!(
        booted.store.ownership().last_owner_generation,
        RunOwnerGeneration(2)
    );
}

/// `RunStarted` is the only pre-owner canonical event; every later write
/// requires a valid fence (an empty fence is rejected).
#[test]
fn run_started_pre_owner_only_writes_require_fence() {
    let mut booted = common::boot();
    // RunStarted already exists; a second initialization fails closed.
    assert!(matches!(
        booted.store.initialize_run(),
        Err(DurabilityError::UnknownJournalContent { .. })
    ));
    // A fence from a run with no owner is invalid.
    let orphan = JournalWriterFence {
        run_id: "run-p5-1".to_owned(),
        epoch: ExecutionEpoch(0),
        owner_generation: RunOwnerGeneration(0),
    };
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    assert!(matches!(
        booted.store.admit_candidate(&orphan, order),
        Err(DurabilityError::StaleOwner)
    ));
}

/// A fence with a foreign run identity or epoch is rejected even if the
/// generation matches.
#[test]
fn fence_identity_validated() {
    let booted = common::boot();
    let foreign_run = JournalWriterFence {
        run_id: "run-OTHER".to_owned(),
        epoch: booted.fence.epoch,
        owner_generation: booted.fence.owner_generation,
    };
    assert!(matches!(
        foreign_run.validate(booted.store.run(), booted.store.ownership()),
        Err(DurabilityError::RunIdentityMismatch { .. })
    ));
    let foreign_epoch = JournalWriterFence {
        run_id: booted.fence.run_id.clone(),
        epoch: ExecutionEpoch(5),
        owner_generation: booted.fence.owner_generation,
    };
    assert!(matches!(
        foreign_epoch.validate(booted.store.run(), booted.store.ownership()),
        Err(DurabilityError::EpochMismatch { .. })
    ));
    // A sub-generation fence is stale (monotonicity: never accepted).
    let stale = stale_fence_of(&booted.fence);
    assert!(matches!(
        stale.validate(booted.store.run(), booted.store.ownership()),
        Err(DurabilityError::StaleOwner)
    ));
}
