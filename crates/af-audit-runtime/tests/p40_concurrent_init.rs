//! P40 CI-01..CI-04 concurrent initialization / empty-store admission harness
//! (spec §7.5, §11).
//!
//! Initialization authority stays with the single writer lock: two
//! independent initializers cannot each mint a stable lock object, and an
//! existing store is never silently re-initialized.

#[path = "p40_common/mod.rs"]
mod p40_common;

use af_audit_runtime::durable::{
    BootstrapAdmission, BootstrapLockMode, VerifiedLocalBootstrapSession,
    classify_bootstrap_admission,
};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use p40_common::*;
use std::fs;

// CI-01: a second exclusive initializer is excluded while the first holds the
// writer lock (the single-writer identity is enforced).
#[test]
fn ci01_two_initializers_cannot_each_hold_the_writer_lock() {
    let root = sandbox("ci01");
    let _store = admit_v1(&root);
    let first = writer_guard(&root, "ci01-a");
    // A second exclusive acquisition must contend rather than create a
    // parallel lock object.
    let second = LocalKernelWriterGuard::try_acquire(&root, writer_record("ci01-b"));
    assert!(
        matches!(
            second,
            af_audit_runtime::kernel_writer::LocalWriterLockAcquisition::Contended
                | af_audit_runtime::kernel_writer::LocalWriterLockAcquisition::Rejected(_)
        ),
        "concurrent exclusive initialization is rejected: {second:?}"
    );
    drop(first);
}

// CI-02: an existing committed store is READY, never re-initialized as empty.
#[test]
fn ci02_committed_store_is_not_re_initialized_to_empty() {
    let root = sandbox("ci02");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ci02", 1);
    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(
        admission,
        BootstrapAdmission::ReadyForProtectedBootstrap
    ));
    // The empty-store classification is distinct and never returned here.
    assert!(!matches!(admission, BootstrapAdmission::EmptyNoPointer));
}

// CI-03: a committed store whose lock object is absent is classified as
// LockObjectMissing and never self-creates a lock.
#[test]
fn ci03_missing_lock_is_classified_not_created() {
    let root = sandbox("ci03");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ci03", 1);
    fs::remove_file(root.join("writer.lock")).unwrap();
    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert!(matches!(admission, BootstrapAdmission::LockObjectMissing));
    assert!(!root.join("writer.lock").exists());
}

// CI-04: a protected session cannot open while an exclusive initializer holds
// the lock, and succeeds once it releases.
#[test]
fn ci04_protected_session_defers_to_active_initializer() {
    let root = sandbox("ci04");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "ci04", 1);
    let initializer = writer_guard(&root, "ci04-init");
    let contended = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("ci04-reader"),
        BootstrapLockMode::ReadOnlyExisting,
    );
    assert!(contended.is_err());
    drop(initializer);
    let mut session = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("ci04-reader-2"),
        BootstrapLockMode::CooperativeExisting,
    )
    .expect("session opens after the initializer releases");
    assert!(session.bootstrap_current().is_ok());
}
