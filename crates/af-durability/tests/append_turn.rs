//! AppendTurn atomic-transaction conformance (SPEC P5 §6/§13): five-component
//! atomic commit, TurnId idempotency, determinism violation, stale
//! base/fence/seq rejection, closure enforcement, mid-turn crash all-or-nothing.

mod common;

use af_durability::{
    DurabilityError, ExecutionEpoch, Failpoint, RunOwnerGeneration, SemanticStateProjection,
    TurnCommitOutcome, TurnKey, build_verified_proposal,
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

/// The five components commit atomically: decision journal events, state
/// pointer, processed seq, outbox entries, TurnCommitDigest.
#[test]
fn append_turn_commits_five_components_atomically() {
    let mut booted = common::boot();
    let version_before = booted.store.version();
    let head_before = booted.store.journal().len() as u64;
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (proposal, outcome) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    let turn = proposal.turn.clone();
    let digest = proposal.commit_digest();
    let decision_count = proposal.decisions.len();
    let command_count = proposal.commands.len();
    match booted
        .store
        .commit_turn(&booted.fence, proposal)
        .expect("commit")
    {
        TurnCommitOutcome::Committed(record) => {
            assert_eq!(record.turn, turn);
            assert_eq!(record.digest, digest);
            assert_eq!(record.external_seq, Some(head));
            assert_eq!(record.decision_events.len(), decision_count);
            assert_eq!(record.processed_seq, head + decision_count as u64);
            assert_eq!(record.command_ids.len(), command_count);
        }
        af_durability::TurnCommitOutcome::IdempotentDuplicate(record) => {
            panic!(
                "expected fresh commit, got idempotent duplicate of turn {:?}",
                record.turn
            )
        }
    }
    // 1. decision journal events present (or zero decisions for this turn).
    assert_eq!(
        booted.store.journal().len() as u64,
        head + decision_count as u64,
        "decisions extend the journal atomically"
    );
    // 2. state pointer advanced (offer + admit happened after version_before;
    //    the turn itself adds exactly one more commit).
    assert_eq!(
        booted.store.version(),
        version_before + 3,
        "ingress + admit + turn"
    );
    // 3. processed seq == head after turn.
    assert_eq!(
        booted.store.state().processed_journal_seq,
        booted.store.journal().len() as u64,
        "gate open after the turn"
    );
    // 4. outbox entries exist for the emitted commands.
    assert_eq!(
        booted.store.outbox().entries.len(),
        command_count.max(booted.store.outbox().entries.len())
    );
    assert!(
        booted
            .store
            .outbox()
            .entries
            .values()
            .all(|entry| entry.state == af_durability::OutboxEntryState::Pending)
    );
    // 5. turn record carries the digest.
    assert_eq!(booted.store.turn(&turn).unwrap().digest, digest);
    let _ = head_before;
    let _ = outcome;
}

/// Same TurnId + same TurnCommitDigest → idempotent duplicate: the original
/// record is returned, nothing commits twice.
#[test]
fn turn_idempotent_duplicate_same_digest() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    // Simulate a crash after commit with the proposal preserved for
    // resubmission: first commit succeeds, then the exact same proposal is
    // resubmitted.
    let first = booted
        .store
        .commit_turn(&booted.fence, proposal.clone())
        .expect("first commit");
    let version_after = booted.store.version();
    let journal_len_after = booted.store.journal().len();
    let second = booted
        .store
        .commit_turn(&booted.fence, proposal)
        .expect("resubmission must reach the idempotent path");
    match (first, second) {
        (TurnCommitOutcome::Committed(a), TurnCommitOutcome::IdempotentDuplicate(b)) => {
            assert_eq!(a, b, "the original record is returned unchanged");
        }
        (x, y) => panic!("expected Committed + IdempotentDuplicate, got {x:?} / {y:?}"),
    }
    assert_eq!(booted.store.version(), version_after, "no double commit");
    assert_eq!(
        booted.store.journal().len(),
        journal_len_after,
        "no duplicate facts"
    );
}

/// Same TurnId + different TurnCommitDigest → determinism violation, fail
/// closed.
#[test]
fn turn_determinism_violation_different_digest() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    booted
        .store
        .commit_turn(&booted.fence, proposal.clone())
        .expect("commit");
    // Tamper: a different state pointer under the same TurnId.
    let mut tampered = proposal.clone();
    tampered.state_after.cancel_requested = true;
    assert!(matches!(
        booted.store.commit_turn(&booted.fence, tampered),
        Err(DurabilityError::TurnDeterminismViolation { .. })
    ));
}

/// Stale base version is rejected (CAS): a proposal computed on an older
/// store version cannot commit over a newer commit.
#[test]
fn stale_base_rejected() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    // A concurrent durable ingress advances the version meanwhile (no
    // fence/owner change, so the CAS — not the fence — rejects).
    booted
        .store
        .offer_candidate(common::candidate(
            "timer/concurrent",
            EventPayload::TimerFired {
                timer_slot: "concurrent".to_owned(),
            },
        ))
        .expect("concurrent ingress");
    assert!(
        matches!(
            booted.store.commit_turn(&booted.fence, proposal),
            Err(DurabilityError::StaleBase { .. })
        ),
        "the stale proposal must lose the CAS"
    );
}

/// Stale fence (older owner generation) is rejected.
#[test]
fn stale_fence_rejected() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (mut proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    proposal.fence_generation = RunOwnerGeneration(0);
    assert!(matches!(
        booted.store.commit_turn(&booted.fence, proposal),
        Err(DurabilityError::StaleOwner)
    ));
}

/// Wrong processed seq is rejected structurally.
#[test]
fn wrong_processed_seq_rejected() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (mut proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    proposal.processed_seq_after += 7;
    assert!(matches!(
        booted.store.commit_turn(&booted.fence, proposal),
        Err(DurabilityError::TurnStructural(_))
    ));
}

/// Cross-run / cross-epoch turn mixing is rejected.
#[test]
fn cross_epoch_turn_rejected() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (mut proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    proposal.turn = TurnKey {
        run_id: booted.store.run().run_id.clone(),
        epoch: 9,
        turn_no: 2,
    };
    assert!(matches!(
        booted.store.commit_turn(&booted.fence, proposal),
        Err(DurabilityError::EpochMismatch { .. })
    ));
}

/// The decision closure is enforced: only the frozen five internal
/// decisions may enter the turn's journal segment.
#[test]
fn decision_closure_enforced() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    let mut smuggled = proposal.clone();
    // A non-decision payload dressed up as a decision event.
    smuggled.decisions = vec![(
        "smuggled-fact".to_owned(),
        EventPayload::TaskAttemptStarted {
            occurrence: child_a(),
            attempt: 1,
        },
    )];
    smuggled.processed_seq_after = head + 1;
    assert!(
        matches!(
            booted.store.commit_turn(&booted.fence, smuggled),
            Err(DurabilityError::TurnStructural(_))
        ),
        "a smuggled external payload cannot enter the decision segment"
    );
}

/// The command closure is enforced by construction: every committed outbox
/// entry's command type is inside the frozen 11-command set.
#[test]
fn command_closure_positive() {
    let booted = common::boot();
    // The bootstrap turn emitted ResolveInvocationPreparation.
    let types: Vec<_> = booted
        .store
        .outbox()
        .entries
        .values()
        .map(|entry| entry.command_type)
        .collect();
    assert!(!types.is_empty(), "boot scheduled preparation commands");
    assert!(types.iter().all(|t| af_spec::RUNTIME_COMMANDS.contains(t)));
}

/// Mid-turn crash: nothing commits — journal, state pointer, processed seq,
/// outbox and turn record all unchanged. Retry after recovery commits the
/// full turn.
#[test]
fn no_partial_commit_on_mid_turn_crash() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep_candidate())
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    let head = booted.store.journal().len() as u64;
    let version = booted.store.version();
    let outbox_len = booted.store.outbox().entries.len();
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    booted.store.arm_failpoint(Failpoint::MidTurnCommit);
    assert!(matches!(
        booted.store.commit_turn(&booted.fence, proposal.clone()),
        Err(DurabilityError::Crashed(Failpoint::MidTurnCommit))
    ));
    assert_eq!(
        booted.store.journal().len() as u64,
        head,
        "no journal fragment"
    );
    assert_eq!(booted.store.version(), version, "no state advance");
    assert_eq!(
        booted.store.outbox().entries.len(),
        outbox_len,
        "no outbox fragment"
    );
    assert_eq!(
        booted.store.state().processed_journal_seq,
        head - 1,
        "processed unchanged"
    );
    assert!(
        booted.store.turn(&proposal.turn).is_none(),
        "no turn record"
    );
    booted.store.disarm_all();
    assert!(
        matches!(
            booted.store.commit_turn(&booted.fence, proposal),
            Ok(TurnCommitOutcome::Committed(_))
        ),
        "retry after recovery commits the full turn"
    );
}

/// The materialized state pointer always equals a committed derivative of
/// the journal (the store never invents state).
#[test]
fn state_pointer_is_journal_derived() {
    let mut booted = common::boot();
    common::admit_process_commit(&mut booted, 2, prep_candidate());
    common::scheduling_turn(&mut booted, 3);
    let projection = SemanticStateProjection::of(booted.store.state());
    // The projection head/processed must equal the committed journal truth.
    assert_eq!(
        projection.journal_head_seq,
        booted.store.journal().len() as u64
    );
    assert_eq!(
        projection.processed_journal_seq,
        booted.store.state().processed_journal_seq
    );
    let _ = ExecutionEpoch(0);
}
