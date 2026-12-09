//! Round32 staged-candidate and final-publication ownership counterexamples.

#![forbid(unsafe_code)]

mod common;

use af_durability::{
    DurabilityError, DurabilityStore, ExecutionEpoch, RunIdentity, StagedTurn, TurnCommitOutcome,
    build_verified_proposal,
};
use af_reference_interpreter::EventPayload;

fn staged_turn_two(store: &mut DurabilityStore) -> StagedTurn {
    let fence = store.current_fence().expect("owner fence");
    let order = store
        .offer_candidate(common::candidate(
            "cancel-r32",
            EventPayload::RunCancelRequested,
        ))
        .expect("offer");
    let seq = match store.admit_candidate(&fence, order).expect("admit") {
        af_durability::AppendOutcome::Accepted { journal_seq, .. }
        | af_durability::AppendOutcome::Duplicate { journal_seq } => journal_seq,
    };
    let (proposal, _) = build_verified_proposal(store, &common::boot().plan, &fence, 2, Some(seq))
        .expect("verified proposal");
    store.stage_turn_commit(&fence, proposal).expect("stage")
}

#[test]
fn old_owner_cannot_install_a_pre_takeover_staged_turn() {
    let mut booted = common::boot();
    let staged = staged_turn_two(&mut booted.store);
    booted
        .store
        .acquire_ownership("new-owner")
        .expect("takeover");
    let error = booted
        .store
        .install_turn_commit(staged)
        .expect_err("old staged writer must lose authority");
    assert!(matches!(error, DurabilityError::StaleOwner), "{error:?}");
}

#[test]
fn old_owner_cannot_publish_final_state_and_cross_run_tokens_are_rejected() {
    let mut booted = common::boot();
    let live_base = booted.store.version();
    let old_fence = booted.fence.clone();
    let mut candidate = booted.store.clone();
    let staged = staged_turn_two(&mut candidate);
    let committed = match candidate
        .install_turn_commit(staged)
        .expect("candidate install")
    {
        TurnCommitOutcome::Committed(turn) => *turn,
        TurnCommitOutcome::IdempotentDuplicate(record) => {
            panic!("unexpected duplicate {:?}", record.turn)
        }
    };
    let publication = candidate
        .seal_turn_publication(live_base, &old_fence, &committed)
        .expect("seal exact candidate");

    booted
        .store
        .acquire_ownership("new-owner")
        .expect("takeover");
    let stale = booted
        .store
        .publish_staged(publication.clone())
        .expect_err("old final publication must lose authority");
    assert!(matches!(stale, DurabilityError::StaleOwner), "{stale:?}");

    let mut foreign = DurabilityStore::new(RunIdentity {
        run_id: "foreign-run-r32".to_owned(),
        epoch: ExecutionEpoch(0),
    });
    let wrong_store = foreign
        .publish_staged(publication)
        .expect_err("cross-Run publication must fail");
    assert!(
        matches!(wrong_store, DurabilityError::RunIdentityMismatch { .. }),
        "{wrong_store:?}"
    );
}
