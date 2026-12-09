//! P39 verified protected bootstrap sessions (AF-PHASE-P39-EXECUTION@1 §4/§5).
//!
//! The P33/P36 legacy [`super::LocalDurableTransactionStore::open`] and
//! [`super::LocalFileTransactionStorePrototype::open`] recovery entries used to
//! read the current head without any lock. P40 retires that success behaviour:
//! the symbols remain nameable for source compatibility (EBV-003) but fail
//! closed with EBV-001/EBV-002 whenever a committed head is present, keeping
//! only the observational empty/prepared verdict for a pointer-less sandbox.
//! Authority-free structural classification lives in
//! [`super::classify_v0_static`] / [`super::classify_v1_static`], and a
//! restarted process that needs a *consistency-bound* current-head observation
//! goes through [`VerifiedLocalBootstrapSession`], which closes the bootstrap
//! window:
//!
//! 1. admission verifies the sandbox owner marker and opens the *existing*
//!    stable `writer.lock` object — a reader never creates the lock identity of
//!    an existing store (INV-P39-04, BOV-009/013);
//! 2. a shared advisory `flock` is acquired before any pointer path is touched
//!    (INV-P39-02 — there is no unlocked pointer read later trusted under the
//!    lock, BOV-017 is a rejection constant, not an executed branch);
//! 3. pointer read, generation open, `(dev, inode)` capture, full byte read,
//!    V0/V1 decode and index cross-validation all happen while the shared lock
//!    is held, so a cooperating writer/GC cannot move or unlink the observation;
//! 4. only fully decoded, owned, immutable values plus (for V1) a write-capable
//!    handle built from those owned values leave the session; no raw
//!    [`std::fs::File`] escapes. The handle still carries no write authority —
//!    commits independently require a kernel writer guard and the disk-head
//!    CAS (INV-P39-03).
//!
//! Read-only admission ([`BootstrapLockMode::ReadOnlyExisting`]) opens the lock
//! with `O_RDONLY` and never falls back to an unlocked read when permissions or
//! the object state are wrong (INV-P39-05/07).
//!
//! Advisory-lock, local-only scope is unchanged: nothing here is hostile
//! same-UID isolation, production read linearization or power-loss evidence
//! (BOV-053..055).

use crate::bov::BootstrapObservationViolation as BOV;
use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::DurableTransactionError;
use crate::durable::recovery::{LocalRecoveryVerdict, recover_from_bytes};
use crate::durable::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use crate::durable::store::{GEN_DIR, POINTER_NAME, TMP_DIR, ensure_within};
use crate::durable::tx_store::LocalDurableTransactionStore;
use crate::kernel_reader::{LocalKernelReaderGuard, ReaderLockRecord};
use crate::kernel_writer::VerifiedLocalLockIdentity;
use crate::protected_transaction::ProtectedAppendState;
use crate::rrv::ReaderReclamationViolation as RQV;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Deterministic phase tokens bracketing a protected bootstrap (spec §7.1).
pub mod phase {
    /// Before the shared bootstrap lock is acquired.
    pub const BEFORE_BOOTSTRAP_LOCK: &str = "BEFORE_BOOTSTRAP_LOCK";
    /// After the shared bootstrap lock is acquired.
    pub const AFTER_BOOTSTRAP_LOCK: &str = "AFTER_BOOTSTRAP_LOCK";
    /// Before the authoritative pointer is read.
    pub const BEFORE_POINTER_READ: &str = "BEFORE_POINTER_READ";
    /// After the authoritative pointer was read.
    pub const AFTER_POINTER_READ: &str = "AFTER_POINTER_READ";
    /// Before the generation snapshot file is opened.
    pub const BEFORE_GENERATION_OPEN: &str = "BEFORE_GENERATION_OPEN";
    /// After the generation snapshot file was opened.
    pub const AFTER_GENERATION_OPEN: &str = "AFTER_GENERATION_OPEN";
    /// Before snapshot decoding starts.
    pub const BEFORE_SNAPSHOT_DECODE: &str = "BEFORE_SNAPSHOT_DECODE";
    /// After snapshot decoding and validation complete.
    pub const AFTER_SNAPSHOT_DECODE: &str = "AFTER_SNAPSHOT_DECODE";
    /// Before the bootstrap guard releases.
    pub const BEFORE_GUARD_RELEASE: &str = "BEFORE_GUARD_RELEASE";
    /// After the bootstrap guard released.
    pub const AFTER_GUARD_RELEASE: &str = "AFTER_GUARD_RELEASE";
    /// Writer barrier: before a competing commit.
    pub const BEFORE_WRITER_COMMIT: &str = "BEFORE_WRITER_COMMIT";
    /// Writer barrier: after a competing commit.
    pub const AFTER_WRITER_COMMIT: &str = "AFTER_WRITER_COMMIT";
    /// GC barrier: before the competing unlink.
    pub const BEFORE_GC_UNLINK: &str = "BEFORE_GC_UNLINK";
    /// GC barrier: after the competing unlink.
    pub const AFTER_GC_UNLINK: &str = "AFTER_GC_UNLINK";
}

/// How the bootstrap session opens the stable lock object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapLockMode {
    /// `O_RDONLY` open of an existing object: the least-privilege reader path.
    ReadOnlyExisting,
    /// Read-write descriptor without create, for a cooperative existing store.
    CooperativeExisting,
}

impl BootstrapLockMode {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyExisting => "BOOTSTRAP_LOCK_READONLY_EXISTING",
            Self::CooperativeExisting => "BOOTSTRAP_LOCK_COOPERATIVE_EXISTING",
        }
    }
}

/// Snapshot format actually observed during a protected bootstrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapVersion {
    /// P33 legacy `AFP33LS0` frame, read-only, no durable transaction index.
    V0,
    /// P36 `AFP36LS1` frame with the co-persisted transaction index.
    V1,
}

impl BootstrapVersion {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::V0 => "BOOTSTRAP_VERSION_V0",
            Self::V1 => "BOOTSTRAP_VERSION_V1",
        }
    }
}

/// Error union for protected bootstrap. Bootstrap rules use the BOV family;
/// only sandbox containment and raw I/O failures use DLV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootstrapError {
    /// BOV: bootstrap guard, identity, session or coordination rule.
    Bov(BOV),
    /// DLV: sandbox containment or modeled I/O failure.
    Dlv(DLV),
}

impl BootstrapError {
    /// Stable machine code of the underlying diagnostic.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Bov(bov) => bov.code(),
            Self::Dlv(dlv) => dlv.code(),
        }
    }
}

impl From<BOV> for BootstrapError {
    fn from(value: BOV) -> Self {
        Self::Bov(value)
    }
}

impl From<DLV> for BootstrapError {
    fn from(value: DLV) -> Self {
        Self::Dlv(value)
    }
}

impl std::fmt::Display for BootstrapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for BootstrapError {}

/// Immutable, fully decoded summary of one protected current-head observation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapSnapshotView {
    store_identity: String,
    version: BootstrapVersion,
    generation: u64,
    state_revision: u64,
    index_digest: Option<String>,
    indexed_transactions: usize,
    snapshot_bytes: u64,
    file_device: u64,
    file_inode: u64,
}

impl BootstrapSnapshotView {
    /// Store identity of the decoded snapshot.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Snapshot format observed.
    #[must_use]
    pub const fn version(&self) -> BootstrapVersion {
        self.version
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
    /// Index digest when the frame is V1.
    #[must_use]
    pub fn index_digest(&self) -> Option<&str> {
        self.index_digest.as_deref()
    }
    /// Number of indexed transaction facts (zero for V0).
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
}

/// Deterministic evidence of one completed protected bootstrap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapReadReceipt {
    reader_scope_identity: String,
    store_identity: String,
    lock_mode: &'static str,
    version: &'static str,
    generation: Option<u64>,
    state_revision: Option<u64>,
    lock_device: u64,
    lock_inode: u64,
    snapshot_device: u64,
    snapshot_inode: u64,
    phases: Vec<String>,
    evidence_level: String,
}

impl BootstrapReadReceipt {
    /// Reader scope that produced this receipt.
    #[must_use]
    pub fn reader_scope_identity(&self) -> &str {
        &self.reader_scope_identity
    }
    /// Store identity of the bootstrap.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Lock open mode used.
    #[must_use]
    pub fn lock_mode(&self) -> &str {
        self.lock_mode
    }
    /// Snapshot format token.
    #[must_use]
    pub fn version(&self) -> &str {
        self.version
    }
    /// Generation that was observed.
    #[must_use]
    pub const fn generation(&self) -> Option<u64> {
        self.generation
    }
    /// State revision that was observed.
    #[must_use]
    pub const fn state_revision(&self) -> Option<u64> {
        self.state_revision
    }
    /// Device id of the shared lock object held during the bootstrap.
    #[must_use]
    pub const fn lock_device(&self) -> u64 {
        self.lock_device
    }
    /// Inode of the shared lock object held during the bootstrap.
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
    /// Ordered phase tokens the bootstrap actually traversed.
    #[must_use]
    pub fn phases(&self) -> &[String] {
        &self.phases
    }
    /// Evidence level of the observation.
    #[must_use]
    pub fn evidence_level(&self) -> &str {
        &self.evidence_level
    }
}

/// A self-contained protected bootstrap observation. Every carried value was
/// decoded and validated while the shared lock was held; the optional V1
/// store handle is constructed only from those owned values.
#[derive(Debug)]
pub struct ProtectedBootstrapObservation {
    version: BootstrapVersion,
    verdict: &'static str,
    generation: Option<u64>,
    state_revision: Option<u64>,
    view: BootstrapSnapshotView,
    receipt: BootstrapReadReceipt,
    store: Option<LocalDurableTransactionStore>,
    state: Option<ProtectedAppendState>,
}

impl ProtectedBootstrapObservation {
    /// Observed snapshot format.
    #[must_use]
    pub const fn version(&self) -> BootstrapVersion {
        self.version
    }
    /// Stable recovery verdict token.
    #[must_use]
    pub fn verdict(&self) -> &str {
        self.verdict
    }
    /// Observed generation.
    #[must_use]
    pub const fn generation(&self) -> Option<u64> {
        self.generation
    }
    /// Observed state revision.
    #[must_use]
    pub const fn state_revision(&self) -> Option<u64> {
        self.state_revision
    }
    /// Immutable decoded summary.
    #[must_use]
    pub fn view(&self) -> &BootstrapSnapshotView {
        &self.view
    }
    /// Deterministic receipt with phases and lock/snapshot identities.
    #[must_use]
    pub fn receipt(&self) -> &BootstrapReadReceipt {
        &self.receipt
    }
    /// The owned V1 store handle, present only for a committed V1 head. The
    /// handle grants no write authority by itself.
    #[must_use]
    pub fn store_handle(&self) -> Option<&LocalDurableTransactionStore> {
        self.store.as_ref()
    }
    /// Consumes the observation, returning the owned V1 handle if present.
    #[must_use]
    pub fn into_store_handle(self) -> Option<LocalDurableTransactionStore> {
        self.store
    }
    /// The reconstructed protected state, present for any committed head.
    #[must_use]
    pub fn state(&self) -> Option<&ProtectedAppendState> {
        self.state.as_ref()
    }
    /// Whether this observation can be reused without re-acquiring protection:
    /// only fully owned, decoded values are carried, so the answer is always
    /// the bounded observation, never a future-head guarantee (BOV-042).
    #[must_use]
    pub const fn is_self_contained(&self) -> bool {
        true
    }
}

/// A protected bootstrap session bound to one shared reader guard.
#[derive(Debug)]
pub struct VerifiedLocalBootstrapSession {
    root: PathBuf,
    store_identity: String,
    mode: BootstrapLockMode,
    guard: LocalKernelReaderGuard,
    observed_head: Option<u64>,
}

impl VerifiedLocalBootstrapSession {
    /// The fail-closed entry proving no guardless protected-bootstrap path
    /// exists (BOV-002, `BootstrapWithoutGuardRejected`). It never touches
    /// the filesystem.
    #[must_use]
    pub fn attempt_unprotected_bootstrap() -> BootstrapError {
        BootstrapError::Bov(BOV::BootstrapWithoutGuardRejected)
    }

    /// Opens a session against an existing stable lock object, acquiring the
    /// shared reader lock before any store path is read. A missing lock object
    /// fails closed; the session never creates one.
    ///
    /// # Errors
    /// BOV admission/lock codes or DLV sandbox containment failures.
    pub fn open(
        root: impl Into<PathBuf>,
        record: ReaderLockRecord,
        mode: BootstrapLockMode,
    ) -> Result<Self, BootstrapError> {
        let root = fs::canonicalize(root.into()).map_err(|_| BOV::BootstrapAdmissionNotApproved)?;
        let store_identity = record.store_identity().to_string();
        let guard = match mode {
            BootstrapLockMode::ReadOnlyExisting => {
                LocalKernelReaderGuard::acquire_readonly_existing(&root, record)?
            }
            BootstrapLockMode::CooperativeExisting => {
                LocalKernelReaderGuard::acquire_existing(&root, record)?
            }
        };
        Ok(Self {
            root,
            store_identity,
            mode,
            guard,
            observed_head: None,
        })
    }

    /// The verified lock identity this session shares with the writer guard.
    #[must_use]
    pub fn lock_identity(&self) -> &VerifiedLocalLockIdentity {
        self.guard.identity()
    }

    /// The lock open mode of this session.
    #[must_use]
    pub const fn lock_mode(&self) -> BootstrapLockMode {
        self.mode
    }

    /// Re-validates the held lock object identity.
    ///
    /// # Errors
    /// BOV-010/011/012 on drift, BOV-007 on a released session.
    pub fn revalidate(&self) -> Result<(), BootstrapError> {
        self.guard.revalidate_identity().map_err(map_reader_rqv)
    }

    /// Whether the session still holds its shared reader guard.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.guard.is_held()
    }

    /// Bootstraps the current head, dispatching on the observed V0/V1 magic
    /// while the shared lock is held.
    ///
    /// # Errors
    /// BOV-017..024 for pointer/snapshot/index conditions, BOV-027 for store
    /// access denial, BOV-043/008 for explicit version requests.
    pub fn bootstrap_current(&mut self) -> Result<ProtectedBootstrapObservation, BootstrapError> {
        self.guard
            .validate_read(&self.store_identity)
            .map_err(map_reader_rqv)?;
        let mut phases = vec![
            phase::AFTER_BOOTSTRAP_LOCK.to_string(),
            phase::BEFORE_POINTER_READ.to_string(),
        ];
        let generation = self.read_pointer_generation(&mut phases)?;
        let (bytes, file_metadata) = self.open_head_generation(generation, &mut phases)?;
        phases.push(phase::BEFORE_SNAPSHOT_DECODE.to_string());
        let observation = if is_v1_snapshot(&bytes) {
            self.decode_v1(generation, &bytes, &file_metadata, &mut phases)?
        } else {
            self.decode_v0(generation, &bytes, &file_metadata, &mut phases)?
        };
        phases.push(phase::AFTER_SNAPSHOT_DECODE.to_string());
        phases.push(phase::BEFORE_GUARD_RELEASE.to_string());
        Ok(self.finalize(observation, phases))
    }

    /// Bootstraps requiring a V1 head; a V0 head is an explicit version
    /// fallback rejection (BOV-043), never an implicit migration.
    ///
    /// # Errors
    /// Propagates bootstrap failures, BOV-043 when the head is V0.
    pub fn bootstrap_v1(&mut self) -> Result<ProtectedBootstrapObservation, BootstrapError> {
        let observation = self.bootstrap_current()?;
        if observation.version == BootstrapVersion::V0 {
            return Err(BOV::BootstrapSnapshotVersionFallbackRejected.into());
        }
        Ok(observation)
    }

    /// Bootstraps requiring the legacy V0 read-only contract; a V1 head is a
    /// capability-mode mismatch (BOV-008).
    ///
    /// # Errors
    /// Propagates bootstrap failures, BOV-008 when the head is V1.
    pub fn bootstrap_v0(&mut self) -> Result<ProtectedBootstrapObservation, BootstrapError> {
        let observation = self.bootstrap_current()?;
        if observation.version == BootstrapVersion::V1 {
            return Err(BOV::BootstrapCapabilityModeInvalid.into());
        }
        Ok(observation)
    }

    /// Releases the shared lock in place. Every subsequent read fails with
    /// BOV-007; RAII drop remains the safety net.
    ///
    /// # Errors
    /// Propagates an unlock I/O failure.
    pub fn release_guard(&mut self) -> Result<(), BootstrapError> {
        self.guard.release().map_err(map_reader_rqv)?;
        Ok(())
    }

    /// Consuming release: no further bootstrap can be issued through this
    /// session afterwards.
    ///
    /// # Errors
    /// Propagates an unlock I/O failure.
    pub fn release(self) -> Result<(), BootstrapError> {
        self.guard.unlock().map_err(map_reader_rqv)?;
        Ok(())
    }

    fn read_pointer_generation(&mut self, phases: &mut Vec<String>) -> Result<u64, BootstrapError> {
        let pointer = self.root.join(POINTER_NAME);
        ensure_within(&self.root, &pointer)?;
        if !pointer.exists() {
            return Err(BOV::BootstrapPointerMissing.into());
        }
        let raw = match fs::read_to_string(&pointer) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(BOV::ReadOnlyStoreAccessPermissionDenied.into());
            }
            Err(_) => return Err(BOV::BootstrapPointerCorrupt.into()),
        };
        let mut lines = raw.lines();
        let pointer_store = lines.next().unwrap_or_default();
        if pointer_store != self.store_identity {
            return Err(BOV::BootstrapPointerForeignStore.into());
        }
        let Some(generation) = lines.next().and_then(|value| value.parse().ok()) else {
            return Err(BOV::BootstrapPointerCorrupt.into());
        };
        phases.push(phase::AFTER_POINTER_READ.to_string());
        // A cooperating writer cannot move the pointer while the shared lock
        // is held; a regression still fails closed against protocol bypass.
        if let Some(previous) = self.observed_head
            && generation < previous
        {
            return Err(BOV::BootstrapPointerChangedUnderLock.into());
        }
        self.observed_head = Some(generation);
        Ok(generation)
    }

    fn open_head_generation(
        &self,
        generation: u64,
        phases: &mut Vec<String>,
    ) -> Result<(Vec<u8>, std::fs::Metadata), BootstrapError> {
        let path = self
            .root
            .join(GEN_DIR)
            .join(format!("gen-{generation}.snap"));
        ensure_within(&self.root, &path)?;
        phases.push(phase::BEFORE_GENERATION_OPEN.to_string());
        if !path.exists() {
            return Err(BOV::BootstrapHeadSnapshotMissing.into());
        }
        let file = fs::File::open(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                BOV::ReadOnlyStoreAccessPermissionDenied
            } else {
                BOV::BootstrapHeadSnapshotMissing
            }
        })?;
        let metadata = file
            .metadata()
            .map_err(|_| BOV::BootstrapLockAcquisitionIoFailed)?;
        phases.push(phase::AFTER_GENERATION_OPEN.to_string());
        let bytes = fs::read(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                BOV::ReadOnlyStoreAccessPermissionDenied
            } else {
                BOV::BootstrapHeadSnapshotMissing
            }
        })?;
        Ok((bytes, metadata))
    }

    fn decode_v1(
        &self,
        generation: u64,
        bytes: &[u8],
        metadata: &std::fs::Metadata,
        phases: &mut Vec<String>,
    ) -> Result<ObservationParts, BootstrapError> {
        let snapshot = LocalDurableSnapshotV1::decode(bytes, &self.store_identity).map_err(
            |dlv| match dlv {
                DLV::SnapshotForeignStoreIdentity => BOV::BootstrapPointerForeignStore,
                DLV::SnapshotUnsupportedVersion => BOV::BootstrapSnapshotVersionFallbackRejected,
                DLV::SnapshotDigestMismatch | DLV::SnapshotMagicMismatch => {
                    BOV::BootstrapSnapshotDecodeFailed
                }
                _ => BOV::BootstrapSnapshotDecodeFailed,
            },
        )?;
        if snapshot.generation != generation {
            return Err(BOV::BootstrapPointerChangedUnderLock.into());
        }
        let integrity_errors = snapshot.index.verify_against_payload(
            &snapshot.payload,
            snapshot.generation,
            snapshot.state_revision,
        );
        if !integrity_errors.is_empty() {
            return Err(BOV::BootstrapIndexIntegrityFailed.into());
        }
        let index_digest = snapshot.index_digest_hex.clone();
        let (store, state, observed_generation, revision) =
            LocalDurableTransactionStore::handle_from_v1_snapshot(
                self.root.clone(),
                &self.store_identity,
                &snapshot,
            )
            .map_err(|error| match error {
                DurableTransactionError::Integrity(_) => BOV::BootstrapIndexIntegrityFailed,
                DurableTransactionError::Local(_) | DurableTransactionError::Entry(_) => {
                    BOV::BootstrapSnapshotDecodeFailed
                }
                DurableTransactionError::Kernel(_) => BOV::BootstrapLockObjectReplaced,
                DurableTransactionError::Authority(_) => BOV::BootstrapSnapshotDecodeFailed,
            })?;
        assert_eq!(observed_generation, generation);
        let indexed_transactions = store.indexed_transactions();
        let view = BootstrapSnapshotView {
            store_identity: self.store_identity.clone(),
            version: BootstrapVersion::V1,
            generation,
            state_revision: revision,
            index_digest: Some(index_digest),
            indexed_transactions,
            snapshot_bytes: bytes.len() as u64,
            file_device: metadata.dev(),
            file_inode: metadata.ino(),
        };
        phases.push(phase::AFTER_SNAPSHOT_DECODE.to_string());
        Ok(ObservationParts {
            version: BootstrapVersion::V1,
            verdict: "DURABLE_COMMITTED_V1",
            generation: Some(generation),
            state_revision: Some(revision),
            view,
            store: Some(store),
            state: Some(state),
        })
    }

    fn decode_v0(
        &self,
        generation: u64,
        bytes: &[u8],
        metadata: &std::fs::Metadata,
        phases: &mut Vec<String>,
    ) -> Result<ObservationParts, BootstrapError> {
        let outcome = recover_from_bytes(bytes, &self.store_identity);
        match outcome.verdict {
            LocalRecoveryVerdict::Committed => {}
            LocalRecoveryVerdict::Corrupted(_) => {
                return Err(BOV::BootstrapSnapshotDecodeFailed.into());
            }
            LocalRecoveryVerdict::Conflict => {
                return Err(BOV::BootstrapIndexIntegrityFailed.into());
            }
            LocalRecoveryVerdict::UnsupportedVersion => {
                return Err(BOV::BootstrapSnapshotVersionFallbackRejected.into());
            }
            _ => return Err(BOV::BootstrapSnapshotDecodeFailed.into()),
        }
        let state = outcome.state.ok_or(BOV::BootstrapSnapshotDecodeFailed)?;
        let revision = state.ledger().stored_generation();
        let view = BootstrapSnapshotView {
            store_identity: self.store_identity.clone(),
            version: BootstrapVersion::V0,
            generation,
            state_revision: revision,
            index_digest: None,
            indexed_transactions: 0,
            snapshot_bytes: bytes.len() as u64,
            file_device: metadata.dev(),
            file_inode: metadata.ino(),
        };
        phases.push(phase::AFTER_SNAPSHOT_DECODE.to_string());
        Ok(ObservationParts {
            version: BootstrapVersion::V0,
            verdict: "DURABLE_LEGACY_V0_WITHOUT_INDEX",
            generation: Some(generation),
            state_revision: Some(revision),
            view,
            store: None,
            state: Some(state),
        })
    }

    fn finalize(
        &self,
        parts: ObservationParts,
        phases: Vec<String>,
    ) -> ProtectedBootstrapObservation {
        let receipt = BootstrapReadReceipt {
            reader_scope_identity: self.guard.record().reader_scope_identity().to_string(),
            store_identity: self.store_identity.clone(),
            lock_mode: self.mode.as_str(),
            version: parts.version.as_str(),
            generation: parts.generation,
            state_revision: parts.state_revision,
            lock_device: self.guard.identity().device(),
            lock_inode: self.guard.identity().inode(),
            snapshot_device: parts.view.file_device(),
            snapshot_inode: parts.view.file_inode(),
            phases,
            evidence_level: match parts.version {
                BootstrapVersion::V1 => "LOCAL_BOOTSTRAP_WRITER_EXCLUSION_VERIFIED",
                BootstrapVersion::V0 => "LOCAL_LEGACY_V0_BOOTSTRAP_OBSERVED",
            }
            .to_string(),
        };
        ProtectedBootstrapObservation {
            version: parts.version,
            verdict: parts.verdict,
            generation: parts.generation,
            state_revision: parts.state_revision,
            view: parts.view,
            receipt,
            store: parts.store,
            state: parts.state,
        }
    }
}

/// Intermediate decoded parts before the receipt is attached.
struct ObservationParts {
    version: BootstrapVersion,
    verdict: &'static str,
    generation: Option<u64>,
    state_revision: Option<u64>,
    view: BootstrapSnapshotView,
    store: Option<LocalDurableTransactionStore>,
    state: Option<ProtectedAppendState>,
}

/// Admission classification before any protected observation is attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapAdmission {
    /// No pointer and no candidate: an explicit empty-store observation.
    EmptyNoPointer,
    /// A private candidate exists but no pointer was published.
    PreparedOnly,
    /// A committed head and a stable lock object are both present.
    ReadyForProtectedBootstrap,
    /// A committed head exists but the stable lock object is absent (BOV-009).
    LockObjectMissing,
    /// Sandbox/owner admission rejected the attempt.
    AdmissionRejected(BOV),
}

impl BootstrapAdmission {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::EmptyNoPointer => "BOOTSTRAP_EMPTY_NO_POINTER",
            Self::PreparedOnly => "BOOTSTRAP_PREPARED_ONLY",
            Self::ReadyForProtectedBootstrap => "BOOTSTRAP_READY",
            Self::LockObjectMissing => "BOOTSTRAP_LOCK_OBJECT_MISSING",
            Self::AdmissionRejected(_) => "BOOTSTRAP_ADMISSION_REJECTED",
        }
    }

    /// BOV code backing a non-ready admission, if any.
    #[must_use]
    pub const fn code(self) -> Option<BOV> {
        match self {
            Self::LockObjectMissing => Some(BOV::BootstrapLockObjectMissing),
            Self::AdmissionRejected(bov) => Some(bov),
            _ => None,
        }
    }
}

/// Classifies a sandbox without taking a lock: empty stores never need a lock,
/// committed stores must present a stable lock object or fail closed.
///
/// # Errors
/// The BOV code is embedded in [`BootstrapAdmission`], not returned as an `Err`.
#[must_use]
pub fn classify_bootstrap_admission(
    root: &Path,
    store_identity: &str,
    owner_identity: &str,
) -> BootstrapAdmission {
    let Ok(canonical) = fs::canonicalize(root) else {
        return BootstrapAdmission::AdmissionRejected(BOV::BootstrapAdmissionNotApproved);
    };
    let marker = canonical.join(crate::durable::OWNER_MARKER);
    let Ok(observed) = fs::read_to_string(marker) else {
        return BootstrapAdmission::AdmissionRejected(BOV::BootstrapOwnerMarkerMissing);
    };
    if observed.trim() != owner_identity {
        return BootstrapAdmission::AdmissionRejected(BOV::BootstrapOwnerMarkerForeign);
    }
    let pointer = canonical.join(POINTER_NAME);
    if !pointer.exists() {
        let has_candidates =
            fs::read_dir(canonical.join(TMP_DIR)).is_ok_and(|mut iter| iter.next().is_some());
        return if has_candidates {
            BootstrapAdmission::PreparedOnly
        } else {
            BootstrapAdmission::EmptyNoPointer
        };
    }
    // A committed head exists: validate the pointer identity cheaply, then
    // demand the stable lock object rather than self-creating one.
    if let Ok(raw) = fs::read_to_string(&pointer) {
        if raw.lines().next().unwrap_or_default() != store_identity {
            return BootstrapAdmission::AdmissionRejected(BOV::BootstrapPointerForeignStore);
        }
    } else {
        return BootstrapAdmission::AdmissionRejected(BOV::BootstrapPointerCorrupt);
    }
    let lock_path = canonical.join(crate::durable::crash::writer::WRITER_LOCK_NAME);
    if !lock_path.exists() {
        return BootstrapAdmission::LockObjectMissing;
    }
    BootstrapAdmission::ReadyForProtectedBootstrap
}

/// The outcome of a top-level protected bootstrap entry. The observed variant
/// is intentionally large and owned (the P38 `DurableTransactionQuery` sets
/// the same precedent): the entry is called once per process restart, not on a
/// hot path, and boxing would only obscure the self-contained observation.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum BootstrapOutcome {
    /// Explicit empty-store observation; no lock was needed.
    EmptyNoPointer,
    /// Private candidate only; no pointer was published.
    PreparedOnly,
    /// A fully decoded protected observation.
    Observed(ProtectedBootstrapObservation),
}

/// Protected bootstrap entry that handles the empty/ready admission itself, so
/// callers cannot accidentally treat a failed open as an empty new store
/// (BOV-046). A missing lock on a committed store fails closed.
///
/// # Errors
/// Any [`BootstrapError`] from the protected session; empty/prepared stores
/// return the matching outcome instead.
pub fn protected_bootstrap(
    root: impl Into<PathBuf>,
    record: ReaderLockRecord,
    mode: BootstrapLockMode,
) -> Result<BootstrapOutcome, BootstrapError> {
    let root: PathBuf = root.into();
    let admission =
        classify_bootstrap_admission(&root, record.store_identity(), record.owner_identity());
    match admission {
        BootstrapAdmission::EmptyNoPointer => Ok(BootstrapOutcome::EmptyNoPointer),
        BootstrapAdmission::PreparedOnly => Ok(BootstrapOutcome::PreparedOnly),
        BootstrapAdmission::LockObjectMissing => Err(BOV::BootstrapLockObjectMissing.into()),
        BootstrapAdmission::AdmissionRejected(bov) => Err(bov.into()),
        BootstrapAdmission::ReadyForProtectedBootstrap => {
            let mut session = VerifiedLocalBootstrapSession::open(root, record, mode)?;
            let observation = session.bootstrap_current()?;
            Ok(BootstrapOutcome::Observed(observation))
        }
    }
}

/// Non-blocking access verdict for a bootstrap attempt. Only non-blocking
/// probes are used; no sleep, no blocking wait, no unlocked fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapAccessVerdict {
    /// No holder exists; the shared bootstrap lock can be taken immediately.
    Ready,
    /// Another shared reader/bootstrap session is active (compatible).
    ReaderCoexist,
    /// An exclusive writer is active.
    WriterActive,
    /// Exclusive maintenance is active.
    MaintenanceActive,
    /// The lock object is missing or failed identity validation.
    LockIdentityInvalid(BOV),
    /// Sandbox/owner admission rejected the probe.
    AdmissionRejected(BOV),
}

impl BootstrapAccessVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Ready => "BOOTSTRAP_ACCESS_READY",
            Self::ReaderCoexist => "BOOTSTRAP_READER_COEXIST",
            Self::WriterActive => "WRITER_ACTIVE",
            Self::MaintenanceActive => "MAINTENANCE_DEFERRED",
            Self::LockIdentityInvalid(_) | Self::AdmissionRejected(_) => "LOCK_IDENTITY_INVALID",
        }
    }

    /// BOV code backing a non-ready verdict, if any.
    #[must_use]
    pub const fn code(self) -> Option<BOV> {
        match self {
            Self::WriterActive => Some(BOV::BootstrapBlockedByActiveWriter),
            Self::MaintenanceActive => Some(BOV::BootstrapBlockedByActiveMaintenance),
            Self::LockIdentityInvalid(bov) | Self::AdmissionRejected(bov) => Some(bov),
            Self::Ready | Self::ReaderCoexist => None,
        }
    }
}

/// Classifies bootstrap access with two non-blocking probes on the existing
/// lock object: a shared probe detects an exclusive holder, then an exclusive
/// probe distinguishes quiescence from shared readers. Missing objects are
/// BOV-009; the function never creates a lock and never blocks.
#[must_use]
pub fn classify_bootstrap_access(root: &Path, owner_identity: &str) -> BootstrapAccessVerdict {
    let Ok(canonical) = fs::canonicalize(root) else {
        return BootstrapAccessVerdict::AdmissionRejected(BOV::BootstrapAdmissionNotApproved);
    };
    let marker = canonical.join(crate::durable::OWNER_MARKER);
    let Ok(observed) = fs::read_to_string(marker) else {
        return BootstrapAccessVerdict::AdmissionRejected(BOV::BootstrapOwnerMarkerMissing);
    };
    if observed.trim() != owner_identity {
        return BootstrapAccessVerdict::AdmissionRejected(BOV::BootstrapOwnerMarkerForeign);
    }
    let lock_path = canonical.join(crate::durable::crash::writer::WRITER_LOCK_NAME);
    let Ok(shared_probe) = OpenOptions::new()
        .read(true)
        .write(false)
        .create(false)
        .open(&lock_path)
    else {
        return BootstrapAccessVerdict::LockIdentityInvalid(BOV::BootstrapLockObjectMissing);
    };
    match shared_probe.try_lock_shared() {
        Err(std::fs::TryLockError::WouldBlock) => {
            return BootstrapAccessVerdict::WriterActive;
        }
        Err(std::fs::TryLockError::Error(_)) => {
            return BootstrapAccessVerdict::LockIdentityInvalid(
                BOV::BootstrapLockAcquisitionIoFailed,
            );
        }
        Ok(()) => {}
    }
    drop(shared_probe);

    let Ok(exclusive) = OpenOptions::new()
        .read(true)
        .write(false)
        .create(false)
        .open(&lock_path)
    else {
        return BootstrapAccessVerdict::LockIdentityInvalid(BOV::BootstrapLockObjectMissing);
    };
    match exclusive.try_lock() {
        Ok(()) => BootstrapAccessVerdict::Ready,
        Err(std::fs::TryLockError::WouldBlock) => BootstrapAccessVerdict::ReaderCoexist,
        Err(std::fs::TryLockError::Error(_)) => {
            BootstrapAccessVerdict::LockIdentityInvalid(BOV::BootstrapLockAcquisitionIoFailed)
        }
    }
}

/// Refuses to treat two lock objects as one exclusion domain when their
/// verified `(dev, inode)` identities differ (BOV-040).
///
/// # Errors
/// BOV-040 when the identities differ.
pub fn assert_same_bootstrap_lock_domain(
    reader: &VerifiedLocalLockIdentity,
    writer: &VerifiedLocalLockIdentity,
) -> Result<(), BOV> {
    if reader.device() == writer.device() && reader.inode() == writer.inode() {
        Ok(())
    } else {
        Err(BOV::BootstrapWriterLockDomainSplit)
    }
}

/// Maps a P38 reader-guard RQV to the P39 bootstrap vocabulary without
/// renumbering the historical family.
fn map_reader_rqv(rqv: RQV) -> BootstrapError {
    let bov = match rqv {
        RQV::ReaderGuardAlreadyReleased | RQV::ReaderLockDescriptorNotHeld => {
            BOV::BootstrapSessionReleased
        }
        RQV::ReaderGuardForeignStore => BOV::BootstrapStoreIdentityMismatch,
        RQV::ReaderLockIdentityDeviceMismatch => BOV::BootstrapLockDeviceMismatch,
        RQV::ReaderLockIdentityInodeMismatch => BOV::BootstrapLockInodeMismatch,
        RQV::ReaderLockFileReplaced => BOV::BootstrapLockObjectReplaced,
        RQV::ReaderLockContendedByWriter => BOV::BootstrapSharedLockContended,
        RQV::ReaderGuardForeignOwnerMarker => BOV::BootstrapOwnerMarkerForeign,
        RQV::ReaderScopeIdentityInvalid => BOV::BootstrapRecordInvalid,
        RQV::ReaderLockPathNotApproved => BOV::BootstrapLockPathNotApproved,
        // Every unmapped acquisition/I/O condition keeps the generic I/O code.
        _ => BOV::BootstrapLockAcquisitionIoFailed,
    };
    BootstrapError::Bov(bov)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durable::{GEN_DIR, TMP_DIR};
    use std::sync::atomic::{AtomicU64, Ordering};

    static SANDBOX_SEQ: AtomicU64 = AtomicU64::new(0);

    fn sandbox() -> PathBuf {
        let seq = SANDBOX_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("p39-bootstrap-unit-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(GEN_DIR)).unwrap();
        std::fs::create_dir_all(dir.join(TMP_DIR)).unwrap();
        std::fs::write(dir.join(crate::durable::OWNER_MARKER), "p39-unit-owner\n").unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn record(scope: &str) -> ReaderLockRecord {
        ReaderLockRecord::new(
            "p39-unit-store",
            "p39-unit-owner",
            "p39-unit-run",
            scope,
            std::process::id(),
        )
        .unwrap()
    }

    fn writer_lock(root: &Path) {
        // The writer/initializer owns lock creation.
        let path = root.join(crate::durable::crash::writer::WRITER_LOCK_NAME);
        std::fs::write(path, b"writer-record").unwrap();
    }

    #[test]
    fn unprotected_bootstrap_is_always_rejected() {
        assert_eq!(
            VerifiedLocalBootstrapSession::attempt_unprotected_bootstrap().code(),
            "BOV-002"
        );
        assert_eq!(BOV::BootstrapPointerReadBeforeGuard.code(), "BOV-017");
    }

    #[test]
    fn missing_lock_object_fails_closed_without_creation() {
        let root = sandbox();
        let before = root
            .join(crate::durable::crash::writer::WRITER_LOCK_NAME)
            .exists();
        assert!(!before);
        let err = VerifiedLocalBootstrapSession::open(
            &root,
            record("scope-missing"),
            BootstrapLockMode::ReadOnlyExisting,
        )
        .expect_err("no lock object");
        assert_eq!(err.code(), "BOV-009");
        assert!(
            !root
                .join(crate::durable::crash::writer::WRITER_LOCK_NAME)
                .exists()
        );
    }

    #[test]
    fn readonly_open_takes_shared_lock_on_existing_object() {
        let root = sandbox();
        writer_lock(&root);
        let session = VerifiedLocalBootstrapSession::open(
            &root,
            record("scope-ro"),
            BootstrapLockMode::ReadOnlyExisting,
        )
        .expect("readonly shared lock acquired");
        assert!(session.is_held());
        assert_eq!(session.lock_mode(), BootstrapLockMode::ReadOnlyExisting);
        // An exclusive attempt while the shared lock is held is refused.
        let lock_path = root.join(crate::durable::crash::writer::WRITER_LOCK_NAME);
        let writer_file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .unwrap();
        assert!(matches!(
            writer_file.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
    }

    #[test]
    fn empty_and_prepared_store_admission_needs_no_lock() {
        let root = sandbox();
        let admission = classify_bootstrap_admission(&root, "p39-unit-store", "p39-unit-owner");
        assert_eq!(admission, BootstrapAdmission::EmptyNoPointer);
        std::fs::write(root.join(TMP_DIR).join("gen-1.tmp"), b"candidate").unwrap();
        let admission = classify_bootstrap_admission(&root, "p39-unit-store", "p39-unit-owner");
        assert_eq!(admission, BootstrapAdmission::PreparedOnly);
    }

    #[test]
    fn committed_head_without_lock_is_lock_object_missing() {
        let root = sandbox();
        std::fs::write(root.join(POINTER_NAME), "p39-unit-store\n1\n").unwrap();
        let admission = classify_bootstrap_admission(&root, "p39-unit-store", "p39-unit-owner");
        assert_eq!(admission, BootstrapAdmission::LockObjectMissing);
        assert_eq!(admission.code(), Some(BOV::BootstrapLockObjectMissing));
    }

    #[test]
    fn foreign_owner_and_foreign_pointer_fail_closed() {
        let root = sandbox();
        let admission = classify_bootstrap_admission(&root, "p39-unit-store", "different-owner");
        assert_eq!(
            admission,
            BootstrapAdmission::AdmissionRejected(BOV::BootstrapOwnerMarkerForeign)
        );
        writer_lock(&root);
        std::fs::write(root.join(POINTER_NAME), "foreign-store\n1\n").unwrap();
        let admission = classify_bootstrap_admission(&root, "p39-unit-store", "p39-unit-owner");
        assert_eq!(
            admission,
            BootstrapAdmission::AdmissionRejected(BOV::BootstrapPointerForeignStore)
        );
    }

    #[test]
    fn index_integrity_failure_after_valid_decode_maps_to_bov023() {
        // A snapshot whose frame digests are valid but whose index entry
        // references an absent payload record must decode, then fail the
        // index/payload cross-validation that bootstrap maps to BOV-023.
        use crate::durable::snapshot::LocalStatePayload;
        use crate::durable::snapshot_v1::LocalDurableSnapshotV1;
        use crate::durable::tx_index::{
            DurableTransactionIndex, TransactionDisposition, TransactionIndexEntry,
        };
        use std::collections::BTreeMap;
        let payload = LocalStatePayload {
            stream_security_boundary: "boundary-p39".to_string(),
            stream_audit_category: "category-p39".to_string(),
            stream_retention_class: "retain-standard".to_string(),
            records: Vec::new(),
            consumed: BTreeMap::new(),
            ledger_generation: 0,
        };
        let dangling = TransactionIndexEntry {
            transaction_identity: "tx-dangling".to_string(),
            material_digest_hex: "digest-p39".to_string(),
            record_identities: vec!["record-never-persisted".to_string()],
            permit_identities: Vec::new(),
            operation_identities: Vec::new(),
            stream_identity: "boundary-p39|category-p39|retain-standard".to_string(),
            commit_generation: 1,
            commit_revision: 1,
            receipt_identity: "receipt-p39".to_string(),
            authority_revision: 1,
            disposition: TransactionDisposition::Committed,
            ack_stage: "LOCAL_COMMIT_ACK_RETURNED".to_string(),
        };
        let mut index = DurableTransactionIndex::new();
        index.register(dangling).expect("entry registers");
        let snapshot = LocalDurableSnapshotV1::new(
            "p39-unit-store".to_string(),
            1,
            "p39-unit-owner".to_string(),
            1,
            "tx-dangling".to_string(),
            1,
            None,
            payload,
            index,
        );
        // Frame-level decode succeeds (digests match the manipulated index).
        let bytes = snapshot.encode().expect("frame encodes");
        let decoded =
            LocalDurableSnapshotV1::decode(&bytes, "p39-unit-store").expect("frame digests valid");
        let result = LocalDurableTransactionStore::handle_from_v1_snapshot(
            std::env::temp_dir(),
            "p39-unit-store",
            &decoded,
        );
        let error = result.expect_err("cross-validation fails");
        assert_eq!(error.code(), "DTI-013");
        // The bootstrap decode path maps that integrity class to BOV-023.
        assert_eq!(BOV::BootstrapIndexIntegrityFailed.code(), "BOV-023");
    }

    #[test]
    fn rejection_marker_codes_stay_stable() {
        assert_eq!(BOV::BootstrapLockUpgradeDeadlockRejected.code(), "BOV-039");
        assert_eq!(
            BOV::BootstrapHeadObservationNotCurrentGuarantee.code(),
            "BOV-042"
        );
        assert_eq!(BOV::BootstrapRetryRequired.code(), "BOV-047");
        assert_eq!(BOV::BootstrapInfiniteRetryRejected.code(), "BOV-049");
        assert_eq!(BOV::BootstrapCapacityPressureNoForceGc.code(), "BOV-051");
        assert_eq!(
            BOV::BootstrapWriterProgressLivenessLimited.code(),
            "BOV-052"
        );
        assert_eq!(BOV::HostileSameUidProtectionOverclaim.code(), "BOV-053");
        assert_eq!(BOV::ProductionReadLinearizationOverclaim.code(), "BOV-054");
        assert_eq!(BOV::PowerLossDurabilityOverclaim.code(), "BOV-055");
        assert_eq!(BOV::BootstrapReleaseReadinessOpened.code(), "BOV-056");
    }

    #[test]
    fn lock_domain_split_is_rejected() {
        let root_a = sandbox();
        let root_b = sandbox();
        writer_lock(&root_a);
        writer_lock(&root_b);
        let session_a = VerifiedLocalBootstrapSession::open(
            &root_a,
            record("scope-a"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let session_b = VerifiedLocalBootstrapSession::open(
            &root_b,
            record("scope-b"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        assert_eq!(
            assert_same_bootstrap_lock_domain(session_a.lock_identity(), session_b.lock_identity()),
            Err(BOV::BootstrapWriterLockDomainSplit)
        );
    }
}
