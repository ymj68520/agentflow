//! P39 GAP-P39-01..07 executable counterexamples
//! (AF-PHASE-P39-EXECUTION@1 §3.3).
//!
//! Every gap starts SUSPECTED from the source audit and is only promoted to
//! CONFIRMED by an executable observation here. Each test then exercises the
//! P39 protected closure that contains the window. The legacy lock-free
//! `open` entries stay behaviourally stable for the P33..P38 corpus; their
//! exposure is recorded honestly rather than silently "fixed" by changing the
//! historical contract.

mod p39_common;

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    BootstrapLockMode, VerifiedLocalBootstrapSession, classify_bootstrap_admission,
    protected_bootstrap,
};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use p39_common::*;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

/// GAP-P39-01 (CONFIRMED→CLOSED): pointer/generation open race.
///
/// The legacy `open` entry takes no flock, so it observes a committed head
/// even while an exclusive writer holds the stable lock. The protected
/// bootstrap loses the same race non-blockingly with BOV-014 and never falls
/// back to an unlocked read.
#[test]
fn gap01_pointer_generation_open_race() {
    let root = sandbox("gap01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gap01", 2);

    // An exclusive writer is active on the stable lock object.
    let writer = writer_guard(&root, "gap01-writer", 1);

    // P40: the retired lock-free legacy recovery now fails closed even while
    // the writer holds the lock — the historical gap01 window is closed and
    // the entry surfaces EBV-001 instead of a guardless success.
    let (rc, lines) = child_run(&["legacy-open", root.to_str().unwrap(), STORE]);
    assert_eq!(rc, 1);
    assert!(any_line(&lines, "P39_ERROR"));
    assert!(any_line(&lines, "EBV-001"));

    // The protected entry is refused rather than reading around the writer.
    let err = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("gap01-ro"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect_err("writer blocks shared bootstrap");
    assert_eq!(err.code(), BOV::BootstrapSharedLockContended.code());

    // The top-level entry has no unlocked fallback either.
    let outcome = protected_bootstrap(
        &root,
        reader_record("gap01-rw"),
        BootstrapLockMode::CooperativeExisting,
    );
    assert_eq!(
        outcome.expect_err("contention surfaces").code(),
        BOV::BootstrapSharedLockContended.code()
    );
    drop(writer);

    // Once the writer exits, the protected bootstrap succeeds.
    let (rc, lines) = child_run(&[
        "bootstrap",
        root.to_str().unwrap(),
        STORE,
        OWNER,
        "gap01-after",
        "ro",
    ]);
    assert_eq!(rc, 0);
    assert!(any_line(
        &lines,
        "P39_BOOTSTRAP verdict=DURABLE_COMMITTED_V1"
    ));
}

/// GAP-P39-02 (CONFIRMED→CLOSED): partial bootstrap read. The shared lock is
/// held across pointer read, generation open and full decode, so a writer
/// cannot publish while the observation is in flight.
#[test]
fn gap02_partial_bootstrap_read_is_fully_covered() {
    let root = sandbox("gap02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gap02", 1);

    let mut session = bootstrap_session(&root, "gap02-scope", BootstrapLockMode::ReadOnlyExisting);
    let observation = session.bootstrap_current().expect("protected bootstrap");
    // P43: genesis is gen 1 and the one business commit is gen 2.
    assert_eq!(observation.view().generation(), 2);
    let phases = observation.receipt().phases();
    let lock_index = phases
        .iter()
        .position(|p| p == "AFTER_BOOTSTRAP_LOCK")
        .expect("lock phase");
    let pointer_index = phases
        .iter()
        .position(|p| p == "AFTER_POINTER_READ")
        .expect("pointer phase");
    let decode_index = phases
        .iter()
        .position(|p| p == "AFTER_SNAPSHOT_DECODE")
        .expect("decode phase");
    assert!(lock_index < pointer_index);
    assert!(pointer_index < decode_index);

    // While the session still holds the guard, a writer is excluded.
    let second = writer_guard_try(&root, "gap02-writer-blocked");
    assert!(
        second.is_none(),
        "exclusive lock must be refused mid-bootstrap"
    );
    session.release_guard().expect("release");
    let _writer = writer_guard(&root, "gap02-writer-ok", 1);
}

/// GAP-P39-03 (CONFIRMED→CLOSED): missing lock object on a committed store
/// fails closed; a reader never self-establishes the lock identity.
#[test]
fn gap03_missing_lock_object_fails_closed() {
    let root = sandbox("gap03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gap03", 1);
    let lock_path = root.join("writer.lock");
    assert!(lock_path.is_file());
    fs::remove_file(&lock_path).expect("lock removed");

    let admission = classify_bootstrap_admission(&root, STORE, OWNER);
    assert_eq!(
        admission.code(),
        Some(BOV::BootstrapLockObjectMissing),
        "committed head without lock is not an empty store"
    );
    let err = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("gap03-scope"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect_err("missing lock rejected");
    assert_eq!(err.code(), BOV::BootstrapLockObjectMissing.code());
    // The failed attempt must not have created a replacement object.
    assert!(!lock_path.exists());
}

/// GAP-P39-04 (CONFIRMED→CLOSED): replacing the lock path inode invalidates
/// the held identity on revalidation.
#[test]
fn gap04_lock_path_replacement_detected() {
    let root = sandbox("gap04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gap04", 1);

    let session = bootstrap_session(&root, "gap04-scope", BootstrapLockMode::CooperativeExisting);
    let original_inode = session.lock_identity().inode();
    let lock_path = root.join("writer.lock");
    fs::remove_file(&lock_path).expect("old lock unlinked");
    fs::write(&lock_path, b"replaced-lock-object").expect("new inode created");
    let new_inode = fs::metadata(&lock_path).unwrap().ino();
    assert_ne!(original_inode, new_inode);

    let err = session.revalidate().expect_err("identity drift detected");
    assert!(
        matches!(err.code(), "BOV-010" | "BOV-012"),
        "got {}",
        err.code()
    );
}

/// GAP-P39-05 (CONFIRMED→CLOSED): a bootstrap handle goes stale when the head
/// advances; its commit is rejected by the disk-head CAS (DTI-017), never
/// silently overwriting the new generation. The cross-process variant is
/// covered by BR-10/BR-11; this deterministic in-process case pins the CAS
/// boundary itself.
#[test]
fn gap05_stale_bootstrap_handle_cannot_overwrite_new_head() {
    let root = sandbox("gap05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gap05", 1);

    // Protected bootstrap at the first business head (generation 2); the
    // genesis proof remains generation 1.
    let mut session = bootstrap_session(
        &root,
        "gap05-bootstrap",
        BootstrapLockMode::CooperativeExisting,
    );
    let observation = session.bootstrap_current().expect("protected bootstrap");
    assert_eq!(observation.view().generation(), 2);
    let stale_handle = observation.into_store_handle().expect("V1 handle");
    session.release_guard().expect("shared lock released");

    // A second writer advances the authoritative head to generation 3.
    let mut later = open_handle(&root);
    commit_distinct(&mut later, &root, "gap05-advance", 1);
    assert_eq!(pointer_generation(&root), Some(3));

    // The stale handle cannot commit even with a fresh writer guard: the
    // sealed authority head revalidation rejects it before the P36 CAS.
    let mut stale = stale_handle;
    let guard = writer_guard(&root, "gap05-stale-write", 1);
    let error = stale
        .commit_with_local_store_authority(
            &authority(&root),
            &guard,
            &empty_state("gap05-stale-material"),
            "tx-gap05-stale",
            None,
            1,
        )
        .expect_err("authority head revalidation rejects the stale handle");
    assert_eq!(
        error.code(),
        af_audit_runtime::gav::GlobalAuthorityViolation::StaleDiskHeadAtAuthorizedCommit.code()
    );
    assert_eq!(pointer_generation(&root), Some(3), "disk unchanged");
}

/// GAP-P39-06 (CONFIRMED→CLOSED): read-only permission mismatch never degrades
/// to an unlocked read. A read-only lock file still admits a shared reader;
/// an unreadable file is an explicit BOV-026.
#[test]
fn gap06_readonly_permission_matrix_has_no_fallback() {
    let root = sandbox("gap06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gap06", 1);
    let lock_path = root.join("writer.lock");

    // Owner read-only bit still allows O_RDONLY + LOCK_SH.
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o400)).unwrap();
    let session = bootstrap_session(&root, "gap06-ro", BootstrapLockMode::ReadOnlyExisting);
    assert!(session.is_held());
    drop(session);

    // No read permission at all: explicit permission rejection, no fallback.
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o000)).unwrap();
    let err = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("gap06-denied"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect_err("permission denied");
    assert_eq!(err.code(), BOV::ReadOnlyLockPermissionDenied.code());
    // Restore so sandbox cleanup can proceed.
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600)).unwrap();
}

/// GAP-P39-07 (CONFIRMED→CLOSED): shared-to-exclusive in-place upgrade is not
/// offered; a second open file description asking for exclusivity while the
/// shared lock is held fails non-blockingly, so no self-deadlock or unbounded
/// wait is reachable.
#[test]
fn gap07_no_shared_to_exclusive_upgrade_path() {
    let root = sandbox("gap07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gap07", 1);

    let session = bootstrap_session(&root, "gap07-scope", BootstrapLockMode::CooperativeExisting);
    // The session surface exposes no `upgrade`/`try_lock_exclusive` method:
    // compile-time closure (probes #181..#192 back this at the release edge).
    // A competing exclusive descriptor is refused without blocking.
    let blocked = writer_guard_try(&root, "gap07-writer");
    assert!(blocked.is_none());
    assert!(session.is_held());
}

// --- test-local helpers -------------------------------------------------

fn writer_guard_try(root: &Path, run_id: &str) -> Option<LocalKernelWriterGuard> {
    let record = WriterLockRecord::new(
        run_id,
        SUPERVISOR,
        STORE,
        OWNER,
        &format!("{run_id}-start"),
        LocalWriterEpoch::from_u64(1),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid record");
    // Non-blocking: contention is a stable KLV-001 error, not a wait.
    LocalKernelWriterGuard::acquire(root, record).ok()
}
