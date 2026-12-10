//! P33 restricted local file-backed transaction store prototype.
//!
//! Scope (INV-P33-05/06/07): all real I/O is confined to an admitted sandbox;
//! a durable ACK is returned only after the full write/sync/rename/dir-sync
//! sequence; the store carries only TEST_ONLY/LOCAL_PROTOTYPE state and can
//! never produce a production authority, witness or admission. Observed local
//! persistence is explicitly not power-loss, process-abort or multi-process
//! linearization evidence.

use crate::consumption::PermitConsumptionLedger;
use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::recovery::{LocalRecoveryOutcome, LocalRecoveryVerdict};
use crate::durable::snapshot::{
    LocalDurableSnapshotV0, LocalStatePayload, StoredConsumption, StoredRecord, domain_token,
};
use crate::kernel_writer::LocalKernelWriterGuard;
use crate::protected_transaction::ProtectedAppendState;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

/// Hard resource contract for one run (spec §3.3).
pub const MAX_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const MAX_FILES_PER_RUN: usize = 128;
pub(crate) const MAX_WRITE_TRANSACTIONS: u64 = 1_000;
pub(crate) const GEN_DIR: &str = "generations";
pub(crate) const TMP_DIR: &str = "tmp";
pub(crate) const POINTER_NAME: &str = "commit.pointer";
pub(crate) const OWNER_MARKER: &str = "p33.owner";

/// The deterministic I/O fault points (spec §8). Faults are injected through
/// a controlled store handle, never by damaging the real filesystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalDurableFaultPoint {
    /// 1. Before candidate encode.
    BeforeCandidateEncode,
    /// 2. After candidate encode.
    AfterCandidateEncode,
    /// 3. Before temp create.
    BeforeTempCreate,
    /// 4. During temp write.
    DuringTempWrite,
    /// 5. Before file sync.
    BeforeFileSync,
    /// 6. File sync failure.
    FileSyncFailure,
    /// 7. Before generation rename.
    BeforeGenerationRename,
    /// 8. Generation rename failure.
    GenerationRenameFailure,
    /// 9. Before generation directory sync.
    BeforeGenerationDirSync,
    /// 10. Generation directory sync failure.
    GenerationDirSyncFailure,
    /// 11. Before commit pointer write.
    BeforePointerWrite,
    /// 12. Pointer write failure.
    PointerWriteFailure,
    /// 13. Pointer sync failure.
    PointerSyncFailure,
    /// 14. Before pointer rename.
    BeforePointerRename,
    /// 15. Pointer rename failure.
    PointerRenameFailure,
    /// 16. Before final directory sync.
    BeforeFinalDirSync,
    /// 17. Final directory sync failure.
    FinalDirSyncFailure,
    /// 18. After publish before ACK.
    AfterPublishBeforeAck,
    /// 19. ACK loss.
    AckLoss,
    /// 20. Recovery read failure.
    RecoveryReadFailure,
    /// 21. Recovery digest mismatch.
    RecoveryDigestMismatch,
    /// 22. Recovery version mismatch.
    RecoveryVersionMismatch,
}

impl LocalDurableFaultPoint {
    // Multiple distinct fault points legitimately surface the same stable
    // DLV diagnostic at the modeled I/O boundary. P43 exposes the stable
    // fault→code table to embedded gates after the V0 write engine retired.
    #[allow(clippy::match_same_arms)]
    pub fn code(self) -> DLV {
        match self {
            Self::BeforeCandidateEncode | Self::AfterCandidateEncode | Self::BeforeTempCreate => {
                DLV::CommitTempCreateFailed
            }
            Self::DuringTempWrite => DLV::CommitTempWriteFailed,
            Self::BeforeFileSync | Self::FileSyncFailure => DLV::CommitFileSyncFailed,
            Self::BeforeGenerationRename | Self::GenerationRenameFailure => {
                DLV::CommitGenerationRenameFailed
            }
            Self::BeforeGenerationDirSync | Self::GenerationDirSyncFailure => {
                DLV::CommitGenerationDirSyncFailed
            }
            Self::BeforePointerWrite | Self::PointerWriteFailure => DLV::CommitPointerWriteFailed,
            Self::PointerSyncFailure => DLV::CommitPointerSyncFailed,
            Self::BeforePointerRename | Self::PointerRenameFailure => {
                DLV::CommitPointerRenameFailed
            }
            Self::BeforeFinalDirSync | Self::FinalDirSyncFailure => DLV::CommitFinalDirSyncFailed,
            Self::AfterPublishBeforeAck | Self::AckLoss => DLV::CommitAckBeforeSync,
            Self::RecoveryReadFailure => DLV::RecoveryPointerMissing,
            Self::RecoveryDigestMismatch => DLV::SnapshotDigestMismatch,
            Self::RecoveryVersionMismatch => DLV::SnapshotUnsupportedVersion,
        }
    }
}

/// Local commit ACK stages (spec §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalCommitAckStage {
    CandidatePrepared,
    LocalCommitPointerPublished,
    LocalSyncSequenceCompleted,
    LocalCommitAckReturned,
    AckLostAfterLocalCommit,
    CommitOutcomeUnknown,
}

impl LocalCommitAckStage {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CandidatePrepared => "CANDIDATE_PREPARED",
            Self::LocalCommitPointerPublished => "LOCAL_COMMIT_POINTER_PUBLISHED",
            Self::LocalSyncSequenceCompleted => "LOCAL_SYNC_SEQUENCE_COMPLETED",
            Self::LocalCommitAckReturned => "LOCAL_COMMIT_ACK_RETURNED",
            Self::AckLostAfterLocalCommit => "ACK_LOST_AFTER_LOCAL_COMMIT",
            Self::CommitOutcomeUnknown => "COMMIT_OUTCOME_UNKNOWN",
        }
    }
}

/// The receipt returned after a fully synced local commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCommitReceipt {
    /// Store identity the commit belongs to.
    pub store_identity: String,
    /// Monotonic commit generation.
    pub generation: u64,
    /// State revision carried in the snapshot.
    pub state_revision: u64,
    /// Transaction identity the commit was bound to.
    pub transaction_identity: String,
    /// Payload integrity digest (non-HashV1).
    pub payload_digest_hex: String,
    /// The ACK stage actually reached.
    pub ack_stage: LocalCommitAckStage,
}

/// Read-only machine admission record (P33-A).
#[derive(Debug, Clone)]
pub struct LocalDurableMachineAdmission {
    pub workspace: String,
    pub filesystem: String,
    pub mount: String,
    pub sandbox_root: String,
    pub permissions: String,
    pub free_space: u64,
    pub inode_budget: u64,
    pub write_budget: u64,
    pub file_budget: usize,
    pub single_writer_contract: &'static str,
    pub allowed_syscalls: Vec<&'static str>,
    pub allowed_faults: &'static str,
    pub cleanup_policy: &'static str,
    pub approval_scope: &'static str,
    /// One of LOCAL_SANDBOX_ADMITTED / LOCAL_SANDBOX_PARTIAL / LOCAL_SANDBOX_BLOCKED.
    pub admission_verdict: &'static str,
}

/// Confines every path to the admitted sandbox: no traversal, no symlink
/// escape, no foreign owner marker.
pub(crate) fn ensure_within(root: &Path, candidate: &Path) -> Result<(), DLV> {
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

/// The restricted local file transaction store prototype.
pub struct LocalFileTransactionStorePrototype {
    root: PathBuf,
    store_identity: String,
    owner_identity: String,
    owner_fence: u64,
    generation: u64,
    state_revision: u64,
    bytes_written: u64,
    files_created: usize,
    transactions: u64,
    fault: Option<LocalDurableFaultPoint>,
}

impl LocalFileTransactionStorePrototype {
    /// Admits and opens (or creates) a sandbox. The root must already exist
    /// and be a directory; an owner marker binds it to this run.
    ///
    /// # Errors
    /// DLV sandbox/symlink/capacity violations block real file work.
    pub fn admit(
        root: impl Into<PathBuf>,
        store_identity: String,
        owner_identity: String,
        owner_fence: u64,
    ) -> Result<Self, DLV> {
        // AF-WIN-05-CLOSURE: admitting a store creates durable material (owner
        // marker plus the generation and temp directories), so the platform
        // capability contract is enforced before the first write. Without this
        // the durable entry points would refuse later at the writer guard and
        // leave an owner-bound, half-built sandbox behind — material that a
        // later run could mistake for an admitted store.
        crate::platform_authority::require_durable_execution_admission()
            .map_err(|_| DLV::SandboxRootNotApproved)?;
        let root = root.into();
        let canonical = fs::canonicalize(&root).map_err(|_| DLV::SandboxRootNotApproved)?;
        if !canonical.is_dir() {
            return Err(DLV::SandboxRootNotApproved);
        }
        let marker = canonical.join(OWNER_MARKER);
        if marker.exists() {
            let existing = fs::read_to_string(&marker).map_err(|_| DLV::SandboxOwnerMismatch)?;
            if existing.trim() != owner_identity {
                return Err(DLV::SandboxOwnerMismatch);
            }
        } else {
            fs::write(&marker, owner_identity.as_bytes())
                .map_err(|_| DLV::SandboxRootNotApproved)?;
        }
        fs::create_dir_all(canonical.join(GEN_DIR)).map_err(|_| DLV::SandboxRootNotApproved)?;
        fs::create_dir_all(canonical.join(TMP_DIR)).map_err(|_| DLV::SandboxRootNotApproved)?;
        Ok(Self {
            root: canonical,
            store_identity,
            owner_identity,
            owner_fence,
            generation: 0,
            state_revision: 0,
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

    #[allow(dead_code)]
    fn check_fault(&self, point: LocalDurableFaultPoint) -> Result<(), DLV> {
        if self.fault == Some(point) {
            Err(point.code())
        } else {
            Ok(())
        }
    }

    #[allow(dead_code)]
    fn account_bytes(&mut self, bytes: u64) -> Result<(), DLV> {
        self.bytes_written = self
            .bytes_written
            .checked_add(bytes)
            .ok_or(DLV::SandboxByteBudgetExceeded)?;
        if self.bytes_written > MAX_SANDBOX_BYTES {
            return Err(DLV::SandboxByteBudgetExceeded);
        }
        self.files_created += 1;
        if self.files_created > MAX_FILES_PER_RUN {
            return Err(DLV::SandboxFileBudgetExceeded);
        }
        Ok(())
    }

    pub(crate) fn derive_payload(state: &ProtectedAppendState) -> LocalStatePayload {
        let key = state.stream().key();
        let records: Vec<StoredRecord> = state
            .stream()
            .records()
            .iter()
            .map(StoredRecord::from)
            .collect();
        let consumed: BTreeMap<String, StoredConsumption> = state
            .ledger()
            .consumed_entries()
            .iter()
            .map(|(identity, record)| {
                let stored = StoredConsumption {
                    append_identity: record.append_identity().to_string(),
                    permit_fingerprint: record.permit_fingerprint_pub().to_string(),
                    domain_token: domain_token(record.domain()),
                    operation_id: record.operation_id().to_string(),
                    material_fingerprint: record.material_fingerprint().to_string(),
                    stream_identity: record.stream_identity().to_string(),
                    seq: record.seq().raw(),
                    generation: record.generation(),
                };
                (identity.clone(), stored)
            })
            .collect();
        LocalStatePayload {
            stream_security_boundary: key.security_boundary.clone(),
            stream_audit_category: key.audit_category.clone(),
            stream_retention_class: key.retention_class.clone(),
            records,
            consumed,
            ledger_generation: state.ledger().stored_generation(),
        }
    }

    /// Guardless protected commit (P33 legacy entry).
    ///
    /// P35 INV-P35-01/02: a protected file commit may no longer succeed without
    /// a held kernel writer lock. This symbol stays compilable for source
    /// compatibility but always fails closed with
    /// [`DLV::SandboxSingleWriterViolation`] and never creates a generation,
    /// moves a pointer, appends a protected record or returns a receipt. Use
    /// [`Self::commit_with_kernel_guard`] with an acquired
    /// [`LocalKernelWriterGuard`] instead.
    ///
    /// # Errors
    /// Always [`DLV::SandboxSingleWriterViolation`] (DLV-006) without side effects.
    pub fn commit(
        &mut self,
        _state: &ProtectedAppendState,
        _transaction_identity: &str,
    ) -> Result<LocalCommitReceipt, DLV> {
        Err(DLV::SandboxSingleWriterViolation)
    }

    /// P43 retired V0 write entry (AF-PHASE-P43-EXECUTION@1 §6).
    ///
    /// A V0 frame cannot carry a V1 genesis proof, so a V0 store can never
    /// satisfy the global store-authority contract. The symbol stays
    /// compilable for source compatibility but always fails closed with
    /// GAV-002 (surfaced through [`DLV::GlobalAuthorityEntry`]) and performs
    /// no file I/O: no generation, no pointer move, no receipt. Historical V0
    /// data stays readable through the restricted recovery/classification
    /// entries; new protected facts require a genesis-verified V1 store and
    /// [`crate::durable::LocalDurableTransactionStore::commit_with_local_store_authority`].
    ///
    /// # Errors
    /// Always GAV-002 without side effects.
    pub fn commit_with_kernel_guard(
        &mut self,
        _guard: &LocalKernelWriterGuard,
        _state: &ProtectedAppendState,
        _transaction_identity: &str,
    ) -> Result<LocalCommitReceipt, DLV> {
        Err(DLV::GlobalAuthorityEntry(
            crate::gav::GlobalAuthorityViolation::LegacyV0CommitEntryRequiresAuthority,
        ))
    }

    /// Historical V0 write engine retained only as an encoding reference; no
    /// release-reachable entry calls it after the P43 retirement.
    #[allow(dead_code)]
    fn commit_locked(
        &mut self,
        guard: &LocalKernelWriterGuard,
        state: &ProtectedAppendState,
        transaction_identity: &str,
    ) -> Result<LocalCommitReceipt, DLV> {
        self.transactions += 1;
        if self.transactions > MAX_WRITE_TRANSACTIONS {
            return Err(DLV::SandboxTransactionBudgetExceeded);
        }
        // 1-2. Encode candidate (faults before/after encode).
        self.check_fault(LocalDurableFaultPoint::BeforeCandidateEncode)?;
        let next_generation = self
            .generation
            .checked_add(1)
            .ok_or(DLV::SnapshotGenerationRegression)?;
        let next_revision = self.state_revision + 1;
        let payload = Self::derive_payload(state);
        let snapshot = LocalDurableSnapshotV0::new(
            self.store_identity.clone(),
            next_generation,
            self.owner_identity.clone(),
            self.owner_fence,
            transaction_identity.to_string(),
            next_revision,
            if self.generation == 0 {
                None
            } else {
                Some(self.generation)
            },
            payload,
        );
        self.check_fault(LocalDurableFaultPoint::AfterCandidateEncode)?;
        let bytes = snapshot.encode()?;
        let byte_len = bytes.len() as u64;
        if byte_len > crate::durable::snapshot::MAX_SNAPSHOT_BYTES as u64 {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }

        // 3-4. Private temp file.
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
            file.write_all(&bytes)
                .map_err(|_| DLV::CommitTempWriteFailed)?;
            // 5-6. Sync the candidate file.
            self.check_fault(LocalDurableFaultPoint::BeforeFileSync)?;
            self.check_fault(LocalDurableFaultPoint::FileSyncFailure)?;
            file.sync_all().map_err(|_| DLV::CommitFileSyncFailed)?;
        }
        self.account_bytes(byte_len)?;

        // 7-8. Publish immutable generation file.
        let gen_path = gen_dir.join(format!("gen-{next_generation}.snap"));
        ensure_within(&self.root, &gen_path)?;
        if gen_path.exists() {
            return Err(DLV::WouldOverwriteUnknownFile);
        }
        self.check_fault(LocalDurableFaultPoint::BeforeGenerationRename)?;
        self.check_fault(LocalDurableFaultPoint::GenerationRenameFailure)?;
        fs::rename(&tmp_path, &gen_path).map_err(|_| DLV::CommitGenerationRenameFailed)?;
        // 9-10. Sync the generation directory.
        self.check_fault(LocalDurableFaultPoint::BeforeGenerationDirSync)?;
        self.check_fault(LocalDurableFaultPoint::GenerationDirSyncFailure)?;
        sync_dir(&gen_dir).map_err(|_| DLV::CommitGenerationDirSyncFailed)?;

        // 11-13. Pointer candidate + sync.
        let pointer_tmp = tmp_dir.join(POINTER_NAME);
        let pointer_final = self.root.join(POINTER_NAME);
        ensure_within(&self.root, &pointer_tmp)?;
        ensure_within(&self.root, &pointer_final)?;
        self.check_fault(LocalDurableFaultPoint::BeforePointerWrite)?;
        self.check_fault(LocalDurableFaultPoint::PointerWriteFailure)?;
        let pointer_bytes = format!("{}\n{}\n", self.store_identity, next_generation);
        fs::write(&pointer_tmp, pointer_bytes.as_bytes())
            .map_err(|_| DLV::CommitPointerWriteFailed)?;
        self.check_fault(LocalDurableFaultPoint::PointerSyncFailure)?;
        fs::File::open(&pointer_tmp)
            .and_then(|file| file.sync_all())
            .map_err(|_| DLV::CommitPointerSyncFailed)?;

        // 14-15. Atomic pointer replacement.
        self.check_fault(LocalDurableFaultPoint::BeforePointerRename)?;
        // Validation B: revalidate the held lock object identity and fence
        // immediately before the authoritative pointer is published, closing
        // the "validate -> lose lock -> still publish" window. A replaced lock
        // file (different inode) or lost descriptor fails closed here.
        guard
            .revalidate_identity()
            .map_err(|_| DLV::SandboxSingleWriterViolation)?;
        self.check_fault(LocalDurableFaultPoint::PointerRenameFailure)?;
        fs::rename(&pointer_tmp, &pointer_final).map_err(|_| DLV::CommitPointerRenameFailed)?;
        // 16-17. Final directory sync.
        self.check_fault(LocalDurableFaultPoint::BeforeFinalDirSync)?;
        self.check_fault(LocalDurableFaultPoint::FinalDirSyncFailure)?;
        sync_dir(&self.root).map_err(|_| DLV::CommitFinalDirSyncFailed)?;

        // 18-19. Publish happened before ACK; ACK-loss leaves the commit intact.
        self.check_fault(LocalDurableFaultPoint::AfterPublishBeforeAck)?;
        let ack_stage = if self.fault == Some(LocalDurableFaultPoint::AckLoss) {
            LocalCommitAckStage::AckLostAfterLocalCommit
        } else {
            LocalCommitAckStage::LocalCommitAckReturned
        };

        // Commit is durable: advance in-memory bookkeeping only after sync.
        self.generation = next_generation;
        self.state_revision = next_revision;
        Ok(LocalCommitReceipt {
            store_identity: self.store_identity.clone(),
            generation: next_generation,
            state_revision: next_revision,
            transaction_identity: transaction_identity.to_string(),
            payload_digest_hex: snapshot.payload_digest_hex.clone(),
            ack_stage,
        })
    }

    /// Legacy recovery entry (P40 retired).
    ///
    /// The symbol is retained for source compatibility (INV-P40-05) but its
    /// lock-free protected-recovery success behaviour is retired. A sandbox
    /// without a committed pointer still returns the observational
    /// empty/prepared verdict, which carries no state and is not an
    /// initialization authority. Once a committed pointer exists, the entry
    /// fails closed with EBV-002 (surfaced through
    /// [`DLV::LegacyBootstrapEntry`]) without reading the generation lock-free;
    /// an authoritative current-head recovery must go through
    /// [`crate::durable::protected_bootstrap`] under a shared reader guard.
    /// Authority-free structural classification stays available through
    /// [`crate::durable::classify_v0_static`].
    ///
    /// # Errors
    /// [`DLV::LegacyBootstrapEntry`] carrying EBV-002 whenever a committed
    /// current head is present; sandbox containment failures keep their
    /// historical DLV code.
    pub fn open(
        root: impl Into<PathBuf>,
        _store_identity: &str,
    ) -> Result<LocalRecoveryOutcome, DLV> {
        let root = root.into();
        let canonical = fs::canonicalize(&root).map_err(|_| DLV::SandboxRootNotApproved)?;
        let pointer = canonical.join(POINTER_NAME);
        ensure_within(&canonical, &pointer)?;
        if !pointer.exists() {
            // Observational only: no committed head, no reconstructed state.
            // This is never a safe-to-initialize authority (EBV-018/021).
            let has_candidates =
                fs::read_dir(canonical.join(TMP_DIR)).is_ok_and(|mut iter| iter.next().is_some());
            let verdict = if has_candidates {
                LocalRecoveryVerdict::PreparedOnly
            } else {
                LocalRecoveryVerdict::NotCommittedWithEvidence
            };
            return Ok(LocalRecoveryOutcome {
                verdict,
                diagnostic: None,
                state: None,
                generation: None,
            });
        }
        // A committed current head exists: the lock-free legacy entry is retired.
        Err(DLV::LegacyBootstrapEntry(
            crate::ebv::EntryBootstrapViolation::LegacyV0OpenUnguardedRejected,
        ))
    }

    /// Read-only admission facts for the machine-admission artifact.
    pub fn admission_record(
        root: &Path,
        filesystem: String,
        mount: String,
        free_space: u64,
        inode_budget: u64,
    ) -> LocalDurableMachineAdmission {
        LocalDurableMachineAdmission {
            workspace: std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("<unknown>"))
                .display()
                .to_string(),
            filesystem,
            mount,
            sandbox_root: root.display().to_string(),
            permissions: "owner rwx; contained under target experiment area".to_string(),
            free_space,
            inode_budget,
            write_budget: MAX_SANDBOX_BYTES,
            file_budget: MAX_FILES_PER_RUN,
            single_writer_contract: "one non-Sync LocalFileTransactionStorePrototype per sandbox",
            allowed_syscalls: vec!["create", "write", "fsync", "rename", "read", "mkdir"],
            allowed_faults: "deterministic LocalDurableFaultPoint only; no real damage",
            cleanup_policy: "per-file ownership-verified removal inside the sandbox",
            approval_scope: "RESTRICTED_LOCAL_FILE_EXPERIMENT",
            admission_verdict: "LOCAL_SANDBOX_ADMITTED",
        }
    }

    /// Current committed generation.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    // P44 closure (AF-PHASE-P44-EXECUTION@1 §6): the P43
    // `publish_historical_v0_fixture` inherent method was a `pub`,
    // unguarded persistent writer reachable by any release dependent (the
    // TEST_ONLY doc label was not access control; see the P44 fixture
    // reachability addendum). It was removed from the release library. Pure
    // V0 frame encoding now lives in `durable::legacy_format`, and the only
    // file-writing recipe lives in the separate, unpublishable
    // `af-audit-runtime-testkit` crate. An external attempt to name this
    // method now fails at compile time with E0599.
}

pub(crate) fn sync_dir(path: &Path) -> std::io::Result<()> {
    fs::File::open(path)?.sync_all()
}

/// Free-function form of the V0 payload derivation so the P36 V1 store and
/// snapshot V1 codec derive the exact same protected-state bytes.
pub(crate) fn payload_for_state(
    state: &ProtectedAppendState,
) -> crate::durable::snapshot::LocalStatePayload {
    LocalFileTransactionStorePrototype::derive_payload(state)
}

/// Linearized cleanup entry (AF-PHASE-P46-EXECUTION@1 §7/§9).
///
/// This is the full P46 contract: after the owner check it enters the shared
/// `writer.lock` exclusion domain before enumerating a single directory entry,
/// so a cooperating committer, genesis initializer or maintenance pass cannot
/// be mid-publication while cleanup inspects the store. A contended domain
/// defers with [`crate::cmv::CleanupMutationViolation::CleanupContendedWithActiveWriter`]
/// (CMV-017) and zero mutation. The P45 provenance gate, protected-inode set,
/// hardlink alias guard and per-unlink identity revalidation all run while the
/// domain is held. The returned [`crate::durable::CleanupLinearizationOutcome`]
/// distinguishes `NO_CANDIDATES` from `CLEANUP_COMPLETED` and never certifies
/// store health or recovery (INV-P46-06).
///
/// # Errors
/// Owner, contention, provenance, identity or containment failures surface
/// through the existing DLV/CPV/CMV vocabulary; every error path is
/// fail-closed with zero removals.
pub fn safe_cleanup_linearized(
    root: impl AsRef<Path>,
    owner_identity: &str,
) -> Result<crate::durable::CleanupLinearizationOutcome, DLV> {
    let root = fs::canonicalize(root.as_ref()).map_err(|_| DLV::SandboxRootNotApproved)?;
    let marker = root.join(OWNER_MARKER);
    let owner = fs::read_to_string(&marker).map_err(|_| DLV::SandboxOwnerMismatch)?;
    if owner.trim() != owner_identity {
        return Err(DLV::SandboxOwnerMismatch);
    }

    // P46: enter the shared exclusion domain before any observation. A held
    // writer domain defers cleanup; an absent lock object is an explicit
    // no-cooperative-writer observation and creates nothing.
    let exclusion = crate::durable::CleanupExclusionGuard::try_acquire(&root)?;
    let lock_observation = exclusion.observation();

    // Idempotent no-op: when no removable candidate exists there is no
    // deletion to authorize, so a previously cleaned store (empty
    // generations/tmp directories) stays a safe repeated cleanup instead of
    // looking like interrupted publication. The distinction is preserved in
    // the outcome rather than collapsed into an unqualified OK.
    let mut candidate_count = 0usize;
    for directory in [root.join(GEN_DIR), root.join(TMP_DIR)] {
        if let Ok(entries) = fs::read_dir(&directory) {
            candidate_count += entries.flatten().count();
        }
    }
    if candidate_count == 0 {
        return Ok(crate::durable::CleanupLinearizationOutcome::no_candidates(
            lock_observation,
            candidate_count,
        ));
    }

    // P45: provenance gate. Any class without cleanup authorization fails
    // closed before a single directory entry is touched.
    let report = crate::durable::classify_store_provenance(&root, owner_identity)?;
    if !report.cleanup_authorized() {
        return Err(DLV::CleanupProvenanceEntry(report.diagnostic()));
    }
    let classification = report.classification();
    let v1_lineage = classification == crate::durable::StoreProvenance::VerifiedGenesisV1Store;
    let protected_head = if v1_lineage {
        report.pointer_generation()
    } else {
        None
    };

    // P45 UB-08: record the protected object identities so a hardlink alias
    // cannot reach a genesis/head inode through a removable-looking name.
    let mut protected_identities: Vec<crate::durable::FileIdentity> = Vec::new();
    if v1_lineage {
        for protected in [
            Some(root.join(GEN_DIR).join("gen-1.snap")),
            protected_head
                .map(|generation| root.join(GEN_DIR).join(format!("gen-{generation}.snap"))),
        ]
        .into_iter()
        .flatten()
        {
            if let Ok(identity) = crate::durable::identity_of(&protected) {
                protected_identities.push(identity);
            }
        }
    }

    let mut removed: Vec<String> = Vec::new();
    for directory in [root.join(GEN_DIR), root.join(TMP_DIR)] {
        ensure_within(&root, &directory)?;
        if !directory.exists() {
            continue;
        }
        // P46: the held exclusion domain must still name the same lock object
        // at execute time, and P45 pins the parent-directory identity at the
        // start of each cleanup pass. Every unlink must still observe this
        // same parent; a swap during iteration fails closed even though each
        // candidate's own identity is captured only when it is reached.
        exclusion.revalidate_identity()?;
        let parent_baseline = crate::durable::identity_of(&directory);
        let is_generation_dir = directory.file_name().is_some_and(|name| name == GEN_DIR);
        for entry in fs::read_dir(&directory).map_err(|_| DLV::PathEscapesSandbox)? {
            let entry = entry.map_err(|_| DLV::PathEscapesSandbox)?;
            let path = entry.path();
            ensure_within(&root, &path)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if is_generation_dir {
                // Unexplained names are never cleanup material; only strict
                // gen-N.snap entries can be considered, and unknown entries
                // already forced an UnknownProvenance classification above.
                let Some(generation) = name
                    .strip_prefix("gen-")
                    .and_then(|rest| rest.strip_suffix(".snap"))
                    .and_then(|value| value.parse::<u64>().ok())
                else {
                    continue;
                };
                if v1_lineage {
                    // The unique genesis proof is permanent in every layout.
                    if generation == 1 {
                        continue;
                    }
                    // The current disk head cannot be cleaned away outside the
                    // maintenance contract.
                    if Some(generation) == protected_head {
                        continue;
                    }
                }
            }
            if entry
                .file_type()
                .map_err(|_| DLV::PathEscapesSandbox)?
                .is_file()
            {
                // P45: revalidate the current file and parent-directory
                // identity immediately before the unlink. A replaced inode,
                // symlink swap or moved parent fails closed (CPV-027..029).
                let planned = crate::durable::identity::PlannedIdentity::capture(&path)
                    .map_err(|_| DLV::PathEscapesSandbox)?;
                if v1_lineage && protected_identities.contains(&planned.file_identity) {
                    return Err(DLV::CleanupProvenanceEntry(
                        crate::cpv::CleanupProvenanceViolation::HardlinkAliasDetectedRejected,
                    ));
                }
                if let Ok(baseline) = &parent_baseline
                    && planned.parent_identity != *baseline
                {
                    return Err(DLV::CleanupProvenanceEntry(
                        crate::cpv::CleanupProvenanceViolation::ParentDirectoryInodeChangedRejected,
                    ));
                }
                crate::durable::identity::revalidate_candidate(&root, &planned)?;
                fs::remove_file(&path).map_err(|_| DLV::PathEscapesSandbox)?;
                let relative = path.strip_prefix(&root).map_or_else(
                    |_| name.into_owned(),
                    |rest| rest.to_string_lossy().into_owned(),
                );
                removed.push(relative);
            }
        }
    }
    Ok(crate::durable::CleanupLinearizationOutcome::completed(
        lock_observation,
        candidate_count,
        removed,
        classification.as_str().to_string(),
    ))
}

/// Removes only files this run owns inside the sandbox, after ownership,
/// exclusion-domain, provenance, containment and current-identity checks. It
/// never performs a broad recursive delete.
///
/// P46 closure (AF-PHASE-P46-EXECUTION@1 §7): this compatibility wrapper now
/// delegates to [`safe_cleanup_linearized`], so the historical lock-free
/// deletion bypass no longer exists — every removal happens inside the shared
/// `writer.lock` exclusion domain. The signature stays
/// `Result<(), DLV>` for the P33/P45 callers; use the linearized entry when
/// the `NO_CANDIDATES` versus `CLEANUP_COMPLETED` distinction or the lock
/// observation is needed.
///
/// P45 closure (AF-PHASE-P45-EXECUTION@1 §6/§7, INV-P45-01..05): an
/// affirmative [`crate::durable::classify_store_provenance`] verdict is a
/// precondition for any removal. A missing, truncated, magic-only, corrupted
/// or identity-conflicting generation-1, a partial genesis, foreign material
/// or unknown provenance all fail closed with a CPV diagnostic and zero
/// removals — format recognition failure is never treated as legacy V0. On a
/// verified V1 genesis-lineage store the generation-1 proof and the current
/// pointer-referenced head remain non-removable here (the maintenance engine
/// owns protected reclamation and refuses gen-1 unlinks with GAV-026). A
/// verified legacy V0 store retains the approved P33 owned-cleanup
/// semantics. Immediately before each unlink the candidate's file and parent
/// directory `(device, inode)` identities are revalidated, closing
/// cooperative replacement races; hostile same-UID races remain a documented
/// non-claim (CPV-054, CMV-054). The pointer, owner marker and lock object
/// are outside the cleaned directories in every layout.
pub fn safe_cleanup(root: impl AsRef<Path>, owner_identity: &str) -> Result<(), DLV> {
    safe_cleanup_linearized(root, owner_identity).map(|_| ())
}

// Keep the ledger import used for type documentation of the single-owner payload.
#[allow(dead_code)]
fn _assert_ledger_type(ledger: &PermitConsumptionLedger) -> usize {
    ledger.len()
}
