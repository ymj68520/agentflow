//! P39 cross-process bootstrap/writer/GC races BR-01..BR-16
//! (AF-PHASE-P39-EXECUTION@1 §7).
//!
//! Every synchronization point is a stdin/stdout line barrier between this
//! supervisor and an independent `p39-bootstrap-child` (or P38 reader child)
//! process. There are no sleeps or polling loops. Controlled SIGKILL cases
//! run only under the explicit AF_P34_ENABLE_CRASH_EXPERIMENT gate.

mod p39_common;

use p39_common::*;
use std::fs;

fn root_str(root: &std::path::Path) -> &str {
    root.to_str().unwrap()
}

/// BR-01: a writer holding the exclusive lock excludes a concurrent bootstrap.
#[test]
fn br01_bootstrap_vs_writer_current_head() {
    let root = sandbox("br01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br01", 1);

    let writer = spawn_writer_holder(&root);
    let (rc, lines) = child_run(&[
        "bootstrap",
        root_str(&root),
        STORE,
        OWNER,
        "br01-reader",
        "ro",
    ]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "code=BOV-014"), "lines: {lines:?}");
    reap(writer);
}

/// BR-02: a bootstrap reader excludes a concurrent GC cycle.
#[test]
fn br02_bootstrap_vs_gc_old_generation() {
    let root = sandbox("br02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br02", 3);

    let holder = spawn_bootstrap_holder(&root, "br02-reader", "ro");
    let (rc, lines) = child_run(&["gc", root_str(&root), STORE, OWNER]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "code=KLV-001"), "lines: {lines:?}");
    reap(holder);
    // No generation was removed while the bootstrap lock was held.
    for generation in 1..=3 {
        assert!(generation_exists(&root, generation));
    }
}

/// BR-03: a held shared bootstrap lock refuses an exclusive writer probe.
#[test]
fn br03_writer_refused_while_bootstrap_held() {
    let root = sandbox("br03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br03", 1);

    let holder = spawn_bootstrap_holder(&root, "br03-reader", "rw");
    let (rc, lines) = p38_child_run(&["exclusive-probe", root_str(&root), STORE, OWNER]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "code=KLV-001"));
    reap(holder);
}

/// BR-04: after the bootstrap completes and exits, a writer can advance.
#[test]
fn br04_writer_advances_after_bootstrap() {
    let root = sandbox("br04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br04", 1);

    let (rc, lines) = child_run(&[
        "bootstrap",
        root_str(&root),
        STORE,
        OWNER,
        "br04-reader",
        "ro",
    ]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "verdict=DURABLE_COMMITTED_V1"));

    let mut reopened = open_handle(&root);
    commit_distinct(&mut reopened, &root, "br04-next", 1);
    assert_eq!(pointer_generation(&root), Some(3));
}

/// BR-05: an in-lock bootstrap spans pointer read and generation open.
#[test]
fn br05_paused_bootstrap_keeps_writer_out() {
    let root = sandbox("br05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br05", 1);

    let (child, mut stdin, mut stdout) = spawn_session(&root, "br05-reader", "ro");
    let answer = command_line(&mut stdin, &mut stdout, "BOOTSTRAP");
    assert!(answer.contains("P39_OBSERVED gen=2"), "{answer}");
    // An exclusive attempt while the session stays open is refused.
    let (rc, lines) = p38_child_run(&["exclusive-probe", root_str(&root), STORE, OWNER]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "code=KLV-001"));
    let _ = writeln_quit(&mut stdin);
    reap(child);
}

/// BR-06: the legacy lock-free entry still observes under an active writer;
/// P40: the legacy lock-free entry no longer succeeds under an active writer;
/// the historical counterexample is now a fail-closed EBV-001 rejection.
#[test]
fn br06_legacy_unprotected_counterexample() {
    let root = sandbox("br06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br06", 1);

    let writer = spawn_writer_holder(&root);
    let (rc, lines) = child_run(&["legacy-open", root_str(&root), STORE]);
    assert_eq!(rc, 1);
    assert!(any_line(&lines, "P39_ERROR"));
    assert!(any_line(&lines, "EBV-001"));
    reap(writer);

    // The protected entry under the same condition fails closed.
    let writer_two = spawn_writer_holder(&root);
    let (rc, lines) = child_run(&[
        "bootstrap",
        root_str(&root),
        STORE,
        OWNER,
        "br06-protected",
        "ro",
    ]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "code=BOV-014"));
    reap(writer_two);
}

/// BR-07: two independent bootstrap readers hold the shared lock together.
#[test]
fn br07_two_bootstrap_readers_coexist() {
    let root = sandbox("br07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br07", 1);

    let holder_a = spawn_bootstrap_holder(&root, "br07-a", "ro");
    let holder_b = spawn_bootstrap_holder(&root, "br07-b", "ro");
    let (rc, _) = child_run(&["access", root_str(&root), OWNER]);
    assert_eq!(rc, 0);
    reap(holder_a);
    reap(holder_b);
}

/// BR-08: a P39 bootstrap reader and a P38 read session coexist.
#[test]
fn br08_bootstrap_and_p38_session_coexist() {
    let root = sandbox("br08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br08", 1);

    let p39_holder = spawn_bootstrap_holder(&root, "br08-p39", "ro");
    let (rc, lines) = p38_child_run(&["shared-probe", root_str(&root), STORE, OWNER, "br08-p38"]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "KERNEL_READER_LOCK_ACQUIRED"));
    reap(p39_holder);
}

/// BR-09: bootstrap and maintenance are mutually exclusive.
#[test]
fn br09_bootstrap_excludes_maintenance() {
    let root = sandbox("br09");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br09", 2);

    let holder = spawn_bootstrap_holder(&root, "br09-reader", "rw");
    let (rc, lines) = child_run(&["gc", root_str(&root), STORE, OWNER]);
    assert_ne!(rc, 0);
    assert!(any_line(&lines, "P39_GC stage=PLAN code=KLV-001"));
    reap(holder);
}

/// BR-10: a recovered handle becomes stale after an independent advance.
#[test]
fn br10_handle_stale_after_remote_advance() {
    let root = sandbox("br10");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br10", 1);

    // `spawn_stale_session` already asserts the P39_STALE_READY barrier line.
    let (child, mut stdin, mut stdout) = spawn_stale_session(&root, "br10-stale");

    // An independent writer advances the head while the child parks without
    // holding its shared lock (the owned observation is self-contained).
    let mut reopened = open_handle(&root);
    commit_distinct(&mut reopened, &root, "br10-advance", 1);
    assert_eq!(pointer_generation(&root), Some(3));

    let answer = command_line(&mut stdin, &mut stdout, "COMMIT tx-br10-stale");
    // P43: the stale head is rejected at the sealed authority layer
    // (GHV-015) before the legacy disk-head CAS (DTI-017) is reached.
    assert!(answer.contains("code=GHV-015"), "{answer}");
    let _ = writeln_quit(&mut stdin);
    reap(child);
}

/// BR-11: the stale handle's commit never overwrites the new head.
#[test]
fn br11_stale_commit_leaves_new_head_intact() {
    let root = sandbox("br11");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br11", 1);

    // P39_STALE_READY is asserted inside `spawn_stale_session`.
    let (child, mut stdin, mut stdout) = spawn_stale_session(&root, "br11-stale");
    let mut reopened = open_handle(&root);
    commit_distinct(&mut reopened, &root, "br11-advance", 1);
    let answer = command_line(&mut stdin, &mut stdout, "COMMIT tx-br11-stale");
    assert!(answer.contains("code=GHV-015"), "{answer}");
    let _ = writeln_quit(&mut stdin);
    reap(child);
    assert_eq!(pointer_generation(&root), Some(3));
    assert!(generation_exists(&root, 2));
}

/// BR-12: same transaction + same material replay stays idempotent after
/// bootstrap, creating no new generation.
#[test]
fn br12_same_tx_same_material_idempotent() {
    let root = sandbox("br12");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "br12", 1);
    let tx = identities[0].clone();
    let head_before = pointer_generation(&root);

    let (rc, lines) = child_run(&[
        "bootstrap",
        root_str(&root),
        STORE,
        OWNER,
        "br12-reader",
        "rw",
    ]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "verdict=DURABLE_COMMITTED_V1"));

    let mut reopened = open_handle(&root);
    let guard = writer_guard(&root, "br12-replay", 1);
    let receipt = reopened
        .commit_with_local_store_authority(
            &authority(&root),
            &guard,
            &empty_state("br12-material-1"),
            &tx,
            None,
            1,
        )
        .expect("replay accepted");
    assert_eq!(
        receipt.outcome.as_str(),
        "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
    );
    assert_eq!(pointer_generation(&root), head_before);
}

/// BR-13: same transaction with different material remains a conflict.
#[test]
fn br13_same_tx_different_material_conflict() {
    let root = sandbox("br13");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "br13", 1);
    let tx = identities[0].clone();

    let mut reopened = open_handle(&root);
    let guard = writer_guard(&root, "br13-conflict", 1);
    let error = reopened
        .commit_with_local_store_authority(
            &authority(&root),
            &guard,
            &empty_state("br13-different-material"),
            &tx,
            None,
            1,
        )
        .expect_err("conflict rejected");
    assert_eq!(error.code(), "DTI-010");
}

/// BR-14: replacing the lock object mid-bootstrap invalidates the observation.
#[test]
fn br14_lock_identity_change_during_bootstrap() {
    let root = sandbox("br14");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br14", 1);

    let (child, mut stdin, mut stdout) = spawn_session(&root, "br14-reader", "rw");
    // Replace the stable lock object while the child parks holding its lock.
    let lock = root.join("writer.lock");
    fs::remove_file(&lock).unwrap();
    fs::write(&lock, b"replaced").unwrap();
    let answer = command_line(&mut stdin, &mut stdout, "BOOTSTRAP");
    assert!(
        answer.contains("code=BOV-010") || answer.contains("code=BOV-012"),
        "{answer}"
    );
    let _ = writeln_quit(&mut stdin);
    reap(child);
}

/// BR-15: corrupting the snapshot while parked fails the in-lock decode.
#[test]
fn br15_snapshot_corruption_during_bootstrap() {
    let root = sandbox("br15");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br15", 1);

    let (child, mut stdin, mut stdout) = spawn_session(&root, "br15-reader", "rw");
    // Damage the business head (gen 2); gen 1 is the permanent genesis proof.
    let snap = root.join("generations").join("gen-2.snap");
    let mut bytes = fs::read(&snap).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();
    let answer = command_line(&mut stdin, &mut stdout, "BOOTSTRAP");
    assert!(
        answer.contains("code=BOV-022") || answer.contains("code=BOV-021"),
        "{answer}"
    );
    let _ = writeln_quit(&mut stdin);
    reap(child);
}

/// BR-16: a controlled child termination releases the lock and a fresh
/// process recovers. SIGKILL runs only under the explicit experiment gate.
#[test]
fn br16_recovery_after_controlled_child_termination() {
    let root = sandbox("br16");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "br16", 1);

    let holder = spawn_bootstrap_holder(&root, "br16-reader", "ro");
    if !crash_enabled() {
        eprintln!("br16 skipped SIGKILL: AF_P34_ENABLE_CRASH_EXPERIMENT not set");
        reap(holder);
        return;
    }
    let mut child = holder;
    child.kill().expect("owned child terminates");
    let status = child.wait().expect("reaped");
    assert!(!status.success());
    // A fresh independent process now acquires the lock and observes.
    let (rc, lines) = child_run(&[
        "bootstrap",
        root_str(&root),
        STORE,
        OWNER,
        "br16-fresh",
        "ro",
    ]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "verdict=DURABLE_COMMITTED_V1"));
}

// --- small line-driver helpers -----------------------------------------

fn writeln_quit(stdin: &mut std::process::ChildStdin) -> std::io::Result<()> {
    use std::io::Write;
    writeln!(stdin, "QUIT")?;
    stdin.flush()
}
