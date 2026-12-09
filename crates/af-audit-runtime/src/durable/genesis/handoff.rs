//! P42 sealed genesis-to-live-store handoff (AF-PHASE-P42-EXECUTION@1 §5, §6).
//!
//! P41 proved how a genesis is first created; it deliberately left the created
//! store disconnected from the ordinary protected transaction runtime. P42
//! supplies that connection without building a second transaction index,
//! commit pointer, hash chain, permit ledger or append state. The handoff:
//!
//! 1. reopens the store through the P39 protected bootstrap under a real shared
//!    reader guard, so the current head is observed under lock rather than
//!    guessed (no guardless reopen is introduced);
//! 2. independently verifies the generation-1 genesis proof, the stable lock
//!    identity and the head lineage through [`super::lineage`];
//! 3. mints a sealed [`VerifiedGenesisHandoff`] — no public constructor, no
//!    conversion from an observational verdict or a legacy `admit` handle —
//!    that carries the one reusable [`LocalDurableTransactionStore`] handle;
//! 4. lets the ordinary P36 commit path publish generation 2..N through that
//!    same handle, re-asserting before and after every commit that the
//!    generation-1 genesis proof, store identity, lock identity and genesis
//!    identity are unchanged.
//!
//! A legacy V0/V1 store created through the historical `admit` paths cannot
//! obtain a handoff: its generation-1 transaction identity is not derivable
//! from any well-formed [`GenesisRequest`], so lineage verification fails
//! closed (GHV-001/002/015). Nothing here is production durability or hostile
//! same-UID isolation (GHV-053..056).

use super::GenesisError;
use super::identity::GenesisRequest;
use super::lineage::{GenesisLineage, genesis_proof_relative_path, verify_genesis_lineage};
use crate::durable::authority::{VerifiedLocalStoreAuthority, resolve_local_store_authority};
use crate::durable::bootstrap::{BootstrapLockMode, VerifiedLocalBootstrapSession};
use crate::durable::crash::writer::WriterLockRecord;
use crate::durable::tx_store::{
    DurableTransactionError, DurableTransactionReceipt, LocalDurableTransactionStore,
};
use crate::ghv::GenesisHandoffViolation as GHV;
use crate::kernel_reader::ReaderLockRecord;
use crate::kernel_writer::LocalKernelWriterGuard;
use crate::protected_transaction::ProtectedAppendState;
use std::path::Path;

/// Fixed provenance marker on a sealed handoff token.
pub const HANDOFF_PROVENANCE: &str = "TEST_ONLY_VERIFIED_GENESIS_HANDOFF";

/// The sealed authority connecting a verified genesis to a live transaction
/// store. It has no public constructor and no `From` for an observation; only
/// [`verify_genesis_handoff`] can mint one.
#[derive(Debug)]
pub struct VerifiedGenesisHandoff {
    request: GenesisRequest,
    lineage: GenesisLineage,
    store: LocalDurableTransactionStore,
    state: ProtectedAppendState,
    provenance: &'static str,
}

impl VerifiedGenesisHandoff {
    /// Crate-internal constructor: the handoff verifier is the sole producer.
    pub(crate) fn new(
        request: GenesisRequest,
        lineage: GenesisLineage,
        store: LocalDurableTransactionStore,
        state: ProtectedAppendState,
    ) -> Self {
        Self {
            request,
            lineage,
            store,
            state,
            provenance: HANDOFF_PROVENANCE,
        }
    }

    /// The genesis request this handoff is bound to.
    #[must_use]
    pub fn request(&self) -> &GenesisRequest {
        &self.request
    }
    /// The verified genesis lineage.
    #[must_use]
    pub fn lineage(&self) -> &GenesisLineage {
        &self.lineage
    }
    /// Store identity, preserved across the handoff.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        self.lineage.store_identity()
    }
    /// Genesis identity, preserved across the handoff.
    #[must_use]
    pub fn genesis_identity(&self) -> &str {
        self.lineage.genesis_identity()
    }
    /// The stable lock object inode the handoff validated.
    #[must_use]
    pub const fn lock_inode(&self) -> u64 {
        self.lineage.lock_inode()
    }
    /// Current business head generation handed to the live runtime.
    #[must_use]
    pub const fn head_generation(&self) -> u64 {
        self.lineage.head_generation()
    }
    /// The sandbox-relative genesis proof location.
    #[must_use]
    pub fn genesis_proof_location(&self) -> &str {
        self.lineage.proof_relative_path()
    }
    /// Fixed provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }
    /// The reconstructed protected state at the handed-off head.
    #[must_use]
    pub fn state(&self) -> &ProtectedAppendState {
        &self.state
    }
    /// The one reusable live transaction store handle. It carries no write
    /// authority by itself; commits still require a kernel writer guard.
    #[must_use]
    pub fn live_store(&self) -> &LocalDurableTransactionStore {
        &self.store
    }
    /// Consumes the handoff, returning the owned live transaction store.
    #[must_use]
    pub fn into_live_store(self) -> LocalDurableTransactionStore {
        self.store
    }
}

/// Reopens a genesis-created store through the protected bootstrap boundary,
/// verifies its generation-1 genesis proof and head lineage, and returns the
/// sealed handoff. A legacy or non-genesis store fails closed here.
///
/// # Errors
/// Bootstrap [`crate::durable::BootstrapError`] conditions mapped to GHV, or any
/// lineage/identity [`GenesisError`].
pub fn verify_genesis_handoff(
    root: &Path,
    request: &GenesisRequest,
) -> Result<VerifiedGenesisHandoff, GenesisError> {
    request.validate()?;
    let canonical =
        std::fs::canonicalize(root).map_err(|_| GHV::HandoffSandboxAdmissionNotApproved)?;
    if !canonical.is_dir() {
        return Err(GHV::HandoffSandboxAdmissionNotApproved.into());
    }

    // 1. Protected bootstrap under a shared reader guard (lock-before-read).
    let pid = std::process::id();
    let reader_record = ReaderLockRecord::new(
        &request.store_identity,
        &request.owner_identity,
        &request.test_run_id,
        &format!("p42-handoff-scope-{pid}"),
        pid,
    )
    .map_err(|_| GHV::HandoffSandboxAdmissionNotApproved)?;
    let mut session = VerifiedLocalBootstrapSession::open(
        canonical.as_path(),
        reader_record,
        BootstrapLockMode::CooperativeExisting,
    )
    .map_err(|error| map_bootstrap_code(error.code()))?;
    let observation = session
        .bootstrap_v1()
        .map_err(|error| map_bootstrap_code(error.code()))?;
    let bootstrap_generation = observation
        .generation()
        .ok_or(GHV::HandoffGenesisProofMissing)?;
    let bootstrap_lock_inode = observation.receipt().lock_inode();
    let state = observation
        .state()
        .cloned()
        .ok_or(GHV::HandoffGenesisProofMissing)?;
    let store = observation
        .into_store_handle()
        .ok_or(GHV::HandoffGenesisProofNotV1)?;
    // The shared reader guard is released here, before any writer guard is
    // taken; only fully owned decoded values leave the session (§6.3).
    drop(session);

    // 2. Independent genesis-lineage verification from raw on-disk evidence.
    let lineage = verify_genesis_lineage(&canonical, request)?;

    // 3. The two planes must describe the same store, head and lock object.
    if lineage.store_identity() != request.store_identity {
        return Err(GHV::HandoffStoreIdentityMismatch.into());
    }
    if lineage.head_generation() != bootstrap_generation {
        return Err(GHV::HandoffHeadLineageBroken.into());
    }
    if lineage.lock_inode() != bootstrap_lock_inode {
        return Err(GHV::HandoffLockIdentityMismatch.into());
    }

    Ok(VerifiedGenesisHandoff::new(
        request.clone(),
        lineage,
        store,
        state,
    ))
}

#[allow(clippy::match_same_arms)]
fn map_bootstrap_code(code: &str) -> GenesisError {
    match code {
        "BOV-009" | "BOV-010" | "BOV-011" | "BOV-012" => GHV::HandoffLockIdentityMismatch.into(),
        "BOV-043" => GHV::HandoffGenesisProofNotV1.into(),
        "BOV-040" => GHV::HandoffLockIdentityMismatch.into(),
        _ => GHV::GenesisProofLocationUnverifiable.into(),
    }
}

/// The business receipt of an ordinary post-genesis commit, paired with the
/// unchanged genesis lineage so the two receipt domains can never be conflated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisHandoffReceipt {
    /// The ordinary protected-transaction receipt (generation 2..N).
    pub business_receipt: DurableTransactionReceipt,
    /// Store identity, unchanged by the commit.
    pub store_identity: String,
    /// Genesis identity, unchanged by the commit.
    pub genesis_identity: String,
    /// Sandbox-relative genesis proof that still verifies.
    pub genesis_proof_location: String,
    /// Content digest of the genesis proof before and after the commit.
    pub genesis_proof_digest_hex: String,
    /// Head generation before this commit.
    pub head_before: u64,
    /// Head generation after this commit.
    pub head_after: u64,
    /// Always false: an ordinary commit never mints a second genesis.
    pub second_genesis_minted: bool,
    /// Evidence level of the observation.
    pub evidence_level: String,
}

/// Error union for a handoff-gated ordinary commit: authority preconditions use
/// the GHV/GNV family, while the reused P36 commit keeps its own DTI/KLV/DLV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandoffCommitError {
    /// A handoff/lineage authority precondition failed.
    Handoff(GenesisError),
    /// The ordinary P36 transaction commit failed with its own diagnostic.
    Commit(DurableTransactionError),
}

impl HandoffCommitError {
    /// Stable machine code of the underlying diagnostic.
    #[must_use]
    pub fn code(&self) -> &str {
        match self {
            Self::Handoff(error) => error.code(),
            Self::Commit(error) => error.code(),
        }
    }
}

impl From<GenesisError> for HandoffCommitError {
    fn from(value: GenesisError) -> Self {
        Self::Handoff(value)
    }
}

impl From<GHV> for HandoffCommitError {
    fn from(value: GHV) -> Self {
        Self::Handoff(GenesisError::Handoff(value))
    }
}

impl From<DurableTransactionError> for HandoffCommitError {
    fn from(value: DurableTransactionError) -> Self {
        Self::Commit(value)
    }
}

impl std::fmt::Display for HandoffCommitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for HandoffCommitError {}

/// Commits one ordinary protected transaction through the sealed handoff. The
/// P36 commit sequence is reused unchanged; this wrapper re-verifies the
/// genesis lineage before and after, and proves the generation-1 proof, the
/// store identity and the genesis identity survive. It never creates a second
/// genesis and never re-consumes a permit (the index-level P36 rules do that).
///
/// # Errors
/// Any handoff/lineage [`GenesisError`] or the reused commit's
/// [`DurableTransactionError`].
#[allow(clippy::too_many_arguments)]
pub fn commit_first_ordinary_transaction(
    handoff: &mut VerifiedGenesisHandoff,
    writer_record: WriterLockRecord,
    state: &ProtectedAppendState,
    transaction_identity: &str,
    expected_revision: Option<u64>,
    authority_revision: u64,
) -> Result<GenesisHandoffReceipt, HandoffCommitError> {
    let root = handoff.lineage.canonical_root().to_path_buf();
    if writer_record.store_identity() != handoff.store_identity() {
        return Err(GHV::HandoffStoreIdentityMismatch.into());
    }

    // Pre-commit lineage: the genesis proof and lock must still be intact.
    let before = verify_genesis_lineage(&root, &handoff.request)?;
    if before.genesis_identity() != handoff.genesis_identity() {
        return Err(GHV::GenesisIdentityLostAfterTransaction.into());
    }
    let head_before = before.head_generation();
    let proof_digest_before = before.proof_digest_hex().to_string();

    // P43: the sealed store authority is re-minted from live lineage evidence
    // for every ordinary commit, so a reused handoff can never keep writing
    // after the genesis proof, lock object or head identity drifts.
    let authority: VerifiedLocalStoreAuthority =
        resolve_local_store_authority(&root, &handoff.request)?;
    let guard = LocalKernelWriterGuard::acquire(&root, writer_record)
        .map_err(|error| HandoffCommitError::Commit(DurableTransactionError::Kernel(error)))?;
    let business_receipt = handoff.store.commit_with_local_store_authority(
        &authority,
        &guard,
        state,
        transaction_identity,
        expected_revision,
        authority_revision,
    )?;
    drop(guard);

    // Post-commit lineage: same genesis, same store, same lock, proof retained.
    let after = verify_genesis_lineage(&root, &handoff.request)?;
    if after.genesis_identity() != handoff.genesis_identity() {
        return Err(GHV::GenesisIdentityLostAfterTransaction.into());
    }
    if after.store_identity() != handoff.store_identity() {
        return Err(GHV::HandoffStoreIdentityMismatch.into());
    }
    if after.lock_inode() != handoff.lock_inode() {
        return Err(GHV::HandoffLockIdentityMismatch.into());
    }
    if after.proof_digest_hex() != proof_digest_before {
        return Err(GHV::GenesisLineageNotCarriedToHead.into());
    }
    let proof_path = root.join(genesis_proof_relative_path());
    if !proof_path.exists() {
        return Err(GHV::HandoffGenesisProofMissing.into());
    }
    // An original ordinary commit advances exactly one generation and its
    // transaction identity is a business identity, not the genesis request.
    if business_receipt.transaction_identity == handoff.lineage.request_identity() {
        return Err(GHV::OrdinaryCommitMintedSecondGenesis.into());
    }

    let head_after = after.head_generation();
    handoff.lineage = after;
    Ok(GenesisHandoffReceipt {
        business_receipt,
        store_identity: handoff.store_identity().to_string(),
        genesis_identity: handoff.genesis_identity().to_string(),
        genesis_proof_location: handoff.genesis_proof_location().to_string(),
        genesis_proof_digest_hex: proof_digest_before,
        head_before,
        head_after,
        second_genesis_minted: false,
        evidence_level: "LOCAL_GENESIS_HANDOFF_VERIFIED".to_string(),
    })
}
