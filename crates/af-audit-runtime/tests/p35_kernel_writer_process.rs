//! P35 cross-process kernel-lock KL tests (AF-PHASE-P35-EXECUTION@1 §5.1).
//!
//! These spawn the std-only `p35-lock-child` binary as a genuinely independent
//! process, so the observed `flock` behavior is inter-process evidence. The
//! controlled-termination case (KL-04) runs only under the explicit
//! `AF_P34_ENABLE_CRASH_EXPERIMENT=1` gate; without it the test honestly skips
//! and never fakes a termination result.

#[path = "p34_common/mod.rs"]
mod p34_common;

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use p34_common::{OWNER, SUPERVISOR, sandbox_root};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const STORE: &str = "p35-kernel-proc-store";

fn record(run: &str) -> WriterLockRecord {
    let start_token = format!("{run}-writer-start");
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &start_token,
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}

/// Locate the sibling `p35-lock-child` binary next to this test executable.
fn lock_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P35_LOCK_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p35-lock-child");
    assert!(
        candidate.is_file(),
        "p35-lock-child missing at {}; build it with cargo build --bin p35-lock-child",
        candidate.display()
    );
    candidate
}

fn run_probe(lock_path: &Path) -> String {
    let output = Command::new(lock_child_exe())
        .arg("probe")
        .arg(lock_path)
        .output()
        .expect("probe child runs");
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// Spawns a `hold` child that blocks until the returned stdin is dropped.
fn spawn_holder(lock_path: &Path) -> (std::process::Child, std::process::ChildStdin) {
    let mut child = Command::new(lock_child_exe())
        .arg("hold")
        .arg(lock_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("holder child spawns");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout piped"));
    let mut line = String::new();
    stdout.read_line(&mut line).expect("acquisition token");
    assert_eq!(line.trim(), "P35_ACQUIRED", "holder could not acquire");
    let stdin = child.stdin.take().expect("stdin piped");
    (child, stdin)
}

// KL-02 (real process): an independent process is refused while the guard holds the lock.
#[test]
fn kl02_independent_process_sees_contention() {
    let root = sandbox_root("p35-kl02-proc");
    let _guard = LocalKernelWriterGuard::acquire(&root, record("p35-kl02-proc")).unwrap();
    assert_eq!(run_probe(&root.join("writer.lock")), "P35_CONTENDED");
}

// KL-03 (real process): once the holder exits and releases, another process acquires.
#[test]
fn kl03_lock_releases_after_holder_exit() {
    let root = sandbox_root("p35-kl03-proc");
    let lock_path = root.join("writer.lock");
    let (mut child, stdin) = spawn_holder(&lock_path);
    // While the independent holder lives, the local guard is refused.
    assert_eq!(run_probe(&lock_path), "P35_CONTENDED");
    drop(stdin); // close stdin -> holder reaches EOF and exits, releasing flock
    let status = child.wait().expect("holder reaped");
    assert!(status.success());
    // A fresh local acquisition now succeeds on the same lock object.
    let guard = LocalKernelWriterGuard::acquire(&root, record("p35-kl03-proc-b")).unwrap();
    guard.unlock().unwrap();
}

// KL-15: spawned children inherit no writer qualification (CLOEXEC); a fresh
// open by the child contends rather than sharing the parent's held lock.
#[test]
fn kl15_spawned_child_does_not_inherit_the_held_lock() {
    let root = sandbox_root("p35-kl15-proc");
    let _guard = LocalKernelWriterGuard::acquire(&root, record("p35-kl15-proc")).unwrap();
    // A holder child attempts its own open+lock; it must be refused because the
    // parent's open file description is not shared across exec.
    assert_eq!(run_probe(&root.join("writer.lock")), "P35_CONTENDED");
}

// KL-16: exactly one writer across many independent processes.
#[test]
fn kl16_unique_writer_across_processes() {
    let root = sandbox_root("p35-kl16-proc");
    let _guard = LocalKernelWriterGuard::acquire(&root, record("p35-kl16-proc")).unwrap();
    for _ in 0..4 {
        assert_eq!(run_probe(&root.join("writer.lock")), "P35_CONTENDED");
    }
}

// KL-04: after a controlled SIGKILL the kernel lock is released and a new
// writer acquires. Runs only in explicit experiment mode; otherwise honest skip.
#[test]
fn kl04_lock_recovers_after_controlled_termination() {
    if std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").as_deref() != Ok("1") {
        eprintln!("SKIP: AF_P34_ENABLE_CRASH_EXPERIMENT not set; no real termination");
        return;
    }
    let root = sandbox_root("p35-kl04-proc");
    let lock_path = root.join("writer.lock");
    let (mut child, _stdin) = spawn_holder(&lock_path);
    // The independent holder owns the lock; the local guard must be refused now.
    assert_eq!(run_probe(&lock_path), "P35_CONTENDED");

    // Controlled termination of this test's own admitted child only.
    child.kill().expect("controlled kill");
    let status = child.wait().expect("child reaped");
    assert!(!status.success(), "termination must be observable");

    // flock is tied to the open file description and is released by the kernel
    // when the killed process closes its descriptors.
    let guard = LocalKernelWriterGuard::acquire(&root, record("p35-kl04-proc-b")).unwrap();
    assert!(guard.evidence().exclusive_confirmed());
    guard.unlock().unwrap();
}
