//! P38 kernel-assisted cooperative reader guard (AF-PHASE-P38-EXECUTION@1 §4).
//!
//! The P35 [`crate::kernel_writer::LocalKernelWriterGuard`] proves single-writer
//! intent with an exclusive advisory `flock` on the stable `writer.lock`
//! object. This module adds the reader half of that contract:
//!
//! 1. open the *same* stable lock path inside an admitted, canonicalized
//!    sandbox, without truncating or rewriting the writer record;
//! 2. acquire a shared advisory `flock` via
//!    [`std::fs::File::try_lock_shared`] (`LOCK_SH | LOCK_NB`), so multiple
//!    cooperating readers may hold the lock concurrently while every
//!    protocol-following exclusive writer/maintenance attempt is refused;
//! 3. re-validate the open object against the path using `(dev, inode)` from
//!    `fstat` on the held descriptor versus `stat` on the path, reusing the
//!    writer's [`crate::kernel_writer::VerifiedLocalLockIdentity`] type so a
//!    reader and a writer can never legitimately bind different inodes while
//!    claiming one exclusion domain (INV-P38-02);
//! 4. keep the descriptor (and therefore the kernel lock) alive for the whole
//!    protected read boundary and re-validate identity on every read.
//!
//! A shared-lock `WouldBlock` can only mean an exclusive holder exists, since
//! shared locks never conflict with each other; the acquisition outcome keeps
//! that distinction explicit instead of flattening every contention into a
//! generic I/O error.
//!
//! Scope is unchanged from P33..P37: the lock is advisory. It coordinates
//! cooperating same-UID processes that follow the same lock protocol only; it
//! does not prevent a hostile same-UID process that bypasses the protocol, and
//! it is never power-loss, production read-linearization or distributed-lease
//! evidence (RQV-053..055).

use crate::bov::BootstrapObservationViolation as BOV;
use crate::durable::OWNER_MARKER;
use crate::durable::crash::writer::WRITER_LOCK_NAME;
use crate::kernel_writer::VerifiedLocalLockIdentity;
use crate::rrv::ReaderReclamationViolation as RQV;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

/// The validated identity record of one reader scope. A reader never rewrites
/// the writer lock record; this record lives in the guard and its evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderLockRecord {
    store_identity: String,
    owner_identity: String,
    test_run_id: String,
    reader_scope_identity: String,
    pid: u32,
}

impl ReaderLockRecord {
    /// Creates a reader record from validated identity strings.
    ///
    /// # Errors
    /// RQV-016 when any identifier is empty or carries a line/path separator.
    pub fn new(
        store_identity: &str,
        owner_identity: &str,
        test_run_id: &str,
        reader_scope_identity: &str,
        pid: u32,
    ) -> Result<Self, RQV> {
        for value in [
            store_identity,
            owner_identity,
            test_run_id,
            reader_scope_identity,
        ] {
            if value.is_empty()
                || value
                    .chars()
                    .any(|ch| matches!(ch, '\0' | '\n' | '\r' | '/'))
            {
                return Err(RQV::ReaderScopeIdentityInvalid);
            }
        }
        Ok(Self {
            store_identity: store_identity.to_string(),
            owner_identity: owner_identity.to_string(),
            test_run_id: test_run_id.to_string(),
            reader_scope_identity: reader_scope_identity.to_string(),
            pid,
        })
    }

    /// Store identity the reader is bound to.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Owner identity the reader is bound to.
    #[must_use]
    pub fn owner_identity(&self) -> &str {
        &self.owner_identity
    }
    /// Test run id of this reader.
    #[must_use]
    pub fn test_run_id(&self) -> &str {
        &self.test_run_id
    }
    /// Distinct scope identity of this reader session.
    #[must_use]
    pub fn reader_scope_identity(&self) -> &str {
        &self.reader_scope_identity
    }
    /// Process id that constructed this record.
    #[must_use]
    pub const fn pid(&self) -> u32 {
        self.pid
    }
}

/// Acquisition outcomes for the kernel reader lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalReaderLockAcquisition {
    /// The shared kernel lock is held by this guard.
    Acquired,
    /// An exclusive holder (writer/maintenance) currently owns the lock.
    Contended,
    /// A safety precondition or identity check rejected the acquisition.
    Rejected(RQV),
}

impl LocalReaderLockAcquisition {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Acquired => "KERNEL_READER_LOCK_ACQUIRED",
            Self::Contended => "KERNEL_READER_LOCK_CONTENDED",
            Self::Rejected(_) => "KERNEL_READER_LOCK_REJECTED",
        }
    }
}

/// Deterministic evidence of one successful shared-lock acquisition (no clock).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalReaderLockEvidence {
    store_identity: String,
    owner_identity: String,
    test_run_id: String,
    reader_scope_identity: String,
    pid: u32,
    lock_device: u64,
    lock_inode: u64,
    shared_confirmed: bool,
}

impl LocalReaderLockEvidence {
    /// Store identity bound to this evidence.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Owner identity bound to this evidence.
    #[must_use]
    pub fn owner_identity(&self) -> &str {
        &self.owner_identity
    }
    /// Run id bound to this evidence.
    #[must_use]
    pub fn test_run_id(&self) -> &str {
        &self.test_run_id
    }
    /// Reader scope bound to this evidence.
    #[must_use]
    pub fn reader_scope_identity(&self) -> &str {
        &self.reader_scope_identity
    }
    /// Pid of the acquiring process.
    #[must_use]
    pub const fn pid(&self) -> u32 {
        self.pid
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
    /// Whether a shared (not exclusive) lock was confirmed by the kernel.
    #[must_use]
    pub const fn shared_confirmed(&self) -> bool {
        self.shared_confirmed
    }
}

/// An acquired kernel-backed shared reader guard.
///
/// Dropping the guard releases the advisory lock (explicit [`unlock`](Self::unlock)
/// first, descriptor close as the safety net). The descriptor is opened
/// close-on-exec by the Rust standard library, so spawned supervised children
/// never inherit the held lock through exec.
#[derive(Debug)]
pub struct LocalKernelReaderGuard {
    file: Option<File>,
    lock_path: PathBuf,
    identity: VerifiedLocalLockIdentity,
    record: ReaderLockRecord,
    released: bool,
}

impl LocalKernelReaderGuard {
    /// Opens the stable lock path inside an admitted, canonicalized sandbox.
    /// The reader opens read-only and never truncates or rewrites the object.
    fn open_lock_file(root: &Path) -> Result<(PathBuf, File), RQV> {
        let canonical = std::fs::canonicalize(root).map_err(|_| RQV::ReaderLockPathNotApproved)?;
        let lock_path = canonical.join(WRITER_LOCK_NAME);
        if !lock_path.starts_with(&canonical) {
            return Err(RQV::ReaderLockPathNotApproved);
        }
        // std rejects O_CREAT without write/append, so the descriptor is
        // opened read-write like the writer guard; the reader only ever takes
        // a shared flock and never writes or truncates the object.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|_| RQV::ReaderLockAcquisitionIoFailed)?;
        Ok((lock_path, file))
    }

    /// Verifies the sandbox owner marker matches the reader record before any
    /// lock is taken, so a foreign-run reader is rejected at admission.
    fn verify_owner_marker(root: &Path, record: &ReaderLockRecord) -> Result<(), RQV> {
        let marker = root.join(OWNER_MARKER);
        let observed =
            std::fs::read_to_string(marker).map_err(|_| RQV::ReaderGuardForeignOwnerMarker)?;
        if observed.trim() != record.owner_identity() {
            return Err(RQV::ReaderGuardForeignOwnerMarker);
        }
        Ok(())
    }

    /// Acquires the shared kernel lock and verified identity for `record`.
    ///
    /// # Errors
    /// RQV-002 when an exclusive holder exists; RQV-009/010/011 when the lock
    /// object was replaced; other RQV codes for admission/I/O failures.
    pub fn acquire(root: &Path, record: ReaderLockRecord) -> Result<Self, RQV> {
        let canonical =
            std::fs::canonicalize(root).map_err(|_| RQV::ReaderGuardAdmissionNotApproved)?;
        Self::verify_owner_marker(&canonical, &record)?;
        let (lock_path, file) = Self::open_lock_file(&canonical)?;

        match file.try_lock_shared() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(RQV::ReaderLockContendedByWriter);
            }
            Err(std::fs::TryLockError::Error(_)) => {
                return Err(RQV::ReaderLockAcquisitionIoFailed);
            }
        }

        // Identity revalidation after lock: the held descriptor must name the
        // same object currently reachable through the path.
        let fd_metadata = file
            .metadata()
            .map_err(|_| RQV::ReaderLockAcquisitionIoFailed)?;
        let identity = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        let path_metadata =
            std::fs::metadata(&lock_path).map_err(|_| RQV::ReaderLockAcquisitionIoFailed)?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if identity.device() != path_identity.device() {
            let _ = file.unlock();
            return Err(RQV::ReaderLockIdentityDeviceMismatch);
        }
        if identity.inode() != path_identity.inode() {
            let _ = file.unlock();
            return Err(RQV::ReaderLockIdentityInodeMismatch);
        }

        Ok(Self {
            file: Some(file),
            lock_path,
            identity,
            record,
            released: false,
        })
    }

    /// Non-panicking classification used by callers that want the contention
    /// verdict instead of an error (mirrors the writer acquisition vocabulary).
    #[must_use]
    pub fn try_acquire(root: &Path, record: ReaderLockRecord) -> LocalReaderLockAcquisition {
        match Self::acquire(root, record) {
            Ok(_) => LocalReaderLockAcquisition::Acquired,
            Err(RQV::ReaderLockContendedByWriter) => LocalReaderLockAcquisition::Contended,
            Err(rqv) => LocalReaderLockAcquisition::Rejected(rqv),
        }
    }

    /// P39 read-only admission against an *existing* stable lock object
    /// (AF-PHASE-P39-EXECUTION@1 §6). The descriptor is opened `O_RDONLY`
    /// without `O_CREAT`, so a reader can neither create the lock identity of
    /// an existing store nor modify the writer record; a missing object fails
    /// closed with BOV-009 instead of self-establishing a lock domain
    /// (INV-P39-04). A shared `flock` on a read-only descriptor is legal on
    /// Linux and coordinates with the same `(dev, inode)` object the writer
    /// guard uses.
    ///
    /// # Errors
    /// BOV-001/003/004 admission failures, BOV-009 missing lock object,
    /// BOV-014 contention, BOV-011/012 identity drift, BOV-015/016/026 I/O or
    /// permission failures. No unlocked fallback is ever attempted.
    pub fn acquire_readonly_existing(root: &Path, record: ReaderLockRecord) -> Result<Self, BOV> {
        let canonical =
            std::fs::canonicalize(root).map_err(|_| BOV::BootstrapAdmissionNotApproved)?;
        Self::verify_owner_marker_bov(&canonical, &record)?;
        let (lock_path, file) = Self::open_existing_lock_readonly(&canonical)?;

        match file.try_lock_shared() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(BOV::BootstrapSharedLockContended);
            }
            Err(std::fs::TryLockError::Error(_)) => {
                return Err(BOV::BootstrapLockAcquisitionIoFailed);
            }
        }

        let identity = Self::post_lock_identity_bov(&file, &lock_path)?;
        Ok(Self {
            file: Some(file),
            lock_path,
            identity,
            record,
            released: false,
        })
    }

    /// P39 cooperative admission against an existing lock object with a
    /// read-write descriptor but no create permission (the P38 lock protocol
    /// for callers that already know the object exists). A missing object is
    /// BOV-009, never an implicit creation.
    ///
    /// # Errors
    /// The same BOV set as [`Self::acquire_readonly_existing`].
    pub fn acquire_existing(root: &Path, record: ReaderLockRecord) -> Result<Self, BOV> {
        let canonical =
            std::fs::canonicalize(root).map_err(|_| BOV::BootstrapAdmissionNotApproved)?;
        Self::verify_owner_marker_bov(&canonical, &record)?;
        let (lock_path, file) = Self::open_existing_lock_readwrite(&canonical)?;

        match file.try_lock_shared() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(BOV::BootstrapSharedLockContended);
            }
            Err(std::fs::TryLockError::Error(_)) => {
                return Err(BOV::BootstrapLockAcquisitionIoFailed);
            }
        }

        let identity = Self::post_lock_identity_bov(&file, &lock_path)?;
        Ok(Self {
            file: Some(file),
            lock_path,
            identity,
            record,
            released: false,
        })
    }

    fn verify_owner_marker_bov(root: &Path, record: &ReaderLockRecord) -> Result<(), BOV> {
        let marker = root.join(OWNER_MARKER);
        let Ok(observed) = std::fs::read_to_string(marker) else {
            return Err(BOV::BootstrapOwnerMarkerMissing);
        };
        if observed.trim() != record.owner_identity() {
            return Err(BOV::BootstrapOwnerMarkerForeign);
        }
        Ok(())
    }

    fn open_existing_lock_readonly(root: &Path) -> Result<(PathBuf, File), BOV> {
        let lock_path = root.join(WRITER_LOCK_NAME);
        if !lock_path.starts_with(root) {
            return Err(BOV::BootstrapLockPathNotApproved);
        }
        // Reject an unknown symlink rather than following it to a foreign inode.
        if std::fs::symlink_metadata(&lock_path)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(BOV::BootstrapLockPathNotApproved);
        }
        // O_RDONLY without O_CREAT: ENOENT proves the object is absent and
        // EACCES is an explicit permission rejection, never a fallback trigger.
        let file = OpenOptions::new()
            .read(true)
            .write(false)
            .create(false)
            .open(&lock_path)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => BOV::BootstrapLockObjectMissing,
                std::io::ErrorKind::PermissionDenied => BOV::ReadOnlyLockPermissionDenied,
                _ => BOV::BootstrapLockAcquisitionIoFailed,
            })?;
        Ok((lock_path, file))
    }

    fn open_existing_lock_readwrite(root: &Path) -> Result<(PathBuf, File), BOV> {
        let lock_path = root.join(WRITER_LOCK_NAME);
        if !lock_path.starts_with(root) {
            return Err(BOV::BootstrapLockPathNotApproved);
        }
        if std::fs::symlink_metadata(&lock_path)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(BOV::BootstrapLockPathNotApproved);
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(false)
            .truncate(false)
            .open(&lock_path)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => BOV::BootstrapLockObjectMissing,
                std::io::ErrorKind::PermissionDenied => BOV::ReadOnlyLockPermissionDenied,
                _ => BOV::BootstrapLockAcquisitionIoFailed,
            })?;
        Ok((lock_path, file))
    }

    fn post_lock_identity_bov(
        file: &File,
        lock_path: &Path,
    ) -> Result<VerifiedLocalLockIdentity, BOV> {
        let fd_metadata = file
            .metadata()
            .map_err(|_| BOV::BootstrapLockAcquisitionIoFailed)?;
        let identity = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        let path_metadata =
            std::fs::metadata(lock_path).map_err(|_| BOV::BootstrapLockObjectReplaced)?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if identity.device() != path_identity.device() {
            let _ = file.unlock();
            return Err(BOV::BootstrapLockDeviceMismatch);
        }
        if identity.inode() != path_identity.inode() {
            let _ = file.unlock();
            return Err(BOV::BootstrapLockInodeMismatch);
        }
        Ok(identity)
    }

    /// Re-validates that the held descriptor still names the lock path object.
    ///
    /// # Errors
    /// RQV-009/010/011 on identity drift, RQV-012 if the descriptor is gone.
    pub fn revalidate_identity(&self) -> Result<(), RQV> {
        let file = self.file.as_ref().ok_or(RQV::ReaderLockDescriptorNotHeld)?;
        let fd_metadata = file
            .metadata()
            .map_err(|_| RQV::ReaderLockAcquisitionIoFailed)?;
        let current = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        if current.device() != self.identity.device() || current.inode() != self.identity.inode() {
            return Err(RQV::ReaderLockFileReplaced);
        }
        let path_metadata =
            std::fs::metadata(&self.lock_path).map_err(|_| RQV::ReaderLockFileReplaced)?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if path_identity.device() != self.identity.device() {
            return Err(RQV::ReaderLockIdentityDeviceMismatch);
        }
        if path_identity.inode() != self.identity.inode() {
            return Err(RQV::ReaderLockIdentityInodeMismatch);
        }
        Ok(())
    }

    /// Validates the guard before a protected read: the descriptor is still
    /// held, the object unchanged, and the store binding still matches.
    ///
    /// # Errors
    /// RQV-005/006/012 on a released/foreign/absent guard.
    pub fn validate_read(&self, store_identity: &str) -> Result<(), RQV> {
        if self.released || self.file.is_none() {
            return Err(RQV::ReaderGuardAlreadyReleased);
        }
        self.revalidate_identity()?;
        if store_identity != self.record.store_identity() {
            return Err(RQV::ReaderGuardForeignStore);
        }
        Ok(())
    }

    /// The verified lock object identity held by this guard.
    #[must_use]
    pub const fn identity(&self) -> &VerifiedLocalLockIdentity {
        &self.identity
    }

    /// The validated reader record persisted in this guard.
    #[must_use]
    pub fn record(&self) -> &ReaderLockRecord {
        &self.record
    }

    /// The canonical lock path.
    #[must_use]
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }

    /// Whether this guard still holds the shared lock.
    #[must_use]
    pub const fn is_held(&self) -> bool {
        self.file.is_some() && !self.released
    }

    /// Deterministic acquisition evidence derived from the held lock.
    #[must_use]
    pub fn evidence(&self) -> LocalReaderLockEvidence {
        LocalReaderLockEvidence {
            store_identity: self.record.store_identity.clone(),
            owner_identity: self.record.owner_identity.clone(),
            test_run_id: self.record.test_run_id.clone(),
            reader_scope_identity: self.record.reader_scope_identity.clone(),
            pid: self.record.pid,
            lock_device: self.identity.device(),
            lock_inode: self.identity.inode(),
            shared_confirmed: self.is_held(),
        }
    }

    /// Releases the lock in place, leaving an inert guard whose read checks now
    /// fail with [`RQV::ReaderGuardAlreadyReleased`] (RQV-005).
    ///
    /// # Errors
    /// Propagates a kernel unlock I/O failure; the descriptor still releases
    /// the lock on close.
    pub fn release(&mut self) -> Result<(), RQV> {
        self.release_internal()
    }

    /// Explicitly releases the lock while consuming the guard; `Drop` provides
    /// the safety net.
    ///
    /// # Errors
    /// Propagates a kernel unlock I/O failure without losing the descriptor,
    /// which still releases the lock on close.
    pub fn unlock(mut self) -> Result<(), RQV> {
        self.release_internal()
    }

    fn release_internal(&mut self) -> Result<(), RQV> {
        if self.released {
            return Ok(());
        }
        if let Some(file) = self.file.take() {
            file.unlock()
                .map_err(|_| RQV::ReaderLockAcquisitionIoFailed)?;
        }
        self.released = true;
        Ok(())
    }
}

impl Drop for LocalKernelReaderGuard {
    fn drop(&mut self) {
        // Best effort explicit unlock; descriptor close releases the flock
        // regardless when the Option<File> is consumed on drop.
        let _ = self.release_internal();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durable::{GEN_DIR, TMP_DIR};
    use std::fs;

    static SANDBOX_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn sandbox() -> PathBuf {
        // Clock resolution can collide under the 2-thread test harness; a
        // process-global counter makes every sandbox name unique.
        let seq = SANDBOX_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("p38-reader-unit-{}-{seq}", std::process::id()));
        fs::create_dir_all(dir.join(GEN_DIR)).unwrap();
        fs::create_dir_all(dir.join(TMP_DIR)).unwrap();
        fs::write(dir.join(OWNER_MARKER), "p38-unit-owner\n").unwrap();
        fs::canonicalize(dir).unwrap()
    }

    fn record(scope: &str) -> ReaderLockRecord {
        ReaderLockRecord::new(
            "p38-unit-store",
            "p38-unit-owner",
            "p38-unit-run",
            scope,
            std::process::id(),
        )
        .unwrap()
    }

    #[test]
    fn two_shared_readers_coexist_and_exclusive_is_refused() {
        let root = sandbox();
        let reader_a = LocalKernelReaderGuard::acquire(&root, record("scope-a")).unwrap();
        let reader_b = LocalKernelReaderGuard::acquire(&root, record("scope-b")).unwrap();
        assert_eq!(reader_a.identity(), reader_b.identity());
        assert!(reader_a.evidence().shared_confirmed());
        // A second open file description asking for the exclusive lock while
        // either shared lock is held must be refused.
        let lock_path = root.join(WRITER_LOCK_NAME);
        let writer_file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .unwrap();
        assert!(matches!(
            writer_file.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        reader_a.unlock().unwrap();
        // B still holds the shared lock: the exclusive attempt stays refused.
        assert!(matches!(
            writer_file.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(reader_b);
        // With every shared descriptor closed, the exclusive lock succeeds.
        writer_file.try_lock().unwrap();
    }

    #[test]
    fn released_guard_rejects_further_read_validation() {
        let root = sandbox();
        let mut reader = LocalKernelReaderGuard::acquire(&root, record("scope-r")).unwrap();
        reader.release().unwrap();
        assert!(!reader.is_held());
        assert_eq!(
            reader.validate_read("p38-unit-store"),
            Err(RQV::ReaderGuardAlreadyReleased)
        );
    }

    #[test]
    fn foreign_owner_and_bad_records_fail_closed() {
        let root = sandbox();
        let foreign =
            ReaderLockRecord::new("p38-unit-store", "different-owner", "run", "scope", 0).unwrap();
        assert!(matches!(
            LocalKernelReaderGuard::acquire(&root, foreign),
            Err(RQV::ReaderGuardForeignOwnerMarker)
        ));
        assert_eq!(
            ReaderLockRecord::new("", "owner", "run", "scope", 0),
            Err(RQV::ReaderScopeIdentityInvalid)
        );
    }
}
