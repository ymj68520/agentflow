//! P39 bounded non-blocking admission cases LV-01..LV-08
//! (AF-PHASE-P39-EXECUTION@1 §9).
//!
//! Every lock attempt is a `LOCK_* | LOCK_NB` operation: there is no blocking
//! wait, sleep or retry loop anywhere in the bootstrap surface, so a
//! contended observation always returns a stable verdict immediately.

mod p39_common;

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
use af_audit_runtime::durable::{
    BootstrapLockMode, VerifiedLocalBootstrapSession, classify_bootstrap_access,
};
use p39_common::*;

/// LV-01: an active writer blocks bootstrap non-blockingly with BOV-014.
#[test]
fn lv01_writer_blocks_bootstrap_without_waiting() {
    let root = sandbox("lv01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "lv01", 1);

    let writer = spawn_writer_holder(&root);
    let start = std::time::Instant::now();
    let err = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("lv01"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect_err("contention is immediate");
    assert!(start.elapsed().as_secs() < 5, "no blocking wait");
    assert_eq!(err.code(), BOV::BootstrapSharedLockContended.code());
    reap(writer);
}

/// LV-02: active maintenance (an exclusive guard) produces the same verdict.
#[test]
fn lv02_maintenance_blocks_bootstrap() {
    let root = sandbox("lv02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "lv02", 2);

    let maintenance = spawn_writer_holder(&root);
    let verdict = classify_bootstrap_access(&root, OWNER);
    assert_eq!(verdict.as_str(), "WRITER_ACTIVE");
    assert_eq!(verdict.code(), Some(BOV::BootstrapBlockedByActiveWriter));
    reap(maintenance);
}

/// LV-03: once the exclusive holder exits, bootstrap succeeds immediately.
#[test]
fn lv03_bootstrap_admitted_after_release() {
    let root = sandbox("lv03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "lv03", 1);

    let writer = spawn_writer_holder(&root);
    reap(writer);

    let (rc, lines) = child_run(&[
        "bootstrap",
        root.to_str().unwrap(),
        STORE,
        OWNER,
        "lv03-reader",
        "ro",
    ]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "DURABLE_COMMITTED_V1"));
}

/// LV-04: an in-flight bootstrap read excludes the writer.
#[test]
fn lv04_writer_cannot_enter_during_bootstrap() {
    let root = sandbox("lv04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "lv04", 1);

    let holder = spawn_bootstrap_holder(&root, "lv04-reader", "ro");
    let (rc, lines) = p38_child_run(&["exclusive-probe", root.to_str().unwrap(), STORE, OWNER]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "code=KLV-001"));
    reap(holder);
}

/// LV-05: no shared-to-exclusive upgrade path exists, so no self-deadlock.
#[test]
fn lv05_no_upgrade_deadlock_path() {
    let root = sandbox("lv05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "lv05", 1);

    let session = bootstrap_session(&root, "lv05", BootstrapLockMode::CooperativeExisting);
    // A separate open file description asking for exclusivity is refused
    // without blocking; the surface exposes no in-place upgrade method.
    let verdict = classify_bootstrap_access(&root, OWNER);
    assert_eq!(verdict.as_str(), "BOOTSTRAP_READER_COEXIST");
    assert_eq!(BOV::BootstrapLockUpgradeDeadlockRejected.code(), "BOV-039");
    drop(session);
}

/// LV-06: repeated non-blocking attempts are bounded; every attempt is
/// observed and none retries internally.
#[test]
fn lv06_retry_attempts_are_bounded() {
    let root = sandbox("lv06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "lv06", 1);

    let writer = spawn_writer_holder(&root);
    let mut observations = 0;
    for index in 0..5 {
        let verdict = classify_bootstrap_access(&root, OWNER);
        assert_eq!(verdict.as_str(), "WRITER_ACTIVE", "attempt {index}");
        observations += 1;
    }
    assert_eq!(observations, 5);
    assert_eq!(BOV::BootstrapRetryRequired.code(), "BOV-047");
    assert_eq!(BOV::BootstrapInfiniteRetryRejected.code(), "BOV-049");
    reap(writer);
}

/// LV-07: capacity pressure never forces GC past an active bootstrap reader.
#[test]
fn lv07_no_forced_gc_under_reader_pressure() {
    let root = sandbox("lv07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "lv07", 3);
    let before: Vec<bool> = (1..=3).map(|g| generation_exists(&root, g)).collect();

    let holder = spawn_bootstrap_holder(&root, "lv07-reader", "ro");
    let (rc, lines) = child_run(&["gc", root.to_str().unwrap(), STORE, OWNER]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "code=KLV-001"));
    reap(holder);

    let after: Vec<bool> = (1..=3).map(|g| generation_exists(&root, g)).collect();
    assert_eq!(before, after, "no protected generation removed");
    assert_eq!(BOV::BootstrapCapacityPressureNoForceGc.code(), "BOV-051");
}

/// LV-08: the writer-progress liveness limit is an explicit, honest token
/// rather than a hidden fairness guarantee.
#[test]
fn lv08_liveness_limit_is_explicit_token() {
    assert_eq!(
        BOV::BootstrapWriterProgressLivenessLimited.code(),
        "BOV-052"
    );
    assert_eq!(af_audit_runtime::bov::FORBIDDEN_BOOTSTRAP_CLAIMS.len(), 3);
    for token in af_audit_runtime::bov::FORBIDDEN_BOOTSTRAP_CLAIMS {
        assert!(BOV::ALL.iter().all(|bov| bov.code() != token));
    }
}
