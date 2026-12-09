//! Reducer-revision binding. Journal bytes are not a version.

mod common;

use af_durability::{DurabilityError, DurabilityStore, ExecutionEpoch, RunIdentity};
use af_reference_interpreter::REDUCER_CLOSURE_REVISION;

#[test]
fn a_fresh_run_binds_the_corrected_revision() {
    let store = DurabilityStore::new(RunIdentity {
        run_id: "run-closure".to_owned(),
        epoch: ExecutionEpoch(0),
    });
    assert_eq!(store.reducer_revision(), REDUCER_CLOSURE_REVISION);
}

#[test]
fn an_unbound_historical_journal_is_refused_without_being_read() {
    let archived = include_bytes!(
        "../../../docs/implementation/reducer-closure/archive/journals/migration-contrast.txt"
    );
    let error = af_durability::recovery::recover_unbound_journal(archived)
        .expect_err("unbound historical bytes must not be recovered");
    assert!(matches!(
        error,
        DurabilityError::HistoricalReducerRevisionUnbound
    ));
    let store = DurabilityStore::open_unbound_historical(RunIdentity {
        run_id: common::RUN_ID.to_owned(),
        epoch: ExecutionEpoch(0),
    });
    let (_pin, plan) = common::pinned_plan(common::sequence_two_invokes_document());
    let error = af_durability::recovery::full_replay(&store, &plan)
        .expect_err("an unbound store must not be replayed under the corrected reducer");
    assert!(matches!(
        error,
        DurabilityError::HistoricalReducerRevisionUnbound
    ));
}
