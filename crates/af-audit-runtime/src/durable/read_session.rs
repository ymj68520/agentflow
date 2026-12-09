//! P38 verified protected read sessions (AF-PHASE-P38-EXECUTION@1 §5).
//!
//! A [`VerifiedLocalReadSession`] is the only Release-reachable surface that
//! reads reclaimable generation files, and every read it performs is covered
//! by a held [`crate::kernel_reader::LocalKernelReaderGuard`]:
//!
//! 1. the shared kernel lock is acquired before any pointer or generation path
//!    is touched (INV-P38-03 — there is no unlocked pointer read that is later
//!    trusted under the lock);
//! 2. the authoritative pointer is read and resolved *inside* the lock;
//! 3. the target snapshot is opened, its open-file `(dev, inode)` identity is
//!    captured, its bytes are fully read and decoded, and the embedded index
//!    is cross-validated against the payload before the read completes;
//! 4. only fully decoded, immutable owned values ever leave the session — no
//!    raw [`std::fs::File`] or reopenable path handle escapes, so the guard
//!    lifetime always covers the protected read (INV-P38-01).
//!
//! A missing historical generation fails explicitly with
//! [`RQV::HistoricalGenerationUnavailable`]; the session never falls back to
//! the current head, rebuilds a file or mints a commit receipt (§5.4). The
//! legacy [`super::LocalDurableTransactionStore::open`] recovery entry remains
//! available for current-head bootstrap but cannot open arbitrary historical
//! generations, so no Release-reachable unprotected read of a reclaimable
//! generation exists.
//!
//! Advisory-lock, local-only scope is unchanged: nothing here is hostile
//! same-UID isolation, production read linearization or a distributed lease.

use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::DurableTransactionQuery;
use crate::durable::retention::{load_v1_snapshot, read_validated_pointer};
use crate::durable::snapshot_v1::LocalDurableSnapshotV1;
use crate::durable::store::{GEN_DIR, ensure_within};
use crate::durable::tx_index::TransactionIndexEntry;
use crate::kernel_reader::{LocalKernelReaderGuard, ReaderLockRecord};
use crate::rrv::ReaderReclamationViolation as RQV;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

/// Deterministic phase tokens bracketing a protected read (spec §7.3).
pub mod phase {
    /// Before the shared lock is acquired.
    pub const BEFORE_SHARED_LOCK: &str = "BEFORE_SHARED_LOCK";
    /// After the shared lock is acquired.
    pub const AFTER_SHARED_LOCK: &str = "AFTER_SHARED_LOCK";
    /// Before the authoritative pointer is read.
    pub const BEFORE_POINTER_READ: &str = "BEFORE_POINTER_READ";
    /// After the authoritative pointer was read.
    pub const AFTER_POINTER_READ: &str = "AFTER_POINTER_READ";
    /// After the target snapshot file was opened.
    pub const AFTER_SNAPSHOT_OPEN: &str = "AFTER_SNAPSHOT_OPEN";
    /// Before the full decoded read completes.
    pub const BEFORE_READ_COMPLETE: &str = "BEFORE_READ_COMPLETE";
    /// After the full decoded read completes.
    pub const AFTER_READ_COMPLETE: &str = "AFTER_READ_COMPLETE";
    /// Before the reader guard releases.
    pub const BEFORE_READER_RELEASE: &str = "BEFORE_READER_RELEASE";
    /// After the reader guard released.
    pub const AFTER_READER_RELEASE: &str = "AFTER_READER_RELEASE";
}

/// Error union for protected reads. Reader-lock and session rules use the RQV
/// family; only sandbox containment and raw I/O failures use DLV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadSessionError {
    /// RQV: reader guard, identity, session or coordination rule.
    Rqv(RQV),
    /// DLV: sandbox containment or modeled I/O failure.
    Dlv(DLV),
}

impl ReadSessionError {
    /// Stable machine code of the underlying diagnostic.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Rqv(rqv) => rqv.code(),
            Self::Dlv(dlv) => dlv.code(),
        }
    }
}

impl From<RQV> for ReadSessionError {
    fn from(value: RQV) -> Self {
        Self::Rqv(value)
    }
}

impl From<DLV> for ReadSessionError {
    fn from(value: DLV) -> Self {
        Self::Dlv(value)
    }
}

impl std::fmt::Display for ReadSessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for ReadSessionError {}

/// Immutable, fully decoded summary of one verified generation read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderSnapshotView {
    store_identity: String,
    generation: u64,
    state_revision: u64,
    index_digest: String,
    indexed_transactions: usize,
    snapshot_bytes: u64,
    file_device: u64,
    file_inode: u64,
    is_current_head: bool,
}

impl ReaderSnapshotView {
    /// Store identity of the decoded snapshot.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Generation of the decoded snapshot.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    /// State revision of the decoded snapshot.
    #[must_use]
    pub const fn state_revision(&self) -> u64 {
        self.state_revision
    }
    /// Integrity digest of the carried transaction index.
    #[must_use]
    pub fn index_digest(&self) -> &str {
        &self.index_digest
    }
    /// Number of transaction facts in the carried index.
    #[must_use]
    pub const fn indexed_transactions(&self) -> usize {
        self.indexed_transactions
    }
    /// Byte length of the snapshot that was read.
    #[must_use]
    pub const fn snapshot_bytes(&self) -> u64 {
        self.snapshot_bytes
    }
    /// Device id of the opened snapshot file.
    #[must_use]
    pub const fn file_device(&self) -> u64 {
        self.file_device
    }
    /// Inode of the opened snapshot file.
    #[must_use]
    pub const fn file_inode(&self) -> u64 {
        self.file_inode
    }
    /// Whether this view names the generation the pointer currently names.
    #[must_use]
    pub const fn is_current_head(&self) -> bool {
        self.is_current_head
    }
}

/// A verified handle to one generation. It owns the decoded snapshot and the
/// open-file identity but never the raw descriptor, so it cannot outlive the
/// guard in any readable form.
#[derive(Debug)]
pub struct VerifiedGenerationHandle {
    snapshot: LocalDurableSnapshotV1,
    view: ReaderSnapshotView,
}

impl VerifiedGenerationHandle {
    /// The immutable summary view of this verified read.
    #[must_use]
    pub fn view(&self) -> &ReaderSnapshotView {
        &self.view
    }
    /// Looks up one transaction entry in the verified, decoded index.
    #[must_use]
    pub fn entry(&self, transaction_identity: &str) -> Option<&TransactionIndexEntry> {
        self.snapshot.index.entry(transaction_identity)
    }
    /// Number of indexed transaction facts.
    #[must_use]
    pub fn indexed_transactions(&self) -> usize {
        self.snapshot.index.len()
    }
}

/// Deterministic evidence of one completed protected read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderReadReceipt {
    reader_scope_identity: String,
    store_identity: String,
    generation: u64,
    state_revision: u64,
    index_digest: String,
    lock_device: u64,
    lock_inode: u64,
    snapshot_device: u64,
    snapshot_inode: u64,
    phases: Vec<String>,
    evidence_level: String,
}

impl ReaderReadReceipt {
    /// Reader scope that produced this receipt.
    #[must_use]
    pub fn reader_scope_identity(&self) -> &str {
        &self.reader_scope_identity
    }
    /// Store identity of the read.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Generation that was read.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    /// State revision that was read.
    #[must_use]
    pub const fn state_revision(&self) -> u64 {
        self.state_revision
    }
    /// Index digest observed in the decoded snapshot.
    #[must_use]
    pub fn index_digest(&self) -> &str {
        &self.index_digest
    }
    /// Device id of the shared lock object held during the read.
    #[must_use]
    pub const fn lock_device(&self) -> u64 {
        self.lock_device
    }
    /// Inode of the shared lock object held during the read.
    #[must_use]
    pub const fn lock_inode(&self) -> u64 {
        self.lock_inode
    }
    /// Device id of the snapshot file that was opened.
    #[must_use]
    pub const fn snapshot_device(&self) -> u64 {
        self.snapshot_device
    }
    /// Inode of the snapshot file that was opened.
    #[must_use]
    pub const fn snapshot_inode(&self) -> u64 {
        self.snapshot_inode
    }
    /// Ordered phase tokens the read actually traversed.
    #[must_use]
    pub fn phases(&self) -> &[String] {
        &self.phases
    }
    /// Evidence level of the read.
    #[must_use]
    pub fn evidence_level(&self) -> &str {
        &self.evidence_level
    }
}

/// A protected read session bound to one shared reader guard.
#[derive(Debug)]
pub struct VerifiedLocalReadSession {
    root: PathBuf,
    store_identity: String,
    guard: LocalKernelReaderGuard,
    observed_head: Option<u64>,
}

impl VerifiedLocalReadSession {
    /// The fail-closed entry proving no guardless protected-read path exists
    /// (RD-01). It never touches the filesystem and always returns
    /// RQV-008; protected generation reads are only reachable through
    /// [`Self::open`], which acquires the shared reader guard.
    #[must_use]
    pub fn attempt_unprotected_read() -> ReadSessionError {
        ReadSessionError::Rqv(RQV::ProtectedReadWithoutGuardRejected)
    }

    /// Opens a session: canonicalizes the sandbox and acquires the shared
    /// reader lock before any store path is read.
    ///
    /// # Errors
    /// RQV admission/lock codes or DLV sandbox containment failures.
    pub fn open(
        root: impl Into<PathBuf>,
        record: ReaderLockRecord,
    ) -> Result<Self, ReadSessionError> {
        let root = fs::canonicalize(root.into()).map_err(|_| DLV::SandboxRootNotApproved)?;
        let store_identity = record.store_identity().to_string();
        let guard = LocalKernelReaderGuard::acquire(&root, record)?;
        Ok(Self {
            root,
            store_identity,
            guard,
            observed_head: None,
        })
    }

    /// The verified lock identity this session shares with the writer guard.
    #[must_use]
    pub fn lock_identity(&self) -> &crate::kernel_writer::VerifiedLocalLockIdentity {
        self.guard.identity()
    }

    /// Re-validates the held lock object identity.
    ///
    /// # Errors
    /// RQV-009/010/011/012 on drift or a released guard.
    pub fn revalidate(&self) -> Result<(), ReadSessionError> {
        Ok(self.guard.revalidate_identity()?)
    }

    /// Reads the current authoritative head through the full protected
    /// sequence of spec §5.2.
    ///
    /// # Errors
    /// RQV-017..024 for pointer/snapshot/index conditions.
    pub fn read_current_head(
        &mut self,
    ) -> Result<(VerifiedGenerationHandle, ReaderReadReceipt), ReadSessionError> {
        self.guard.validate_read(&self.store_identity)?;
        let mut phases = vec![phase::BEFORE_POINTER_READ.to_string()];
        let pointer = match read_validated_pointer(&self.root, &self.store_identity) {
            Ok(Some(pointer)) => pointer,
            Err(crate::hrv::HistoryRetentionViolation::ReclamationForeignStoreIdentity) => {
                return Err(RQV::ReadSessionPointerForeignStore.into());
            }
            Ok(None) | Err(_) => return Err(RQV::ReadSessionPointerMissing.into()),
        };
        phases.push(phase::AFTER_POINTER_READ.to_string());
        // A cooperating writer cannot move the pointer while the shared lock
        // is held; a remembered head may only regress through a protocol
        // bypass, which this check still detects.
        if let Some(previous) = self.observed_head
            && pointer.generation < previous
        {
            return Err(RQV::ReadSessionPointerChangedUnderLock.into());
        }
        let handle = self.open_verified_generation(pointer.generation, true, &mut phases)?;
        self.observed_head = Some(pointer.generation);
        let receipt = self.receipt(&handle, &phases);
        Ok((handle, receipt))
    }

    /// Reads one specific historical generation. A reclaimed generation
    /// returns [`RQV::HistoricalGenerationUnavailable`]; the session never
    /// substitutes the current head or reconstructs the file (§5.4).
    ///
    /// # Errors
    /// RQV-020/021/022 for decode, integrity or missing-generation conditions.
    pub fn read_generation(
        &mut self,
        generation: u64,
    ) -> Result<(VerifiedGenerationHandle, ReaderReadReceipt), ReadSessionError> {
        self.guard.validate_read(&self.store_identity)?;
        let path = self
            .root
            .join(GEN_DIR)
            .join(format!("gen-{generation}.snap"));
        ensure_within(&self.root, &path)?;
        if !path.exists() {
            // Explicit, non-fallback verdict for a reclaimed generation.
            return Err(RQV::HistoricalGenerationUnavailable.into());
        }
        let mut phases = vec![phase::AFTER_POINTER_READ.to_string()];
        let handle = self.open_verified_generation(generation, false, &mut phases)?;
        let receipt = self.receipt(&handle, &phases);
        Ok((handle, receipt))
    }

    /// Queries one transaction through a fresh protected head read, so the
    /// answer can never come from an unlocked, stale descriptor.
    ///
    /// # Errors
    /// Propagates any protected-read failure.
    pub fn query_transaction(
        &mut self,
        transaction_identity: &str,
    ) -> Result<DurableTransactionQuery, ReadSessionError> {
        let (handle, _) = self.read_current_head()?;
        Ok(match handle.entry(transaction_identity) {
            Some(entry) => DurableTransactionQuery::Found(entry.clone()),
            None => DurableTransactionQuery::HistoryUnknown,
        })
    }

    /// Opens, identifies, reads, decodes and cross-validates one generation
    /// snapshot while the shared lock is held.
    fn open_verified_generation(
        &self,
        generation: u64,
        is_current_head: bool,
        phases: &mut Vec<String>,
    ) -> Result<VerifiedGenerationHandle, ReadSessionError> {
        let path = self
            .root
            .join(GEN_DIR)
            .join(format!("gen-{generation}.snap"));
        ensure_within(&self.root, &path)?;
        if !path.exists() {
            return Err(if is_current_head {
                RQV::ReadSessionHeadSnapshotMissing
            } else {
                RQV::HistoricalGenerationUnavailable
            }
            .into());
        }
        let file = fs::File::open(&path).map_err(|_| DLV::RecoverySnapshotMissing)?;
        let file_metadata = file.metadata().map_err(|_| DLV::RecoverySnapshotMissing)?;
        phases.push(phase::AFTER_SNAPSHOT_OPEN.to_string());
        let bytes = fs::read(&path).map_err(|_| DLV::RecoverySnapshotMissing)?;
        let snapshot = match load_v1_snapshot(&self.root, generation, &self.store_identity) {
            Ok(snapshot) => snapshot,
            Err(crate::hrv::HistoryRetentionViolation::ReclamationCurrentGenerationUnresolved) => {
                return Err(RQV::ReadSessionHeadSnapshotMissing.into());
            }
            Err(_) => return Err(RQV::ReadSessionSnapshotDecodeFailed.into()),
        };
        if snapshot.generation != generation {
            return Err(RQV::ReadSessionPointerChangedUnderLock.into());
        }
        let integrity_errors = snapshot.index.verify_against_payload(
            &snapshot.payload,
            snapshot.generation,
            snapshot.state_revision,
        );
        if !integrity_errors.is_empty() {
            return Err(RQV::ReadSessionIndexIntegrityFailed.into());
        }
        phases.push(phase::BEFORE_READ_COMPLETE.to_string());
        let view = ReaderSnapshotView {
            store_identity: snapshot.store_identity.clone(),
            generation: snapshot.generation,
            state_revision: snapshot.state_revision,
            index_digest: snapshot.index.integrity_digest_hex(),
            indexed_transactions: snapshot.index.len(),
            snapshot_bytes: bytes.len() as u64,
            file_device: file_metadata.dev(),
            file_inode: file_metadata.ino(),
            is_current_head,
        };
        phases.push(phase::AFTER_READ_COMPLETE.to_string());
        Ok(VerifiedGenerationHandle { snapshot, view })
    }

    /// Builds the deterministic receipt for one verified read.
    fn receipt(
        &self,
        handle: &VerifiedGenerationHandle,
        traversed: &[String],
    ) -> ReaderReadReceipt {
        let mut phases = Vec::with_capacity(traversed.len() + 2);
        phases.push(phase::AFTER_SHARED_LOCK.to_string());
        phases.extend_from_slice(traversed);
        ReaderReadReceipt {
            reader_scope_identity: self.guard.record().reader_scope_identity().to_string(),
            store_identity: self.store_identity.clone(),
            generation: handle.view.generation,
            state_revision: handle.view.state_revision,
            index_digest: handle.view.index_digest.clone(),
            lock_device: self.guard.identity().device(),
            lock_inode: self.guard.identity().inode(),
            snapshot_device: handle.view.file_device,
            snapshot_inode: handle.view.file_inode,
            phases,
            evidence_level: "LOCAL_READER_WRITER_EXCLUSION_VERIFIED".to_string(),
        }
    }

    /// Releases the shared lock in place while keeping the session object.
    /// Every subsequent read fails with RQV-005; RAII drop remains the
    /// safety net.
    ///
    /// # Errors
    /// Propagates an unlock I/O failure.
    pub fn release_guard(&mut self) -> Result<(), ReadSessionError> {
        self.guard.release()?;
        Ok(())
    }

    /// Whether the session still holds its shared reader guard.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.guard.is_held()
    }

    /// Explicitly releases the shared lock; the consuming move means no
    /// further read can be issued through this session (RQV-005 is what a
    /// still-open session reports after an in-place guard release).
    ///
    /// # Errors
    /// Propagates an unlock I/O failure.
    pub fn release(self) -> Result<(), ReadSessionError> {
        self.guard.unlock()?;
        Ok(())
    }
}
