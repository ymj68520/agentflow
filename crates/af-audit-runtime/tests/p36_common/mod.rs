//! Shared helpers for P36 durable transaction identity tests.
//!
//! Every test gets a fresh sandbox under the gitignored `target/` tree. Real
//! file I/O is confined to that sandbox; no test deletes or rewrites paths
//! outside it. The kernel guard and V1 store are constructed through the
//! same public surface a restarted writer would use.

#![allow(dead_code)]

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, BootstrapVersion, DurableRecoveryVerdict, DurableTransactionError,
    DurableTransactionRecoveryOutcome, LocalDurableTransactionStore, VerifiedLocalBootstrapSession,
    VerifiedLocalStoreAuthority, classify_v1_static, resolve_local_store_authority,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BASE: &str = "target/p36-durable-tx";
pub const STORE: &str = "p36-store";
pub const OWNER: &str = "p36-owner";
pub const SUPERVISOR: &str = "p36-supervisor";

static READER_SEQ: AtomicU64 = AtomicU64::new(0);

/// Fresh canonicalized sandbox for one test run.
pub fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("p36 sandbox created");
    fs::canonicalize(&root).expect("canonical p36 sandbox")
}

/// Empty protected state; distinct labels yield distinct stream material and
/// therefore distinct canonical material digests.
pub fn empty_state(label: &str) -> ProtectedAppendState {
    let key =
        AuditStreamKey::new("boundary-p36", label, "retain-standard").expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// Kernel writer guard over one sandbox, carrying the supplied fence.
pub fn guard(root: &Path, run_id: &str, fence: u64) -> LocalKernelWriterGuard {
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
    LocalKernelWriterGuard::acquire(root, record).expect("kernel guard acquired")
}

/// Fresh legacy V1 store handle at owner fence 1 (P43: no genesis authority, so
/// its public commit entry fails closed with GAV-001; retained for negatives).
pub fn admit(root: &Path) -> LocalDurableTransactionStore {
    LocalDurableTransactionStore::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string(), 1)
        .expect("v1 store admitted")
}

/// Deterministic, pid-free genesis request shared by every p36 fixture so a
/// restarted process or reopened handle derives the identical request id.
pub fn genesis_request() -> GenesisRequest {
    GenesisRequest {
        store_namespace: "p36-namespace-fixture".to_string(),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: "p36-fixture".to_string(),
        initial_epoch: 1,
        canonical_material: "p36-fixture|empty-genesis-state".to_string(),
    }
}

/// Publishes a real genesis into `root` through the P41 admission gate.
pub fn initialize_genesis(root: &Path) {
    let record = WriterLockRecord::new(
        "p36-genesis-fixture",
        SUPERVISOR,
        STORE,
        OWNER,
        "p36-genesis-fixture-start",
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

/// A genesis-verified V1 store: real genesis publication followed by the
/// protected bootstrap, ready for authorized business commits.
pub fn genesis_store(root: &Path) -> LocalDurableTransactionStore {
    initialize_genesis(root);
    open_v1(root)
        .store
        .expect("protected bootstrap returns the genesis store handle")
}

/// Validated reader record for one bootstrap scope (P40 migration helper).
pub fn reader_record(scope: &str) -> ReaderLockRecord {
    let seq = READER_SEQ.fetch_add(1, Ordering::Relaxed);
    ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("p36-run-{}-{seq}", std::process::id()),
        scope,
        std::process::id(),
    )
    .expect("valid reader record")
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
        reader_record("p36-open-v1"),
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

/// Generation currently named by the authoritative pointer.
pub fn pointer_generation(root: &Path) -> Option<u64> {
    let text = fs::read_to_string(root.join("commit.pointer")).ok()?;
    text.lines().nth(1).and_then(|value| value.parse().ok())
}

/// The supervised child binary, resolved next to the test executable.
pub fn tx_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P36_TX_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p36-tx-child");
    assert!(
        candidate.is_file(),
        "p36-tx-child missing at {}",
        candidate.display()
    );
    candidate
}

/// Stable machine code of a transaction error for assertions.
pub fn error_code(error: &DurableTransactionError) -> &'static str {
    error.code()
}
