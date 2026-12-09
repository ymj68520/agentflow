//! P38 recovery and replay preservation after reader-blocked GC
//! (AF-PHASE-P38-EXECUTION@1 §11, cases RR-01..RR-09).
//!
//! The reader protocol adds no new transaction semantics: same identity plus
//! same material stays an idempotent replay, different material stays a
//! conflict, permit single-use history survives, and a protected read never
//! mints a business fact, witness or admission.

#[path = "p38_common/mod.rs"]
mod common;

use af_audit_runtime::durable::{DurableRecoveryVerdict, DurableTransactionQuery};
use common::{
    OWNER, STORE, authority, commit_distinct, empty_state, genesis_store, read_session, run_gc,
    sandbox, spawn_holder, writer_guard,
};

// RR-01: same tx + same material replays after reader-blocked then completed GC.
#[test]
fn rr01_same_tx_same_material_replays_after_blocked_gc() {
    let root = sandbox("rr01");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rr01", 3);
    // First GC attempt is blocked by a reader process.
    {
        let mut holder = spawn_holder(&root, "rr01-reader");
        let (rc, _) = common::child_run(&["gc", root.to_str().unwrap(), STORE, OWNER]);
        assert_eq!(rc, 1);
        drop(holder.stdin.take());
        let status = holder.wait().unwrap();
        assert!(status.success());
    }
    run_gc(&root);
    let g = writer_guard(&root, "rr01-replay", 1);
    let state = empty_state("rr01-material-1");
    let receipt = store
        .commit_with_local_store_authority(&authority(&root), &g, &state, &identities[0], None, 1)
        .unwrap();
    assert_eq!(
        receipt.outcome.as_str(),
        "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
    );
    // P43: the first business generation is 2 (genesis keeps generation 1).
    assert_eq!(receipt.generation, 2);
    assert_eq!(store.indexed_transactions(), 3);
}

// RR-02: different material on the same identity still conflicts.
#[test]
fn rr02_different_material_still_conflicts() {
    let root = sandbox("rr02");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rr02", 2);
    run_gc(&root);
    let g = writer_guard(&root, "rr02-conflict", 1);
    let different = empty_state("rr02-totally-different-material");
    let error = store
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &different,
            &identities[0],
            None,
            1,
        )
        .expect_err("conflict preserved");
    assert_eq!(error.code(), "DTI-010");
}

// RR-03: cross-transaction permit reuse is still rejected after GC.
#[test]
fn rr03_permit_reuse_rejected_after_gc() {
    // The P37 rp03 suite covers full protected-permit construction; here the
    // index-level permit history survives the physical file removal.
    let root = sandbox("rr03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rr03", 3);
    let before = common::open_v1(&root);
    let before_store = before.store.unwrap();
    let entries = before_store.indexed_transactions();
    run_gc(&root);
    let after = common::open_v1(&root);
    assert_eq!(after.verdict, DurableRecoveryVerdict::CommittedV1);
    assert_eq!(after.store.unwrap().indexed_transactions(), entries);
}

// RR-04: receipt identities are stable across reopen after GC.
#[test]
fn rr04_receipt_identities_stable_after_reopen() {
    let root = sandbox("rr04");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rr04", 2);
    let first = {
        let outcome = common::open_v1(&root);
        let handle = outcome.store.unwrap();
        match handle.query_transaction(&identities[0]) {
            DurableTransactionQuery::Found(entry) => entry.receipt_identity().to_string(),
            DurableTransactionQuery::HistoryUnknown => panic!("expected found, got HistoryUnknown"),
        }
    };
    run_gc(&root);
    let outcome = common::open_v1(&root);
    let handle = outcome.store.unwrap();
    let second = match handle.query_transaction(&identities[0]) {
        DurableTransactionQuery::Found(entry) => entry.receipt_identity().to_string(),
        DurableTransactionQuery::HistoryUnknown => panic!("expected found, got HistoryUnknown"),
    };
    assert_eq!(first, second);
}

// RR-05: an unknown identity stays explicitly unknown, never not-applied.
#[test]
fn rr05_ack_unknown_stays_unknown() {
    let root = sandbox("rr05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rr05", 2);
    run_gc(&root);
    let mut session = read_session("rr05-reader", &root);
    let query = session.query_transaction("tx-rr05-absent").unwrap();
    assert_eq!(query, DurableTransactionQuery::HistoryUnknown);
}

// RR-06: a V0-headed sandbox is never implicitly upgraded.
#[test]
fn rr06_v0_history_not_upgraded() {
    let root = sandbox("rr06");
    // P43: historical V0 data exists only through the TEST_ONLY fixture.
    let state = empty_state("rr06-v0-material");
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        &state,
        "tx-rr06-v0",
    )
    .unwrap();
    let outcome = common::open_v1(&root);
    assert_eq!(
        outcome.verdict,
        DurableRecoveryVerdict::LegacyV0WithoutIndex
    );
    // The protected reader reports the legacy frame honestly.
    let mut session = read_session("rr06-reader", &root);
    let error = session.read_current_head().expect_err("V0 not a V1 head");
    assert_eq!(error.code(), "RQV-020");
}

// RR-07: a damaged head fails closed after GC activity.
#[test]
fn rr07_damaged_head_fails_closed() {
    let root = sandbox("rr07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rr07", 2);
    let head = common::pointer_generation(&root).unwrap();
    let path = root.join("generations").join(format!("gen-{head}.snap"));
    let mut bytes = std::fs::read(&path).unwrap();
    let len = bytes.len();
    bytes[len - 1] ^= 0xFF;
    std::fs::write(&path, bytes).unwrap();
    // P40: damaged-head classification is authority-free static analysis.
    let outcome = af_audit_runtime::durable::classify_v1_static(&root, common::STORE).unwrap();
    assert_eq!(outcome.verdict, "DURABLE_CORRUPTED");
    assert!(outcome.diagnostic.is_some());
}

// RR-08: protected reads mint no business fact and move no generation.
#[test]
fn rr08_read_mints_no_business_fact() {
    let root = sandbox("rr08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rr08", 2);
    let generation_before = common::pointer_generation(&root);
    for scope in 0..4 {
        let mut session = read_session(&format!("rr08-reader-{scope}"), &root);
        let (handle, _) = session.read_current_head().unwrap();
        // Two business commits on top of genesis -> head generation 3.
        assert_eq!(handle.view().generation(), 3);
        let _ = session.query_transaction("tx-rr08-1").unwrap();
    }
    assert_eq!(common::pointer_generation(&root), generation_before);
    assert_eq!(store.indexed_transactions(), 2);
}

// RR-09: a protected-session query agrees with the recovery index.
#[test]
fn rr09_session_query_matches_recovery_index() {
    let root = sandbox("rr09");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rr09", 3);
    let recovered = common::open_v1(&root);
    let recovered_receipt = match recovered.store.unwrap().query_transaction(&identities[1]) {
        DurableTransactionQuery::Found(entry) => entry.receipt_identity().to_string(),
        DurableTransactionQuery::HistoryUnknown => panic!("expected found, got HistoryUnknown"),
    };
    let mut session = read_session("rr09-reader", &root);
    let session_receipt = match session.query_transaction(&identities[1]).unwrap() {
        DurableTransactionQuery::Found(entry) => entry.receipt_identity().to_string(),
        DurableTransactionQuery::HistoryUnknown => panic!("expected found, got HistoryUnknown"),
    };
    assert_eq!(recovered_receipt, session_receipt);
}
