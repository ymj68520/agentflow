//! P35 real cross-process lock competition evidence (24 independent rounds).
//!
//! Every round spawns genuinely independent processes against the same lock
//! object: a `p35-lock-child hold` holder and one or more `probe` processes.
//! The observed kernel verdict (`P35_CONTENDED` / `P35_ACQUIRED`) is written
//! as a per-case JSON record under
//! `target/p35-local-writer/process-competition/`, which the standalone
//! 176-case Python oracle consumes as its process-competition Actual
//! evidence. Nothing here is simulated in-process: each verdict comes from a
//! separate process performing its own `open()` + `flock(LOCK_EX|LOCK_NB)`.

#[path = "p34_common/mod.rs"]
mod p34_common;

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use p34_common::{OWNER, SUPERVISOR};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SANDBOX_BASE: &str = "target/p35-local-writer/process-competition";
const STORE: &str = "p35-pc-store";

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

fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("pc sandbox created");
    fs::canonicalize(&root).expect("canonical sandbox")
}

fn record(run: &str) -> WriterLockRecord {
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &format!("{run}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}

fn probe(lock_path: &Path) -> String {
    let output = Command::new(lock_child_exe())
        .arg("probe")
        .arg(lock_path)
        .output()
        .expect("probe child runs");
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn spawn_holder(lock_path: &Path) -> (std::process::Child, std::process::ChildStdin) {
    let mut child = Command::new(lock_child_exe())
        .arg("hold")
        .arg(lock_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("holder spawns");
    let pid = child.id();
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout piped"));
    let mut line = String::new();
    stdout.read_line(&mut line).expect("acquisition token");
    assert_eq!(
        line.trim(),
        "P35_ACQUIRED",
        "holder {pid} could not acquire"
    );
    let stdin = child.stdin.take().expect("stdin piped");
    (child, stdin)
}

fn write_record(
    case_id: &str,
    run_id: &str,
    holder_pid: Option<u32>,
    expected: &str,
    actual: &str,
    root: &Path,
) {
    let evidence_dir = Path::new(SANDBOX_BASE).join("evidence");
    fs::create_dir_all(&evidence_dir).unwrap();
    let passed = expected == actual;
    let doc = serde_json::json!({
        "case_id": case_id,
        "run_id": run_id,
        "holder_pid": holder_pid,
        "probe_process": "p35-lock-child independent process",
        "expected_verdict": expected,
        "actual_verdict": actual,
        "passed": passed,
        "lock_identity": fs::metadata(root.join("writer.lock"))
            .map(|m| std::os::unix::fs::MetadataExt::ino(&m))
            .ok(),
        "evidence_level": "RUNTIME_PROCESS",
    });
    fs::write(
        evidence_dir.join(format!("{case_id}.json")),
        serde_json::to_vec_pretty(&doc).unwrap(),
    )
    .unwrap();
    assert!(passed, "{case_id}: expected {expected}, got {actual}");
}

// PC-01..PC-12: while a holder lives, twelve independent probe processes are
// all refused — one effective writer across real process boundaries.
#[test]
fn pc01_pc12_contention_against_live_holder() {
    let root = sandbox("pc-contention");
    let lock_path = root.join("writer.lock");
    let (mut holder, stdin) = spawn_holder(&lock_path);
    let holder_pid = Some(holder.id());
    for index in 1..=12 {
        let case_id = format!("pc{index:02}");
        let actual = probe(&lock_path);
        write_record(
            &case_id,
            &format!("pc-contention-{index}"),
            holder_pid,
            "P35_CONTENDED",
            &actual,
            &root,
        );
    }
    drop(stdin);
    let status = holder.wait().unwrap();
    assert!(status.success());
}

// PC-13..PC-18: after the holder exits and the kernel releases the flock, six
// independent probe processes each acquire successfully.
#[test]
fn pc13_pc18_acquire_after_holder_exit() {
    let root = sandbox("pc-release");
    let lock_path = root.join("writer.lock");
    let (mut holder, stdin) = spawn_holder(&lock_path);
    assert_eq!(probe(&lock_path), "P35_CONTENDED");
    drop(stdin);
    assert!(holder.wait().unwrap().success());
    for index in 13..=18 {
        let case_id = format!("pc{index:02}");
        let actual = probe(&lock_path);
        write_record(
            &case_id,
            &format!("pc-release-{index}"),
            None,
            "P35_ACQUIRED",
            &actual,
            &root,
        );
    }
}

// PC-19..PC-24: ownership transfers between sequential holder processes; each
// new holder excludes fresh probe processes while it lives.
#[test]
fn pc19_pc24_sequential_holder_transfers() {
    let root = sandbox("pc-transfer");
    let lock_path = root.join("writer.lock");
    for index in 19..=24 {
        let case_id = format!("pc{index:02}");
        let (mut holder, stdin) = spawn_holder(&lock_path);
        let holder_pid = Some(holder.id());
        let actual = probe(&lock_path);
        write_record(
            &case_id,
            &format!("pc-transfer-{index}"),
            holder_pid,
            "P35_CONTENDED",
            &actual,
            &root,
        );
        drop(stdin);
        assert!(holder.wait().unwrap().success());
        // Between holders the lock is immediately re-acquirable.
        assert_eq!(probe(&lock_path), "P35_ACQUIRED");
    }
    // An in-process guard on the same object still respects kernel exclusivity.
    let guard = LocalKernelWriterGuard::acquire(&root, record("pc-transfer-guard")).unwrap();
    assert!(guard.evidence().exclusive_confirmed());
    guard.unlock().unwrap();
}
