//! P38 reader termination and file-descriptor lifetime tests
//! (AF-PHASE-P38-EXECUTION@1 §8, cases RL-01..RL-08).
//!
//! Controlled SIGKILL cases run only under the explicit
//! `AF_P34_ENABLE_CRASH_EXPERIMENT=1` gate inherited from P34; without it the
//! suite honestly skips the kill and never fakes a termination verdict.
//! Everything else is real inter-process `flock` evidence via the
//! `p38-reader-child` binary.

#[path = "p38_common/mod.rs"]
mod common;

use af_audit_runtime::rrv::ReaderReclamationViolation as RQV;
use common::{
    OWNER, STORE, child_run, commit_distinct, crash_enabled, genesis_store, read_session, reap,
    sandbox, spawn_holder,
};
use std::os::unix::process::ExitStatusExt;

// RL-01: dropping the guard releases the lock while an owned decoded view
// stays readable as an immutable value.
#[test]
fn rl01_guard_drop_releases_lock_and_handle_stays_immutable() {
    let root = sandbox("rl01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rl01", 2);
    let view = {
        let mut session = read_session("rl01-reader", &root);
        let (handle, _) = session.read_current_head().unwrap();
        handle.view().clone()
    };
    // Session dropped: the shared lock is released and a writer can enter.
    let (rc, lines) = child_run(&["exclusive-probe", root.to_str().unwrap(), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(common::any_line(&lines, "KERNEL_WRITER_LOCK_ACQUIRED"));
    assert_eq!(view.generation(), 3);
    assert_eq!(view.indexed_transactions(), 2);
}

// RL-02: an explicit release blocks every further protected read.
#[test]
fn rl02_explicit_release_blocks_further_read() {
    let root = sandbox("rl02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rl02", 1);
    let mut session = read_session("rl02-reader", &root);
    session.release_guard().unwrap();
    let error = session.read_current_head().expect_err("read blocked");
    assert_eq!(error.code(), "RQV-005");
}

// RL-03: a reader process exiting normally releases the shared lock.
#[test]
fn rl03_reader_normal_exit_releases_lock() {
    let root = sandbox("rl03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rl03", 1);
    let mut child = spawn_holder(&root, "rl03-reader");
    // While the child parks, an exclusive attempt is refused.
    let (rc, lines) = child_run(&["exclusive-probe", root.to_str().unwrap(), STORE, OWNER]);
    assert_eq!(rc, 1);
    assert!(common::any_line(&lines, "KERNEL_WRITER_LOCK_CONTENDED"));
    // Closing stdin ends the child normally; descriptor close frees the lock.
    drop(child.stdin.take());
    let status = child.wait().expect("child exits");
    assert!(status.success());
    let (rc, lines) = child_run(&["exclusive-probe", root.to_str().unwrap(), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(common::any_line(&lines, "KERNEL_WRITER_LOCK_ACQUIRED"));
}

// RL-04: controlled SIGKILL of an owned reader child releases the shared lock.
#[test]
fn rl04_controlled_sigkill_releases_shared_lock() {
    let root = sandbox("rl04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rl04", 1);
    let mut child = spawn_holder(&root, "rl04-reader");
    if !crash_enabled() {
        // Honest skip: without the explicit gate we still verify the hold
        // blocks writers, but send no signal.
        let (rc, _) = child_run(&["exclusive-probe", root.to_str().unwrap(), STORE, OWNER]);
        assert_eq!(rc, 1);
        eprintln!("rl04 skipped SIGKILL: AF_P34_ENABLE_CRASH_EXPERIMENT not set");
        reap(child);
        return;
    }
    child.kill().expect("owned child is killable");
    let status = child.wait().expect("child status reaped");
    assert!(status.signal().is_some_and(|signal| signal == 9));
    // The kernel closes every descriptor and releases the flock.
    let (rc, lines) = child_run(&["exclusive-probe", root.to_str().unwrap(), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(common::any_line(&lines, "KERNEL_WRITER_LOCK_ACQUIRED"));
}

// RL-05: a duplicated descriptor keeps the lock alive until every copy closes.
#[test]
fn rl05_duplicated_descriptor_keeps_lock_alive() {
    let root = sandbox("rl05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rl05", 1);
    // The child performs open -> LOCK_SH -> dup -> unlock(original) and reports
    // whether the duplicate still blocks an exclusive attempt.
    let (rc, lines) = child_run(&["dup-hold", root.to_str().unwrap()]);
    assert_eq!(rc, 0);
    assert!(common::any_line(
        &lines,
        "shared_lock_retained_after_original_close=true"
    ));
    assert!(common::any_line(
        &lines,
        "lock_released_after_all_descriptors_close=true"
    ));
}

// RL-06: releasing one guard cannot release another guard's shared lock.
#[test]
fn rl06_one_guard_unlock_cannot_release_another() {
    let root = sandbox("rl06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rl06", 1);
    let reader_a = common::reader_guard(&root, "rl06-a");
    let reader_b = common::reader_guard(&root, "rl06-b");
    assert_eq!(reader_a.identity(), reader_b.identity());
    reader_a.unlock().expect("guard A releases its descriptor");
    // Guard B still protects the store.
    let (rc, lines) = child_run(&["exclusive-probe", root.to_str().unwrap(), STORE, OWNER]);
    assert_eq!(rc, 1);
    assert!(common::any_line(&lines, "KERNEL_WRITER_LOCK_CONTENDED"));
    drop(reader_b);
}

// RL-07: maintenance is re-admitted after a controlled reader crash.
#[test]
fn rl07_maintenance_readmitted_after_reader_crash() {
    let root = sandbox("rl07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rl07", 3);
    let mut child = spawn_holder(&root, "rl07-reader");
    if !crash_enabled() {
        eprintln!("rl07 skipped SIGKILL: AF_P34_ENABLE_CRASH_EXPERIMENT not set");
        reap(child);
        return;
    }
    child.kill().expect("owned child is killable");
    child.wait().expect("child status reaped");
    let removed = common::run_gc(&root);
    assert!(!removed.is_empty());
    let outcome = common::open_v1(&root);
    assert_eq!(
        outcome.verdict,
        af_audit_runtime::durable::DurableRecoveryVerdict::CommittedV1
    );
}

// RL-08: an interrupted/failed read never counts as a completed protected read.
#[test]
fn rl08_interrupted_read_never_counted_as_complete() {
    let root = sandbox("rl08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rl08", 1);
    // Damage the business head (gen 2); gen 1 is the permanent genesis proof.
    let gen_path = root.join("generations").join("gen-2.snap");
    let mut bytes = std::fs::read(&gen_path).unwrap();
    let len = bytes.len();
    bytes[len - 1] ^= 0xFF;
    std::fs::write(&gen_path, bytes).unwrap();
    let mut session = read_session("rl08-reader", &root);
    let error = session.read_current_head().expect_err("damaged read fails");
    assert!(matches!(
        error,
        af_audit_runtime::durable::ReadSessionError::Rqv(
            RQV::ReadSessionSnapshotDecodeFailed | RQV::ReadSessionIndexIntegrityFailed
        )
    ));
    // No receipt was produced and the guard still protects the store.
    assert!(session.is_held());
    let (rc, _) = child_run(&["exclusive-probe", root.to_str().unwrap(), STORE, OWNER]);
    assert_eq!(rc, 1);
}
