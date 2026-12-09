//! P42 genesis lineage, retention-root protection and GC-safe replay
//! (AF-PHASE-P42-EXECUTION@1 §7, §8).
//!
//! P41 published the genesis identity into the generation-1 V1 snapshot's
//! `transaction_identity` slot and proved it with `replay_genesis`, but that
//! replay reads the *current pointer head*. Once ordinary protected
//! transactions advance the head to generation 2..N, the head's transaction
//! identity is an ordinary business identity and the P41 replay can no longer
//! match the genesis request; independently, P37 reclamation treats an old
//! generation as reclaimable whenever the head index inherits its (empty)
//! facts — so the unique generation-1 genesis proof could be deleted.
//!
//! P42 closes both sides without changing the frozen V1 byte encoding:
//!
//! * the generation-1 snapshot is the single durable genesis proof and is
//!   registered as a required retention root for any genesis-created store
//!   (the P42-GENESIS-LINEAGE-STORAGE-DECISION chooses storage Plan A — keep an
//!   unreclaimable genesis generation — because Plan B would need a new V1
//!   field that this phase is not authorized to add);
//! * [`replay_genesis_lineage`] verifies the genesis from the retained
//!   generation-1 proof regardless of how far the business head advanced or
//!   which intermediate generations were reclaimed;
//! * the reclamation guard refuses any plan or unlink that targets the genesis
//!   proof even when the ten historical P37 eligibility predicates pass.
//!
//! Everything stays local and advisory: SHA-256 content checks plus an
//! advisory `flock` are neither production authority nor power-loss durability
//! (GHV-053..056).

use super::GenesisError;
use super::identity::{GenesisIdentity, GenesisRequest, GenesisRequestIdentity};
use super::publication::LocalGenesisReceipt;
use crate::durable::crash::writer::{WRITER_LOCK_NAME, WriterLockRecord};
use crate::durable::retention::VerifiedReclamationPlan;
use crate::durable::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use crate::durable::store::{GEN_DIR, ensure_within};
use crate::durable::tx_store::read_pointer;
use crate::ghv::GenesisHandoffViolation as GHV;
use crate::gnv::GenesisNamespaceViolation as GNV;
use crate::integrity::frame_hash;
use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The generation that carries the unique genesis proof.
#[must_use]
pub const fn genesis_proof_generation() -> u64 {
    1
}

/// Sandbox-relative path of the immutable genesis proof.
#[must_use]
pub fn genesis_proof_relative_path() -> String {
    format!("{GEN_DIR}/gen-{}.snap", genesis_proof_generation())
}

/// Fixed provenance marker on a verified lineage token.
pub const GENESIS_LINEAGE_PROVENANCE: &str = "TEST_ONLY_VERIFIED_GENESIS_LINEAGE";

/// A verified, owned statement that a store's current head descends from one
/// immutable generation-1 genesis proof. It has no public constructor; only
/// [`verify_genesis_lineage`] can mint one from on-disk evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisLineage {
    canonical_root: PathBuf,
    store_identity: String,
    genesis_identity: String,
    request_identity: String,
    owner_identity: String,
    initial_epoch: u64,
    proof_generation: u64,
    proof_relative_path: String,
    proof_digest_hex: String,
    head_generation: u64,
    head_state_revision: u64,
    lock_device: u64,
    lock_inode: u64,
    chain_reached_genesis: bool,
    provenance: &'static str,
}

impl GenesisLineage {
    /// Crate-internal constructor: the lineage verifier is the sole producer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        canonical_root: PathBuf,
        request: &GenesisRequest,
        genesis_identity: String,
        request_identity: String,
        proof_digest_hex: String,
        head_generation: u64,
        head_state_revision: u64,
        lock_device: u64,
        lock_inode: u64,
        chain_reached_genesis: bool,
    ) -> Self {
        Self {
            canonical_root,
            store_identity: request.store_identity.clone(),
            genesis_identity,
            request_identity,
            owner_identity: request.owner_identity.clone(),
            initial_epoch: request.initial_epoch,
            proof_generation: genesis_proof_generation(),
            proof_relative_path: genesis_proof_relative_path(),
            proof_digest_hex,
            head_generation,
            head_state_revision,
            lock_device,
            lock_inode,
            chain_reached_genesis,
            provenance: GENESIS_LINEAGE_PROVENANCE,
        }
    }

    /// Canonical sandbox root.
    #[must_use]
    pub fn canonical_root(&self) -> &Path {
        &self.canonical_root
    }
    /// Bound store identity (unchanged since genesis).
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Deterministic genesis identity.
    #[must_use]
    pub fn genesis_identity(&self) -> &str {
        &self.genesis_identity
    }
    /// Deterministic genesis request identity stored in the gen-1 proof.
    #[must_use]
    pub fn request_identity(&self) -> &str {
        &self.request_identity
    }
    /// Bound owner identity.
    #[must_use]
    pub fn owner_identity(&self) -> &str {
        &self.owner_identity
    }
    /// Initial writer epoch captured at genesis.
    #[must_use]
    pub const fn initial_epoch(&self) -> u64 {
        self.initial_epoch
    }
    /// Generation that carries the genesis proof (always 1).
    #[must_use]
    pub const fn proof_generation(&self) -> u64 {
        self.proof_generation
    }
    /// Sandbox-relative location of the genesis proof.
    #[must_use]
    pub fn proof_relative_path(&self) -> &str {
        &self.proof_relative_path
    }
    /// Content digest of the generation-1 proof snapshot (non-HashV1).
    #[must_use]
    pub fn proof_digest_hex(&self) -> &str {
        &self.proof_digest_hex
    }
    /// Current business head generation at verification time.
    #[must_use]
    pub const fn head_generation(&self) -> u64 {
        self.head_generation
    }
    /// Current business head state revision at verification time.
    #[must_use]
    pub const fn head_state_revision(&self) -> u64 {
        self.head_state_revision
    }
    /// Stable lock object device id.
    #[must_use]
    pub const fn lock_device(&self) -> u64 {
        self.lock_device
    }
    /// Stable lock object inode.
    #[must_use]
    pub const fn lock_inode(&self) -> u64 {
        self.lock_inode
    }
    /// Whether the on-disk previous-generation links present reach gen-1.
    #[must_use]
    pub const fn chain_reached_genesis(&self) -> bool {
        self.chain_reached_genesis
    }
    /// Fixed provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }
    /// The retention paths that must survive every maintenance run.
    #[must_use]
    pub fn retention_roots(&self) -> BTreeSet<String> {
        BTreeSet::from([self.proof_relative_path.clone()])
    }
}

fn load_v1(
    root: &Path,
    generation: u64,
    store_identity: &str,
) -> Result<LocalDurableSnapshotV1, GenesisError> {
    let path = root.join(GEN_DIR).join(format!("gen-{generation}.snap"));
    ensure_within(root, &path).map_err(|_| GHV::HandoffPathTraversalRejected)?;
    if !path.exists() {
        return Err(GHV::HandoffGenesisProofMissing.into());
    }
    let bytes = std::fs::read(&path).map_err(|_| GHV::GenesisProofLocationUnverifiable)?;
    if !is_v1_snapshot(&bytes) {
        return Err(GHV::HandoffGenesisProofNotV1.into());
    }
    LocalDurableSnapshotV1::decode(&bytes, store_identity)
        .map_err(|_| GHV::GenesisProofLocationUnverifiable.into())
}

fn verify_lock(root: &Path, store_identity: &str) -> Result<(u64, u64), GenesisError> {
    let lock_path = root.join(WRITER_LOCK_NAME);
    ensure_within(root, &lock_path).map_err(|_| GHV::HandoffPathTraversalRejected)?;
    if !lock_path.exists() {
        return Err(GNV::LockObjectMissingForRecovery.into());
    }
    let metadata =
        std::fs::symlink_metadata(&lock_path).map_err(|_| GNV::LockObjectMissingForRecovery)?;
    if metadata.file_type().is_symlink() {
        return Err(GNV::SymlinkEscapeRejected.into());
    }
    // The persisted record must name the same store; an empty/foreign lock is
    // not a stable genesis domain.
    let persisted =
        std::fs::read_to_string(&lock_path).map_err(|_| GHV::HandoffLockIdentityMismatch)?;
    if let Ok(record) = WriterLockRecord::decode(&persisted)
        && record.store_identity() != store_identity
    {
        return Err(GHV::HandoffLockIdentityMismatch.into());
    }
    Ok((metadata.dev(), metadata.ino()))
}

/// Walks the `previous_generation` links that still exist on disk back toward
/// generation 1. Reclaimed intermediate generations end the walk; the genesis
/// proof is always verified independently, so a gap from permitted GC does not
/// by itself break lineage.
fn existing_chain_reaches_genesis(root: &Path, store_identity: &str, head_generation: u64) -> bool {
    let mut current = head_generation;
    let mut seen = BTreeSet::new();
    loop {
        if current == genesis_proof_generation() {
            return true;
        }
        if !seen.insert(current) {
            return false;
        }
        let Ok(snapshot) = load_v1(root, current, store_identity) else {
            return false;
        };
        match snapshot.previous_generation {
            Some(previous) if previous < current => current = previous,
            _ => return false,
        }
    }
}

/// Verifies that `request` is the genesis authority of the store at `root` and
/// that the current business head still descends from the immutable
/// generation-1 proof. This is observation backed by a real protected
/// boundary, not a constructor for new write authority.
///
/// # Errors
/// GHV-009..018 / GNV-015 for any failed identity, proof, lock or chain check.
pub fn verify_genesis_lineage(
    root: &Path,
    request: &GenesisRequest,
) -> Result<GenesisLineage, GenesisError> {
    request.validate()?;
    let canonical =
        std::fs::canonicalize(root).map_err(|_| GHV::HandoffSandboxAdmissionNotApproved)?;
    if !canonical.is_dir() {
        return Err(GHV::HandoffSandboxAdmissionNotApproved.into());
    }

    // The committed pointer must name this store and a head at or beyond gen-1.
    let head = read_pointer(&canonical, &request.store_identity)
        .map_err(|_| GHV::GenesisProofLocationUnverifiable)?
        .ok_or(GHV::HandoffGenesisProofMissing)?;
    if head.generation < genesis_proof_generation() {
        return Err(GHV::HandoffHeadLineageBroken.into());
    }

    // The generation-1 proof is the unique genesis evidence.
    let proof_path = canonical.join(genesis_proof_relative_path());
    ensure_within(&canonical, &proof_path).map_err(|_| GHV::HandoffPathTraversalRejected)?;
    if !proof_path.exists() {
        return Err(GHV::HandoffGenesisProofMissing.into());
    }
    let proof_bytes =
        std::fs::read(&proof_path).map_err(|_| GHV::GenesisProofLocationUnverifiable)?;
    if !is_v1_snapshot(&proof_bytes) {
        return Err(GHV::HandoffGenesisProofNotV1.into());
    }
    let proof = LocalDurableSnapshotV1::decode(&proof_bytes, &request.store_identity)
        .map_err(|_| GHV::GenesisProofLocationUnverifiable)?;
    if proof.generation != genesis_proof_generation() || proof.previous_generation.is_some() {
        return Err(GHV::HandoffHeadLineageBroken.into());
    }
    let presented = GenesisRequestIdentity::from_request(request);
    // The authoritative genesis binding: a legacy gen-1 carries an ordinary
    // transaction identity that no well-formed GenesisRequest can derive.
    if proof.transaction_identity != presented.as_hex() {
        return Err(GHV::HandoffRequestIdentityMismatch.into());
    }
    if proof.index.len() != 0 {
        // A bound genesis generation still carrying business facts would mean
        // an ordinary transaction reused the genesis slot.
        return Err(GHV::OrdinaryCommitMintedSecondGenesis.into());
    }

    // The current head must decode for the same store and stay ahead of gen-1.
    let head_snapshot = load_v1(&canonical, head.generation, &request.store_identity)?;
    if head_snapshot.store_identity != request.store_identity
        || head_snapshot.generation != head.generation
    {
        return Err(GHV::HandoffStoreIdentityMismatch.into());
    }

    let (lock_device, lock_inode) = verify_lock(&canonical, &request.store_identity)?;
    let chain_reached =
        existing_chain_reaches_genesis(&canonical, &request.store_identity, head.generation);

    let genesis_identity = GenesisIdentity::from_request(request, &presented);
    let proof_digest_hex = frame_hash("p41.genesis-snapshot/1-draft", &proof_bytes)
        .as_hex()
        .to_string();
    Ok(GenesisLineage::new(
        canonical,
        request,
        genesis_identity.as_hex().to_string(),
        presented.as_hex().to_string(),
        proof_digest_hex,
        head_snapshot.generation,
        head_snapshot.state_revision,
        lock_device,
        lock_inode,
        chain_reached,
    ))
}

/// The outcome of a GC-safe genesis replay: the same genesis identity is
/// recovered from the retained generation-1 proof regardless of the head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisReceiptQuery {
    /// Stable verdict token.
    pub verdict: &'static str,
    /// The recovered genesis receipt.
    pub receipt: LocalGenesisReceipt,
}

/// Replays the genesis from the retained generation-1 proof rather than the
/// moving pointer head, so the genesis stays verifiable after ordinary
/// transactions and permitted historical reclamation (INV-P42-04/05).
///
/// # Errors
/// Propagates every [`verify_genesis_lineage`] failure.
pub fn replay_genesis_lineage(
    root: &Path,
    request: &GenesisRequest,
) -> Result<GenesisReceiptQuery, GenesisError> {
    let lineage = verify_genesis_lineage(root, request)?;
    let lock_metadata = std::fs::symlink_metadata(lineage.canonical_root().join(WRITER_LOCK_NAME))
        .map_err(|_| GNV::LockObjectMissingForRecovery)?;
    let receipt = LocalGenesisReceipt::recovered(
        request,
        lineage.genesis_identity().to_string(),
        lineage.request_identity().to_string(),
        genesis_proof_generation(),
        genesis_proof_generation(),
        lock_metadata.dev(),
        lock_metadata.ino(),
        lineage.proof_digest_hex().to_string(),
    );
    Ok(GenesisReceiptQuery {
        verdict: "GENESIS_REPLAY_CONFIRMED",
        receipt,
    })
}

/// Returns true when a sandbox-relative path is the immutable genesis proof.
#[must_use]
pub fn is_genesis_proof_path(relative_path: &str) -> bool {
    relative_path == genesis_proof_relative_path()
}

/// A reclamation plan must never target the genesis proof. This is the
/// plan-time half of the double check (§8.3); the unlink-time half is
/// [`assert_genesis_unlink_safe`].
///
/// # Errors
/// GHV-018 when the plan proposes the generation-1 proof for removal.
pub fn verify_plan_preserves_genesis(eligible_paths: &[String]) -> Result<(), GenesisError> {
    if eligible_paths
        .iter()
        .any(|path| is_genesis_proof_path(path))
    {
        return Err(GHV::GenesisGenerationReclamationProposed.into());
    }
    Ok(())
}

/// Removes the genesis proof from a set of eligible paths, returning the safe
/// remainder. Callers execute only the filtered set.
#[must_use]
pub fn filter_genesis_proof_paths(eligible_paths: &[String]) -> Vec<String> {
    eligible_paths
        .iter()
        .filter(|path| !is_genesis_proof_path(path))
        .cloned()
        .collect()
}

/// The unlink-time half of the genesis retention double check (§8.3). Even a
/// stale or forced plan cannot remove the unique genesis proof through this
/// boundary.
///
/// # Errors
/// GHV-029 when the requested unlink targets the generation-1 proof.
pub fn assert_genesis_unlink_safe(relative_path: &str) -> Result<(), GenesisError> {
    if is_genesis_proof_path(relative_path) {
        return Err(GHV::GenesisUnlinkDoubleCheckFailed.into());
    }
    Ok(())
}

/// Produces a reclamation plan that is safe to execute on a genesis-created
/// store by stripping the immutable generation-1 proof from the eligible set.
/// The head generation, index digest and maintenance sequence are preserved, so
/// the executor's stale-plan and head-index checks still bind. This is the
/// integration point with the reused P37 engine: no second GC is constructed.
#[must_use]
pub fn guard_plan_for_genesis(plan: &VerifiedReclamationPlan) -> VerifiedReclamationPlan {
    VerifiedReclamationPlan {
        store_identity: plan.store_identity.clone(),
        head_generation: plan.head_generation,
        head_index_digest: plan.head_index_digest.clone(),
        eligible_paths: filter_genesis_proof_paths(plan.eligible_paths()),
        retained_path_count: plan.retained_path_count() + 1,
        sequence: plan.sequence(),
    }
}
