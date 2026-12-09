//! P43 sealed local store authority (AF-PHASE-P43-EXECUTION@1 §5).
//!
//! P42 proved a genesis could be connected to the live runtime through a
//! sealed handoff, but the ordinary P33/P36 commit entries remained publicly
//! reachable without any genesis proof. P43 closes that gap with a single
//! sealed capability that every release-reachable protected commit now
//! requires:
//!
//! * [`VerifiedLocalStoreAuthority`] has no public constructor and no `From`
//!   for an observation, a writer guard, an owner marker or a legacy `admit`
//!   handle. The only producer is [`resolve_local_store_authority`], which
//!   mints the capability from a re-verified P42 genesis lineage;
//! * every capability is revalidated against live disk evidence inside the
//!   exclusive writer boundary before a commit publishes, so a stale process
//!   cannot keep writing after the genesis proof, lock object or store
//!   identity changes;
//! * the capability never creates a second transaction index, commit pointer,
//!   hash chain or permit ledger: it gates the unchanged P36 commit algorithm.
//!
//! Local, advisory scope is unchanged: a sealed local authority is not
//! production durable authority, hostile same-UID isolation or power-loss
//! durability (GAV-054..056).

use crate::durable::crash::writer::WRITER_LOCK_NAME;
use crate::durable::genesis::GenesisError;
use crate::durable::genesis::identity::GenesisRequest;
use crate::durable::genesis::lineage::{
    GenesisLineage, genesis_proof_generation, verify_genesis_lineage,
};
use crate::durable::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use crate::durable::store::ensure_within;
use crate::durable::tx_store::read_pointer;
use crate::gav::GlobalAuthorityViolation as GAV;
use crate::integrity::frame_hash;
use crate::kernel_writer::LocalKernelWriterGuard;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Fixed provenance marker on a sealed local store authority token.
pub const LOCAL_STORE_AUTHORITY_PROVENANCE: &str = "TEST_ONLY_VERIFIED_LOCAL_STORE_AUTHORITY";

const PROOF_DIGEST_TAG: &str = "p41.genesis-snapshot/1-draft";

/// The sealed capability proving that one local store descends from a verified
/// genesis and that the current process may publish protected facts through
/// it. Constructable only via [`resolve_local_store_authority`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedLocalStoreAuthority {
    canonical_root: PathBuf,
    store_identity: String,
    request_identity: String,
    genesis_identity: String,
    owner_identity: String,
    initial_epoch: u64,
    proof_generation: u64,
    proof_relative_path: String,
    proof_digest_hex: String,
    head_generation: u64,
    lock_device: u64,
    lock_inode: u64,
    provenance: &'static str,
}

impl VerifiedLocalStoreAuthority {
    /// Crate-internal constructor: the lineage verifier via the public
    /// resolver is the sole producer.
    pub(crate) fn from_lineage(lineage: &GenesisLineage) -> Self {
        Self {
            canonical_root: lineage.canonical_root().to_path_buf(),
            store_identity: lineage.store_identity().to_string(),
            request_identity: lineage.request_identity().to_string(),
            genesis_identity: lineage.genesis_identity().to_string(),
            owner_identity: lineage.owner_identity().to_string(),
            initial_epoch: lineage.initial_epoch(),
            proof_generation: lineage.proof_generation(),
            proof_relative_path: lineage.proof_relative_path().to_string(),
            proof_digest_hex: lineage.proof_digest_hex().to_string(),
            head_generation: lineage.head_generation(),
            lock_device: lineage.lock_device(),
            lock_inode: lineage.lock_inode(),
            provenance: LOCAL_STORE_AUTHORITY_PROVENANCE,
        }
    }

    /// Canonical sandbox root the authority is bound to.
    #[must_use]
    pub fn canonical_root(&self) -> &Path {
        &self.canonical_root
    }
    /// Bound store identity.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Genesis request identity recorded in the generation-1 proof.
    #[must_use]
    pub fn request_identity(&self) -> &str {
        &self.request_identity
    }
    /// Deterministic genesis identity.
    #[must_use]
    pub fn genesis_identity(&self) -> &str {
        &self.genesis_identity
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
    /// Generation carrying the unique genesis proof (always 1).
    #[must_use]
    pub const fn proof_generation(&self) -> u64 {
        self.proof_generation
    }
    /// Sandbox-relative location of the genesis proof.
    #[must_use]
    pub fn proof_relative_path(&self) -> &str {
        &self.proof_relative_path
    }
    /// Content digest the genesis proof must keep for the authority's lifetime.
    #[must_use]
    pub fn proof_digest_hex(&self) -> &str {
        &self.proof_digest_hex
    }
    /// Business head generation observed when the authority was minted.
    #[must_use]
    pub const fn head_generation_at_mint(&self) -> u64 {
        self.head_generation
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
    /// Fixed provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }

    /// Re-reads the generation-1 proof and confirms it still matches the
    /// bound identity and digest. This never reconstructs missing state.
    pub(crate) fn verify_proof_intact(&self) -> Result<(), GAV> {
        let proof_path = self.canonical_root.join(&self.proof_relative_path);
        ensure_within(&self.canonical_root, &proof_path)
            .map_err(|_| GAV::SandboxPathTraversalRejected)?;
        if !proof_path.exists() {
            return Err(GAV::CommitAuthorityGenesisProofMissing);
        }
        let bytes = fs::read(&proof_path).map_err(|_| GAV::CommitAuthorityGenesisProofCorrupted)?;
        if !is_v1_snapshot(&bytes) {
            return Err(GAV::CommitAuthorityGenesisProofCorrupted);
        }
        let digest = frame_hash(PROOF_DIGEST_TAG, &bytes).as_hex().to_string();
        if digest != self.proof_digest_hex {
            return Err(GAV::GenesisProofDigestChangedBeforeUnlink);
        }
        let proof = LocalDurableSnapshotV1::decode(&bytes, &self.store_identity)
            .map_err(|_| GAV::CommitAuthorityGenesisProofCorrupted)?;
        if proof.generation != genesis_proof_generation() || proof.previous_generation.is_some() {
            return Err(GAV::CommitAuthorityLineageInvalid);
        }
        if proof.transaction_identity != self.request_identity {
            return Err(GAV::CommitAuthorityRequestIdentityMismatch);
        }
        if proof.index.len() != 0 {
            return Err(GAV::CommitAuthorityLineageInvalid);
        }
        Ok(())
    }

    /// Confirms the on-disk lock object is still the stable inode the lineage
    /// validated and that the held guard names that same object.
    fn verify_lock_continuity(&self, guard: &LocalKernelWriterGuard) -> Result<(), GAV> {
        let lock_path = self.canonical_root.join(WRITER_LOCK_NAME);
        ensure_within(&self.canonical_root, &lock_path)
            .map_err(|_| GAV::SandboxPathTraversalRejected)?;
        let metadata =
            fs::symlink_metadata(&lock_path).map_err(|_| GAV::LockIdentityConflictAtCommit)?;
        if metadata.file_type().is_symlink()
            || metadata.dev() != self.lock_device
            || metadata.ino() != self.lock_inode
        {
            return Err(GAV::LockIdentityConflictAtCommit);
        }
        if guard.identity().device() != self.lock_device
            || guard.identity().inode() != self.lock_inode
        {
            return Err(GAV::AuthorityLockInodeMismatch);
        }
        if guard.record().store_identity() != self.store_identity {
            return Err(GAV::StoreIdentityConflictAtCommit);
        }
        Ok(())
    }

    /// Full pre-commit revalidation inside the exclusive writer boundary:
    /// root binding, current head, proof integrity/digest and lock continuity.
    /// The disk-head CAS itself stays with the P36 commit algorithm.
    pub(crate) fn revalidate_for_commit(
        &self,
        guard: &LocalKernelWriterGuard,
        handle_generation: u64,
    ) -> Result<(), GAV> {
        self.verify_proof_intact()?;
        self.verify_lock_continuity(guard)?;
        let head = read_pointer(&self.canonical_root, &self.store_identity)
            .map_err(|_| GAV::CommitAuthorityLineageInvalid)?
            .ok_or(GAV::CommitAuthorityGenesisProofMissing)?;
        if head.generation < self.proof_generation {
            return Err(GAV::CommitAuthorityLineageInvalid);
        }
        if head.generation != handle_generation {
            return Err(GAV::StaleDiskHeadAtAuthorizedCommit);
        }
        Ok(())
    }
}

/// Resolves the one sealed store authority for `request` from current on-disk
/// evidence. A legacy store, a missing/corrupted genesis proof, a replaced
/// lock or a drifted head fails closed here and yields no capability.
///
/// # Errors
/// Any [`GenesisError`] raised by the underlying lineage verification.
pub fn resolve_local_store_authority(
    root: &Path,
    request: &GenesisRequest,
) -> Result<VerifiedLocalStoreAuthority, GenesisError> {
    let lineage = verify_genesis_lineage(root, request)?;
    Ok(VerifiedLocalStoreAuthority::from_lineage(&lineage))
}
