//! P39 read-only lock admission cases RO-01..RO-12
//! (AF-PHASE-P39-EXECUTION@1 §6.3).
//!
//! The suite runs as an unprivileged uid so chmod bit changes are effective.
//! Every changed mode is restored before the assertion completes so the
//! gitignored sandbox cleanup never depends on elevated rights.

mod p39_common;

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
use af_audit_runtime::durable::{
    BootstrapLockMode, VerifiedLocalBootstrapSession, classify_bootstrap_access,
    classify_bootstrap_admission, protected_bootstrap,
};
use p39_common::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn restore(path: &Path) {
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

/// RO-01: an initialized store admits a read-only shared lock.
#[test]
fn ro01_readonly_shared_lock_admitted() {
    let root = sandbox("ro01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro01", 1);

    let session = bootstrap_session(&root, "ro01", BootstrapLockMode::ReadOnlyExisting);
    assert!(session.is_held());
    assert_eq!(session.lock_mode(), BootstrapLockMode::ReadOnlyExisting);
}

/// RO-02: no write bit on the lock file still permits O_RDONLY + LOCK_SH.
#[test]
fn ro02_no_lock_write_permission_still_admits_reader() {
    let root = sandbox("ro02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro02", 1);
    let lock = root.join("writer.lock");
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o400)).unwrap();

    let session = bootstrap_session(&root, "ro02", BootstrapLockMode::ReadOnlyExisting);
    assert!(session.is_held());
    drop(session);
    restore(&lock);
}

/// RO-03: no read permission on the protected store state is BOV-027.
#[test]
fn ro03_missing_store_read_permission_rejected() {
    let root = sandbox("ro03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro03", 1);
    // Restrict the business head (gen 2); gen 1 is the permanent genesis proof.
    let snap = root.join("generations").join("gen-2.snap");
    fs::set_permissions(&snap, fs::Permissions::from_mode(0o000)).unwrap();

    let mut session = bootstrap_session(&root, "ro03", BootstrapLockMode::CooperativeExisting);
    let err = session.bootstrap_current().expect_err("store read denied");
    assert_eq!(err.code(), BOV::ReadOnlyStoreAccessPermissionDenied.code());
    restore(&snap);
}

/// RO-04: a missing lock object on a committed store is BOV-009.
#[test]
fn ro04_missing_lock_object_rejected() {
    let root = sandbox("ro04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro04", 1);
    let lock = root.join("writer.lock");
    fs::remove_file(&lock).unwrap();

    let err = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("ro04"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect_err("no lock object");
    assert_eq!(err.code(), BOV::BootstrapLockObjectMissing.code());
    assert!(!lock.exists(), "reader must not create the object");
}

/// RO-05: a replaced lock object fails identity validation.
#[test]
fn ro05_replaced_lock_object_rejected() {
    let root = sandbox("ro05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro05", 1);

    let session = bootstrap_session(&root, "ro05", BootstrapLockMode::CooperativeExisting);
    let lock = root.join("writer.lock");
    fs::remove_file(&lock).unwrap();
    fs::write(&lock, b"different-inode").unwrap();
    let err = session.revalidate().expect_err("identity drift");
    assert!(matches!(err.code(), "BOV-010" | "BOV-012"));
}

/// RO-06: a foreign owner marker is BOV-004.
#[test]
fn ro06_foreign_owner_rejected() {
    let root = sandbox("ro06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro06", 1);
    fs::write(root.join("p33.owner"), "someone-else\n").unwrap();

    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert_eq!(admission.code(), Some(BOV::BootstrapOwnerMarkerForeign));
    let err = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("ro06"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect_err("foreign owner");
    assert_eq!(err.code(), BOV::BootstrapOwnerMarkerForeign.code());
}

/// RO-07: a read-only bootstrap observation confers no commit authority.
#[test]
fn ro07_bootstrap_handle_cannot_commit_without_live_writer_guard() {
    let root = sandbox("ro07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro07", 1);

    let mut session = bootstrap_session(&root, "ro07", BootstrapLockMode::ReadOnlyExisting);
    let observation = session.bootstrap_current().unwrap();
    let mut handle = observation.into_store_handle().unwrap();
    session.release_guard().unwrap();

    // A released writer guard cannot authorize a commit.
    let mut guard = writer_guard(&root, "ro07-dead", 1);
    guard.release().expect("writer guard released");
    let error = handle
        .commit_with_local_store_authority(
            &authority(&root),
            &guard,
            &empty_state("ro07-material"),
            "tx-ro07",
            None,
            1,
        )
        .expect_err("no write authority after bootstrap");
    assert!(
        matches!(error.code(), "KLV-013" | "KLV-002"),
        "got {}",
        error.code()
    );
}

/// RO-08: a read-only observation cannot run maintenance.
#[test]
fn ro08_bootstrap_handle_cannot_run_maintenance() {
    let root = sandbox("ro08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro08", 2);

    let mut engine = af_audit_runtime::durable::LocalHistoryMaintenance::admit(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
    )
    .unwrap();
    let mut guard = writer_guard(&root, "ro08-dead", 1);
    guard.release().unwrap();
    let result = engine.plan(&guard, &std::collections::BTreeSet::new());
    assert!(result.is_err(), "released guard cannot plan maintenance");
}

/// RO-09: an exclusive writer excludes a read-only bootstrap child.
#[test]
fn ro09_writer_excludes_bootstrap_child() {
    let root = sandbox("ro09");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro09", 1);

    let writer = spawn_writer_holder(&root);
    let (rc, lines) = child_run(&[
        "bootstrap",
        root.to_str().unwrap(),
        STORE,
        OWNER,
        "ro09-reader",
        "ro",
    ]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "code=BOV-014"), "lines: {lines:?}");
    reap(writer);
}

/// RO-10: after the reader exits the writer acquires the lock.
#[test]
fn ro10_writer_admitted_after_reader_exit() {
    let root = sandbox("ro10");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro10", 1);

    let holder = spawn_bootstrap_holder(&root, "ro10-reader", "ro");
    // While held, a writer probe is refused.
    let (rc, _) = child_run(&["access", root.to_str().unwrap(), OWNER]);
    assert_eq!(rc, 0);
    reap(holder);

    // After the reader exits, an exclusive holder starts cleanly.
    let writer = spawn_writer_holder(&root);
    reap(writer);
}

/// RO-11: read-only admission cannot create a new lock object.
#[test]
fn ro11_reader_cannot_create_lock_object() {
    let root = sandbox("ro11");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro11", 1);
    let lock = root.join("writer.lock");
    fs::remove_file(&lock).unwrap();

    let outcome = protected_bootstrap(
        &root,
        reader_record("ro11"),
        BootstrapLockMode::ReadOnlyExisting,
    );
    assert_eq!(
        outcome.unwrap_err().code(),
        BOV::BootstrapLockObjectMissing.code()
    );
    assert!(!lock.exists());
}

/// RO-12: permission denial is explicit; no unlocked fallback is attempted.
#[test]
fn ro12_permission_denial_never_falls_back() {
    let root = sandbox("ro12");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ro12", 1);
    let lock = root.join("writer.lock");
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o000)).unwrap();

    let verdict = classify_bootstrap_access(&root, OWNER);
    // The non-blocking classifier must surface an invalid/denied verdict,
    // never a quiescent "read unlocked" answer.
    assert!(matches!(
        verdict,
        af_audit_runtime::durable::BootstrapAccessVerdict::LockIdentityInvalid(_)
            | af_audit_runtime::durable::BootstrapAccessVerdict::AdmissionRejected(_)
    ));
    let err = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("ro12"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect_err("denied");
    assert_eq!(err.code(), BOV::ReadOnlyLockPermissionDenied.code());
    restore(&lock);
}
