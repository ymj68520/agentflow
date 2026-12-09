//! Shared helpers for P42 genesis handoff continuity tests.
//!
//! Every test performs real, sandbox-confined file I/O under
//! `target/p42-genesis-handoff/<run-id>/` (AF-PHASE-P42-EXECUTION@1 §12). A
//! genesis-created store is built through the P41 admission gate; the legacy
//! bypass constructors reproduce the historical `admit` + guarded first commit
//! so the GAP counterexamples are executable rather than asserted from docs.

#![allow(dead_code)]

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{
    GenesisHandoffReceipt, GenesisRequest, LocalGenesisReceipt, VerifiedGenesisHandoff,
    commit_first_ordinary_transaction, verify_genesis_handoff,
};
use af_audit_runtime::durable::{
    LocalCommitReceipt, LocalDurableTransactionStore, LocalFileTransactionStorePrototype,
};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BASE: &str = "target/p42-genesis-handoff";
pub const STORE: &str = "p42-store";
pub const OWNER: &str = "p42-owner";
pub const SUPERVISOR: &str = "p42-supervisor";
pub const LOCK_NAME: &str = "writer.lock";
pub const OWNER_MARKER: &str = "p33.owner";
pub const POINTER: &str = "commit.pointer";
pub const GEN_DIR: &str = "generations";
pub const TMP_DIR: &str = "tmp";

static SEQ: AtomicU64 = AtomicU64::new(0);

/// A genuinely fresh, empty, canonicalized sandbox root.
pub fn fresh_sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(BASE).join(format!("{run_id}-{}", SEQ.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("fresh sandbox root");
    fs::canonicalize(&root).expect("canonical fresh sandbox")
}

/// A sandbox pre-shaped with an owner marker and empty generations/tmp dirs.
pub fn admitted_sandbox(run_id: &str) -> PathBuf {
    let root = fresh_sandbox(run_id);
    fs::create_dir_all(root.join(GEN_DIR)).expect("gen dir");
    fs::create_dir_all(root.join(TMP_DIR)).expect("tmp dir");
    fs::write(root.join(OWNER_MARKER), OWNER).expect("owner marker");
    root
}

/// A deterministic genesis request bound to the shared store/owner labels.
pub fn request(run_id: &str) -> GenesisRequest {
    GenesisRequest {
        store_namespace: format!("p42-namespace-{run_id}"),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: run_id.to_string(),
        initial_epoch: 1,
        canonical_material: format!("{run_id}|empty-genesis-state"),
    }
}

/// A request carrying different canonical material (conflict tests).
pub fn request_with_material(run_id: &str, material: &str) -> GenesisRequest {
    let mut req = request(run_id);
    req.canonical_material = material.to_string();
    req
}

/// A validated writer ownership record for this run.
pub fn writer_record(run_id: &str) -> WriterLockRecord {
    WriterLockRecord::new(
        run_id,
        SUPERVISOR,
        STORE,
        OWNER,
        &format!("{run_id}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer record")
}

/// Runs the full P41 genesis admission + publication happy path.
pub fn initialize(run_id: &str, root: &Path) -> LocalGenesisReceipt {
    let admission = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        root,
        &request(run_id),
        writer_record(run_id),
    )
    .expect("fresh genesis admission");
    admission
        .publish(None)
        .expect("genesis publication succeeds")
}

/// Verifies and returns the sealed genesis-to-live-store handoff.
pub fn handoff(run_id: &str, root: &Path) -> VerifiedGenesisHandoff {
    verify_genesis_handoff(root, &request(run_id)).expect("verified genesis handoff")
}

/// An empty protected business state with a P42 boundary label.
pub fn business_state(label: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p42-handoff", label, "retain-standard")
        .expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// Commits one ordinary protected transaction through the sealed handoff.
pub fn ordinary_commit(
    run_id: &str,
    handoff: &mut VerifiedGenesisHandoff,
    tx: &str,
    label: &str,
) -> GenesisHandoffReceipt {
    commit_first_ordinary_transaction(
        handoff,
        writer_record(run_id),
        &business_state(label),
        tx,
        None,
        1,
    )
    .expect("ordinary handoff commit succeeds")
}

/// Acquires a kernel writer guard over the shared stable lock object.
pub fn kernel_guard(run_id: &str, root: &Path) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, writer_record(run_id)).expect("kernel guard acquired")
}

/// P46: result-returning guard acquisition so contention tests can assert the
/// exact KLV diagnostic instead of panicking inside the harness helper.
pub fn kernel_guard_result(
    run_id: &str,
    root: &Path,
) -> Result<LocalKernelWriterGuard, af_audit_runtime::klv::KernelLocalWriterViolation> {
    LocalKernelWriterGuard::acquire(root, writer_record(run_id))
}

/// P43 closure proof for GAP-P42-01: the retired V1 guard-only commit entry
/// now fails closed with GAV-001 and publishes nothing.
pub fn assert_legacy_v1_commit_blocked(root: &Path, tx: &str) {
    let mut store = LocalDurableTransactionStore::admit(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .expect("legacy v1 admit");
    let guard = LocalKernelWriterGuard::acquire(root, legacy_record(root)).expect("legacy guard");
    let error = store
        .commit_idempotent_with_kernel_guard(&guard, &business_state("legacy-v1"), tx, None, 1)
        .expect_err("legacy V1 commit entry must be retired");
    assert_eq!(
        error.code(),
        af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV1CommitEntryRequiresAuthority
            .code()
    );
    assert!(pointer_generation(root).is_none(), "no pointer may appear");
}

/// P43 closure proof for GAP-P42-02: the retired V0 guarded commit entry fails
/// closed with GAV-002 and publishes nothing.
pub fn assert_legacy_v0_commit_blocked(root: &Path, tx: &str) {
    let mut store = LocalFileTransactionStorePrototype::admit(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .expect("v0 prototype admitted");
    let guard = LocalKernelWriterGuard::acquire(root, legacy_record(root)).expect("legacy guard");
    let error = store
        .commit_with_kernel_guard(&guard, &business_state("legacy-v0"), tx)
        .expect_err("legacy V0 commit entry must be retired");
    assert_eq!(
        error.code(),
        af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV0CommitEntryRequiresAuthority
            .code()
    );
    assert!(pointer_generation(root).is_none(), "no pointer may appear");
}

/// Plants a fully decodable historical legacy V1 head through the TEST_ONLY
/// fixture constructor (no commit entry, no genesis, no write qualification).
pub fn legacy_v1_first_commit(
    root: &Path,
    tx: &str,
) -> af_audit_runtime::durable::DurableTransactionReceipt {
    af_audit_runtime_testkit::publish_historical_v1_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER,
        &business_state("legacy-v1"),
        tx,
    )
    .expect("legacy V1 fixture planted")
}

/// Plants a fully decodable historical legacy V0 head through the TEST_ONLY
/// fixture constructor (no commit entry, no genesis, no write qualification).
pub fn legacy_v0_first_commit(root: &Path, tx: &str) -> LocalCommitReceipt {
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        &business_state("legacy-v0"),
        tx,
    )
    .expect("legacy V0 fixture planted")
}

fn legacy_record(root: &Path) -> WriterLockRecord {
    let run = format!(
        "p42-legacy-{}-{}",
        root.file_name().map_or("x", |n| n.to_str().unwrap_or("x")),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    WriterLockRecord::new(
        &run,
        SUPERVISOR,
        STORE,
        OWNER,
        &format!("{run}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid legacy writer record")
}

/// Generation currently named by the authoritative pointer.
pub fn pointer_generation(root: &Path) -> Option<u64> {
    let text = fs::read_to_string(root.join(POINTER)).ok()?;
    text.lines().nth(1).and_then(|value| value.parse().ok())
}

/// Whether a generation snapshot file exists.
pub fn generation_exists(root: &Path, generation: u64) -> bool {
    root.join(GEN_DIR)
        .join(format!("gen-{generation}.snap"))
        .exists()
}

/// Writes an orphan stable lock object (no pointer, no generation).
pub fn plant_orphan_lock(root: &Path) {
    fs::write(
        root.join(LOCK_NAME),
        "child_role=writer\nstore_identity=p42-store\n",
    )
    .expect("lock");
}

/// Writes a private prepared candidate in the tmp directory.
pub fn plant_prepared_candidate(root: &Path) {
    fs::create_dir_all(root.join(TMP_DIR)).expect("tmp dir");
    fs::write(root.join(TMP_DIR).join("gen-1.tmp"), b"candidate").expect("candidate");
}

/// Writes a generation file without a commit pointer (interrupted publication).
pub fn plant_orphan_generation(root: &Path) {
    fs::create_dir_all(root.join(GEN_DIR)).expect("gen dir");
    fs::write(root.join(GEN_DIR).join("gen-1.snap"), b"orphan-generation").expect("gen");
}

/// Writes a foreign owner marker.
pub fn plant_foreign_owner(root: &Path) {
    fs::write(root.join(OWNER_MARKER), "different-owner").expect("foreign marker");
}

/// Writes an unexplained root-level file.
pub fn plant_unknown_file(root: &Path, name: &str) {
    fs::write(root.join(name), b"unexplained").expect("unknown file");
}

/// Copies the live generation-1 proof out of a completed genesis store and
/// then removes the pointer, reproducing an interrupted post-gen state.
pub fn detach_pointer(root: &Path) {
    let _ = fs::remove_file(root.join(POINTER));
}

/// Locates the sibling `p42-handoff-child` binary next to the test executable.
pub fn handoff_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P42_HANDOFF_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p42-handoff-child");
    assert!(
        candidate.is_file(),
        "p42-handoff-child missing at {}; build it with cargo build --bin p42-handoff-child",
        candidate.display()
    );
    candidate
}
