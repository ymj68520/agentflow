//! P40 ER-01..ER-07 recovery error / forbidden-fallback harness (spec §8).
//!
//! A recovery or classification error can never be silently mapped to an
//! empty store, a no-commit, a safe replay or an implicit version upgrade.

#[path = "p40_common/mod.rs"]
mod p40_common;

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
use af_audit_runtime::durable::{
    DurableRecoveryVerdict, LocalDurableTransactionStore, LocalFileTransactionStorePrototype,
};
use af_audit_runtime::ebv::EntryBootstrapViolation as EBV;
use p40_common::*;
use std::fs;

// ER-01: a legacy rejection is never mapped to an empty-store verdict.
#[test]
fn er01_legacy_rejection_not_mapped_to_empty_store() {
    let root = sandbox("er01");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "er01", 1);
    let error = LocalDurableTransactionStore::open(&root, STORE).unwrap_err();
    assert_eq!(error.code(), EBV::LegacyV1OpenUnguardedRejected.code());
    // The genuine empty-store path is separate and carries no handle.
    let empty_root = sandbox("er01-empty");
    let _ = admit_v1(&empty_root);
    let empty = LocalDurableTransactionStore::open(&empty_root, STORE).unwrap();
    assert!(matches!(
        empty.verdict,
        DurableRecoveryVerdict::NotCommittedWithEvidence
    ));
}

// ER-02: a busy lock is a contention condition, never a no-commit inference.
#[test]
fn er02_busy_lock_is_not_no_commit() {
    let root = sandbox("er02");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "er02", 1);
    let writer = writer_guard(&root, "er02-held");
    let protected = af_audit_runtime::durable::protected_bootstrap(
        &root,
        reader_record("er02"),
        af_audit_runtime::durable::BootstrapLockMode::ReadOnlyExisting,
    );
    assert_eq!(
        protected.unwrap_err().code(),
        BOV::BootstrapSharedLockContended.code()
    );
    // The commit is still durably present once read after the writer drops.
    drop(writer);
    assert_eq!(protected_v1_outcome(&root).generation, Some(2));
}

// ER-03: a missing pointer is never inferred as NOT_APPLIED.
#[test]
fn er03_missing_pointer_not_inferred_not_applied() {
    let root = sandbox("er03");
    let _store = admit_v1(&root);
    let v0 = LocalFileTransactionStorePrototype::open(&root, STORE).unwrap();
    assert!(v0.state.is_none(), "no fabricated history");
    assert_eq!(
        v0.verdict,
        af_audit_runtime::durable::LocalRecoveryVerdict::NotCommittedWithEvidence
    );
}

// ER-04: a corrupt snapshot is never treated as safe replay.
#[test]
fn er04_corrupt_snapshot_not_safe_replay() {
    let root = sandbox("er04");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "er04", 1);
    let snap = root.join("generations/gen-2.snap");
    let mut bytes = fs::read(&snap).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();
    let observation = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(observation.verdict, "DURABLE_CORRUPTED");
    assert!(observation.diagnostic.is_some());
}

// ER-05: a V0 head never becomes an empty fabricated V1 history.
#[test]
fn er05_v0_head_not_empty_v1_history() {
    let root = sandbox("er05");
    plant_v0_head(&root, "er05");
    let v1 = protected_v1_outcome(&root);
    assert_eq!(v1.verdict, DurableRecoveryVerdict::LegacyV0WithoutIndex);
    assert!(v1.store.is_none());
}

// ER-06: ACK UNKNOWN stays an explicit history-unknown, never NOT_APPLIED.
#[test]
fn er06_ack_unknown_stays_explicit() {
    let root = sandbox("er06");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "er06", 1);
    let handle = protected_v1_outcome(&root).store.unwrap();
    let query = handle.query_transaction("identity-that-never-committed");
    assert!(matches!(
        query,
        af_audit_runtime::durable::DurableTransactionQuery::HistoryUnknown
    ));
}

// ER-07: after a recovery error, the only forward path is a guarded retry.
#[test]
fn er07_recovery_requires_protected_retry() {
    let root = sandbox("er07");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "er07", 1);
    assert!(LocalDurableTransactionStore::open(&root, STORE).is_err());
    // The guarded protected entry recovers the same head successfully.
    let retry = protected_v1_outcome(&root);
    assert_eq!(retry.verdict, DurableRecoveryVerdict::CommittedV1);
    assert!(retry.store.is_some());
}
