//! P35 KL-01..KL-16 kernel-assisted writer lock tests
//! (AF-PHASE-P35-EXECUTION@1 §5.1).
//!
//! Single-process cases open independent file descriptions to exercise real
//! `flock(LOCK_EX | LOCK_NB)` contention (flock is bound to the open file
//! description, so two `open()` calls on the same inode contend even in one
//! process). Cross-process cases use the `p35-lock-child` binary.
//!
//! Advisory scope only: these prove cooperative same-UID exclusion, never
//! hostile-process prevention (KLV-045 stays an open threat).

#[path = "p34_common/mod.rs"]
mod p34_common;

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::kernel_writer::{LocalKernelWriterGuard, LocalWriterLockAcquisition};
use af_audit_runtime::klv::KernelLocalWriterViolation as KLV;
use p34_common::{OWNER, SUPERVISOR, sandbox_root};
use std::fs::{OpenOptions, metadata};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const STORE: &str = "p35-kernel-store";

fn record(run: &str, epoch: LocalWriterEpoch) -> WriterLockRecord {
    let start_token = format!("{run}-writer-start");
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &start_token,
        epoch,
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}

fn lock_path(root: &Path) -> std::path::PathBuf {
    root.join("writer.lock")
}

/// Independent second open file description on the same lock path.
fn second_description_try_lock(root: &Path) -> Result<(), std::fs::TryLockError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path(root))
        .unwrap();
    file.try_lock()
}

// KL-01: writer A acquires the exclusive kernel lock and gets verified identity.
#[test]
fn kl01_writer_a_acquires_exclusive_lock() {
    let root = sandbox_root("p35-kl01");
    let guard = LocalKernelWriterGuard::acquire(&root, record("kl01", LocalWriterEpoch::initial()))
        .unwrap();
    let evidence = guard.evidence();
    assert!(evidence.exclusive_confirmed());
    assert_ne!(evidence.lock_inode(), 0);
    // The held descriptor identity equals the path object identity.
    let path_inode = metadata(lock_path(&root)).unwrap().ino();
    assert_eq!(guard.identity().inode(), path_inode);
    guard.unlock().unwrap();
}

// KL-02: a second open description on the same store is refused while A holds it.
#[test]
fn kl02_second_writer_same_store_is_refused() {
    let root = sandbox_root("p35-kl02");
    let _guard_a =
        LocalKernelWriterGuard::acquire(&root, record("kl02", LocalWriterEpoch::initial()))
            .unwrap();
    let err = LocalKernelWriterGuard::acquire(&root, record("kl02-b", LocalWriterEpoch::initial()))
        .unwrap_err();
    assert_eq!(err, KLV::KernelLockContended);
    // The raw independent description also sees the kernel conflict.
    assert!(matches!(
        second_description_try_lock(&root),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    assert_eq!(
        LocalKernelWriterGuard::try_acquire(&root, record("kl02-c", LocalWriterEpoch::initial())),
        LocalWriterLockAcquisition::Contended
    );
}

// KL-03: after A releases, B acquires the same lock successfully.
#[test]
fn kl03_writer_b_succeeds_after_release() {
    let root = sandbox_root("p35-kl03");
    let guard_a =
        LocalKernelWriterGuard::acquire(&root, record("kl03", LocalWriterEpoch::initial()))
            .unwrap();
    guard_a.unlock().unwrap();
    let guard_b =
        LocalKernelWriterGuard::acquire(&root, record("kl03-b", LocalWriterEpoch::from_u64(2)))
            .unwrap();
    assert_eq!(guard_b.evidence().writer_epoch(), 2);
    guard_b.unlock().unwrap();
}

// KL-05: a stale writer epoch is rejected at the commit fence.
#[test]
fn kl05_stale_epoch_rejected() {
    let root = sandbox_root("p35-kl05");
    let guard =
        LocalKernelWriterGuard::acquire(&root, record("kl05", LocalWriterEpoch::from_u64(3)))
            .unwrap();
    let err = guard.validate_commit(STORE, 9, None, None).unwrap_err();
    assert_eq!(err, KLV::KernelStaleWriterEpoch);
    guard.validate_commit(STORE, 3, None, None).unwrap();
}

// KL-06: a different path alias to the same store resolves to the same identity.
#[test]
fn kl06_path_alias_resolves_to_same_lock_identity() {
    let root = sandbox_root("p35-kl06");
    let guard = LocalKernelWriterGuard::acquire(&root, record("kl06", LocalWriterEpoch::initial()))
        .unwrap();
    let alias = root.join(".").join("writer.lock");
    let alias_inode = metadata(&alias).unwrap().ino();
    assert_eq!(guard.identity().inode(), alias_inode);
}

// KL-07/KL-08: replacing the lock file changes the inode; the held guard detects it.
#[test]
fn kl07_kl08_lock_file_replacement_detected_via_identity() {
    let root = sandbox_root("p35-kl07");
    let guard = LocalKernelWriterGuard::acquire(&root, record("kl07", LocalWriterEpoch::initial()))
        .unwrap();
    let original_inode = guard.identity().inode();

    // A same-UID cooperator replaces the lock path underneath the held lock.
    std::fs::remove_file(lock_path(&root)).unwrap();
    let _new = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(lock_path(&root))
        .unwrap();
    let replacement_inode = metadata(lock_path(&root)).unwrap().ino();
    assert_ne!(original_inode, replacement_inode);

    // The held descriptor still names the old (now unlinked) inode; revalidation
    // against the path catches the replacement before any pointer publish.
    let err = guard.revalidate_identity().unwrap_err();
    assert!(
        matches!(err, KLV::LockIdentityInodeMismatch | KLV::LockFileReplaced),
        "got {err:?}"
    );
    assert_eq!(
        guard.validate_commit(STORE, 0, None, None).unwrap_err(),
        KLV::LockIdentityInodeMismatch
    );
}

// KL-09: a released guard cannot authorize a commit.
#[test]
fn kl09_released_guard_rejected() {
    let root = sandbox_root("p35-kl09");
    let mut guard =
        LocalKernelWriterGuard::acquire(&root, record("kl09", LocalWriterEpoch::initial()))
            .unwrap();
    guard.release().unwrap();
    assert_eq!(
        guard.validate_commit(STORE, 0, None, None).unwrap_err(),
        KLV::LockDescriptorNotHeld
    );
}

// KL-10: pointer revision drift is rejected while the lock is held.
#[test]
fn kl10_pointer_revision_drift_rejected() {
    let root = sandbox_root("p35-kl10");
    let guard = LocalKernelWriterGuard::acquire(&root, record("kl10", LocalWriterEpoch::initial()))
        .unwrap();
    assert_eq!(
        guard
            .validate_commit(STORE, 0, Some(5), Some(6))
            .unwrap_err(),
        KLV::KernelPointerRevisionMismatch
    );
    guard.validate_commit(STORE, 0, Some(5), Some(5)).unwrap();
}

// KL-14: a contended acquisition grows no protected state and writes no record.
#[test]
fn kl14_contention_writes_nothing() {
    let root = sandbox_root("p35-kl14");
    let _guard_a =
        LocalKernelWriterGuard::acquire(&root, record("kl14", LocalWriterEpoch::initial()))
            .unwrap();
    let before = metadata(lock_path(&root)).unwrap().len();
    let result =
        LocalKernelWriterGuard::try_acquire(&root, record("kl14-b", LocalWriterEpoch::initial()));
    assert_eq!(result, LocalWriterLockAcquisition::Contended);
    let after = metadata(lock_path(&root)).unwrap().len();
    assert_eq!(
        before, after,
        "contended writer must not rewrite the record"
    );
}

// KL-16: among many concurrent descriptions exactly one exclusive holder exists.
#[test]
fn kl16_only_one_exclusive_holder_across_descriptions() {
    let root = sandbox_root("p35-kl16");
    let _winner =
        LocalKernelWriterGuard::acquire(&root, record("kl16", LocalWriterEpoch::initial()))
            .unwrap();
    let mut contended = 0;
    for _ in 0..8 {
        match second_description_try_lock(&root) {
            Err(std::fs::TryLockError::WouldBlock) => contended += 1,
            other => panic!("expected WouldBlock, got {other:?}"),
        }
    }
    assert_eq!(contended, 8);
}
