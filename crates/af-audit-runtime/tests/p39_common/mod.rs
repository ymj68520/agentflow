//! Shared helpers for P39 bootstrap consistency tests.
//!
//! Every test gets a fresh sandbox under the gitignored `target/` tree. Real
//! cross-process `flock` behavior, real permission bits, generation unlinks and
//! controlled child termination stay confined to that sandbox. Bootstrap,
//! writer and maintenance handles are constructed through the public surface
//! a restarted process would use.

#![allow(dead_code)]

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, LocalDurableTransactionStore, LocalHistoryMaintenance,
    VerifiedLocalBootstrapSession, VerifiedLocalStoreAuthority, resolve_local_store_authority,
};
use af_audit_runtime::kernel_reader::{LocalKernelReaderGuard, ReaderLockRecord};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const BASE: &str = "target/p39-bootstrap";
pub const STORE: &str = "p39-store";
pub const OWNER: &str = "p39-owner";
pub const SUPERVISOR: &str = "p39-supervisor";

/// Fresh canonicalized sandbox for one test run, pre-initialized to the same
/// on-disk shape a real `admit` produces for an empty store (owner marker plus
/// the generations/tmp directories) so empty-store bootstrap cases exercise
/// the production admission path rather than a missing-marker corner.
pub fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("generations")).expect("gen dir created");
    fs::create_dir_all(root.join("tmp")).expect("tmp dir created");
    fs::write(root.join("p33.owner"), format!("{OWNER}\n")).expect("owner marker written");
    fs::canonicalize(&root).expect("canonical p39 sandbox")
}

/// Empty protected state; distinct labels yield distinct material digests.
pub fn empty_state(label: &str) -> ProtectedAppendState {
    let key =
        AuditStreamKey::new("boundary-p39", label, "retain-standard").expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// Kernel writer guard over one sandbox, carrying the supplied fence.
pub fn writer_guard(root: &Path, run_id: &str, fence: u64) -> LocalKernelWriterGuard {
    let start = format!("{run_id}-start");
    let record = WriterLockRecord::new(
        run_id,
        SUPERVISOR,
        STORE,
        OWNER,
        &start,
        LocalWriterEpoch::from_u64(fence),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer lock record");
    LocalKernelWriterGuard::acquire(root, record).expect("kernel writer guard acquired")
}

/// Validated reader record for one bootstrap scope.
pub fn reader_record(scope: &str) -> ReaderLockRecord {
    ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("p39-run-{}", std::process::id()),
        scope,
        std::process::id(),
    )
    .expect("valid reader lock record")
}

/// P38 shared reader guard (used for mixed reader/bootstrap coexistence tests).
pub fn reader_guard(root: &Path, scope: &str) -> LocalKernelReaderGuard {
    LocalKernelReaderGuard::acquire(root, reader_record(scope)).expect("reader guard acquired")
}

/// A protected bootstrap session in the default read-only existing-object mode.
pub fn bootstrap_session(
    root: &Path,
    scope: &str,
    mode: BootstrapLockMode,
) -> VerifiedLocalBootstrapSession {
    VerifiedLocalBootstrapSession::open(root, reader_record(scope), mode)
        .expect("bootstrap session opens")
}

/// Fresh legacy V1 store handle (P43: no genesis authority; commit entry is
/// retired to GAV-001; retained for negative/legacy fixtures).
pub fn admit(root: &Path) -> LocalDurableTransactionStore {
    LocalDurableTransactionStore::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string(), 1)
        .expect("v1 store admitted")
}

/// Deterministic, pid-free genesis request shared by every p39 fixture.
pub fn genesis_request() -> GenesisRequest {
    GenesisRequest {
        store_namespace: "p39-namespace-fixture".to_string(),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: "p39-fixture".to_string(),
        initial_epoch: 1,
        canonical_material: "p39-fixture|empty-genesis-state".to_string(),
    }
}

/// Publishes a real genesis into `root` through the P41 admission gate.
pub fn initialize_genesis(root: &Path) {
    let record = WriterLockRecord::new(
        "p39-genesis-fixture",
        SUPERVISOR,
        STORE,
        OWNER,
        "p39-genesis-fixture-start",
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid genesis writer record");
    let admission =
        admit_fresh_genesis(root, &genesis_request(), record).expect("fresh genesis admission");
    admission
        .publish(None)
        .expect("genesis publication succeeds");
}

/// Sealed store authority resolved from the fixture genesis.
pub fn authority(root: &Path) -> VerifiedLocalStoreAuthority {
    resolve_local_store_authority(root, &genesis_request()).expect("verified store authority")
}

/// A genesis-verified V1 store opened through the protected bootstrap.
pub fn genesis_store(root: &Path) -> LocalDurableTransactionStore {
    initialize_genesis(root);
    open_handle(root)
}

/// Reopens an existing committed V1 sandbox through the P40 protected
/// bootstrap and returns its write-capable handle. The shared reader guard is
/// acquired before the pointer/generation/snapshot are read; commits still
/// independently require a kernel writer guard and the disk-head CAS.
pub fn open_handle(root: &Path) -> LocalDurableTransactionStore {
    let mut session = bootstrap_session(
        root,
        "p39-open-handle",
        BootstrapLockMode::CooperativeExisting,
    );
    let observation = session
        .bootstrap_v1()
        .expect("protected V1 bootstrap recovers the committed head");
    observation
        .into_store_handle()
        .expect("committed V1 head yields a store handle")
}

/// Commits `count` distinct transactions, each a new generation. Returns the
/// resulting head generation and the ordered transaction identities.
pub fn commit_distinct(
    store: &mut LocalDurableTransactionStore,
    root: &Path,
    run_id: &str,
    count: u64,
) -> (u64, Vec<String>) {
    let mut identities = Vec::new();
    for index in 1..=count {
        let expected = store.generation() + 1;
        let tx = format!("tx-{run_id}-{index}");
        let state = empty_state(&format!("{run_id}-material-{index}"));
        let guard = writer_guard(root, &format!("{run_id}-g{index}"), 1);
        let receipt = store
            .commit_with_local_store_authority(&authority(root), &guard, &state, &tx, None, 1)
            .expect("distinct commit succeeds");
        assert_eq!(receipt.generation, expected);
        identities.push(tx);
    }
    (store.generation(), identities)
}

/// Runs maintenance to completion under a fresh writer guard.
pub fn run_gc(root: &Path) -> Vec<String> {
    let guard = writer_guard(root, "p39-gc", 1);
    let mut engine =
        LocalHistoryMaintenance::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string())
            .expect("maintenance admitted");
    let plan = engine
        .plan(&guard, &std::collections::BTreeSet::new())
        .expect("gc plan formed");
    let report = engine
        .execute(&guard, &plan, &std::collections::BTreeSet::new())
        .expect("gc executes");
    report.removed().to_vec()
}

/// Generation currently named by the authoritative pointer.
pub fn pointer_generation(root: &Path) -> Option<u64> {
    let text = fs::read_to_string(root.join("commit.pointer")).ok()?;
    text.lines().nth(1).and_then(|value| value.parse().ok())
}

/// Whether a generation file still exists on disk.
pub fn generation_exists(root: &Path, generation: u64) -> bool {
    root.join("generations")
        .join(format!("gen-{generation}.snap"))
        .is_file()
}

/// Locates the sibling `p39-bootstrap-child` binary next to the test executable.
pub fn bootstrap_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P39_BOOTSTRAP_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p39-bootstrap-child");
    assert!(
        candidate.is_file(),
        "p39-bootstrap-child missing at {}; build it with cargo build --bin p39-bootstrap-child",
        candidate.display()
    );
    candidate
}

/// Runs one child subcommand and returns (exit code, stdout lines).
pub fn child_run(args: &[&str]) -> (i32, Vec<String>) {
    let output = Command::new(bootstrap_child_exe())
        .args(args)
        .output()
        .expect("p39 bootstrap child runs");
    let lines = String::from_utf8(output.stdout)
        .expect("utf8 child output")
        .lines()
        .map(str::to_string)
        .collect();
    (output.status.code().unwrap_or(-1), lines)
}

/// Whether any output line contains the needle.
pub fn any_line(lines: &[String], needle: &str) -> bool {
    lines.iter().any(|line| line.contains(needle))
}

/// Locates the sibling P38 reader child for mixed-suite exclusion probes.
pub fn p38_reader_child_exe() -> PathBuf {
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p38-reader-child");
    assert!(
        candidate.is_file(),
        "p38-reader-child missing at {}",
        candidate.display()
    );
    candidate
}

/// Runs one P38 child subcommand (exclusive/shared probes), evidencing that
/// P38 and P39 participants coordinate on the same lock domain.
pub fn p38_child_run(args: &[&str]) -> (i32, Vec<String>) {
    let output = Command::new(p38_reader_child_exe())
        .args(args)
        .output()
        .expect("p38 reader child runs");
    let lines = String::from_utf8(output.stdout)
        .expect("utf8 child output")
        .lines()
        .map(str::to_string)
        .collect();
    (output.status.code().unwrap_or(-1), lines)
}

/// Whether controlled-termination experiments are explicitly enabled.
pub fn crash_enabled() -> bool {
    std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").is_ok_and(|value| value == "1")
}

/// Closes a parked child's stdin and reaps its exit status.
pub fn reap(mut child: std::process::Child) {
    drop(child.stdin.take());
    let status = child.wait().expect("child exits");
    assert!(status.success());
}

/// Spawns an interactive `hold` child and waits for the acquisition line.
pub fn spawn_bootstrap_holder(root: &Path, scope: &str, mode: &str) -> std::process::Child {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let mut child = Command::new(bootstrap_child_exe())
        .arg("hold")
        .arg(root)
        .arg(STORE)
        .arg(OWNER)
        .arg(scope)
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("holder child spawns");
    let stdout = child.stdout.take().expect("stdout piped");
    let mut lines = BufReader::new(stdout).lines();
    let acquired = loop {
        let line = lines
            .next()
            .expect("child produces output")
            .expect("valid output line");
        if line.contains("P39_BOOTSTRAP_ACQUIRED") || line.contains("P39_ERROR") {
            break line;
        }
    };
    assert!(
        acquired.contains("P39_BOOTSTRAP_ACQUIRED"),
        "expected acquisition, got {acquired}"
    );
    child
}

/// Spawns an interactive exclusive writer holder and waits for its line.
pub fn spawn_writer_holder(root: &Path) -> std::process::Child {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let mut child = Command::new(bootstrap_child_exe())
        .arg("writer-hold")
        .arg(root)
        .arg(STORE)
        .arg(OWNER)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("writer holder child spawns");
    let stdout = child.stdout.take().expect("stdout piped");
    let mut lines = BufReader::new(stdout).lines();
    let acquired = loop {
        let line = lines
            .next()
            .expect("child produces output")
            .expect("valid output line");
        if line.contains("P39_WRITER_ACQUIRED") || line.contains("P39_ERROR") {
            break line;
        }
    };
    assert!(
        acquired.contains("P39_WRITER_ACQUIRED"),
        "expected writer acquisition, got {acquired}"
    );
    child
}

/// Sends one stdin line to a parked child.
pub fn tell(child: &mut std::process::Child, line: &str) {
    use std::io::Write as _;
    let stdin = child.stdin.as_mut().expect("stdin piped");
    writeln!(stdin, "{line}").expect("command sent");
    stdin.flush().expect("stdin flushed");
}

/// Plants one fully decodable historical V0 (`AFP33LS0`) generation through
/// the P43 TEST_ONLY fixture constructor. No commit entry, lock or CAS is
/// involved: the resulting head is read-only legacy data that can never gain
/// write qualification (GAV-002 on any commit attempt).
pub fn plant_v0_head(root: &Path, run_id: &str) -> u64 {
    let state = empty_state(&format!("{run_id}-v0-material"));
    let receipt = af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        &state,
        &format!("tx-{run_id}-v0"),
    )
    .expect("historical v0 fixture planted");
    receipt.generation
}

/// Interactive holder with both pipes retained for command/response cycles.
pub fn spawn_session(
    root: &Path,
    scope: &str,
    mode: &str,
) -> (
    std::process::Child,
    std::process::ChildStdin,
    std::io::BufReader<std::process::ChildStdout>,
) {
    use std::io::BufReader;
    use std::process::{Command, Stdio};
    let mut child = Command::new(bootstrap_child_exe())
        .arg("hold")
        .arg(root)
        .arg(STORE)
        .arg(OWNER)
        .arg(scope)
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("session child spawns");
    let stdin = child.stdin.take().expect("stdin piped");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout piped"));
    let mut acquired = String::new();
    loop {
        acquired.clear();
        let read = stdout.read_line(&mut acquired).expect("child output");
        assert!(read > 0, "child closed before acquisition");
        if acquired.contains("P39_BOOTSTRAP_ACQUIRED") || acquired.contains("P39_ERROR") {
            assert!(acquired.contains("P39_BOOTSTRAP_ACQUIRED"), "{acquired}");
            break;
        }
    }
    (child, stdin, stdout)
}

/// Sends one command and reads until a non-PHASE answer line arrives.
pub fn command_line(
    stdin: &mut std::process::ChildStdin,
    stdout: &mut std::io::BufReader<std::process::ChildStdout>,
    command: &str,
) -> String {
    use std::io::{BufRead, Write};
    writeln!(stdin, "{command}").unwrap();
    stdin.flush().unwrap();
    loop {
        let mut line = String::new();
        stdout.read_line(&mut line).expect("child responds");
        let line = line.trim().to_string();
        if !line.starts_with("P39_PHASE") {
            return line;
        }
    }
}

/// Spawns the interactive stale-handle child and waits for P39_STALE_READY.
pub fn spawn_stale_session(
    root: &Path,
    scope: &str,
) -> (
    std::process::Child,
    std::process::ChildStdin,
    std::io::BufReader<std::process::ChildStdout>,
) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let mut child = Command::new(bootstrap_child_exe())
        .arg("stale-hold")
        .arg(root)
        .arg(STORE)
        .arg(OWNER)
        .arg(scope)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("stale child spawns");
    let stdin = child.stdin.take().expect("stdin piped");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout piped"));
    let mut line = String::new();
    loop {
        line.clear();
        let read = stdout.read_line(&mut line).expect("child output");
        assert!(read > 0);
        if line.contains("P39_STALE_READY") || line.contains("P39_ERROR") {
            assert!(line.contains("P39_STALE_READY"), "{line}");
            break;
        }
    }
    (child, stdin, stdout)
}
