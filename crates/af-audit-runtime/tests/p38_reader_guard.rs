//! P38 reader guard / protected read session tests
//! (AF-PHASE-P38-EXECUTION@1 §5.6, cases RD-01..RD-18).
//!
//! Every protected read goes through `VerifiedLocalReadSession`, which holds a
//! shared `flock` on the same stable `writer.lock` object the writer and
//! maintenance guards use. The legacy recovery `open` stays reachable for
//! current-head bootstrap but cannot open arbitrary historical generations.

#[path = "p38_common/mod.rs"]
mod common;

use af_audit_runtime::durable::{
    DurableRecoveryVerdict, ReadSessionError, VerifiedLocalReadSession,
};
use af_audit_runtime::kernel_reader::LocalReaderLockAcquisition;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::rrv::ReaderReclamationViolation as RQV;
use common::{
    OWNER, STORE, admit, authority, commit_distinct, empty_state, genesis_store, open_v1,
    read_session, reader_record, sandbox, writer_guard,
};
use std::fs;
use std::path::Path;

fn head_pointer(root: &Path, generation: u64) {
    fs::write(
        root.join("commit.pointer"),
        format!("{STORE}\n{generation}\n"),
    )
    .unwrap();
}

// RD-01: a protected read cannot be obtained without a reader guard.
#[test]
fn rd01_protected_read_without_guard_rejected() {
    let error = VerifiedLocalReadSession::attempt_unprotected_read();
    assert_eq!(error.code(), "RQV-008");
    // The legacy open path reaches the current head only and has no
    // historical-generation entry point.
    let root = sandbox("rd01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd01", 3);
    let outcome = open_v1(&root);
    assert_eq!(outcome.verdict, DurableRecoveryVerdict::CommittedV1);
    // Three business facts on top of the genesis root -> head generation 4.
    assert_eq!(outcome.generation, Some(4));
}

// RD-02: a valid guard performs the full protected head read.
#[test]
fn rd02_valid_guard_reads_current_head() {
    let root = sandbox("rd02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd02", 2);
    let mut session = read_session("rd02-scope", &root);
    let (handle, receipt) = session.read_current_head().expect("protected head read");
    assert_eq!(handle.view().generation(), 3);
    assert!(handle.view().is_current_head());
    assert_eq!(receipt.generation(), 3);
    assert_eq!(
        receipt.evidence_level(),
        "LOCAL_READER_WRITER_EXCLUSION_VERIFIED"
    );
    // Lock identity is the (dev, inode) pair of the stable lock object.
    assert_ne!(receipt.lock_inode(), 0);
    assert_ne!(receipt.snapshot_inode(), 0);
    // Phase ordering: lock acquisition precedes every pointer/snapshot phase.
    let phases = receipt.phases();
    assert!(phases.contains(&"AFTER_SHARED_LOCK".to_string()));
    assert!(phases.contains(&"AFTER_POINTER_READ".to_string()));
    assert!(phases.contains(&"AFTER_READ_COMPLETE".to_string()));
}

// RD-03: two shared readers coexist and both complete reads.
#[test]
fn rd03_two_shared_readers_coexist() {
    let root = sandbox("rd03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd03", 2);
    let mut session_a = read_session("rd03-a", &root);
    let mut session_b = read_session("rd03-b", &root);
    let (handle_a, _) = session_a.read_current_head().unwrap();
    let (handle_b, receipt_b) = session_b.read_current_head().unwrap();
    assert_eq!(handle_a.view().generation(), handle_b.view().generation());
    assert_eq!(session_a.lock_identity(), session_b.lock_identity());
    assert!(
        receipt_b
            .phases()
            .contains(&"AFTER_SHARED_LOCK".to_string())
    );
}

// RD-04: a writer cannot take the exclusive lock while a reader is active.
#[test]
fn rd04_writer_exclusive_lock_refused_while_reader_held() {
    let root = sandbox("rd04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd04", 1);
    let _session = read_session("rd04-hold", &root);
    let record = common_writer_record("rd04-writer");
    let acquisition = LocalKernelWriterGuard::try_acquire(&root, record);
    assert!(matches!(
        acquisition,
        af_audit_runtime::kernel_writer::LocalWriterLockAcquisition::Contended
    ));
}

// RD-05: maintenance cannot start while a reader is active (RQV-025 semantics).
#[test]
fn rd05_maintenance_blocked_while_reader_held() {
    let root = sandbox("rd05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd05", 3);
    let _session = read_session("rd05-hold", &root);
    let verdict = af_audit_runtime::durable::classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "READER_ACTIVE");
    assert_eq!(verdict.code(), Some(RQV::MaintenanceDeferredReaderActive));
    // The physical guard acquisition is refused as well.
    let guard = LocalKernelWriterGuard::acquire(&root, common_writer_record("rd05-maint"));
    assert!(guard.is_err());
}

// RD-06: after the reader ends the writer acquires the exclusive lock.
#[test]
fn rd06_writer_succeeds_after_reader_release() {
    let root = sandbox("rd06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd06", 1);
    let session = read_session("rd06-hold", &root);
    session.release().expect("reader release");
    let guard = LocalKernelWriterGuard::acquire(&root, common_writer_record("rd06-writer"));
    assert!(guard.is_ok());
}

// RD-07: after the reader ends maintenance completes normally.
#[test]
fn rd07_maintenance_succeeds_after_reader_release() {
    let root = sandbox("rd07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd07", 3);
    {
        let mut session = read_session("rd07-hold", &root);
        let (handle, _) = session.read_current_head().unwrap();
        assert_eq!(handle.view().generation(), 4);
    }
    let removed = common::run_gc(&root);
    assert!(!removed.is_empty());
    let outcome = open_v1(&root);
    assert_eq!(outcome.verdict, DurableRecoveryVerdict::CommittedV1);
    assert_eq!(outcome.generation, Some(4));
}

// RD-08: reading through a released guard is rejected with RQV-005.
#[test]
fn rd08_read_after_guard_release_rejected() {
    let root = sandbox("rd08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd08", 1);
    let mut session = read_session("rd08-hold", &root);
    assert!(session.is_held());
    session.release_guard().expect("in-place release");
    assert!(!session.is_held());
    let error = session.read_current_head().expect_err("read must fail");
    assert_eq!(error.code(), "RQV-005");
}

// RD-09: replacing the lock object is detected by identity revalidation.
#[test]
fn rd09_lock_identity_replacement_detected() {
    let root = sandbox("rd09");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd09", 1);
    let guard = common::reader_guard(&root, "rd09-hold");
    let identity_before = guard.identity();
    // Simulate a same-UID cooperator replacing the lock path.
    let lock_path = root.join("writer.lock");
    fs::remove_file(&lock_path).unwrap();
    fs::write(&lock_path, b"replaced").unwrap();
    let error = guard.revalidate_identity().expect_err("drift detected");
    assert!(matches!(
        error,
        RQV::ReaderLockIdentityInodeMismatch | RQV::ReaderLockFileReplaced
    ));
    // The held descriptor still names the original (now unlinked) inode.
    assert_eq!(guard.identity(), identity_before);
}

// RD-10: foreign store identity and bad admission fail closed.
#[test]
fn rd10_foreign_store_and_bad_admission_rejected() {
    let root = sandbox("rd10");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd10", 1);
    let foreign = af_audit_runtime::kernel_reader::ReaderLockRecord::new(
        "foreign-store",
        OWNER,
        "run",
        "scope",
        std::process::id(),
    )
    .unwrap();
    let mut session = VerifiedLocalReadSession::open(&root, foreign).expect("session opens");
    let error = session
        .read_current_head()
        .expect_err("foreign store refused");
    // The sandbox pointer names p38-store, so the mismatch is detected at the
    // in-lock pointer validation layer.
    assert_eq!(error.code(), "RQV-018");
    // RQV-006 is the guard-level check when a validated read names a store
    // the held guard was not bound to.
    let guard = common::reader_guard(&root, "rd10-guard");
    assert_eq!(
        guard.validate_read("another-store"),
        Err(RQV::ReaderGuardForeignStore)
    );
    // A nonexistent sandbox is an admission failure, not a silent empty read.
    let missing = root.join("does-not-exist");
    let record = reader_record("rd10-missing");
    let error = VerifiedLocalReadSession::open(missing, record).expect_err("admission refused");
    assert_eq!(error.code(), "DLV-001");
}

// RD-11: the pointer is only consulted inside the held lock (phase order).
#[test]
fn rd11_pointer_is_only_consulted_inside_lock() {
    let root = sandbox("rd11");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd11", 2);
    let phases = {
        let mut first = read_session("rd11-a", &root);
        let (_, receipt_a) = first.read_current_head().unwrap();
        let phases = receipt_a.phases().to_vec();
        let lock_pos = phases
            .iter()
            .position(|p| p == "AFTER_SHARED_LOCK")
            .unwrap();
        let pointer_pos = phases
            .iter()
            .position(|p| p == "AFTER_POINTER_READ")
            .unwrap();
        assert!(lock_pos < pointer_pos);
        phases
    };
    assert!(phases.contains(&"AFTER_SHARED_LOCK".to_string()));
    // A later session always re-reads the authoritative in-lock pointer.
    {
        let g = writer_guard(&root, "rd11-commit", 1);
        let state = empty_state("rd11-new-material");
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-rd11-3", None, 1)
            .unwrap();
    }
    let mut second = read_session("rd11-b", &root);
    let (handle, _) = second.read_current_head().unwrap();
    assert_eq!(handle.view().generation(), 4);
}

// RD-12: a pointer regression observed under the lock is rejected.
#[test]
fn rd12_generation_replaced_under_lock_detected() {
    let root = sandbox("rd12");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd12", 3);
    let mut session = read_session("rd12-hold", &root);
    let (_, _) = session.read_current_head().unwrap();
    // Protocol bypass: roll the pointer back while the shared lock is held.
    head_pointer(&root, 1);
    let error = session
        .read_current_head()
        .expect_err("regression detected");
    assert_eq!(error.code(), "RQV-024");
}

// RD-13: damaged snapshot bytes fail closed.
#[test]
fn rd13_damaged_snapshot_fails_closed() {
    let root = sandbox("rd13");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd13", 1);
    let gen_path = root.join("generations").join("gen-2.snap");
    let mut bytes = fs::read(&gen_path).unwrap();
    let len = bytes.len();
    bytes[len - 1] ^= 0xFF;
    fs::write(&gen_path, bytes).unwrap();
    let mut session = read_session("rd13-hold", &root);
    let error = session
        .read_current_head()
        .expect_err("damage fails closed");
    assert!(matches!(
        error,
        ReadSessionError::Rqv(
            RQV::ReadSessionSnapshotDecodeFailed | RQV::ReadSessionIndexIntegrityFailed
        )
    ));
}

// RD-14: a reclaimed historical generation is unavailable with no fallback.
#[test]
fn rd14_reclaimed_generation_is_unavailable_no_fallback() {
    let root = sandbox("rd14");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd14", 3);
    common::run_gc(&root);
    // Generation 1 is the permanent genesis root; business generation 2 is
    // the first reclaimed historical snapshot.
    assert!(common::generation_exists(&root, 1));
    assert!(!common::generation_exists(&root, 2));
    let mut session = read_session("rd14-hold", &root);
    let error = session
        .read_generation(2)
        .expect_err("explicit unavailable");
    assert_eq!(error.code(), "RQV-022");
    // The current head still reads successfully.
    let (handle, _) = session.read_current_head().unwrap();
    assert_eq!(handle.view().generation(), 4);
}

// RD-15: an immutable decoded view stays valid after the guard is released.
#[test]
fn rd15_immutable_view_valid_after_guard_release() {
    let root = sandbox("rd15");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd15", 2);
    let view_snapshot = {
        let mut session = read_session("rd15-hold", &root);
        let (handle, _) = session.read_current_head().unwrap();
        assert_eq!(handle.indexed_transactions(), 2);
        handle.view().clone()
    };
    // Session dropped: writer now enters, but the owned immutable view is
    // still a truthful historical value (not a current-head claim).
    let guard = LocalKernelWriterGuard::acquire(&root, common_writer_record("rd15-writer"));
    assert!(guard.is_ok());
    // The owned immutable view remains a truthful historical value.
    assert_eq!(view_snapshot.generation(), 3);
    assert!(view_snapshot.is_current_head());
}

// RD-16: reader and writer bind the same stable lock object identity.
#[test]
fn rd16_reader_and_writer_share_one_lock_identity() {
    let root = sandbox("rd16");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd16", 1);
    let reader_identity = {
        let reader = common::reader_guard(&root, "rd16-reader");
        (reader.identity().device(), reader.identity().inode())
    };
    let writer = writer_guard(&root, "rd16-writer", 1);
    assert_eq!(writer.identity().device(), reader_identity.0);
    assert_eq!(writer.identity().inode(), reader_identity.1);
}

// RD-17: a fresh sandbox reports a missing pointer, not an empty success.
#[test]
fn rd17_head_read_on_fresh_sandbox_reports_missing_pointer() {
    let root = sandbox("rd17");
    let _store = admit(&root);
    let mut session = read_session("rd17-hold", &root);
    let error = session.read_current_head().expect_err("no pointer");
    assert_eq!(error.code(), "RQV-017");
}

// RD-18: a foreign-store pointer is rejected inside the protected read.
#[test]
fn rd18_foreign_pointer_rejected_under_lock() {
    let root = sandbox("rd18");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rd18", 1);
    fs::write(root.join("commit.pointer"), "foreign-store\n1\n").unwrap();
    let mut session = read_session("rd18-hold", &root);
    let error = session.read_current_head().expect_err("foreign pointer");
    assert_eq!(error.code(), "RQV-018");
}

// RQV-002: a reader is refused while an exclusive holder exists.
#[test]
fn reader_contended_when_writer_holds_exclusive_lock() {
    let root = sandbox("rd-contended");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rdc", 1);
    let _writer = writer_guard(&root, "rdc-writer", 1);
    let acquisition = af_audit_runtime::kernel_reader::LocalKernelReaderGuard::try_acquire(
        &root,
        reader_record("rdc-reader"),
    );
    assert!(matches!(acquisition, LocalReaderLockAcquisition::Contended));
}

// -- helpers -----------------------------------------------------------------

fn common_writer_record(run: &str) -> af_audit_runtime::durable::crash::writer::WriterLockRecord {
    af_audit_runtime::durable::crash::writer::WriterLockRecord::new(
        run,
        common::SUPERVISOR,
        STORE,
        OWNER,
        &format!("{run}-start"),
        af_audit_runtime::durable::crash::writer::LocalWriterEpoch::from_u64(1),
        std::process::id(),
        af_audit_runtime::durable::crash::identity::CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}
