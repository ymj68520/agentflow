//! P37 RP-01..RP-08 replay, permit, receipt and ACK safety after physical
//! generation reclamation (AF-PHASE-P37-EXECUTION@1 §7/§9/§17C), migrated to
//! the P43 authority plane.
//!
//! Every "after GC" assertion runs against a sandbox whose historical
//! business generations were really removed. Genesis generation 1 stays on
//! disk as the permanent retention root. Replay must return the original
//! logical commit, conflict must still be rejected, and V0 history must never
//! be silently upgraded.

#[path = "p37_common/mod.rs"]
mod p37_common;

use af_audit_runtime::durable::{
    DurableCommitOutcome, DurableRecoveryVerdict, DurableTransactionQuery,
};
use p37_common::{
    OWNER, STORE, authority, commit_distinct, empty_state, generation_exists, genesis_store, guard,
    large_state, maintenance, open_v1, pointer_generation, sandbox,
};
use std::collections::BTreeSet;
use std::fs;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

fn reclaim_all(root: &std::path::Path) {
    let g = guard(root, "rp-gc", 1);
    let mut engine = maintenance(root);
    let plan = engine.plan(&g, &no_pins()).unwrap();
    let report = engine.execute(&g, &plan, &no_pins()).unwrap();
    assert_eq!(
        report.outcome(),
        af_audit_runtime::durable::MaintenanceOutcome::Completed
    );
}

// RP-01: same transaction + same material after GC replays without a new
// generation, fact or receipt identity.
#[test]
fn rp01_same_tx_same_material_replays_after_gc() {
    let root = sandbox("rp01");
    let mut store = genesis_store(&root);
    let state = empty_state("rp01-material");
    let first = {
        let g = guard(&root, "rp01-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-rp01", None, 1)
            .unwrap()
    };
    commit_distinct(&mut store, &root, "rp01-extra", 2);
    reclaim_all(&root);
    // The genesis retention root survives; business history was reclaimed.
    assert!(generation_exists(&root, 1));

    let recovered = open_v1(&root);
    let mut handle = recovered.store.unwrap();
    let g = guard(&root, "rp01-replay", 1);
    let replay = handle
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-rp01", None, 1)
        .unwrap();
    assert_eq!(replay.outcome, DurableCommitOutcome::ReplayedExisting);
    assert_eq!(replay.receipt_identity, first.receipt_identity);
    assert_eq!(replay.generation, first.generation);
    assert_eq!(pointer_generation(&root), Some(handle.generation()));
    assert_eq!(handle.indexed_transactions(), 3);
}

// RP-02: same transaction + different material still conflicts after GC.
#[test]
fn rp02_different_material_conflicts_after_gc() {
    let root = sandbox("rp02");
    let mut store = genesis_store(&root);
    let original = empty_state("rp02-material-a");
    {
        let g = guard(&root, "rp02-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &original, "tx-rp02", None, 1)
            .unwrap();
    }
    commit_distinct(&mut store, &root, "rp02-extra", 2);
    reclaim_all(&root);

    let recovered = open_v1(&root);
    let mut handle = recovered.store.unwrap();
    let conflicting = empty_state("rp02-material-b");
    let g = guard(&root, "rp02-b", 1);
    let error = handle
        .commit_with_local_store_authority(&authority(&root), &g, &conflicting, "tx-rp02", None, 1)
        .unwrap_err();
    assert_eq!(error.code(), "DTI-010");
    assert_eq!(handle.generation(), pointer_generation(&root).unwrap());
}

// RP-03: a permit already consumed under another transaction is rejected both
// before and after GC (single-use history survives physical reclamation).
#[test]
fn rp03_cross_transaction_permit_reuse_rejected_after_gc() {
    let root = sandbox("rp03");
    let mut store = genesis_store(&root);
    let shared = large_state("rp03", 32);
    {
        let g = guard(&root, "rp03-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &shared, "tx-rp03-a", None, 1)
            .unwrap();
    }
    let reuse_attempt = |handle: &mut af_audit_runtime::durable::LocalDurableTransactionStore,
                         root: &std::path::Path,
                         run: &str| {
        let state = large_state("rp03", 32);
        let g = guard(root, run, 1);
        handle
            .commit_with_local_store_authority(&authority(root), &g, &state, "tx-rp03-b", None, 1)
            .unwrap_err()
            .code()
            .to_string()
    };
    assert_eq!(reuse_attempt(&mut store, &root, "rp03-b"), "DTI-012");

    reclaim_all(&root);
    let mut handle = open_v1(&root).store.unwrap();
    assert_eq!(reuse_attempt(&mut handle, &root, "rp03-c"), "DTI-012");
    let fact = match handle.query_transaction("tx-rp03-a") {
        DurableTransactionQuery::Found(entry) => entry,
        DurableTransactionQuery::HistoryUnknown => panic!("expected Found, got HistoryUnknown"),
    };
    assert!(!fact.permit_identities().is_empty());
}

// RP-04: historical receipt identities remain queryable after GC.
#[test]
fn rp04_historical_receipt_query_after_gc() {
    let root = sandbox("rp04");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rp04", 4);
    reclaim_all(&root);
    let handle = open_v1(&root).store.unwrap();
    for identity in &identities {
        match handle.query_transaction(identity) {
            DurableTransactionQuery::Found(entry) => {
                assert_eq!(entry.transaction_identity(), identity);
                assert!(!entry.receipt_identity().is_empty());
                assert_eq!(entry.disposition_token(), "COMMITTED");
            }
            DurableTransactionQuery::HistoryUnknown => {
                panic!("{identity} lost after GC: HistoryUnknown")
            }
        }
    }
}

// RP-05: an unknown identity stays HistoryUnknown; it is never inferred as
// NOT_APPLIED after GC.
#[test]
fn rp05_ack_unknown_stays_unknown_after_gc() {
    let root = sandbox("rp05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rp05", 3);
    reclaim_all(&root);
    let handle = open_v1(&root).store.unwrap();
    assert!(matches!(
        handle.query_transaction("tx-never-seen"),
        DurableTransactionQuery::HistoryUnknown
    ));
}

// RP-06: a head snapshot damaged after GC fails closed with a corruption
// verdict; no empty index is fabricated.
#[test]
fn rp06_damaged_head_fails_closed_after_gc() {
    let root = sandbox("rp06");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rp06", 3);
    reclaim_all(&root);
    let head_path = root.join("generations").join(format!("gen-{head}.snap"));
    let mut bytes = fs::read(&head_path).unwrap();
    let truncate_at = bytes.len() - 16;
    bytes.truncate(truncate_at);
    fs::write(&head_path, bytes).unwrap();

    let outcome = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(outcome.verdict, "DURABLE_CORRUPTED");
    assert!(outcome.diagnostic.is_some());
}

// RP-07: index/payload disagreement after a targeted byte flip is corruption.
#[test]
fn rp07_index_digest_tamper_fails_closed() {
    let root = sandbox("rp07");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rp07", 3);
    reclaim_all(&root);
    let head_path = root.join("generations").join(format!("gen-{head}.snap"));
    let mut bytes = fs::read(&head_path).unwrap();
    let idx = bytes.len() - 40;
    bytes[idx] ^= 0xFF;
    fs::write(&head_path, bytes).unwrap();

    let outcome = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(outcome.verdict, "DURABLE_CORRUPTED");
}

// RP-08: historical V0 data is never upgraded; maintenance refuses to plan
// against a legacy head rather than migrating or reclaiming it.
#[test]
fn rp08_v0_history_is_not_upgraded_or_reclaimed() {
    let root = sandbox("rp08");
    {
        let state = empty_state("rp08-v0-s");
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            root.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state,
            "tx-v0",
        )
        .unwrap();
    }
    assert_eq!(
        open_v1(&root).verdict,
        DurableRecoveryVerdict::LegacyV0WithoutIndex
    );
    let g = guard(&root, "rp08-maint", 1);
    let mut engine = maintenance(&root);
    let error = engine.plan(&g, &no_pins()).unwrap_err();
    assert_eq!(
        error.code(),
        af_audit_runtime::hrv::HistoryRetentionViolation::RetentionRootSetIncomplete.code()
    );
    assert!(generation_exists(&root, 1));
}
