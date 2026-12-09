//! P44 isolated historical fixture testkit
//! (AF-PHASE-P44-EXECUTION@1 §6, approach A).
//!
//! Before P44 the two historical fixture constructors lived as `pub`
//! inherent methods on the release library types
//! (`LocalFileTransactionStorePrototype::publish_historical_v0_fixture` and
//! `LocalDurableTransactionStore::publish_historical_v1_fixture`), labelled
//! `TEST_ONLY` by documentation alone. A detached external crate proved they
//! were in fact reachable and executable by any release dependent (see
//! `tools/p44-fixture-reachability/before/` and the P44 fixture reachability
//! addendum): naming is not access control (INV-P44-01).
//!
//! This crate is the isolated replacement:
//!
//! * `publish = false` and path-only — it cannot be resolved from a registry
//!   by an ordinary release dependent;
//! * `af-audit-runtime` never depends on or re-exports it, so no feature
//!   flag or `--all-features` combination can reopen the fixture writers on
//!   the release library;
//! * the only file-writing recipe for historical frames lives here, while
//!   the release library exposes just the pure, non-mutating frame encoders
//!   in [`af_audit_runtime::durable::legacy_format`].
//!
//! The fixtures reproduce fully decodable legacy V0/V1 generation-1 heads
//! with no kernel guard, no disk-head CAS, no genesis and no protected-commit
//! publication. They are historical byte construction for read/recovery
//! tests, never a write qualification: no `VerifiedGenesisHandoff` or
//! `VerifiedLocalStoreAuthority` can ever be minted from the resulting
//! stores.
//!
//! Every write stays inside a caller-owned sandbox re-checked with the same
//! containment rules the retired library functions used (no traversal, no
//! symlink escape, no foreign root).

use std::fs;
use std::path::{Component, Path, PathBuf};

use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{
    LocalWriterEpoch, WRITER_LOCK_NAME, WriterLockRecord,
};
use af_audit_runtime::durable::{
    DurableCommitOutcome, DurableTransactionError, DurableTransactionReceipt, LocalCommitAckStage,
    LocalCommitReceipt, encode_historical_v0_frame, encode_historical_v1_frame,
};
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::protected_transaction::ProtectedAppendState;

// Frozen historical layout names. These are fixed by the P33/P36 on-disk
// formats and never change; duplicating them here keeps the release library's
// path constants private while the testkit owns the file-writing recipe.
const OWNER_MARKER: &str = "p33.owner";
const GEN_DIR: &str = "generations";
const TMP_DIR: &str = "tmp";
const POINTER_NAME: &str = "commit.pointer";
const GENESIS_GENERATION: u64 = 1;

/// Refuses to plant fixture bytes over an already-provisioned store
/// (MU-09/MU-10): a test fixture can never overwrite an existing commit
/// pointer or generation-1 frame, so even inside the test boundary it cannot
/// rewrite a committed genesis store or replace its head.
fn ensure_unprovisioned(root: &Path) -> Result<(), DLV> {
    if root.join(POINTER_NAME).exists() || root.join(GEN_DIR).join("gen-1.snap").exists() {
        return Err(DLV::WouldOverwriteUnknownFile);
    }
    Ok(())
}

/// Mirrors the release library's strong sandbox containment: no parent
/// traversal, no symlink component, no path outside the canonical root.
fn ensure_within(root: &Path, candidate: &Path) -> Result<(), DLV> {
    for component in candidate.components() {
        if matches!(component, Component::ParentDir) {
            return Err(DLV::SandboxPathTraversal);
        }
    }
    if let Ok(metadata) = fs::symlink_metadata(candidate)
        && metadata.file_type().is_symlink()
    {
        return Err(DLV::SandboxSymlinkEscape);
    }
    if !candidate.starts_with(root) {
        return Err(DLV::PathEscapesSandbox);
    }
    Ok(())
}

fn prepare_layout(
    root: &Path,
    store_identity: &str,
    owner_identity: &str,
    role: &str,
) -> Result<(), DLV> {
    let marker = root.join(OWNER_MARKER);
    if !marker.exists() {
        fs::write(&marker, owner_identity.as_bytes()).map_err(|_| DLV::SandboxRootNotApproved)?;
    }
    let gen_dir = root.join(GEN_DIR);
    let tmp_dir = root.join(TMP_DIR);
    fs::create_dir_all(&gen_dir).map_err(|_| DLV::SandboxRootNotApproved)?;
    fs::create_dir_all(&tmp_dir).map_err(|_| DLV::SandboxRootNotApproved)?;
    // The stable lock object must exist for the protected bootstrap to
    // observe the historical head; it carries no write qualification. The
    // record fields mirror the retired library constructors byte-for-byte.
    let lock_path = root.join(WRITER_LOCK_NAME);
    ensure_within(root, &lock_path)?;
    if !lock_path.exists() {
        let record = WriterLockRecord::new(
            role,
            &format!("{role}-supervisor"),
            store_identity,
            owner_identity,
            &format!("{role}-start"),
            LocalWriterEpoch::initial(),
            std::process::id(),
            CrashChildRole::Writer.as_str(),
        )
        .map_err(|_| DLV::SandboxRootNotApproved)?;
        fs::write(&lock_path, record.encode()).map_err(|_| DLV::SandboxRootNotApproved)?;
    }
    Ok(())
}

/// Writes one fully decodable legacy V0 generation-1 head and its pointer
/// directly inside `root`, without any guard, CAS, genesis or authority.
///
/// Test-only: the resulting store is read-only legacy data; every protected
/// commit attempt fails closed and no store authority can be minted.
///
/// # Errors
/// DLV sandbox containment or modeled I/O failures.
///
/// `owner_identity` stays an owned `String` to mirror the retired release-
/// library method signature one-to-one, keeping the P43→P44 call-site
/// migration mechanical.
#[allow(clippy::needless_pass_by_value)]
pub fn publish_historical_v0_fixture(
    root: impl Into<PathBuf>,
    store_identity: String,
    owner_identity: String,
    state: &ProtectedAppendState,
    transaction_identity: &str,
) -> Result<LocalCommitReceipt, DLV> {
    let root = fs::canonicalize(root.into()).map_err(|_| DLV::SandboxRootNotApproved)?;
    ensure_unprovisioned(&root)?;
    prepare_layout(&root, &store_identity, &owner_identity, "p43-v0-fixture")?;
    let frame = encode_historical_v0_frame(
        store_identity.clone(),
        owner_identity.clone(),
        transaction_identity,
        state,
    )?;
    let gen_path = root.join(GEN_DIR).join("gen-1.snap");
    ensure_within(&root, &gen_path)?;
    fs::write(&gen_path, frame.bytes).map_err(|_| DLV::CommitGenerationRenameFailed)?;
    let pointer = root.join(POINTER_NAME);
    ensure_within(&root, &pointer)?;
    fs::write(&pointer, format!("{store_identity}\n1\n"))
        .map_err(|_| DLV::CommitPointerWriteFailed)?;
    Ok(LocalCommitReceipt {
        store_identity,
        generation: GENESIS_GENERATION,
        state_revision: 1,
        transaction_identity: transaction_identity.to_string(),
        payload_digest_hex: frame.payload_digest_hex,
        ack_stage: LocalCommitAckStage::LocalCommitAckReturned,
    })
}

/// Writes one fully decodable legacy V1 generation-1 head (empty transaction
/// index) and its pointer directly inside `root`, without any guard, CAS,
/// genesis or authority.
///
/// Test-only: valid bytes never qualify as a genesis proof or a protected
/// write entry (INV-P44-04/05).
///
/// # Errors
/// DLV I/O failures mapped into the durable transaction error, or codec
/// failures from the pure frame encoder.
pub fn publish_historical_v1_fixture(
    root: impl Into<PathBuf>,
    store_identity: String,
    owner_identity: &str,
    state: &ProtectedAppendState,
    transaction_identity: &str,
) -> Result<DurableTransactionReceipt, DurableTransactionError> {
    let root = std::fs::canonicalize(root.into()).map_err(|_| DLV::SandboxRootNotApproved)?;
    ensure_unprovisioned(&root)?;
    prepare_layout(&root, &store_identity, owner_identity, "p43-v1-fixture")?;
    let frame = encode_historical_v1_frame(
        store_identity.clone(),
        owner_identity.to_string(),
        transaction_identity,
        state,
    )?;
    let gen_path = root.join(GEN_DIR).join("gen-1.snap");
    ensure_within(&root, &gen_path)?;
    std::fs::write(&gen_path, frame.bytes).map_err(|_| DLV::CommitGenerationRenameFailed)?;
    let pointer = root.join(POINTER_NAME);
    ensure_within(&root, &pointer)?;
    std::fs::write(&pointer, format!("{store_identity}\n1\n"))
        .map_err(|_| DLV::CommitPointerWriteFailed)?;
    let receipt_identity = frame_hash(
        "p36.commit-receipt",
        format!("{store_identity}:1:{transaction_identity}").as_bytes(),
    )
    .as_hex()
    .to_string();
    Ok(DurableTransactionReceipt {
        store_identity,
        transaction_identity: transaction_identity.to_string(),
        material_digest_hex: frame.payload_digest_hex,
        receipt_identity,
        generation: GENESIS_GENERATION,
        state_revision: 1,
        outcome: DurableCommitOutcome::Original,
        ack_stage: LocalCommitAckStage::LocalCommitAckReturned
            .as_str()
            .to_string(),
    })
}
