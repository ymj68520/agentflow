//! P35 CU-01..CU-08 sandbox ownership and cleanup contract
//! (AF-PHASE-P35-FINAL-CONTINUATION@1 §4).
//!
//! Cleanup stays ownership-verified and narrow: only run-owned artifacts inside
//! the admitted sandbox are removable; foreign owners, unknown files, active
//! writers/live children, symlink escapes and UNKNOWN recovery evidence all
//! fail closed. Every sandbox lives under `target/p35-gate-sandbox/`; no `/tmp`
//! is used and nothing outside the run root is ever deleted.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::cleanup::{classify_sandbox_artifacts, crash_safe_cleanup};
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::safe_cleanup;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SANDBOX_BASE: &str = "target/p35-gate-sandbox";
const STORE: &str = "p35-cu-store";
const OWNER: &str = "p35-cu-owner";
const SUPERVISOR: &str = "p35-cu-supervisor";
const CRASH_OWNER_MARKER: &str = "p34.owner";

fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("cleanup sandbox created");
    fs::canonicalize(&root).expect("canonical sandbox")
}

fn record_for(run: &str) -> WriterLockRecord {
    let start = format!("{run}-writer-start");
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &start,
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}

fn empty_state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p35-cu", run, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// P43: leaves a fully decodable historical V0 head through the TEST_ONLY
/// fixture constructor (the V0 commit entry is retired; cleanup tests only
/// need run-owned artifacts on disk).
fn guarded_commit(root: &Path, run: &str) {
    let state = empty_state(run);
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        &state,
        &format!("tx-{run}"),
    )
    .unwrap();
}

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
        "p35-lock-child missing at {}",
        candidate.display()
    );
    candidate
}

fn spawn_holder(lock_path: &Path) -> (std::process::Child, std::process::ChildStdin) {
    let mut child = Command::new(lock_child_exe())
        .arg("hold")
        .arg(lock_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("holder child spawns");
    let mut stdout = std::io::BufReader::new(child.stdout.take().expect("stdout piped"));
    let mut line = String::new();
    stdout.read_line(&mut line).expect("acquisition token");
    assert_eq!(line.trim(), "P35_ACQUIRED");
    let stdin = child.stdin.take().expect("stdin piped");
    (child, stdin)
}

fn crash_marker(root: &Path, owner: &str) {
    fs::create_dir_all(root.join("generations")).unwrap();
    fs::create_dir_all(root.join("tmp")).unwrap();
    fs::write(root.join(CRASH_OWNER_MARKER), owner.as_bytes()).unwrap();
}

// CU-01: normal cleanup removes only this run's owned artifacts; a second
// cleanup is an idempotent no-op.
#[test]
fn cu01_normal_run_cleanup_succeeds_and_is_idempotent() {
    let root = sandbox("cu01");
    guarded_commit(&root, "p35-cu01");
    let gen_file = root.join("generations/gen-1.snap");
    assert!(gen_file.is_file());

    safe_cleanup(&root, OWNER).unwrap();
    assert!(!gen_file.exists(), "owned generation removed");
    // Pointer and owner marker are outside the cleaned dirs and survive.
    assert!(root.join("commit.pointer").is_file());

    // Crash-shaped artifacts on a second run are cleaned via the P34 contract.
    let root2 = sandbox("cu01-crash");
    crash_marker(&root2, OWNER);
    fs::write(root2.join("generations/gen-1.snap"), b"snap").unwrap();
    fs::write(root2.join("tmp/gen-1.tmp"), b"tmp").unwrap();
    let report = crash_safe_cleanup(&root2, OWNER, &[1], false, false).unwrap();
    assert_eq!(report.removed.len(), 2);
    let again = crash_safe_cleanup(&root2, OWNER, &[1], false, false).unwrap();
    assert!(
        again.removed.is_empty(),
        "repeat cleanup has nothing to remove"
    );
}

// CU-02: a foreign owner marker blocks both cleanup entry points.
#[test]
fn cu02_foreign_owner_marker_rejected() {
    let root = sandbox("cu02");
    guarded_commit(&root, "p35-cu02");
    let gen_file = root.join("generations/gen-1.snap");

    let error = safe_cleanup(&root, "p35-foreign-owner").unwrap_err();
    assert_eq!(error, DLV::SandboxOwnerMismatch);
    assert!(
        gen_file.is_file(),
        "foreign cleanup must not delete anything"
    );

    let root2 = sandbox("cu02-crash");
    crash_marker(&root2, OWNER);
    fs::write(root2.join("generations/gen-1.snap"), b"snap").unwrap();
    let lcr = crash_safe_cleanup(&root2, "p35-foreign-owner", &[1], false, false).unwrap_err();
    assert_eq!(lcr, LCR::CleanupUnknownOwnerRejected);
    assert!(root2.join("generations/gen-1.snap").is_file());
}

// CU-03: files not registered to the run are preserved, never broad-deleted.
#[test]
fn cu03_unknown_files_are_preserved() {
    let root = sandbox("cu03");
    crash_marker(&root, OWNER);
    fs::write(root.join("generations/gen-1.snap"), b"owned").unwrap();
    fs::write(root.join("generations/gen-9.snap"), b"unknown").unwrap();
    fs::write(root.join("investigation-notes.txt"), b"do-not-touch").unwrap();

    // Only gen-1 is registered to this run; gen-9 is an unknown orphan.
    let report = crash_safe_cleanup(&root, OWNER, &[1], false, false).unwrap();
    assert!(report.removed.iter().any(|name| name.contains("gen-1")));
    assert_eq!(report.orphan_generations_preserved, vec![9]);
    assert!(root.join("generations/gen-9.snap").is_file());
    // Root-level unknown files are outside the cleanup scope entirely.
    assert!(root.join("investigation-notes.txt").is_file());
    let artifacts = classify_sandbox_artifacts(&root).unwrap();
    assert_eq!(artifacts.orphan_generations, vec![9]);
}

// CU-04: cleanup while a writer guard is still held is refused.
#[test]
fn cu04_cleanup_refused_while_writer_lock_held() {
    let root = sandbox("cu04");
    crash_marker(&root, OWNER);
    fs::write(root.join("generations/gen-1.snap"), b"snap").unwrap();
    let guard = LocalKernelWriterGuard::acquire(&root, record_for("p35-cu04")).unwrap();

    let error = crash_safe_cleanup(&root, OWNER, &[1], true, false).unwrap_err();
    assert_eq!(error, LCR::CleanupWhileWriterActiveRejected);
    assert!(root.join("generations/gen-1.snap").is_file());

    guard.unlock().unwrap();
    let report = crash_safe_cleanup(&root, OWNER, &[1], false, false).unwrap();
    assert!(report.removed.iter().any(|name| name.contains("gen-1")));
}

// CU-05: cleanup while a supervised child is still running is refused; after
// the child exits and is reaped, cleanup proceeds.
#[test]
fn cu05_cleanup_refused_while_child_running() {
    let root = sandbox("cu05");
    crash_marker(&root, OWNER);
    fs::write(root.join("generations/gen-1.snap"), b"snap").unwrap();
    let (mut child, stdin) = spawn_holder(&root.join("writer.lock"));
    assert!(
        child.try_wait().unwrap().is_none(),
        "holder child is genuinely alive"
    );

    let error = crash_safe_cleanup(&root, OWNER, &[1], true, false).unwrap_err();
    assert_eq!(error, LCR::CleanupWhileWriterActiveRejected);
    assert!(root.join("generations/gen-1.snap").is_file());

    drop(stdin); // EOF -> holder exits; reap before cleanup.
    let status = child.wait().unwrap();
    assert!(status.success());
    let report = crash_safe_cleanup(&root, OWNER, &[1], false, false).unwrap();
    assert!(report.removed.iter().any(|name| name.contains("gen-1")));
}

// CU-06: a symlink escaping the sandbox is rejected and its external target is
// never touched.
#[test]
fn cu06_symlink_escape_rejected_and_target_preserved() {
    let root = sandbox("cu06");
    guarded_commit(&root, "p35-cu06");
    let sentinel = Path::new(SANDBOX_BASE).join("cu06-external-sentinel");
    fs::write(&sentinel, b"outside").unwrap();
    let link = root.join("tmp/escape-link");
    std::os::unix::fs::symlink(&sentinel, &link).unwrap();

    let error = safe_cleanup(&root, OWNER).unwrap_err();
    assert_eq!(error, DLV::SandboxSymlinkEscape);
    assert!(sentinel.is_file(), "external target must survive");
    assert_eq!(fs::read_to_string(&sentinel).unwrap(), "outside");
    let _ = fs::remove_file(&sentinel);
}

// CU-07: when recovery is UNKNOWN, evidence is preserved rather than removed.
#[test]
fn cu07_unknown_recovery_preserves_evidence() {
    let root = sandbox("cu07");
    crash_marker(&root, OWNER);
    fs::write(root.join("generations/gen-1.snap"), b"snap").unwrap();
    fs::write(root.join("tmp/gen-1.tmp"), b"tmp").unwrap();

    let error = crash_safe_cleanup(&root, OWNER, &[1], false, true).unwrap_err();
    assert_eq!(error, LCR::CleanupUnknownEvidencePreserved);
    assert!(root.join("generations/gen-1.snap").is_file());
    assert!(
        root.join("tmp/gen-1.tmp").is_file(),
        "no artifact is removed on UNKNOWN recovery"
    );
    let artifacts = classify_sandbox_artifacts(&root).unwrap();
    assert_eq!(artifacts.orphan_temps.len(), 1);
}

// CU-08: cleanup is scoped per run; repeating it never touches another run.
#[test]
fn cu08_repeated_cleanup_never_affects_other_runs() {
    let root_a = sandbox("cu08-a");
    let root_b = sandbox("cu08-b");
    guarded_commit(&root_a, "p35-cu08-a");
    guarded_commit(&root_b, "p35-cu08-b");
    let b_generation = root_b.join("generations/gen-1.snap");
    assert!(b_generation.is_file());

    safe_cleanup(&root_a, OWNER).unwrap();
    safe_cleanup(&root_a, OWNER).unwrap(); // repeat: no-op, no error.
    assert!(
        b_generation.is_file(),
        "run B is untouched by run A cleanup"
    );
    assert!(!root_a.join("generations/gen-1.snap").exists());
}
