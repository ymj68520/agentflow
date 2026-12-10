//! P36 durable transaction store: persistent idempotency, conflict rejection
//! and authoritative disk-head CAS (AF-PHASE-P36-EXECUTION@1 §4/§5).
//!
//! This is the V1 companion to the P33
//! [`super::store::LocalFileTransactionStorePrototype`]. The legacy store
//! records only the latest transaction identity in each snapshot header and
//! performs no durable dedup (its tk09/tk10 behaviour is honestly labelled
//! `NO_EXACTLY_ONCE_CLAIM`). This store instead:
//!
//! 1. reads the authoritative commit pointer and head snapshot *from disk*
//!    while the kernel writer lock is held, so a stale in-memory handle can
//!    never authorize a commit against an old revision (INV-P36-04);
//! 2. evaluates every candidate against the co-persisted
//!    [`super::tx_index::DurableTransactionIndex`]: same identity + same
//!    material returns the existing logical commit without a new generation
//!    or new protected facts (INV-P36-02), same identity + different material
//!    is rejected as a conflict (INV-P36-03);
//! 3. publishes the protected state and the extended index inside one V1
//!    snapshot blob through the unchanged temp/sync/rename/dir-sync sequence,
//!    so the two planes have no separate publication window (§4.3);
//! 4. re-reads the disk head a second time immediately before the pointer
//!    rename and fails closed if anything moved under the lock.
//!
//! A V0-headed sandbox is never silently upgraded: writes are refused with an
//! explicit legacy verdict (DTI-039/040), and damaged history is never replaced
//! by an empty index (DTI-043). Advisory-lock, local-only scope is unchanged:
//! nothing here is hostile-process, power-loss or external exactly-once
//! evidence.

use super::authority::VerifiedLocalStoreAuthority;
use crate::dlv::DurableLocalViolation as DLV;
use crate::dti::DurableTransactionIntegrityViolation as DTI;
use crate::durable::LocalCommitAckStage;
use crate::durable::LocalDurableFaultPoint;
use crate::durable::recovery::reconstruct_payload;
use crate::durable::snapshot::{LocalStatePayload, PAYLOAD_DIGEST_TAG, encode_payload};
use crate::durable::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use crate::durable::store::{
    GEN_DIR, MAX_FILES_PER_RUN, MAX_SANDBOX_BYTES, MAX_WRITE_TRANSACTIONS, OWNER_MARKER,
    POINTER_NAME, TMP_DIR, ensure_within, sync_dir,
};
use crate::durable::tx_index::{
    DurableTransactionIndex, TransactionDisposition, TransactionIndexDecision,
    TransactionIndexEntry,
};
use crate::gav::GlobalAuthorityViolation as GAV;
use crate::integrity::frame_hash;
use crate::kernel_writer::LocalKernelWriterGuard;
use crate::klv::KernelLocalWriterViolation as KLV;
use crate::protected_transaction::ProtectedAppendState;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

const RECEIPT_DIGEST_TAG: &str = "p36.commit-receipt";
const MAX_IDENTITY_BYTES: usize = 512;

/// The error union for a V1 durable transaction. Each layer keeps its own
/// diagnostic family instead of flattening kernel, I/O and integrity
/// conditions into one code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DurableTransactionError {
    /// DTI: transaction identity, replay, CAS, recovery or governance rule.
    Integrity(DTI),
    /// DLV: sandbox, snapshot codec or modeled I/O failure.
    Local(DLV),
    /// KLV: kernel lock ownership, identity or fence failure.
    Kernel(KLV),
    /// EBV: P40 legacy entry retirement / protected recovery entry closure.
    Entry(crate::ebv::EntryBootstrapViolation),
    /// GAV: P43 global store authority enforcement (retired commit entry,
    /// missing sealed authority, genesis lineage or unlink boundary).
    Authority(crate::gav::GlobalAuthorityViolation),
}

impl DurableTransactionError {
    /// Stable machine code of the underlying diagnostic.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Integrity(dti) => dti.code(),
            Self::Local(dlv) => dlv.code(),
            Self::Kernel(klv) => klv.code(),
            Self::Entry(ebv) => ebv.code(),
            Self::Authority(gav) => gav.code(),
        }
    }
}

impl From<DTI> for DurableTransactionError {
    fn from(value: DTI) -> Self {
        Self::Integrity(value)
    }
}

impl From<DLV> for DurableTransactionError {
    fn from(value: DLV) -> Self {
        Self::Local(value)
    }
}

impl From<KLV> for DurableTransactionError {
    fn from(value: KLV) -> Self {
        Self::Kernel(value)
    }
}

impl From<crate::ebv::EntryBootstrapViolation> for DurableTransactionError {
    fn from(value: crate::ebv::EntryBootstrapViolation) -> Self {
        Self::Entry(value)
    }
}

impl From<crate::gav::GlobalAuthorityViolation> for DurableTransactionError {
    fn from(value: crate::gav::GlobalAuthorityViolation) -> Self {
        Self::Authority(value)
    }
}

impl std::fmt::Display for DurableTransactionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for DurableTransactionError {}

/// Whether a receipt belongs to the original commit or an idempotent replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurableCommitOutcome {
    /// This call performed the original protected commit and published a generation.
    Original,
    /// The durable index already held this transaction and material; no new
    /// generation or protected fact was created.
    ReplayedExisting,
}

impl DurableCommitOutcome {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Original => "ORIGINAL_COMMIT",
            Self::ReplayedExisting => "IDEMPOTENT_REPLAY_EXISTING_COMMIT",
        }
    }
}

/// The receipt returned by a V1 durable transaction commit or replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableTransactionReceipt {
    pub store_identity: String,
    pub transaction_identity: String,
    pub material_digest_hex: String,
    pub receipt_identity: String,
    pub generation: u64,
    pub state_revision: u64,
    pub outcome: DurableCommitOutcome,
    pub ack_stage: String,
}

/// Recovery interpretations specific to the durable transaction store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DurableRecoveryVerdict {
    /// Evidence shows no commit ever reached publication.
    NotCommittedWithEvidence,
    /// Only a private candidate exists; no pointer was published.
    PreparedOnly,
    /// A V1 head was decoded and its index cross-validated.
    CommittedV1,
    /// A V0 head exists; the state is readable through the legacy store but
    /// it cannot prove transaction replay history.
    LegacyV0WithoutIndex,
    /// Persisted state failed integrity or index cross-validation.
    Corrupted(DTI),
}

impl DurableRecoveryVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::NotCommittedWithEvidence => "DURABLE_NOT_COMMITTED_WITH_EVIDENCE",
            Self::PreparedOnly => "DURABLE_PREPARED_ONLY",
            Self::CommittedV1 => "DURABLE_COMMITTED_V1",
            Self::LegacyV0WithoutIndex => "DURABLE_LEGACY_V0_WITHOUT_INDEX",
            Self::Corrupted(_) => "DURABLE_CORRUPTED",
        }
    }
}

/// The outcome of opening a V1 store, carrying the ready handle only when the
/// verdict supports further durable transactions.
#[derive(Debug)]
pub struct DurableTransactionRecoveryOutcome {
    pub verdict: DurableRecoveryVerdict,
    pub generation: Option<u64>,
    pub state_revision: Option<u64>,
    pub store: Option<LocalDurableTransactionStore>,
    pub state: Option<ProtectedAppendState>,
}

/// Result of a durable transaction query against the recovered index.
/// The fact variant intentionally carries the full observed entry rather
/// than a boxed reference: recovery produces one owner and no hot enum path.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DurableTransactionQuery {
    /// A durable fact exists for the identity and may be returned to the client.
    Found(TransactionIndexEntry),
    /// The index is healthy but has never observed this identity. This is an
    /// explicit UNKNOWN, never a NOT_APPLIED inference (DTI-025).
    HistoryUnknown,
}

/// The in-memory handle of a V1 durable transaction store. Every commit
/// revalidates the handle against the current disk head before mutating it.
#[derive(Debug)]
pub struct LocalDurableTransactionStore {
    root: PathBuf,
    store_identity: String,
    owner_identity: String,
    owner_fence: u64,
    disk_generation: u64,
    disk_revision: u64,
    index: DurableTransactionIndex,
    bytes_written: u64,
    files_created: usize,
    transactions: u64,
    fault: Option<LocalDurableFaultPoint>,
}

impl LocalDurableTransactionStore {
    /// Admits and opens a fresh V1 sandbox. A sandbox that already contains a
    /// V0 head must be opened through [`Self::open`], which reports the legacy
    /// boundary instead of upgrading it implicitly.
    ///
    /// # Errors
    /// DLV sandbox admission failures or DTI when a legacy head is present.
    pub fn admit(
        root: impl Into<PathBuf>,
        store_identity: String,
        owner_identity: String,
        owner_fence: u64,
    ) -> Result<Self, DurableTransactionError> {
        // AF-WIN-05-CLOSURE: same reason as `LocalFileTransactionStorePrototype
        // ::admit` — admission creates the owner marker and the protocol
        // directories, so it must be refused before the first write when the
        // platform cannot carry the durable contract.
        crate::platform_authority::require_durable_execution_admission()
            .map_err(|_| DLV::SandboxRootNotApproved)?;
        let root = root.into();
        let canonical = fs::canonicalize(&root).map_err(|_| DLV::SandboxRootNotApproved)?;
        if !canonical.is_dir() {
            return Err(DLV::SandboxRootNotApproved.into());
        }
        let marker = canonical.join(OWNER_MARKER);
        if marker.exists() {
            let existing = fs::read_to_string(&marker).map_err(|_| DLV::SandboxOwnerMismatch)?;
            if existing.trim() != owner_identity {
                return Err(DLV::SandboxOwnerMismatch.into());
            }
        } else {
            fs::write(&marker, owner_identity.as_bytes())
                .map_err(|_| DLV::SandboxRootNotApproved)?;
        }
        fs::create_dir_all(canonical.join(GEN_DIR)).map_err(|_| DLV::SandboxRootNotApproved)?;
        fs::create_dir_all(canonical.join(TMP_DIR)).map_err(|_| DLV::SandboxRootNotApproved)?;
        if canonical.join(POINTER_NAME).exists() {
            // Refuse to silently adopt unknown history through the fresh path.
            return Err(DTI::LegacyV0AssumedCompleteIndex.into());
        }
        Ok(Self {
            root: canonical,
            store_identity,
            owner_identity,
            owner_fence,
            disk_generation: 0,
            disk_revision: 0,
            index: DurableTransactionIndex::new(),
            bytes_written: 0,
            files_created: 0,
            transactions: 0,
            fault: None,
        })
    }

    /// Installs a deterministic fault for the next commit operation.
    #[must_use]
    pub fn with_fault(mut self, fault: LocalDurableFaultPoint) -> Self {
        self.fault = Some(fault);
        self
    }

    /// Legacy recovery entry (P40 retired).
    ///
    /// The symbol is retained for source compatibility (INV-P40-05) but its
    /// lock-free protected-recovery success behaviour is retired. A sandbox
    /// without a committed pointer still returns the observational
    /// empty/prepared verdict, which carries no head, handle or state and is
    /// not an initialization authority. Once a committed pointer exists, the
    /// entry fails closed with EBV-001 without opening or decoding the
    /// generation lock-free; an authoritative current-head recovery must go
    /// through [`crate::durable::protected_bootstrap`] /
    /// [`VerifiedLocalBootstrapSession`] under a shared reader guard.
    /// Authority-free structural classification stays available through
    /// [`crate::durable::classify_v1_static`].
    ///
    /// # Errors
    /// [`crate::ebv::EntryBootstrapViolation::LegacyV1OpenUnguardedRejected`]
    /// (EBV-001) whenever a committed current head is present; sandbox
    /// containment failures keep their historical DLV code.
    pub fn open(
        root: impl Into<PathBuf>,
        _store_identity: &str,
    ) -> Result<DurableTransactionRecoveryOutcome, DurableTransactionError> {
        let root = root.into();
        let canonical = fs::canonicalize(&root).map_err(|_| DLV::SandboxRootNotApproved)?;
        let pointer = canonical.join(POINTER_NAME);
        ensure_within(&canonical, &pointer)?;
        if !pointer.exists() {
            // Observational only: no committed head, no handle, no state. This
            // is never a safe-to-initialize authority (EBV-018/021).
            let has_candidates =
                fs::read_dir(canonical.join(TMP_DIR)).is_ok_and(|mut iter| iter.next().is_some());
            let verdict = if has_candidates {
                DurableRecoveryVerdict::PreparedOnly
            } else {
                DurableRecoveryVerdict::NotCommittedWithEvidence
            };
            return Ok(DurableTransactionRecoveryOutcome {
                verdict,
                generation: None,
                state_revision: None,
                store: None,
                state: None,
            });
        }
        // A committed current head exists: the lock-free legacy entry is retired.
        Err(crate::ebv::EntryBootstrapViolation::LegacyV1OpenUnguardedRejected.into())
    }

    /// Builds the owned write-capable handle and reconstructed protected state
    /// from a fully decoded, in-lock V1 snapshot. Shared by the legacy
    /// lock-free `open` and the P39 protected bootstrap so both validate the
    /// index/payload plane identically; the bootstrap caller alone adds the
    /// shared-lock observation boundary. The handle still carries no write
    /// authority: every commit requires a fresh kernel writer guard and the
    /// authoritative disk-head CAS (INV-P39-03).
    pub(crate) fn handle_from_v1_snapshot(
        root: PathBuf,
        store_identity: &str,
        snapshot: &LocalDurableSnapshotV1,
    ) -> Result<(Self, ProtectedAppendState, u64, u64), DurableTransactionError> {
        let integrity_errors = snapshot.index.verify_against_payload(
            &snapshot.payload,
            snapshot.generation,
            snapshot.state_revision,
        );
        if let Some(first) = integrity_errors.into_iter().next() {
            return Err(first.into());
        }
        let Ok(state) = reconstruct_payload(snapshot.payload.clone()) else {
            return Err(DTI::IndexSnapshotRecordInconsistency.into());
        };
        let generation = snapshot.generation;
        let revision = snapshot.state_revision;
        let store = Self {
            root,
            store_identity: store_identity.to_string(),
            owner_identity: snapshot.owner_identity.clone(),
            owner_fence: snapshot.owner_fence,
            disk_generation: generation,
            disk_revision: revision,
            index: snapshot.index.clone(),
            bytes_written: 0,
            files_created: 0,
            transactions: 0,
            fault: None,
        };
        Ok((store, state, generation, revision))
    }

    /// Re-reads the authoritative disk pointer and head snapshot under the
    /// caller's held lock and realigns this handle. A stale handle must call
    /// this before starting a new legal transaction (DH-05).
    ///
    /// # Errors
    /// DTI staleness/corruption codes or DLV I/O failures.
    pub fn refresh_disk_head(&mut self) -> Result<u64, DurableTransactionError> {
        let Some(head) = read_pointer(&self.root, &self.store_identity)? else {
            return Err(DTI::DiskPointerSnapshotMissing.into());
        };
        let snapshot = self.load_head_v1(head.generation)?;
        if snapshot.generation != head.generation {
            return Err(DTI::DiskHeadChangedBetweenChecks.into());
        }
        let errors = snapshot.index.verify_against_payload(
            &snapshot.payload,
            snapshot.generation,
            snapshot.state_revision,
        );
        if let Some(first) = errors.into_iter().next() {
            return Err(first.into());
        }
        self.disk_generation = snapshot.generation;
        self.disk_revision = snapshot.state_revision;
        self.index = snapshot.index;
        Ok(self.disk_revision)
    }

    /// Reloads the complete protected snapshot under the caller's held P35
    /// writer guard. Unlike `refresh_disk_head`, this also reconstructs the
    /// payload state so a caller can classify idempotency/conflicts against
    /// current facts before staging another commit. No nested P39 shared lock
    /// is acquired (which would correctly fail with BOV-014).
    ///
    /// # Errors
    /// Kernel lock/identity, DTI/DTI-index or DLV read/integrity failures.
    pub fn recover_current_state_under_writer(
        &mut self,
        guard: &LocalKernelWriterGuard,
    ) -> Result<Option<ProtectedAppendState>, DurableTransactionError> {
        guard
            .validate_commit(&self.store_identity, self.owner_fence, None, None)
            .map_err(DurableTransactionError::Kernel)?;
        let Some(head) = read_pointer(&self.root, &self.store_identity)? else {
            return Ok(None);
        };
        let snapshot = self.load_head_v1(head.generation)?;
        if snapshot.generation != head.generation {
            return Err(DTI::DiskHeadChangedBetweenChecks.into());
        }
        let errors = snapshot.index.verify_against_payload(
            &snapshot.payload,
            snapshot.generation,
            snapshot.state_revision,
        );
        if let Some(first) = errors.into_iter().next() {
            return Err(first.into());
        }
        let state = reconstruct_payload(snapshot.payload.clone())
            .map_err(|_| DTI::IndexSnapshotRecordInconsistency)?;
        self.disk_generation = snapshot.generation;
        self.disk_revision = snapshot.state_revision;
        self.index = snapshot.index;
        Ok(Some(state))
    }

    // P44 closure (AF-PHASE-P44-EXECUTION@1 §6): the P43
    // `publish_historical_v1_fixture` inherent method was a `pub`, unguarded
    // persistent writer reachable by any release dependent (the TEST_ONLY doc
    // label was not access control; see the P44 fixture reachability
    // addendum). It was removed from the release library. Pure V1 frame
    // encoding now lives in `durable::legacy_format`, and the only
    // file-writing recipe lives in the separate, unpublishable
    // `af-audit-runtime-testkit` crate. An external attempt to name this
    // method now fails at compile time with E0599.

    /// P43 retired legacy commit entry (AF-PHASE-P43-EXECUTION@1 §5.4).
    ///
    /// A kernel writer guard proves cooperative process exclusivity, never
    /// store authority (INV-P43-02). The symbol stays compilable for source
    /// compatibility but always fails closed with GAV-001 and performs no file
    /// I/O: it creates no generation, moves no pointer, registers no index
    /// entry, consumes no permit and returns no receipt. Protected commits go
    /// through [`Self::commit_with_local_store_authority`] with a sealed
    /// [`VerifiedLocalStoreAuthority`] minted from a verified genesis.
    ///
    /// # Errors
    /// Always [`GAV::LegacyV1CommitEntryRequiresAuthority`] (GAV-001) without
    /// side effects.
    pub fn commit_idempotent_with_kernel_guard(
        &mut self,
        _guard: &LocalKernelWriterGuard,
        _state: &ProtectedAppendState,
        _transaction_identity: &str,
        _expected_revision: Option<u64>,
        _authority_revision: u64,
    ) -> Result<DurableTransactionReceipt, DurableTransactionError> {
        Err(GAV::LegacyV1CommitEntryRequiresAuthority.into())
    }

    /// Unified P43 protected commit entry. The sealed
    /// [`VerifiedLocalStoreAuthority`] is revalidated against the live genesis
    /// proof, lock object and disk head before the unchanged P36 commit
    /// algorithm runs, and the proof is re-checked afterwards; the kernel
    /// guard, disk-head CAS and index/permit rules are all reused inside the
    /// same exclusive boundary. No second index, pointer, chain or ledger is
    /// created.
    ///
    /// # Errors
    /// GAV for any authority/lineage failure, otherwise the reused commit's
    /// DTI/KLV/DLV/EBV diagnostic; every error path leaves the disk unchanged.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_with_local_store_authority(
        &mut self,
        authority: &VerifiedLocalStoreAuthority,
        guard: &LocalKernelWriterGuard,
        state: &ProtectedAppendState,
        transaction_identity: &str,
        expected_revision: Option<u64>,
        authority_revision: u64,
    ) -> Result<DurableTransactionReceipt, DurableTransactionError> {
        if authority.canonical_root() != self.root
            || authority.store_identity() != self.store_identity
        {
            return Err(GAV::AuthorityStoreRootMismatch.into());
        }
        // Pre-publication authority revalidation inside the exclusive boundary.
        authority.revalidate_for_commit(guard, self.disk_generation)?;
        let receipt = self.commit_idempotent_locked(
            guard,
            state,
            transaction_identity,
            expected_revision,
            authority_revision,
        )?;
        // Post-publication: the genesis proof and its digest survive the commit.
        authority.verify_proof_intact()?;
        Ok(receipt)
    }

    /// The unchanged P36 durable commit algorithm, now crate-internal and
    /// reachable only behind the P43 authority entry or the genesis/handoff
    /// layer. `expected_revision` is the caller's remembered disk revision (a
    /// stale process passes its old value and is rejected); the store always
    /// re-reads the authoritative disk pointer under the held lock regardless.
    ///
    /// # Errors
    /// [`DurableTransactionError`] for any lock, CAS, conflict, integrity or
    /// modeled I/O failure; every error path leaves the disk unchanged.
    pub(crate) fn commit_idempotent_locked(
        &mut self,
        guard: &LocalKernelWriterGuard,
        state: &ProtectedAppendState,
        transaction_identity: &str,
        expected_revision: Option<u64>,
        authority_revision: u64,
    ) -> Result<DurableTransactionReceipt, DurableTransactionError> {
        validate_identity(transaction_identity)?;

        // Validation A: lock ownership, store identity and epoch fence. The
        // P35 expected/current revision fence is deliberately not delegated to
        // the guard here: the V1 disk-head CAS below compares the caller's
        // expected revision against the authoritative re-read pointer, so a
        // stale expectation is rejected with the DTI family even when this
        // handle's own memory has already been refreshed.
        guard
            .validate_commit(&self.store_identity, self.owner_fence, None, None)
            .map_err(DurableTransactionError::Kernel)?;

        // 1. Authoritative disk head read under the kernel lock.
        let head = read_pointer(&self.root, &self.store_identity)?;
        let disk_generation = head.as_ref().map_or(0, |point| point.generation);
        if disk_generation != self.disk_generation {
            // Another process advanced the pointer after this handle opened.
            return Err(DTI::StaleMemoryGeneration.into());
        }
        if let Some(expected) = expected_revision
            && expected != self.disk_revision
        {
            return Err(if expected > self.disk_revision {
                DTI::ExpectedRevisionDiskMismatch
            } else {
                DTI::StaleMemoryRevision
            }
            .into());
        }

        // 2. Load the V1 head and its durable index (fresh sandbox => empty).
        let head_snapshot = match head {
            Some(point) => Some(self.load_head_v1(point.generation)?),
            None => None,
        };
        if let Some(snapshot) = &head_snapshot {
            let errors = snapshot.index.verify_against_payload(
                &snapshot.payload,
                snapshot.generation,
                snapshot.state_revision,
            );
            if let Some(first) = errors.into_iter().next() {
                return Err(first.into());
            }
            if snapshot.index != self.index || snapshot.state_revision != self.disk_revision {
                return Err(DTI::StaleMemoryRevision.into());
            }
        }

        // 3. Canonical material digest over the candidate protected state.
        let candidate_payload = crate::durable::store::payload_for_state(state);
        let payload_bytes = encode_payload(&candidate_payload)?;
        let material_digest_hex = frame_hash(PAYLOAD_DIGEST_TAG, &payload_bytes)
            .as_hex()
            .to_string();

        // 4. Durable transaction decision: absent / replay / conflict.
        match self
            .index
            .lookup(transaction_identity, &material_digest_hex)
        {
            TransactionIndexDecision::Replay(existing) => {
                // Same identity + same material but a different authority
                // revision is a re-binding conflict, not an idempotent replay.
                if existing.authority_revision != authority_revision {
                    return Err(DTI::SameTransactionDifferentMaterialConflict.into());
                }
                // No generation, no pointer move, no new protected fact. The
                // receipt carries the original durable identity and ACK stage.
                return Ok(DurableTransactionReceipt {
                    store_identity: self.store_identity.clone(),
                    transaction_identity: existing.transaction_identity,
                    material_digest_hex: existing.material_digest_hex,
                    receipt_identity: existing.receipt_identity,
                    generation: existing.commit_generation,
                    state_revision: existing.commit_revision,
                    outcome: DurableCommitOutcome::ReplayedExisting,
                    ack_stage: existing.ack_stage,
                });
            }
            TransactionIndexDecision::Conflict(_) => {
                return Err(DTI::SameTransactionDifferentMaterialConflict.into());
            }
            TransactionIndexDecision::Absent => {}
        }

        // 4b. A permit already consumed under another transaction can never
        // be re-consumed here, even when the new material otherwise differs.
        let candidate_permits: BTreeSet<String> = candidate_payload
            .consumed
            .values()
            .map(|consumption| consumption.permit_fingerprint.clone())
            .collect();
        if let Some(dti) = self
            .index
            .detect_cross_transaction_permit_reuse(&candidate_permits, transaction_identity)
        {
            return Err(dti.into());
        }

        // 5. Budget and candidate construction.
        self.transactions += 1;
        if self.transactions > MAX_WRITE_TRANSACTIONS {
            return Err(DLV::SandboxTransactionBudgetExceeded.into());
        }
        self.check_fault(LocalDurableFaultPoint::BeforeCandidateEncode)?;
        let next_generation = self
            .disk_generation
            .checked_add(1)
            .ok_or(DLV::SnapshotGenerationRegression)?;
        let next_revision = self.disk_revision + 1;
        let head_payload = head_snapshot.as_ref().map(|s| &s.payload);
        let entry = self.build_index_entry(
            transaction_identity,
            &material_digest_hex,
            &candidate_payload,
            head_payload,
            next_generation,
            next_revision,
            authority_revision,
        );
        let receipt_identity = entry.receipt_identity.clone();
        let ack_stage = if self.fault == Some(LocalDurableFaultPoint::AckLoss) {
            LocalCommitAckStage::AckLostAfterLocalCommit.as_str()
        } else {
            LocalCommitAckStage::LocalCommitAckReturned.as_str()
        };
        let acked_entry = TransactionIndexEntry {
            ack_stage: ack_stage.to_string(),
            ..entry
        };
        let mut next_index = self.index.clone();
        next_index.register(acked_entry)?;
        let snapshot = LocalDurableSnapshotV1::new(
            self.store_identity.clone(),
            next_generation,
            self.owner_identity.clone(),
            self.owner_fence,
            transaction_identity.to_string(),
            next_revision,
            if self.disk_generation == 0 {
                None
            } else {
                Some(self.disk_generation)
            },
            candidate_payload,
            next_index.clone(),
        );
        self.check_fault(LocalDurableFaultPoint::AfterCandidateEncode)?;
        let bytes = snapshot.encode()?;
        let byte_len = bytes.len() as u64;
        if byte_len > crate::durable::snapshot::MAX_SNAPSHOT_BYTES as u64 {
            return Err(DLV::SnapshotSizeBudgetExceeded.into());
        }
        self.publish_locked(guard, &bytes, byte_len, next_generation)?;

        // 6. Publication succeeded: advance the handle to the new disk head.
        self.disk_generation = next_generation;
        self.disk_revision = next_revision;
        self.index = next_index;
        Ok(DurableTransactionReceipt {
            store_identity: self.store_identity.clone(),
            transaction_identity: transaction_identity.to_string(),
            material_digest_hex,
            receipt_identity,
            generation: next_generation,
            state_revision: next_revision,
            outcome: DurableCommitOutcome::Original,
            ack_stage: ack_stage.to_string(),
        })
    }

    /// Queries one transaction against the recovered durable index. A missing
    /// identity is [`DurableTransactionQuery::HistoryUnknown`], never a
    /// not-applied verdict.
    #[must_use]
    pub fn query_transaction(&self, transaction_identity: &str) -> DurableTransactionQuery {
        match self.index.entry(transaction_identity) {
            Some(entry) => DurableTransactionQuery::Found(entry.clone()),
            None => DurableTransactionQuery::HistoryUnknown,
        }
    }

    /// Current authoritative generation remembered by this handle.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.disk_generation
    }

    /// Current authoritative state revision remembered by this handle.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.disk_revision
    }

    /// Number of durable transaction facts currently indexed.
    #[must_use]
    pub fn indexed_transactions(&self) -> usize {
        self.index.len()
    }

    fn check_fault(&self, point: LocalDurableFaultPoint) -> Result<(), DurableTransactionError> {
        if self.fault == Some(point) {
            Err(point.code().into())
        } else {
            Ok(())
        }
    }

    fn load_head_v1(
        &self,
        generation: u64,
    ) -> Result<LocalDurableSnapshotV1, DurableTransactionError> {
        let path = self
            .root
            .join(GEN_DIR)
            .join(format!("gen-{generation}.snap"));
        ensure_within(&self.root, &path)?;
        if !path.exists() {
            return Err(DTI::DiskPointerSnapshotMissing.into());
        }
        let bytes = fs::read(&path).map_err(|_| DLV::RecoverySnapshotMissing)?;
        if !is_v1_snapshot(&bytes) {
            // A V0 generation inside a V1-owned store means mixed history.
            return Err(DTI::LegacyV0AssumedCompleteIndex.into());
        }
        LocalDurableSnapshotV1::decode(&bytes, &self.store_identity).map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_index_entry(
        &self,
        transaction_identity: &str,
        material_digest_hex: &str,
        candidate: &LocalStatePayload,
        head: Option<&LocalStatePayload>,
        generation: u64,
        revision: u64,
        authority_revision: u64,
    ) -> TransactionIndexEntry {
        let head_records: BTreeSet<&str> = head
            .map(|payload| {
                payload
                    .records
                    .iter()
                    .map(|record| record.core.idempotency_key.as_str())
                    .collect()
            })
            .unwrap_or_default();
        let head_permits: BTreeSet<&str> = head
            .map(|payload| {
                payload
                    .consumed
                    .values()
                    .map(|consumption| consumption.permit_fingerprint.as_str())
                    .collect()
            })
            .unwrap_or_default();
        let head_operations: BTreeSet<&str> = head
            .map(|payload| {
                payload
                    .consumed
                    .values()
                    .map(|consumption| consumption.operation_id.as_str())
                    .collect()
            })
            .unwrap_or_default();
        let record_identities = candidate
            .records
            .iter()
            .map(|record| record.core.idempotency_key.clone())
            .filter(|key| !head_records.contains(key.as_str()))
            .collect();
        let permit_identities = candidate
            .consumed
            .values()
            .map(|consumption| consumption.permit_fingerprint.clone())
            .filter(|fingerprint| !head_permits.contains(fingerprint.as_str()))
            .collect();
        let operation_identities = candidate
            .consumed
            .values()
            .map(|consumption| consumption.operation_id.clone())
            .filter(|operation| !head_operations.contains(operation.as_str()))
            .collect();
        let stream_identity = format!(
            "{}|{}|{}",
            candidate.stream_security_boundary,
            candidate.stream_audit_category,
            candidate.stream_retention_class
        );
        let receipt_identity = frame_hash(
            RECEIPT_DIGEST_TAG,
            format!(
                "{}|{}|{}|{}|{}",
                self.store_identity,
                transaction_identity,
                material_digest_hex,
                generation,
                revision
            )
            .as_bytes(),
        )
        .as_hex()
        .to_string();
        TransactionIndexEntry {
            transaction_identity: transaction_identity.to_string(),
            material_digest_hex: material_digest_hex.to_string(),
            record_identities,
            permit_identities,
            operation_identities,
            stream_identity,
            commit_generation: generation,
            commit_revision: revision,
            receipt_identity,
            authority_revision,
            disposition: TransactionDisposition::Committed,
            ack_stage: LocalCommitAckStage::LocalCommitAckReturned
                .as_str()
                .to_string(),
        }
    }

    fn publish_locked(
        &mut self,
        guard: &LocalKernelWriterGuard,
        bytes: &[u8],
        byte_len: u64,
        next_generation: u64,
    ) -> Result<(), DurableTransactionError> {
        let tmp_dir = self.root.join(TMP_DIR);
        let gen_dir = self.root.join(GEN_DIR);
        ensure_within(&self.root, &tmp_dir)?;
        ensure_within(&self.root, &gen_dir)?;
        self.check_fault(LocalDurableFaultPoint::BeforeTempCreate)?;
        let tmp_path = tmp_dir.join(format!("gen-{next_generation}.tmp"));
        ensure_within(&self.root, &tmp_path)?;
        self.check_fault(LocalDurableFaultPoint::DuringTempWrite)?;
        {
            let mut file = fs::File::create(&tmp_path).map_err(|_| DLV::CommitTempCreateFailed)?;
            file.write_all(bytes)
                .map_err(|_| DLV::CommitTempWriteFailed)?;
            self.check_fault(LocalDurableFaultPoint::BeforeFileSync)?;
            self.check_fault(LocalDurableFaultPoint::FileSyncFailure)?;
            file.sync_all().map_err(|_| DLV::CommitFileSyncFailed)?;
        }
        self.account_bytes(byte_len)?;

        let gen_path = gen_dir.join(format!("gen-{next_generation}.snap"));
        ensure_within(&self.root, &gen_path)?;
        if gen_path.exists() {
            return Err(DLV::WouldOverwriteUnknownFile.into());
        }
        self.check_fault(LocalDurableFaultPoint::BeforeGenerationRename)?;
        self.check_fault(LocalDurableFaultPoint::GenerationRenameFailure)?;
        fs::rename(&tmp_path, &gen_path).map_err(|_| DLV::CommitGenerationRenameFailed)?;
        self.check_fault(LocalDurableFaultPoint::BeforeGenerationDirSync)?;
        self.check_fault(LocalDurableFaultPoint::GenerationDirSyncFailure)?;
        sync_dir(&gen_dir).map_err(|_| DLV::CommitGenerationDirSyncFailed)?;

        let pointer_tmp = tmp_dir.join(POINTER_NAME);
        let pointer_final = self.root.join(POINTER_NAME);
        ensure_within(&self.root, &pointer_tmp)?;
        ensure_within(&self.root, &pointer_final)?;
        self.check_fault(LocalDurableFaultPoint::BeforePointerWrite)?;
        self.check_fault(LocalDurableFaultPoint::PointerWriteFailure)?;
        let pointer_bytes = format!("{}\n{next_generation}\n", self.store_identity);
        fs::write(&pointer_tmp, pointer_bytes.as_bytes())
            .map_err(|_| DLV::CommitPointerWriteFailed)?;
        self.check_fault(LocalDurableFaultPoint::PointerSyncFailure)?;
        fs::File::open(&pointer_tmp)
            .and_then(|file| file.sync_all())
            .map_err(|_| DLV::CommitPointerSyncFailed)?;

        // Second authoritative disk-head read before the pointer rename: the
        // pointer must still name exactly the generation this handle built on.
        self.check_fault(LocalDurableFaultPoint::BeforePointerRename)?;
        let current = read_pointer(&self.root, &self.store_identity)?
            .as_ref()
            .map_or(0, |point| point.generation);
        if current != self.disk_generation {
            return Err(DTI::DiskHeadChangedBetweenChecks.into());
        }
        guard
            .revalidate_identity()
            .map_err(DurableTransactionError::Kernel)?;
        self.check_fault(LocalDurableFaultPoint::PointerRenameFailure)?;
        fs::rename(&pointer_tmp, &pointer_final).map_err(|_| DLV::CommitPointerRenameFailed)?;
        self.check_fault(LocalDurableFaultPoint::BeforeFinalDirSync)?;
        self.check_fault(LocalDurableFaultPoint::FinalDirSyncFailure)?;
        sync_dir(&self.root).map_err(|_| DLV::CommitFinalDirSyncFailed)?;
        self.check_fault(LocalDurableFaultPoint::AfterPublishBeforeAck)?;
        Ok(())
    }

    fn account_bytes(&mut self, bytes: u64) -> Result<(), DurableTransactionError> {
        self.bytes_written = self
            .bytes_written
            .checked_add(bytes)
            .ok_or(DLV::SandboxByteBudgetExceeded)?;
        if self.bytes_written > MAX_SANDBOX_BYTES {
            return Err(DLV::SandboxByteBudgetExceeded.into());
        }
        self.files_created += 1;
        if self.files_created > MAX_FILES_PER_RUN {
            return Err(DLV::SandboxFileBudgetExceeded.into());
        }
        Ok(())
    }
}

/// Pointer content after parsing and store-identity validation.
pub(crate) struct HeadPointer {
    pub(crate) generation: u64,
}

pub(crate) fn read_pointer(
    root: &Path,
    store_identity: &str,
) -> Result<Option<HeadPointer>, DurableTransactionError> {
    let pointer = root.join(POINTER_NAME);
    if !pointer.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&pointer).map_err(|_| DLV::RecoveryPointerCorrupt)?;
    let mut lines = raw.lines();
    let pointer_store = lines.next().unwrap_or_default();
    if pointer_store != store_identity {
        return Err(DTI::DiskPointerForeignStore.into());
    }
    let generation = lines
        .next()
        .and_then(|value| value.parse().ok())
        .ok_or(DTI::DiskPointerForeignStore)?;
    Ok(Some(HeadPointer { generation }))
}

fn validate_identity(transaction_identity: &str) -> Result<(), DurableTransactionError> {
    if transaction_identity.is_empty() {
        return Err(DTI::TransactionIdentityMissing.into());
    }
    if transaction_identity.len() > MAX_IDENTITY_BYTES
        || transaction_identity
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(DTI::TransactionIdentityMalformed.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durable::snapshot_v1::SNAPSHOT_V1_MAGIC;

    #[test]
    fn identity_validation_covers_missing_and_malformed() {
        assert!(matches!(
            validate_identity(""),
            Err(DurableTransactionError::Integrity(
                DTI::TransactionIdentityMissing
            ))
        ));
        assert!(matches!(
            validate_identity("contains space"),
            Err(DurableTransactionError::Integrity(
                DTI::TransactionIdentityMalformed
            ))
        ));
        assert!(validate_identity("tx-ok").is_ok());
    }

    #[test]
    fn v1_magic_constant_is_distinct_from_v0() {
        assert_ne!(SNAPSHOT_V1_MAGIC, b"AFP33LS0");
        assert_eq!(SNAPSHOT_V1_MAGIC, b"AFP36LS1");
    }
}
