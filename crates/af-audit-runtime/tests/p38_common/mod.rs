//! Shared helpers for P38 reader/reclamation coordination tests.
//!
//! Every test gets a fresh sandbox under the gitignored `target/` tree. Real
//! cross-process `flock` behavior, real generation removal and controlled
//! child termination stay confined to that sandbox. Reader, writer and
//! maintenance handles are all constructed through the public surface a
//! restarted process would use.

#![allow(dead_code)]

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, BootstrapVersion, DurableRecoveryVerdict, DurableTransactionRecoveryOutcome,
    LocalDurableTransactionStore, LocalHistoryMaintenance, VerifiedLocalBootstrapSession,
    VerifiedLocalReadSession, VerifiedLocalStoreAuthority, classify_v1_static,
    resolve_local_store_authority,
};
use af_audit_runtime::kernel_reader::{LocalKernelReaderGuard, ReaderLockRecord};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const BASE: &str = "target/p38-history";
pub const STORE: &str = "p38-store";
pub const OWNER: &str = "p38-owner";
pub const SUPERVISOR: &str = "p38-supervisor";

/// Fresh canonicalized sandbox for one test run.
pub fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("p38 sandbox created");
    fs::canonicalize(&root).expect("canonical p38 sandbox")
}

/// Empty protected state; distinct labels yield distinct material digests.
pub fn empty_state(label: &str) -> ProtectedAppendState {
    let key =
        AuditStreamKey::new("boundary-p38", label, "retain-standard").expect("valid stream key");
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

/// Validated reader record for one scope.
pub fn reader_record(scope: &str) -> ReaderLockRecord {
    ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("p38-run-{}", std::process::id()),
        scope,
        std::process::id(),
    )
    .expect("valid reader lock record")
}

/// Shared reader guard over one sandbox.
pub fn reader_guard(root: &Path, scope: &str) -> LocalKernelReaderGuard {
    LocalKernelReaderGuard::acquire(root, reader_record(scope)).expect("reader guard acquired")
}

/// A protected read session owning one shared reader guard.
pub fn read_session(scope: &str, root: &Path) -> VerifiedLocalReadSession {
    VerifiedLocalReadSession::open(root, reader_record(scope)).expect("read session opens")
}

/// Fresh legacy V1 store handle (P43: no genesis authority; commit entry is
/// retired to GAV-001; retained for negative/legacy fixtures).
pub fn admit(root: &Path) -> LocalDurableTransactionStore {
    LocalDurableTransactionStore::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string(), 1)
        .expect("v1 store admitted")
}

/// Deterministic, pid-free genesis request shared by every p38 fixture.
pub fn genesis_request() -> GenesisRequest {
    GenesisRequest {
        store_namespace: "p38-namespace-fixture".to_string(),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: "p38-fixture".to_string(),
        initial_epoch: 1,
        canonical_material: "p38-fixture|empty-genesis-state".to_string(),
    }
}

/// Publishes a real genesis into `root` through the P41 admission gate.
pub fn initialize_genesis(root: &Path) {
    let record = WriterLockRecord::new(
        "p38-genesis-fixture",
        SUPERVISOR,
        STORE,
        OWNER,
        "p38-genesis-fixture-start",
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

/// A genesis-verified V1 store ready for authorized business commits.
pub fn genesis_store(root: &Path) -> LocalDurableTransactionStore {
    initialize_genesis(root);
    open_v1(root)
        .store
        .expect("protected bootstrap returns the genesis store handle")
}

/// Recovery of a committed V1 sandbox through the P40 protected bootstrap:
/// a shared reader guard is acquired before the pointer/generation/snapshot
/// are read. A pointer-less sandbox still returns the observational
/// empty/prepared outcome; it never yields a head or handle without a guard.
pub fn open_v1(root: &Path) -> DurableTransactionRecoveryOutcome {
    if !root.join("commit.pointer").exists() {
        let observation = classify_v1_static(root, STORE).expect("static empty classification");
        let verdict = if observation.verdict == "DURABLE_PREPARED_ONLY" {
            DurableRecoveryVerdict::PreparedOnly
        } else {
            DurableRecoveryVerdict::NotCommittedWithEvidence
        };
        return DurableTransactionRecoveryOutcome {
            verdict,
            generation: None,
            state_revision: None,
            store: None,
            state: None,
        };
    }
    let mut session = VerifiedLocalBootstrapSession::open(
        root,
        reader_record("p38-open-v1"),
        BootstrapLockMode::CooperativeExisting,
    )
    .expect("protected session opens");
    let observation = session
        .bootstrap_current()
        .expect("protected bootstrap recovers the committed head");
    let verdict = match observation.version() {
        BootstrapVersion::V1 => DurableRecoveryVerdict::CommittedV1,
        BootstrapVersion::V0 => DurableRecoveryVerdict::LegacyV0WithoutIndex,
    };
    let state = observation.state().cloned();
    let generation = observation.generation();
    let state_revision = observation.state_revision();
    let store = observation.into_store_handle();
    DurableTransactionRecoveryOutcome {
        verdict,
        generation,
        state_revision,
        store,
        state,
    }
}

/// Maintenance engine admitted against an existing sandbox.
pub fn maintenance(root: &Path) -> LocalHistoryMaintenance {
    LocalHistoryMaintenance::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string())
        .expect("maintenance admitted")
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
        let g = writer_guard(root, &format!("{run_id}-g{index}"), 1);
        let receipt = store
            .commit_with_local_store_authority(&authority(root), &g, &state, &tx, None, 1)
            .expect("distinct commit succeeds");
        assert_eq!(receipt.generation, expected);
        identities.push(tx);
    }
    (store.generation(), identities)
}

/// Runs maintenance to completion under a fresh writer guard, returning the
/// removed relative paths.
pub fn run_gc(root: &Path) -> Vec<String> {
    let guard = writer_guard(root, "p38-gc", 1);
    let mut engine = maintenance(root);
    let plan = engine
        .plan(&guard, &std::collections::BTreeSet::new())
        .expect("gc plan formed");
    let report = engine
        .execute(&guard, &plan, &std::collections::BTreeSet::new())
        .expect("gc executes");
    report.removed().to_vec()
}

/// Locates the sibling `p38-reader-child` binary next to the test executable.
pub fn reader_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P38_READER_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p38-reader-child");
    assert!(
        candidate.is_file(),
        "p38-reader-child missing at {}; build it with cargo build --bin p38-reader-child",
        candidate.display()
    );
    candidate
}

/// Runs one child subcommand and returns (exit code, stdout lines).
pub fn child_run(args: &[&str]) -> (i32, Vec<String>) {
    let output = Command::new(reader_child_exe())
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

/// Whether any output line contains the needle.
pub fn any_line(lines: &[String], needle: &str) -> bool {
    lines.iter().any(|line| line.contains(needle))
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

/// Spawns an interactive `shared-hold` child and waits for the acquisition
/// line. The returned child parks on stdin until it is dropped, released or
/// terminated; no sleeps are involved.
pub fn spawn_holder(root: &Path, scope: &str) -> std::process::Child {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let mut child = Command::new(reader_child_exe())
        .arg("shared-hold")
        .arg(root)
        .arg(STORE)
        .arg(OWNER)
        .arg(scope)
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
        if line.contains("P38_SHARED_ACQUIRED") || line.contains("P38_ERROR") {
            break line;
        }
    };
    assert!(
        acquired.contains("P38_SHARED_ACQUIRED"),
        "expected acquisition, got {acquired}"
    );
    child
}
