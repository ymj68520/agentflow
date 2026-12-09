//! P42 genesis vs transaction receipt separation and ACK inference tests
//! (AF-PHASE-P42-EXECUTION@1 §10).
//!
//! `LocalGenesisReceipt` (the local store-creation fact, generation 1) and the
//! ordinary `DurableTransactionReceipt` (business facts, generation 2..N) are
//! distinct identity domains. None of the forbidden implications in §10.4 hold.

mod p42_common;

use af_audit_runtime::durable::genesis::{
    commit_first_ordinary_transaction, forward_resume, replay_genesis_lineage,
    verify_genesis_lineage,
};
use af_audit_runtime::ghv::GenesisHandoffViolation as GHV;
use p42_common::*;

#[test]
fn genesis_ack_does_not_imply_a_business_transaction_applied() {
    let run = "rc01";
    let root = fresh_sandbox(run);
    let genesis = initialize(run, &root);
    assert_eq!(genesis.ack_stage(), "GENESIS_ACK_RETURNED");

    let live = handoff(run, &root);
    // The genesis generation carries an empty transaction index.
    assert_eq!(live.live_store().indexed_transactions(), 0);
}

#[test]
fn business_commit_does_not_issue_a_new_genesis() {
    let run = "rc02";
    let root = fresh_sandbox(run);
    let genesis = initialize(run, &root);
    let mut live = handoff(run, &root);
    ordinary_commit(run, &mut live, "rc02-tx", "business");

    let query = replay_genesis_lineage(&root, &request(run)).unwrap();
    assert_eq!(query.receipt.genesis_identity(), genesis.genesis_identity());
    assert_eq!(query.receipt.generation(), 1);
    // A second genesis would require a second generation-1 file; there is one.
    assert!(generation_exists(&root, 1));
    assert!(generation_exists(&root, 2));
}

#[test]
fn genesis_replay_consumes_no_permit_and_appends_no_fact() {
    let run = "rc03";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut live = handoff(run, &root);
    ordinary_commit(run, &mut live, "rc03-tx", "business");
    let facts_before = live.live_store().indexed_transactions();

    // Repeated genesis replay is a pure read and never changes business state.
    let first = replay_genesis_lineage(&root, &request(run)).unwrap();
    let second = replay_genesis_lineage(&root, &request(run)).unwrap();
    assert_eq!(
        first.receipt.genesis_identity(),
        second.receipt.genesis_identity()
    );
    let reopened = handoff(run, &root);
    assert_eq!(reopened.live_store().indexed_transactions(), facts_before);
}

#[test]
fn genesis_identity_valid_is_not_production_authority() {
    let run = "rc04";
    let root = fresh_sandbox(run);
    let genesis = initialize(run, &root);
    // Every genesis/replay evidence label stays explicitly local.
    assert!(genesis.evidence_level().starts_with("LOCAL_"));
    let query = replay_genesis_lineage(&root, &request(run)).unwrap();
    assert!(query.receipt.evidence_level().contains("LOCAL_"));
}

#[test]
fn genesis_conflict_and_transaction_conflict_are_distinct_domains() {
    let run = "rc05";
    let root = fresh_sandbox(run);
    initialize(run, &root);

    // A different genesis request is a GHV genesis-lineage conflict.
    let wrong_genesis = request_with_material(run, "different-genesis-material");
    let genesis_error = replay_genesis_lineage(&root, &wrong_genesis).unwrap_err();
    assert_eq!(
        genesis_error.ghv(),
        Some(GHV::HandoffRequestIdentityMismatch)
    );

    // A business transaction conflict is a DTI code from the P36 index layer,
    // surfaced through the commit error union rather than a GHV genesis code.
    let mut live = handoff(run, &root);
    ordinary_commit(run, &mut live, "rc05-material-a", "a");
    let conflict = commit_first_ordinary_transaction(
        &mut live,
        writer_record(run),
        &business_state("different-business-state"),
        "rc05-material-a",
        None,
        1,
    );
    // Same transaction identity, different material is an index conflict.
    let error = conflict.unwrap_err();
    let code = error.code();
    assert!(code.starts_with("DTI-"), "observed {code}");
}

#[test]
fn ack_unknown_resolves_without_duplicate_genesis() {
    let run = "rc06";
    let root = fresh_sandbox(run);
    let genesis = initialize(run, &root);
    // Simulate a caller that never observed the genesis ACK: safe resolution
    // confirms the existing genesis rather than re-initializing.
    let resolved = forward_resume(&root, &request(run)).unwrap();
    assert_eq!(resolved.verdict, "GENESIS_REPLAY_CONFIRMED");
    assert_eq!(
        resolved.receipt.genesis_identity(),
        genesis.genesis_identity()
    );
    assert_eq!(
        verify_genesis_lineage(&root, &request(run))
            .unwrap()
            .head_generation(),
        1
    );
}
