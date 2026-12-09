//! Shared helpers for P41 store genesis admission tests.
//!
//! Every test performs real, sandbox-confined file I/O under
//! `target/p41-store-genesis/<run-id>/`. A genuinely fresh sandbox is an empty
//! owned directory; partial/legacy/foreign states are constructed explicitly so
//! a test never relies on an observation it did not create.

#![allow(dead_code)]

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisAdmission, GenesisRequest, LocalGenesisReceipt};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BASE: &str = "target/p41-store-genesis";
pub const STORE: &str = "p41-store";
pub const OWNER: &str = "p41-owner";
pub const SUPERVISOR: &str = "p41-supervisor";
pub const LOCK_NAME: &str = "writer.lock";
pub const OWNER_MARKER: &str = "p33.owner";
pub const POINTER: &str = "commit.pointer";
pub const GEN_DIR: &str = "generations";
pub const TMP_DIR: &str = "tmp";

static SEQ: AtomicU64 = AtomicU64::new(0);

/// A genuinely fresh, empty, canonicalized sandbox root with no durable
/// material at all (no owner marker, no lock, no pointer).
pub fn fresh_sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(BASE).join(format!("{run_id}-{}", SEQ.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("fresh sandbox root");
    fs::canonicalize(root).expect("canonical fresh sandbox")
}

/// A sandbox pre-shaped like the P33+ empty stores: owner marker plus empty
/// generations/tmp directories, but no lock, candidate or pointer.
pub fn admitted_sandbox(run_id: &str) -> PathBuf {
    let root = fresh_sandbox(run_id);
    fs::create_dir_all(root.join(GEN_DIR)).expect("gen dir");
    fs::create_dir_all(root.join(TMP_DIR)).expect("tmp dir");
    fs::write(root.join(OWNER_MARKER), OWNER).expect("owner marker");
    root
}

/// A deterministic genesis request bound to the shared store/owner labels.
/// The namespace is a slash-free label: path containment is enforced
/// separately by canonicalization and `ensure_within`, while the identity
/// validator forbids path separators inside an identity field.
pub fn request(run_id: &str) -> GenesisRequest {
    GenesisRequest {
        store_namespace: format!("p41-namespace-{run_id}"),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: run_id.to_string(),
        initial_epoch: 1,
        canonical_material: format!("{run_id}|empty-genesis-state"),
    }
}

/// A request with alternate material, used for same-identity conflict tests.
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

/// Admits a fresh genesis (no fault) against an empty sandbox.
pub fn admit(run_id: &str, root: &Path) -> GenesisAdmission {
    af_audit_runtime::durable::genesis::admit_fresh_genesis(
        root,
        &request(run_id),
        writer_record(run_id),
    )
    .expect("fresh genesis admission")
}

/// Runs the full admission + publication happy path and returns the receipt.
pub fn initialize(run_id: &str, root: &Path) -> LocalGenesisReceipt {
    let admission = admit(run_id, root);
    admission
        .publish(None)
        .expect("genesis publication succeeds")
}

/// Writes an orphan stable lock object (no pointer, no generation).
pub fn plant_orphan_lock(root: &Path) {
    fs::write(
        root.join(LOCK_NAME),
        "child_role=writer\nstore_identity=p41-store\n",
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

/// Locates the sibling `p41-genesis-child` binary next to the test executable.
pub fn genesis_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P41_GENESIS_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p41-genesis-child");
    assert!(
        candidate.is_file(),
        "p41-genesis-child missing at {}; build it with cargo build --bin p41-genesis-child",
        candidate.display()
    );
    candidate
}
