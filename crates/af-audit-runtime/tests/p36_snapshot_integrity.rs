//! P36 snapshot/index integrity and V0/V1 compatibility
//! (AF-PHASE-P36-EXECUTION@1 §7/§9), migrated to the P43 authority plane.
//!
//! Damage is applied only to files inside the test's own sandbox and is
//! non-destructive to the repository. Every damaged history must fail closed:
//! recovery returns an explicit Corrupted verdict instead of fabricating an
//! empty index. Genesis occupies generation 1; business generations start at 2.

#[path = "p36_common/mod.rs"]
mod p36_common;

use af_audit_runtime::dti::DurableTransactionIntegrityViolation as DTI;
use af_audit_runtime::durable::{
    DurableRecoveryVerdict, LocalDurableTransactionStore, classify_v0_static, classify_v1_static,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use p36_common::{
    OWNER, STORE, authority, empty_state, genesis_store, guard, open_v1, pointer_generation,
    sandbox,
};
use std::fs;

/// One authorized business commit on a genesis-verified store.
fn commit_one(root: &std::path::Path, tx: &str, label: &str, expected: Option<u64>) {
    let mut store = genesis_store(root);
    let g = guard(root, tx, 1);
    store
        .commit_with_local_store_authority(
            &authority(root),
            &g,
            &empty_state(label),
            tx,
            expected,
            1,
        )
        .unwrap();
}

// The business head (generation 2) goes missing while the pointer names it;
// the genesis proof at generation 1 stays intact.
#[test]
fn integrity_missing_head_snapshot_fails_closed() {
    let root = sandbox("int-missing");
    commit_one(&root, "tx-1", "int-s1", None);
    fs::remove_file(root.join("generations/gen-2.snap")).unwrap();
    let outcome = classify_v1_static(&root, STORE).unwrap();
    assert_eq!(outcome.verdict, "DURABLE_CORRUPTED");
    assert_eq!(
        outcome.diagnostic,
        Some(DTI::DiskPointerSnapshotMissing.code())
    );
}

// An unreferenced orphan generation is preserved and never treated as the
// authoritative head.
#[test]
fn integrity_orphan_generation_is_not_authoritative() {
    let root = sandbox("int-orphan");
    commit_one(&root, "tx-1", "int-s1", None);
    fs::copy(
        root.join("generations/gen-2.snap"),
        root.join("generations/gen-3.snap"),
    )
    .unwrap();
    let outcome = open_v1(&root);
    assert_eq!(outcome.verdict, DurableRecoveryVerdict::CommittedV1);
    assert_eq!(outcome.generation, Some(2), "pointer still names gen 2");
    assert!(
        root.join("generations/gen-3.snap").exists(),
        "orphan preserved"
    );
}

// A truncated business head frame is a corruption verdict, not an empty index.
#[test]
fn integrity_truncated_index_fails_closed() {
    let root = sandbox("int-trunc");
    commit_one(&root, "tx-1", "int-s1", None);
    let snap = root.join("generations/gen-2.snap");
    let mut bytes = fs::read(&snap).unwrap();
    bytes.truncate(bytes.len() / 2);
    fs::write(&snap, bytes).unwrap();
    let outcome = classify_v1_static(&root, STORE).unwrap();
    assert_eq!(outcome.verdict, "DURABLE_CORRUPTED");
    assert!(outcome.diagnostic.is_some());
}

// A pointer rolled back behind the handle is rejected at the authority head
// revalidation before any publication can occur.
#[test]
fn integrity_pointer_rollback_is_stale_head_rejection() {
    let root = sandbox("int-rollback");
    commit_one(&root, "tx-1", "int-s1", None);
    let mut handle = open_v1(&root).store.unwrap();
    {
        let g = guard(&root, "tx-2", 1);
        handle
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("int-s2"),
                "tx-2",
                Some(2),
                1,
            )
            .unwrap();
    }
    assert_eq!(pointer_generation(&root), Some(3));
    // Attacker-style rollback of the pointer to the genesis generation.
    fs::write(root.join("commit.pointer"), format!("{STORE}\n1\n")).unwrap();
    let g = guard(&root, "tx-3", 1);
    let error = handle
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("int-s3"),
            "tx-3",
            Some(3),
            1,
        )
        .unwrap_err();
    // P43: the sealed authority detects the moved head first.
    assert_eq!(error.code(), GAV::StaleDiskHeadAtAuthorizedCommit.code());
    assert!(matches!(
        handle.query_transaction("tx-3"),
        af_audit_runtime::durable::DurableTransactionQuery::HistoryUnknown
    ));
}

// Historical V0 data exists only through the TEST_ONLY fixture constructor;
// it stays byte-identical and read-only, and V1 admission refuses it.
#[test]
fn integrity_v0_fixture_stays_readable_and_v1_refuses_mixed_history() {
    let root = sandbox("int-v0");
    {
        let state = empty_state("int-v0-s");
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            root.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state,
            "tx-v0",
        )
        .unwrap();
    }
    let v0_bytes = fs::read(root.join("generations/gen-1.snap")).unwrap();
    assert_eq!(&v0_bytes[4..12], b"AFP33LS0", "V0 magic framing retained");
    // Legacy V0 classification still works through the authority-free static.
    let legacy_outcome = classify_v0_static(root.clone(), STORE).unwrap();
    assert_eq!(legacy_outcome.verdict, "LOCAL_RECOVERY_COMMITTED");
    // The protected bootstrap reports the legacy boundary and no write handle.
    let v1 = open_v1(&root);
    assert_eq!(v1.verdict, DurableRecoveryVerdict::LegacyV0WithoutIndex);
    let admit_error =
        LocalDurableTransactionStore::admit(root, STORE.to_string(), OWNER.to_string(), 1)
            .unwrap_err();
    assert_eq!(admit_error.code(), DTI::LegacyV0AssumedCompleteIndex.code());
}

// Two business commits after recovery extend the index and both facts survive
// a further reopen: durable history is cumulative, not rebuilt.
#[test]
fn integrity_history_is_cumulative_across_reopens() {
    let root = sandbox("int-cumulative");
    commit_one(&root, "tx-1", "int-s1", None);
    {
        let mut store = open_v1(&root).store.unwrap();
        let g = guard(&root, "tx-2", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("int-s2"),
                "tx-2",
                Some(2),
                1,
            )
            .unwrap();
    }
    let final_outcome = open_v1(&root);
    let store = final_outcome.store.unwrap();
    assert_eq!(store.indexed_transactions(), 2);
    assert_eq!(final_outcome.generation, Some(3));
    for tx in ["tx-1", "tx-2"] {
        assert!(matches!(
            store.query_transaction(tx),
            af_audit_runtime::durable::DurableTransactionQuery::Found(_)
        ));
    }
}
