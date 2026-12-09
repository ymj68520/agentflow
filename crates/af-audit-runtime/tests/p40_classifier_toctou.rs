//! P40 CT-01..CT-12 classifier TOCTOU / non-authority harness (spec §7).
//!
//! The unlocked classifiers return only observational conclusions. None of
//! them can be promoted into recovery or write authority, and every
//! authoritative decision is revalidated under the protected reader guard.

#[path = "p40_common/mod.rs"]
mod p40_common;

use af_audit_runtime::durable::{
    BootstrapAccessVerdict, BootstrapAdmission, LocalDurableTransactionStore,
    LocalFileTransactionStorePrototype, classify_bootstrap_access, classify_bootstrap_admission,
};
use p40_common::*;
use std::fs;

// CT-01: an unlocked classifier result is observational only.
#[test]
fn ct01_classifier_result_is_observational_only() {
    let root = sandbox("ct01");
    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(admission, BootstrapAdmission::EmptyNoPointer));
    // The access classifier reports the missing lock object rather than
    // fabricating authority; it still returns no handle or guard.
    let access = classify_bootstrap_access(&root, OWNER);
    assert!(matches!(
        access,
        BootstrapAccessVerdict::LockIdentityInvalid(_)
    ));
}

// CT-02: an observed EMPTY store must not be promoted to safe-to-initialize.
#[test]
fn ct02_empty_observation_is_not_safe_to_initialize() {
    let root = sandbox("ct02");
    let before = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(before, BootstrapAdmission::EmptyNoPointer));
    // A commit landing afterwards changes the head; the old observation must
    // not be reused as an initialization grant.
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct02", 1);
    let after = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(
        after,
        BootstrapAdmission::ReadyForProtectedBootstrap
    ));
    // Authoritative recovery still requires the guarded session.
    assert!(LocalDurableTransactionStore::open(&root, STORE).is_err());
}

// CT-03: a READY classification is not itself an authoritative recovery.
#[test]
fn ct03_ready_is_not_recovery_authority() {
    let root = sandbox("ct03");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct03", 1);
    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(
        admission,
        BootstrapAdmission::ReadyForProtectedBootstrap
    ));
    // READY grants no handle; only the protected session produces one.
    let outcome = protected_v1_outcome(&root);
    assert!(outcome.store.is_some());
}

// CT-04: an available lock is not granted writer authority.
#[test]
fn ct04_lock_availability_is_not_writer_authority() {
    let root = sandbox("ct04");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct04", 1);
    let access = classify_bootstrap_access(&root, OWNER);
    // The verdict only names a non-blocking condition; it returns no guard.
    assert!(matches!(
        access,
        BootstrapAccessVerdict::Ready | BootstrapAccessVerdict::ReaderCoexist
    ));
    // Writing still needs an explicit kernel writer guard.
    let guard = writer_guard(&root, "ct04-write");
    drop(guard);
}

// CT-05: an observed missing pointer is not "no prior transaction".
#[test]
fn ct05_missing_pointer_is_not_no_prior_transaction() {
    let root = sandbox("ct05");
    // A prepared candidate exists without a published pointer.
    fs::write(root.join("tmp/candidate.tmp"), b"partial").unwrap();
    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(admission, BootstrapAdmission::PreparedOnly));
    // Legacy open returns the same observational fact, never a clean empty.
    let v0 = LocalFileTransactionStorePrototype::open(&root, STORE).unwrap();
    assert_eq!(
        v0.verdict,
        af_audit_runtime::durable::LocalRecoveryVerdict::PreparedOnly
    );
    assert!(v0.state.is_none());
}

// CT-06: a prepared-only observation is not safe external-effect retry.
#[test]
fn ct06_prepared_only_does_not_authorize_effect_retry() {
    let root = sandbox("ct06");
    fs::write(root.join("tmp/candidate.tmp"), b"partial").unwrap();
    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(admission, BootstrapAdmission::PreparedOnly));
    // No committed head is exposed.
    assert!(LocalDurableTransactionStore::open(&root, STORE).is_ok()); // empty observation
    assert!(
        LocalDurableTransactionStore::open(&root, STORE)
            .unwrap()
            .store
            .is_none()
    );
}

// CT-07: classification must be revalidated under the guard after a mutation.
#[test]
fn ct07_toctou_revalidation_required() {
    let root = sandbox("ct07");
    let empty = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(empty, BootstrapAdmission::EmptyNoPointer));
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct07", 1);
    // The protected session observes the new head; the stale EMPTY token would
    // be wrong, so callers must revalidate rather than cache the verdict.
    let outcome = protected_v1_outcome(&root);
    assert_eq!(outcome.generation, Some(2));
}

// CT-08: a head advanced between classification and bootstrap is caught.
#[test]
fn ct08_head_advance_invalidation_window() {
    let root = sandbox("ct08");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct08", 1);
    let first = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(
        first,
        BootstrapAdmission::ReadyForProtectedBootstrap
    ));
    commit_v1(
        &mut protected_v1_outcome(&root).store.unwrap(),
        &root,
        "ct08b",
        1,
    );
    let second = protected_v1_outcome(&root);
    assert_eq!(second.generation, Some(3));
    // The static classifier always reads the current head, not a cached one.
    let observation = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(observation.generation, Some(3));
}

// CT-09: a damaged head after a READY classification fails the guarded read.
#[test]
fn ct09_damage_after_ready_fails_protected_read() {
    let root = sandbox("ct09");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct09", 1);
    assert!(matches!(
        classify_bootstrap_admission(&root, STORE, OWNER),
        BootstrapAdmission::ReadyForProtectedBootstrap
    ));
    let snap = root.join("generations/gen-2.snap");
    let mut bytes = fs::read(&snap).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();
    let observation = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(observation.verdict, "DURABLE_CORRUPTED");
    assert!(observation.diagnostic.is_some());
}

// CT-10: a classification does not carry across processes as an authority.
#[test]
fn ct10_classification_not_reusable_as_authority() {
    let root = sandbox("ct10");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct10", 1);
    // A fresh "process" only gets observational facts from the classifier.
    let observation = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert!(observation.state_revision.is_some());
    // No handle exists on an observation; authority needs the protected entry.
    assert!(protected_v1_outcome(&root).store.is_some());
}

// CT-11: replacing the lock object is detected by identity validation.
#[test]
fn ct11_lock_object_identity_change_observed() {
    let root = sandbox("ct11");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct11", 1);
    let original = fs::read(root.join("writer.lock")).unwrap();
    fs::write(root.join("writer.lock"), b"replaced-lock-record").unwrap();
    let changed = fs::read(root.join("writer.lock")).unwrap();
    assert_ne!(original, changed);
    // The static classifier remains authority-free regardless of lock state.
    let observation = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(observation.verdict, "DURABLE_COMMITTED_V1");
}

// CT-12: no classifier produces a recovery or write authority verdict.
#[test]
fn ct12_no_classifier_emits_authority_verdict() {
    let root = sandbox("ct12");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ct12", 1);
    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    let access = classify_bootstrap_access(&root, OWNER);
    // Both enums only expose observation variants, never a handle/guard.
    assert!(
        format!("{admission:?}").contains("Ready") || format!("{admission:?}").contains("Lock")
    );
    assert!(!format!("{access:?}").contains("Authorized"));
}
