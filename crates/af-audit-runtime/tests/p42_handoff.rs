//! P42 genesis-to-live-store handoff and identity continuity tests
//! (AF-PHASE-P42-EXECUTION@1 §6, HO-01..HO-16 core).
//!
//! These tests drive the real authority chain end to end in one sandbox:
//! P41 genesis publication → protected bootstrap handoff → first ordinary
//! protected transaction → reopen → idempotent replay, asserting the store,
//! lock and genesis identities never change and no second genesis is minted.

mod p42_common;

use af_audit_runtime::durable::genesis::{
    GenesisError, commit_first_ordinary_transaction, replay_genesis_lineage,
    verify_genesis_handoff, verify_genesis_lineage,
};
use af_audit_runtime::ghv::GenesisHandoffViolation as GHV;
use p42_common::*;

#[test]
fn ho01_genesis_then_verified_handoff_bootstrap() {
    let run = "ho01";
    let root = fresh_sandbox(run);
    let receipt = initialize(run, &root);
    assert_eq!(receipt.generation(), 1);

    let handoff = handoff(run, &root);
    assert_eq!(handoff.provenance(), "TEST_ONLY_VERIFIED_GENESIS_HANDOFF");
    assert_eq!(handoff.head_generation(), 1);
    assert_eq!(handoff.genesis_identity(), receipt.genesis_identity());
}

#[test]
fn ho02_bootstrap_recovers_correct_genesis_identity() {
    let run = "ho02";
    let root = fresh_sandbox(run);
    let receipt = initialize(run, &root);

    let lineage = verify_genesis_lineage(&root, &request(run)).expect("lineage verified");
    assert_eq!(lineage.genesis_identity(), receipt.genesis_identity());
    assert_eq!(lineage.request_identity(), receipt.request_identity());
    assert!(lineage.chain_reached_genesis());
    assert_eq!(lineage.proof_generation(), 1);
}

#[test]
fn ho03_handoff_constructs_live_transaction_store() {
    let run = "ho03";
    let root = fresh_sandbox(run);
    initialize(run, &root);

    let handoff = handoff(run, &root);
    assert_eq!(handoff.live_store().generation(), 1);
    assert_eq!(handoff.live_store().revision(), 1);
    assert_eq!(handoff.live_store().indexed_transactions(), 0);
}

#[test]
fn ho04_first_ordinary_business_commit_publishes_generation_two() {
    let run = "ho04";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut handoff = handoff(run, &root);

    let receipt = ordinary_commit(run, &mut handoff, "tx-business-1", "first-business");
    assert_eq!(receipt.business_receipt.generation, 2);
    assert_eq!(receipt.business_receipt.state_revision, 2);
    assert_eq!(receipt.head_before, 1);
    assert_eq!(receipt.head_after, 2);
    assert!(!receipt.second_genesis_minted);
    assert_eq!(receipt.genesis_proof_location, "generations/gen-1.snap");
    assert_eq!(pointer_generation(&root), Some(2));
}

#[test]
fn ho05_first_commit_does_not_mint_second_genesis() {
    let run = "ho05";
    let root = fresh_sandbox(run);
    let genesis_receipt = initialize(run, &root);
    let mut handoff = handoff(run, &root);
    ordinary_commit(run, &mut handoff, "tx-business-1", "first-business");

    // The generation-1 proof is untouched and still verifies as the same genesis.
    assert!(generation_exists(&root, 1));
    let query = replay_genesis_lineage(&root, &request(run)).expect("gc-safe genesis replay");
    assert_eq!(query.verdict, "GENESIS_REPLAY_CONFIRMED");
    assert_eq!(
        query.receipt.genesis_identity(),
        genesis_receipt.genesis_identity()
    );
    assert_eq!(query.receipt.generation(), 1);
    // Exactly one genesis generation exists; the business head moved to gen-2.
    assert!(generation_exists(&root, 2));
}

#[test]
fn ho06_store_and_lock_identities_preserved_across_handoff() {
    let run = "ho06";
    let root = fresh_sandbox(run);
    let genesis_receipt = initialize(run, &root);
    let handoff = handoff(run, &root);

    assert_eq!(handoff.store_identity(), STORE);
    assert_eq!(handoff.lock_inode(), genesis_receipt.lock_inode());
    assert_eq!(
        handoff.genesis_identity(),
        genesis_receipt.genesis_identity()
    );

    let lineage = verify_genesis_lineage(&root, &request(run)).unwrap();
    assert_eq!(lineage.lock_inode(), genesis_receipt.lock_inode());
    assert_eq!(lineage.store_identity(), STORE);
}

#[test]
fn ho08_handoff_survives_reopen_after_head_advanced() {
    let run = "ho08";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut first = handoff(run, &root);
    ordinary_commit(run, &mut first, "tx-business-1", "first-business");
    ordinary_commit(run, &mut first, "tx-business-2", "second-business");
    let genesis_identity = first.genesis_identity().to_string();
    drop(first);

    // A fresh process-equivalent reopen re-verifies the same genesis at head 3.
    let reopened = handoff(run, &root);
    assert_eq!(reopened.head_generation(), 3);
    assert_eq!(reopened.genesis_identity(), genesis_identity);
    assert_eq!(reopened.live_store().indexed_transactions(), 2);
    assert!(reopened.lineage().chain_reached_genesis());
}

#[test]
fn ho09_ordinary_transaction_idempotent_replay_appends_no_fact() {
    let run = "ho09";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut handoff = handoff(run, &root);
    let first = ordinary_commit(run, &mut handoff, "tx-idem", "idem");
    let head_after_first = first.head_after;

    // Re-presenting the identical transaction is an index-level replay: no
    // new generation, no duplicate protected fact.
    let replay = commit_first_ordinary_transaction(
        &mut handoff,
        writer_record(run),
        &business_state("idem"),
        "tx-idem",
        None,
        1,
    )
    .expect("idempotent replay");
    assert_eq!(
        replay.business_receipt.outcome.as_str(),
        "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
    );
    assert_eq!(replay.head_after, head_after_first);
    assert_eq!(pointer_generation(&root), Some(head_after_first));
}

#[test]
fn ho15_wrong_genesis_identity_is_rejected() {
    let run = "ho15";
    let root = fresh_sandbox(run);
    initialize(run, &root);

    let wrong = request_with_material(run, "different-canonical-material");
    let error = verify_genesis_handoff(&root, &wrong).expect_err("wrong request rejected");
    assert_eq!(error.ghv(), Some(GHV::HandoffRequestIdentityMismatch));
}

#[test]
fn ho_legacy_v1_store_cannot_obtain_genesis_handoff() {
    let run = "hole-v1";
    let root = admitted_sandbox(run);
    // P43: the legacy V1 commit entry is retired (GAV-001); historical data
    // can exist only through the TEST_ONLY fixture constructor.
    assert_legacy_v1_commit_blocked(&root, "legacy-tx-1");
    let legacy = legacy_v1_first_commit(&root, "legacy-tx-1");
    assert_eq!(legacy.generation, 1);

    // The same store structurally cannot prove a genesis: no GenesisRequest
    // identity matches its ordinary generation-1 transaction identity.
    let error = verify_genesis_handoff(&root, &request(run)).expect_err("no handoff for legacy");
    assert_eq!(error.ghv(), Some(GHV::HandoffRequestIdentityMismatch));
}

#[test]
fn ho_lineage_chain_walks_back_to_generation_one() {
    let run = "hochain";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut handoff = handoff(run, &root);
    for index in 1..=4 {
        ordinary_commit(
            run,
            &mut handoff,
            &format!("tx-{index}"),
            &format!("business-{index}"),
        );
    }
    let lineage = verify_genesis_lineage(&root, &request(run)).unwrap();
    assert_eq!(lineage.head_generation(), 5);
    assert!(lineage.chain_reached_genesis());
    assert_eq!(lineage.retention_roots().len(), 1);
    assert!(lineage.retention_roots().contains("generations/gen-1.snap"));
}

#[test]
fn ho_observation_alone_cannot_construct_handoff() {
    // Compile-time structural guarantee is covered by the release probes; at
    // runtime, an empty observational sandbox simply fails handoff verification.
    let run = "hoempty";
    let root = admitted_sandbox(run);
    let error = verify_genesis_handoff(&root, &request(run)).expect_err("no proof in empty store");
    assert!(matches!(error, GenesisError::Handoff(_)));
}
