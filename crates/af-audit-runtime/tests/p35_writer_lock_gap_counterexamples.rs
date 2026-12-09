//! P35 P0-1 executable counterexamples (AF-PHASE-P35-EXECUTION@1 §3/§19 step 4).
//!
//! These tests convert the SUSPECTED writer-lock gaps into CONFIRMED facts by
//! exercising the *actual current behavior* of the P34 record-only
//! [`LocalSingleWriterGuard`]. They are deliberate "before" evidence: the guard
//! holds no open file descriptor and relies on `O_CREAT|O_EXCL` creation plus
//! lock-file contents, so a same-UID cooperator that replaces the lock path is
//! not contained. The P35 kernel-backed guard (`flock` on a held fd + inode
//! identity) must reject every scenario proven here; see the KL-* tests.
//!
//! Scope: same-UID cooperative processes on the local host. This is not a
//! hostile-kernel/root claim and does not weaken any P34 assertion.

#[path = "p34_common/mod.rs"]
mod p34_common;

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{
    LocalSingleWriterGuard, LocalWriterEpoch, WriterLockRecord,
};
use p34_common::{OWNER, STORE, SUPERVISOR, sandbox_root};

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

/// GAP-P35-01 CONFIRMED: after a same-UID cooperator unlinks and re-creates the
/// lock path, two guards for the same store coexist and both pass the commit
/// fence. The record-only lock provides no kernel-held exclusive state.
#[test]
fn gap01_two_guards_coexist_after_lock_path_replacement() {
    let root = sandbox_root("p35-gap01");
    let guard_a =
        LocalSingleWriterGuard::acquire(&root, record("p35-gap01-a", LocalWriterEpoch::initial()))
            .unwrap();

    // A still holds its in-memory guard; cooperator B replaces the lock path.
    std::fs::remove_file(root.join("writer.lock")).unwrap();
    let guard_b =
        LocalSingleWriterGuard::acquire(&root, record("p35-gap01-b", LocalWriterEpoch::initial()))
            .unwrap();

    // Both guards validate the same store fence successfully: two effective
    // writers can reach the protected commit path.
    guard_a.validate_commit(STORE, 0, Some(0), Some(0)).unwrap();
    guard_b.validate_commit(STORE, 0, Some(0), Some(0)).unwrap();
}

/// GAP-P35-02 CONFIRMED: `validate_commit` is an in-memory check with no fd and
/// no lock re-read. A successful validation stays valid after the underlying
/// lock file is replaced underneath the guard, leaving the
/// "validate -> lose lock -> still publish" window open.
#[test]
fn gap02_validation_survives_lock_replacement_between_check_and_publish() {
    let root = sandbox_root("p35-gap02");
    let guard =
        LocalSingleWriterGuard::acquire(&root, record("p35-gap02", LocalWriterEpoch::initial()))
            .unwrap();
    guard.validate_commit(STORE, 0, Some(1), Some(1)).unwrap();

    // The lock ownership changes after the entry fence but before publish.
    std::fs::remove_file(root.join("writer.lock")).unwrap();
    LocalSingleWriterGuard::acquire(
        &root,
        record("p35-gap02-other", LocalWriterEpoch::initial()),
    )
    .unwrap();

    // The original guard re-validates with no error: nothing proves it still
    // owns the writer qualification at pointer publish time.
    guard.validate_commit(STORE, 0, Some(2), Some(2)).unwrap();
}

/// GAP-P35-03 CONFIRMED: identity is path/string based with no open-object
/// verification. After the on-disk lock content is replaced by a different
/// writer, the original in-memory guard still reports its own record and passes
/// the fence: it has no held descriptor or `(dev, inode)` accessor that could
/// observe the substitution. (Inode numbers are not asserted: an unreferenced,
/// unlinked inode may be immediately reused by the filesystem. The held-fd
/// kernel guard in the KL tests is what makes open-object identity stable.)
#[test]
fn gap03_lock_content_replacement_is_invisible_to_the_guard() {
    let root = sandbox_root("p35-gap03");
    let guard =
        LocalSingleWriterGuard::acquire(&root, record("p35-gap03", LocalWriterEpoch::initial()))
            .unwrap();
    let original_on_disk = std::fs::read_to_string(root.join("writer.lock")).unwrap();
    assert!(original_on_disk.contains("test_run_id=p35-gap03\n"));

    // A same-UID cooperator replaces the lock with a different writer's record.
    std::fs::remove_file(root.join("writer.lock")).unwrap();
    let _replacement =
        LocalSingleWriterGuard::acquire(&root, record("p35-gap03-b", LocalWriterEpoch::initial()))
            .unwrap();
    let replaced_on_disk = std::fs::read_to_string(root.join("writer.lock")).unwrap();
    assert_ne!(original_on_disk, replaced_on_disk);
    assert!(replaced_on_disk.contains("test_run_id=p35-gap03-b\n"));

    // The original guard cannot observe the replacement: its in-memory record
    // is unchanged and its fence still passes against the mutated store path.
    assert_eq!(guard.record().test_run_id(), "p35-gap03");
    guard.validate_commit(STORE, 0, None, None).unwrap();
}
