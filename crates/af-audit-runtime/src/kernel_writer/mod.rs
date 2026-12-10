//! P35 kernel-assisted cooperative writer exclusion (spec §4).
//!
//! The P34 [`crate::durable::crash::writer::LocalSingleWriterGuard`] proves
//! single-writer intent through an `O_CREAT|O_EXCL` lock *file* plus an
//! ownership record, but it holds no open descriptor: a same-UID cooperator
//! that replaces the lock path is not contained (GAP-P35-01/02/03, confirmed by
//! the `p35_writer_lock_gap_counterexamples` tests).
//!
//! This module adds a kernel-held layer on top of the unchanged record:
//!
//! 1. open a stable lock path without truncating it;
//! 2. acquire an exclusive advisory `flock` via [`std::fs::File::try_lock`]
//!    (`LOCK_EX | LOCK_NB`), so a second open file description in this or any
//!    other process is refused;
//! 3. re-validate the open object against the path using `(dev, inode)` from
//!    `fstat` on the held descriptor versus `stat` on the path, rejecting a
//!    lock file that was replaced between open and lock;
//! 4. keep the descriptor (and therefore the kernel lock) alive for the whole
//!    commit boundary and re-validate identity again before pointer publish.
//!
//! The lock is advisory. It coordinates cooperating same-UID processes only;
//! it does not prevent a hostile process with arbitrary write access, and it
//! is never power-loss or production-authority evidence (KLV-045..047).

use crate::durable::crash::writer::{WRITER_LOCK_NAME, WriterLockRecord};
use crate::klv::KernelLocalWriterViolation as KLV;
use std::fs::{File, Metadata, OpenOptions};
use std::io::Write;
use crate::platform::MetadataExt;
use std::path::{Path, PathBuf};

/// The verified open-object identity of a held kernel lock (spec §4.3).
///
/// Identity is the `(device, inode)` pair observed on the *held descriptor*,
/// never the path string. Path aliases canonicalize to the same pair; a
/// replaced lock file resolves to a different inode and fails revalidation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedLocalLockIdentity {
    device: u64,
    inode: u64,
}

impl VerifiedLocalLockIdentity {
    /// Shared by the P38 reader guard so both guards derive identity from the
    /// same held-descriptor `(dev, inode)` evidence (INV-P38-02).
    pub(crate) fn from_metadata(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }

    /// Device id of the held lock object.
    #[must_use]
    pub const fn device(&self) -> u64 {
        self.device
    }

    /// Inode of the held lock object.
    #[must_use]
    pub const fn inode(&self) -> u64 {
        self.inode
    }
}

/// Acquisition outcomes for the kernel-assisted writer lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalWriterLockAcquisition {
    /// The exclusive kernel lock is held by this guard.
    Acquired,
    /// Another open file description already holds the exclusive lock.
    Contended,
    /// A safety precondition or identity check rejected the acquisition.
    Rejected(KLV),
}

impl LocalWriterLockAcquisition {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Acquired => "KERNEL_WRITER_LOCK_ACQUIRED",
            Self::Contended => "KERNEL_WRITER_LOCK_CONTENDED",
            Self::Rejected(_) => "KERNEL_WRITER_LOCK_REJECTED",
        }
    }
}

/// Deterministic evidence of one successful lock acquisition (no wall clock).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalWriterLockEvidence {
    store_identity: String,
    owner_identity: String,
    test_run_id: String,
    writer_epoch: u64,
    pid: u32,
    lock_device: u64,
    lock_inode: u64,
    exclusive_confirmed: bool,
}

impl LocalWriterLockEvidence {
    /// The store identity bound to the lock.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// The owner identity bound to the lock.
    #[must_use]
    pub fn owner_identity(&self) -> &str {
        &self.owner_identity
    }
    /// The run id bound to the lock.
    #[must_use]
    pub fn test_run_id(&self) -> &str {
        &self.test_run_id
    }
    /// Writer epoch captured in the record.
    #[must_use]
    pub const fn writer_epoch(&self) -> u64 {
        self.writer_epoch
    }
    /// Device id of the held lock object.
    #[must_use]
    pub const fn lock_device(&self) -> u64 {
        self.lock_device
    }
    /// Inode of the held lock object.
    #[must_use]
    pub const fn lock_inode(&self) -> u64 {
        self.lock_inode
    }
    /// Whether exclusive acquisition was confirmed by the kernel.
    #[must_use]
    pub const fn exclusive_confirmed(&self) -> bool {
        self.exclusive_confirmed
    }
}

/// An acquired kernel-backed single-writer guard.
///
/// Dropping the guard releases the advisory lock (explicit [`unlock`](Self::unlock)
/// first, descriptor close as the safety net). The descriptor is opened
/// close-on-exec by the Rust standard library, so spawned supervised children
/// never inherit the held lock.
#[derive(Debug)]
pub struct LocalKernelWriterGuard {
    file: Option<File>,
    lock_path: PathBuf,
    identity: VerifiedLocalLockIdentity,
    record: WriterLockRecord,
    released: bool,
}

impl LocalKernelWriterGuard {
    /// Opens the stable lock path inside an admitted, canonicalized sandbox.
    fn open_lock_file(root: &Path) -> Result<(PathBuf, File), KLV> {
        let canonical = std::fs::canonicalize(root).map_err(|_| KLV::KernelLockPathNotApproved)?;
        let lock_path = canonical.join(WRITER_LOCK_NAME);
        // Containment: the resolved lock path must stay inside the store root.
        if !lock_path.starts_with(&canonical) {
            return Err(KLV::KernelLockPathNotApproved);
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|_| KLV::KernelLockOpenFailed)?;
        Ok((lock_path, file))
    }

    /// Acquires the exclusive kernel lock and verified identity for `record`.
    ///
    /// # Errors
    /// KLV-006 when the platform cannot satisfy the durable commit contract, so
    /// no write authority may be minted at all (AF-WIN-B04); KLV-001 when
    /// another holder exists; KLV-009/010/011 when the lock object was
    /// replaced; other KLV codes for admission/I/O failures.
    pub fn acquire(root: &Path, record: WriterLockRecord) -> Result<Self, KLV> {
        // AF-WIN-B04 admission, before any lock object is created: this guard
        // exists only to authorise a durable commit, and a platform that cannot
        // sync a directory cannot satisfy that commit contract. Refusing here
        // means no authority is issued and no business handler runs, instead of
        // granting authority and failing later inside the commit sequence.
        //
        // AF-WIN-05-CLOSURE: the decision is taken from the declared platform
        // capability contract (`platform_authority`), which names every premise
        // a durable commit needs — object identity, volume identity, owner/ACL,
        // private-file protection, atomic publication, directory durability,
        // process identity and exit authority. AF-WIN-05A gated on the single
        // observable fact "this directory cannot be opened as a file object";
        // that inference is a symptom of one missing premise, not the contract.
        // The probe below is retained as a second, independent guard so a
        // platform that declares a capability it does not actually implement
        // still cannot reach the commit sequence.
        crate::platform_authority::require_durable_execution_admission()
            .map_err(|_| KLV::KernelLockAdmissionBlocked)?;
        crate::platform::require_directory_durability(root)
            .map_err(|_| KLV::KernelLockAdmissionBlocked)?;

        let (lock_path, file) = Self::open_lock_file(root)?;

        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(KLV::KernelLockContended),
            Err(std::fs::TryLockError::Error(_)) => return Err(KLV::KernelLockAcquisitionIoFailed),
        }

        // Identity revalidation after lock: the held descriptor must name the
        // same object currently reachable through the path.
        let fd_metadata = file
            .metadata()
            .map_err(|_| KLV::KernelLockAcquisitionIoFailed)?;
        let identity = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        let path_metadata =
            std::fs::metadata(&lock_path).map_err(|_| KLV::KernelLockAcquisitionIoFailed)?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if identity.device != path_identity.device {
            let _ = file.unlock();
            return Err(KLV::LockIdentityDeviceMismatch);
        }
        if identity.inode != path_identity.inode {
            let _ = file.unlock();
            return Err(KLV::LockIdentityInodeMismatch);
        }

        // We hold the exclusive lock, so only this writer may update the record.
        // The lock object is transient scratch replaced through set_len(0)+write
        // on every acquisition: its authority is the exclusive flock plus the
        // inode/device identity revalidation above, and the record content
        // lives in the guard and its evidence, not in the file bytes. A
        // durable sync here measured as the single largest fsync hotspot of
        // the durable store paths (Round37 baseline: hundreds of lock-record
        // fsyncs per collaboration advance cycle, each waiting on the ext4
        // journal commit) without carrying any committed fact, pointer,
        // generation or fence, so it is deliberately not synced. Every
        // committed artifact keeps its explicit fsync-before-publish
        // semantics unchanged.
        let mut writable = &file;
        writable
            .set_len(0)
            .map_err(|_| KLV::KernelLockAcquisitionIoFailed)?;
        writable
            .write_all(record.encode().as_bytes())
            .map_err(|_| KLV::KernelLockAcquisitionIoFailed)?;

        Ok(Self {
            file: Some(file),
            lock_path,
            identity,
            record,
            released: false,
        })
    }

    /// Non-panicking classification used by callers that want the contention
    /// verdict instead of an error (mirrors the P34 acquisition vocabulary).
    #[must_use]
    pub fn try_acquire(root: &Path, record: WriterLockRecord) -> LocalWriterLockAcquisition {
        match Self::acquire(root, record) {
            Ok(_) => LocalWriterLockAcquisition::Acquired,
            Err(KLV::KernelLockContended) => LocalWriterLockAcquisition::Contended,
            Err(klv) => LocalWriterLockAcquisition::Rejected(klv),
        }
    }

    /// Re-validates that the held descriptor still names the lock path object.
    ///
    /// Called immediately before pointer publish to close the
    /// "validate -> lose lock -> still publish" window (GAP-P35-02): a same-UID
    /// cooperator that unlinks and re-creates the lock changes the path inode,
    /// which this check detects even though the advisory lock on the old inode
    /// remains held by this descriptor.
    ///
    /// # Errors
    /// KLV-009/010/011 on identity drift, KLV-013 if the descriptor is gone.
    pub fn revalidate_identity(&self) -> Result<(), KLV> {
        let file = self.file.as_ref().ok_or(KLV::LockDescriptorNotHeld)?;
        let fd_metadata = file
            .metadata()
            .map_err(|_| KLV::KernelLockAcquisitionIoFailed)?;
        let current = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        if current != self.identity {
            return Err(KLV::LockFileReplaced);
        }
        let path_metadata =
            std::fs::metadata(&self.lock_path).map_err(|_| KLV::LockFileReplaced)?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if path_identity.device != self.identity.device {
            return Err(KLV::LockIdentityDeviceMismatch);
        }
        if path_identity.inode != self.identity.inode {
            return Err(KLV::LockIdentityInodeMismatch);
        }
        Ok(())
    }

    /// The verified lock object identity held by this guard.
    #[must_use]
    pub const fn identity(&self) -> &VerifiedLocalLockIdentity {
        &self.identity
    }

    /// The validated ownership record persisted under the held lock.
    #[must_use]
    pub fn record(&self) -> &WriterLockRecord {
        &self.record
    }

    /// The canonical lock path.
    #[must_use]
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }

    /// Deterministic acquisition evidence derived from the held lock.
    #[must_use]
    pub fn evidence(&self) -> LocalWriterLockEvidence {
        LocalWriterLockEvidence {
            store_identity: self.record.store_identity().to_string(),
            owner_identity: self.record.owner_identity().to_string(),
            test_run_id: self.record.test_run_id().to_string(),
            writer_epoch: self.record.writer_epoch().as_u64(),
            pid: self.record.pid(),
            lock_device: self.identity.device(),
            lock_inode: self.identity.inode(),
            exclusive_confirmed: self.file.is_some() && !self.released,
        }
    }

    /// Commits the writer-epoch / pointer-revision fence while the kernel lock
    /// is held, combining P34 record fencing with lock ownership.
    ///
    /// # Errors
    /// KLV-017 stale epoch, KLV-018 foreign store, KLV-019/020 revision drift.
    pub fn validate_commit(
        &self,
        store_identity: &str,
        persisted_fence: u64,
        expected_revision: Option<u64>,
        current_revision: Option<u64>,
    ) -> Result<(), KLV> {
        if self.released || self.file.is_none() {
            return Err(KLV::LockDescriptorNotHeld);
        }
        // A successful commit requires the lock object to be unchanged.
        self.revalidate_identity()?;
        if store_identity != self.record.store_identity() {
            return Err(KLV::KernelForeignStoreIdentity);
        }
        if self.record.writer_epoch().as_u64() < persisted_fence {
            return Err(KLV::KernelStaleWriterEpoch);
        }
        if let (Some(expected), Some(current)) = (expected_revision, current_revision)
            && expected != current
        {
            return Err(if expected > current {
                KLV::KernelExpectedRevisionMismatch
            } else {
                KLV::KernelPointerRevisionMismatch
            });
        }
        Ok(())
    }

    /// Releases the lock in place, leaving an inert guard whose commit checks
    /// now fail with [`KLV::LockDescriptorNotHeld`] (KL-09). Prefer the
    /// consuming [`unlock`](Self::unlock) when the guard leaves scope naturally.
    ///
    /// # Errors
    /// Propagates a kernel unlock I/O failure; the descriptor still releases
    /// the lock on close.
    pub fn release(&mut self) -> Result<(), KLV> {
        self.release_internal()
    }

    /// Explicitly releases the lock while consuming the guard; `Drop` provides
    /// the safety net.
    ///
    /// # Errors
    /// Propagates a kernel unlock I/O failure without losing the descriptor,
    /// which still releases the lock on close.
    pub fn unlock(mut self) -> Result<(), KLV> {
        self.release_internal()
    }

    fn release_internal(&mut self) -> Result<(), KLV> {
        if self.released {
            return Ok(());
        }
        if let Some(file) = self.file.take() {
            file.unlock()
                .map_err(|_| KLV::KernelLockAcquisitionIoFailed)?;
        }
        self.released = true;
        Ok(())
    }
}

impl Drop for LocalKernelWriterGuard {
    fn drop(&mut self) {
        // Best effort explicit unlock; descriptor close releases the flock
        // regardless when the Option<File> is consumed on drop.
        let _ = self.release_internal();
    }
}
