//! P39 protected bootstrap core cases BO-01..BO-16
//! (AF-PHASE-P39-EXECUTION@1 §16.A).
//!
//! Every case performs real local file I/O inside a unique gitignored
//! sandbox. Cross-process competition lives in `p39_races.rs`; these cases
//! pin the lock-before-pointer observation boundary, V0/V1 dispatch and the
//! fail-closed error vocabulary of the protected bootstrap surface.

mod p39_common;

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
use af_audit_runtime::durable::{
    BootstrapLockMode, BootstrapOutcome, BootstrapVersion, VerifiedLocalBootstrapSession,
    classify_bootstrap_admission, protected_bootstrap,
};
use p39_common::*;
use std::fs;

/// BO-01: V1 happy path returns a self-contained committed observation.
#[test]
fn bo01_v1_bootstrap_observation() {
    let root = sandbox("bo01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo01", 2);

    let mut session = bootstrap_session(&root, "bo01-scope", BootstrapLockMode::ReadOnlyExisting);
    let observation = session.bootstrap_current().expect("bootstrap ok");
    assert_eq!(observation.version(), BootstrapVersion::V1);
    assert_eq!(observation.verdict(), "DURABLE_COMMITTED_V1");
    assert_eq!(observation.generation(), Some(3));
    assert!(observation.view().indexed_transactions() >= 2);
    assert!(observation.store_handle().is_some());
    assert!(observation.state().is_some());
    assert!(observation.is_self_contained());
    assert_eq!(
        observation.receipt().lock_inode(),
        session.lock_identity().inode()
    );
}

/// BO-02: the shared lock is acquired before any pointer read (phase order).
#[test]
fn bo02_lock_before_pointer_ordering() {
    let root = sandbox("bo02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo02", 1);

    let mut session =
        bootstrap_session(&root, "bo02-scope", BootstrapLockMode::CooperativeExisting);
    let observation = session.bootstrap_current().unwrap();
    let phases = observation.receipt().phases();
    let lock = phases
        .iter()
        .position(|p| p == "AFTER_BOOTSTRAP_LOCK")
        .unwrap();
    let pointer = phases
        .iter()
        .position(|p| p == "AFTER_POINTER_READ")
        .unwrap();
    let gen_open = phases
        .iter()
        .position(|p| p == "AFTER_GENERATION_OPEN")
        .unwrap();
    let decode = phases
        .iter()
        .position(|p| p == "AFTER_SNAPSHOT_DECODE")
        .unwrap();
    assert!(lock < pointer);
    assert!(pointer < gen_open);
    assert!(gen_open < decode);
}

/// BO-03: an empty store needs no lock and reports the explicit empty verdict.
#[test]
fn bo03_empty_store_outcome_without_lock() {
    let root = sandbox("bo03");
    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert_eq!(admission.as_str(), "BOOTSTRAP_EMPTY_NO_POINTER");
    let outcome = protected_bootstrap(
        &root,
        reader_record("bo03"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect("empty store is not an error");
    assert!(matches!(outcome, BootstrapOutcome::EmptyNoPointer));
    assert!(
        !root.join("writer.lock").exists(),
        "reader never creates a lock"
    );
}

/// BO-04: a private candidate without a pointer is PreparedOnly.
#[test]
fn bo04_prepared_only_outcome() {
    let root = sandbox("bo04");
    fs::write(root.join("tmp").join("gen-1.tmp"), b"candidate").unwrap();
    let outcome = protected_bootstrap(
        &root,
        reader_record("bo04"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .unwrap();
    assert!(matches!(outcome, BootstrapOutcome::PreparedOnly));
}

/// BO-05: a session opened on a committed store whose pointer vanished gets
/// BOV-018 rather than an empty-store interpretation.
#[test]
fn bo05_missing_pointer_is_not_empty_store() {
    let root = sandbox("bo05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo05", 1);
    fs::remove_file(root.join("commit.pointer")).unwrap();

    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert_eq!(admission.as_str(), "BOOTSTRAP_EMPTY_NO_POINTER");
    // A direct protected session with an existing lock still refuses the
    // missing-pointer read with the explicit BOV code.
    let mut session = bootstrap_session(&root, "bo05", BootstrapLockMode::CooperativeExisting);
    let err = session.bootstrap_current().expect_err("no pointer");
    assert_eq!(err.code(), BOV::BootstrapPointerMissing.code());
}

/// BO-06: a foreign-store pointer is BOV-019.
#[test]
fn bo06_foreign_store_pointer_rejected() {
    let root = sandbox("bo06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo06", 1);
    fs::write(root.join("commit.pointer"), "foreign-store\n1\n").unwrap();

    let mut session = bootstrap_session(&root, "bo06", BootstrapLockMode::CooperativeExisting);
    let err = session.bootstrap_current().expect_err("foreign pointer");
    assert_eq!(err.code(), BOV::BootstrapPointerForeignStore.code());
}

/// BO-07: a malformed pointer is BOV-020, never a parse-default generation.
#[test]
fn bo07_corrupt_pointer_rejected() {
    let root = sandbox("bo07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo07", 1);
    fs::write(
        root.join("commit.pointer"),
        format!("{STORE}\nnot-a-number\n"),
    )
    .unwrap();

    let mut session = bootstrap_session(&root, "bo07", BootstrapLockMode::CooperativeExisting);
    let err = session.bootstrap_current().expect_err("corrupt pointer");
    assert_eq!(err.code(), BOV::BootstrapPointerCorrupt.code());
}

/// BO-08: a pointer naming a missing snapshot is BOV-021.
#[test]
fn bo08_missing_head_snapshot_rejected() {
    let root = sandbox("bo08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo08", 1);
    // Remove the business head (gen 2); gen 1 is the permanent genesis proof.
    fs::remove_file(root.join("generations").join("gen-2.snap")).unwrap();

    let mut session = bootstrap_session(&root, "bo08", BootstrapLockMode::CooperativeExisting);
    let err = session.bootstrap_current().expect_err("missing snapshot");
    assert_eq!(err.code(), BOV::BootstrapHeadSnapshotMissing.code());
}

/// BO-09: damaged snapshot bytes are BOV-022, not a silent fallback.
#[test]
fn bo09_corrupt_snapshot_rejected() {
    let root = sandbox("bo09");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo09", 1);
    let snap = root.join("generations").join("gen-2.snap");
    let mut bytes = fs::read(&snap).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();

    let mut session = bootstrap_session(&root, "bo09", BootstrapLockMode::CooperativeExisting);
    let err = session.bootstrap_current().expect_err("damaged frame");
    assert_eq!(err.code(), BOV::BootstrapSnapshotDecodeFailed.code());
}

/// BO-10: a pointer that moves under a protocol bypass is BOV-024.
#[test]
fn bo10_pointer_regression_under_lock_detected() {
    let root = sandbox("bo10");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo10", 2);

    let mut session = bootstrap_session(&root, "bo10", BootstrapLockMode::CooperativeExisting);
    let first = session.bootstrap_current().unwrap();
    assert_eq!(first.generation(), Some(3));
    // A hostile same-UID rewrite bypasses the advisory protocol; the observed
    // head regression must still fail closed on the second observation.
    fs::write(root.join("commit.pointer"), format!("{STORE}\n1\n")).unwrap();
    let err = session
        .bootstrap_current()
        .expect_err("regression detected");
    assert_eq!(err.code(), BOV::BootstrapPointerChangedUnderLock.code());
}

/// BO-11: a V0 head is observed with the legacy contract and no write handle.
#[test]
fn bo11_v0_head_legacy_observation() {
    let root = sandbox("bo11");
    let generation = plant_v0_head(&root, "bo11");
    assert_eq!(generation, 1);

    let mut session = bootstrap_session(&root, "bo11", BootstrapLockMode::ReadOnlyExisting);
    let observation = session.bootstrap_current().unwrap();
    assert_eq!(observation.version(), BootstrapVersion::V0);
    assert_eq!(observation.verdict(), "DURABLE_LEGACY_V0_WITHOUT_INDEX");
    assert!(
        observation.store_handle().is_none(),
        "V0 mints no write handle"
    );
    assert!(observation.view().index_digest().is_none());
}

/// BO-12: explicit version requests fail with the precise BOV code.
#[test]
fn bo12_explicit_version_mismatch() {
    let root = sandbox("bo12");
    plant_v0_head(&root, "bo12");
    let mut session = bootstrap_session(&root, "bo12-v1", BootstrapLockMode::CooperativeExisting);
    let err = session.bootstrap_v1().expect_err("V0 cannot satisfy V1");
    assert_eq!(
        err.code(),
        BOV::BootstrapSnapshotVersionFallbackRejected.code()
    );

    let root2 = sandbox("bo12b");
    let mut store = genesis_store(&root2);
    commit_distinct(&mut store, &root2, "bo12b", 1);
    let mut session2 = bootstrap_session(&root2, "bo12-v0", BootstrapLockMode::CooperativeExisting);
    let err = session2.bootstrap_v0().expect_err("V1 cannot satisfy V0");
    assert_eq!(err.code(), BOV::BootstrapCapabilityModeInvalid.code());
}

/// BO-13: a V0 head is never implicitly migrated to a V1 index.
#[test]
fn bo13_no_implicit_v0_to_v1_migration() {
    let root = sandbox("bo13");
    plant_v0_head(&root, "bo13");
    let mut session = bootstrap_session(&root, "bo13", BootstrapLockMode::ReadOnlyExisting);
    let observation = session.bootstrap_current().unwrap();
    assert_eq!(observation.version(), BootstrapVersion::V0);
    assert_eq!(observation.view().indexed_transactions(), 0);
    // No V1 index frame appeared on disk. P40: the V0/V1 boundary is now read
    // through authority-free static classification; the legacy lock-free
    // open no longer returns a protected recovery result.
    let legacy = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(legacy.verdict, "DURABLE_LEGACY_V0_WITHOUT_INDEX");
}

/// BO-14: a released session refuses further observations with BOV-007.
#[test]
fn bo14_released_session_is_inert() {
    let root = sandbox("bo14");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo14", 1);
    let mut session = bootstrap_session(&root, "bo14", BootstrapLockMode::CooperativeExisting);
    session.release_guard().unwrap();
    assert!(!session.is_held());
    let err = session.bootstrap_current().expect_err("inert session");
    assert_eq!(err.code(), BOV::BootstrapSessionReleased.code());
}

/// BO-15: receipt lock and snapshot identities are both captured, distinct.
#[test]
fn bo15_receipt_identities() {
    let root = sandbox("bo15");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "bo15", 1);
    let mut session = bootstrap_session(&root, "bo15", BootstrapLockMode::ReadOnlyExisting);
    let observation = session.bootstrap_current().unwrap();
    let receipt = observation.receipt();
    assert_ne!(receipt.lock_inode(), 0);
    assert_ne!(receipt.snapshot_inode(), 0);
    assert_ne!(receipt.lock_inode(), receipt.snapshot_inode());
    assert_eq!(receipt.lock_mode(), "BOOTSTRAP_LOCK_READONLY_EXISTING");
    assert!(receipt.phases().iter().any(|p| p == "BEFORE_GUARD_RELEASE"));
}

/// BO-16: the guardless entry always fails without touching the filesystem.
#[test]
fn bo16_unprotected_entry_is_constant_rejection() {
    let err = VerifiedLocalBootstrapSession::attempt_unprotected_bootstrap();
    assert_eq!(err.code(), BOV::BootstrapWithoutGuardRejected.code());
    assert_eq!(BOV::BootstrapPointerReadBeforeGuard.code(), "BOV-017");
}
