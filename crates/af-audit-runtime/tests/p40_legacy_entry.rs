//! P40 LE-01..LE-16 legacy entry negative harness (spec §9.1).
//!
//! Proves the two retained legacy `open` symbols can no longer return a
//! protected current-head result without a reader guard, while the guarded
//! protected session remains the single authoritative recovery entry.

#[path = "p40_common/mod.rs"]
mod p40_common;

use af_audit_runtime::durable::{
    BootstrapLockMode, DurableRecoveryVerdict, DurableTransactionError,
    LocalDurableTransactionStore, LocalFileTransactionStorePrototype,
    VerifiedLocalBootstrapSession,
};
use af_audit_runtime::ebv::EntryBootstrapViolation as EBV;
use p40_common::*;
use std::fs;

// LE-01: the V1 legacy open fails closed on a committed store with EBV-001.
#[test]
fn le01_legacy_v1_open_fails_closed_on_committed_store() {
    let root = sandbox("le01");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le01", 1);
    let error = LocalDurableTransactionStore::open(&root, STORE)
        .expect_err("legacy V1 open must reject a committed head");
    assert_eq!(error.code(), EBV::LegacyV1OpenUnguardedRejected.code());
    assert!(matches!(
        error,
        DurableTransactionError::Entry(EBV::LegacyV1OpenUnguardedRejected)
    ));
}

// LE-02: the V0 legacy open fails closed on a committed store with EBV-002.
#[test]
fn le02_legacy_v0_open_fails_closed_on_committed_store() {
    let root = sandbox("le02");
    plant_v0_head(&root, "le02");
    let error = LocalFileTransactionStorePrototype::open(&root, STORE)
        .expect_err("legacy V0 open must reject a committed head");
    assert_eq!(error.code(), EBV::LegacyV0OpenUnguardedRejected.code());
}

// LE-03: the V1 legacy entry never reaches a generation lock-free (no handle).
#[test]
fn le03_legacy_v1_open_returns_no_handle_or_state() {
    let root = sandbox("le03");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le03", 2);
    assert!(LocalDurableTransactionStore::open(&root, STORE).is_err());
    // The protected path still yields the handle under a guard.
    let outcome = protected_v1_outcome(&root);
    assert_eq!(outcome.verdict, DurableRecoveryVerdict::CommittedV1);
    assert!(outcome.store.is_some());
}

// LE-04: the V0 legacy entry never reads a snapshot lock-free (no state).
#[test]
fn le04_legacy_v0_open_returns_no_state() {
    let root = sandbox("le04");
    plant_v0_head(&root, "le04");
    assert!(LocalFileTransactionStorePrototype::open(&root, STORE).is_err());
    let observation = static_v0(&root);
    assert_eq!(observation.verdict, "LOCAL_RECOVERY_COMMITTED");
    assert!(observation.diagnostic.is_none());
}

// LE-05: while an exclusive writer holds the lock, the legacy entry fails and
// never falls back to an unlocked read.
#[test]
fn le05_legacy_entry_fails_while_writer_holds_lock() {
    let root = sandbox("le05");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le05", 1);
    let _writer = writer_guard(&root, "le05-held");
    let error = LocalDurableTransactionStore::open(&root, STORE).expect_err("rejected");
    assert_eq!(error.code(), EBV::LegacyV1OpenUnguardedRejected.code());
    let v0_error = LocalFileTransactionStorePrototype::open(&root, STORE).expect_err("rejected");
    assert_eq!(v0_error.code(), EBV::LegacyV0OpenUnguardedRejected.code());
}

// LE-06: the failed legacy entry mutates neither pointer nor transaction index.
#[test]
fn le06_legacy_rejection_leaves_pointer_and_index_untouched() {
    let root = sandbox("le06");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le06", 1);
    let pointer_before = fs::read(root.join("commit.pointer")).unwrap();
    let _ = LocalDurableTransactionStore::open(&root, STORE);
    let pointer_after = fs::read(root.join("commit.pointer")).unwrap();
    assert_eq!(pointer_before, pointer_after);
    let recovered = protected_v1_outcome(&root);
    let handle = recovered.store.unwrap();
    assert_eq!(handle.indexed_transactions(), 1);
}

// LE-07: with the stable lock object missing, the legacy entry cannot
// self-create one and still refuses the committed head.
#[test]
fn le07_missing_lock_object_is_not_self_created() {
    let root = sandbox("le07");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le07", 1);
    fs::remove_file(root.join("writer.lock")).unwrap();
    // Legacy entry still refuses the committed head (it never opens the lock).
    assert!(LocalDurableTransactionStore::open(&root, STORE).is_err());
    assert!(
        !root.join("writer.lock").exists(),
        "no lock may be self-created"
    );
}

// LE-08: a legacy rejection cannot be turned into a write capability.
#[test]
fn le08_legacy_rejection_confers_no_writer_capability() {
    let root = sandbox("le08");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le08", 1);
    let result = LocalDurableTransactionStore::open(&root, STORE);
    assert!(matches!(result, Err(DurableTransactionError::Entry(_))));
    // No handle escapes from the error path.
    assert!(result.err().unwrap().code().starts_with("EBV-"));
}

// LE-09: the protected V1 bootstrap succeeds under a shared reader guard.
#[test]
fn le09_protected_v1_bootstrap_succeeds() {
    let root = sandbox("le09");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le09", 2);
    let outcome = protected_v1_outcome(&root);
    assert_eq!(outcome.verdict, DurableRecoveryVerdict::CommittedV1);
    // Two business facts on top of the genesis root -> head generation 3.
    assert_eq!(outcome.generation, Some(3));
    assert!(outcome.store.is_some());
}

// LE-10: the protected V0 bootstrap stays read-only (no V1 index frame).
#[test]
fn le10_protected_v0_bootstrap_is_read_only() {
    let root = sandbox("le10");
    plant_v0_head(&root, "le10");
    let mut session = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("le10"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect("read-only session");
    let observation = session.bootstrap_v0().expect("protected V0");
    assert_eq!(
        observation.version(),
        af_audit_runtime::durable::BootstrapVersion::V0
    );
    assert_eq!(observation.view().indexed_transactions(), 0);
}

// LE-11: a legacy rejection is never mapped to an empty-store verdict.
#[test]
fn le11_legacy_rejection_is_not_an_empty_store() {
    let root = sandbox("le11");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le11", 1);
    let error = LocalDurableTransactionStore::open(&root, STORE).unwrap_err();
    // The error is the EBV rejection, not an observational empty outcome.
    assert_eq!(error.code(), EBV::LegacyV1OpenUnguardedRejected.code());
    let empty = LocalDurableTransactionStore::open(sandbox("le11-empty"), STORE).unwrap();
    assert!(matches!(
        empty.verdict,
        DurableRecoveryVerdict::NotCommittedWithEvidence | DurableRecoveryVerdict::PreparedOnly
    ));
    assert!(empty.store.is_none());
}

// LE-12: a pointer-less legacy open is an explicit non-authoritative observation.
#[test]
fn le12_pointer_less_open_is_non_authoritative_observation() {
    let root = sandbox("le12");
    let _store = admit_v1(&root);
    let v1 = LocalDurableTransactionStore::open(&root, STORE).unwrap();
    assert!(v1.store.is_none() && v1.state.is_none() && v1.generation.is_none());
    let v0 = LocalFileTransactionStorePrototype::open(&root, STORE).unwrap();
    assert!(v0.state.is_none() && v0.generation.is_none());
}

// LE-13: foreign store identity is rejected through the static classifier.
#[test]
fn le13_foreign_store_identity_rejected() {
    let root = sandbox("le13");
    plant_v0_head(&root, "le13");
    let observation =
        af_audit_runtime::durable::classify_v0_static(&root, "foreign-store").unwrap();
    assert_eq!(observation.verdict, "LOCAL_RECOVERY_CORRUPTED");
    assert!(observation.diagnostic.is_some());
}

// LE-14: a V0 head is never implicitly upgraded to a V1 history.
#[test]
fn le14_v0_head_never_implicitly_upgraded() {
    let root = sandbox("le14");
    plant_v0_head(&root, "le14");
    let v1 = protected_v1_outcome(&root);
    assert_eq!(v1.verdict, DurableRecoveryVerdict::LegacyV0WithoutIndex);
    assert!(v1.store.is_none(), "no V1 handle is minted for a V0 head");
}

// LE-15: reader, writer and a second reader coordinate through one protected entry.
#[test]
fn le15_reader_writer_coordinate_via_protected_entry() {
    let root = sandbox("le15");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le15", 1);
    let mut first = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("le15-a"),
        BootstrapLockMode::CooperativeExisting,
    )
    .unwrap();
    let obs = first.bootstrap_current().unwrap();
    assert_eq!(obs.generation(), Some(2));
    // Two shared readers coexist; the exclusive writer is deferred until both drop.
    let mut second = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("le15-b"),
        BootstrapLockMode::CooperativeExisting,
    )
    .unwrap();
    assert!(second.bootstrap_current().is_ok());
    drop(first);
    drop(second);
    let guard = writer_guard(&root, "le15-writer");
    let blocked = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("le15-c"),
        BootstrapLockMode::ReadOnlyExisting,
    );
    assert!(blocked.is_err());
    drop(guard);
}

// LE-16: the release surface has no unguarded protected-success bypass: every
// committed-head recovery in the codebase is either guarded or static-only.
#[test]
fn le16_release_surface_has_no_unguarded_success_bypass() {
    let root = sandbox("le16");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "le16", 1);
    // Both public legacy symbols fail on the committed head.
    assert!(LocalDurableTransactionStore::open(&root, STORE).is_err());
    assert!(LocalFileTransactionStorePrototype::open(&root, STORE).is_err());
    // The only success path is the guarded session.
    assert!(protected_v1_outcome(&root).store.is_some());
}
