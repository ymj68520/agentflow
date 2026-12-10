//! P41 stable genesis lock object (AF-PHASE-P41-EXECUTION@1 §6).
//!
//! The two historical lock layers each prove half of the genesis requirement:
//!
//! * the P34 [`crate::durable::crash::writer::LocalSingleWriterGuard`] creates
//!   `writer.lock` with `O_CREAT|O_EXCL` so exactly one creator wins, but holds
//!   no open descriptor, so a same-UID cooperator that replaces the path is not
//!   contained;
//! * the P35 [`crate::kernel_writer::LocalKernelWriterGuard`] holds an open
//!   descriptor with an exclusive `flock` and `(dev, inode)` revalidation, but
//!   opens with `create(true)` and therefore cannot tell first creation from
//!   opening an existing object.
//!
//! [`GenesisLockGuard`] combines the two for the genesis boundary:
//!
//! 1. first creation uses `OpenOptions::create_new(true)` (`O_EXCL`): the
//!    creator learns it *created* the domain and a second creator receives
//!    `AlreadyExists` instead of a silent open-or-create (GNV-009/010);
//! 2. the descriptor is retained and an exclusive non-blocking `flock` is
//!    acquired, so two initializers cannot each hold a working domain;
//! 3. the held descriptor `(dev, inode)` is compared against the path object,
//!    rejecting a replaced lock file (GNV-013/014);
//! 4. an existing object is reused only after its ownership record names the
//!    same store namespace — never overwritten or unlinked (GNV-011/012);
//! 5. on normal release the advisory lock is dropped but the lock object is
//!    retained: the stable domain outlives the initializer (GNV-016).
//!
//! Advisory, cooperating same-UID scope only: this is not hostile-process
//! isolation and never unlinks the object as part of normal release.

use super::GenesisError;
use crate::durable::crash::writer::{WRITER_LOCK_NAME, WriterLockRecord};
use crate::gnv::GenesisNamespaceViolation as GNV;
use crate::kernel_writer::VerifiedLocalLockIdentity;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Whether the guard created the lock object or reused a verified existing one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenesisLockEstablishment {
    /// This guard atomically created the stable lock object (`O_EXCL` won).
    Created,
    /// This guard reused an existing lock object whose identity matched.
    ReusedExisting,
}

impl GenesisLockEstablishment {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "GENESIS_LOCK_CREATED",
            Self::ReusedExisting => "GENESIS_LOCK_REUSED_EXISTING",
        }
    }
}

/// An exclusively held genesis lock domain over a stable, identity-checked
/// lock object. Dropping the guard releases the advisory `flock` but never
/// removes the file.
#[derive(Debug)]
pub struct GenesisLockGuard {
    file: Option<File>,
    lock_path: PathBuf,
    identity: VerifiedLocalLockIdentity,
    record: WriterLockRecord,
    establishment: GenesisLockEstablishment,
    released: bool,
}

impl GenesisLockGuard {
    /// Establishes the single stable lock domain for `record`.
    ///
    /// First creation is exclusive (`O_EXCL`); an existing object is reused
    /// only when its persisted ownership record names the same store identity.
    /// This is the composition of [`Self::create_object`] (the `O_EXCL`
    /// boundary) and [`Self::acquire_exclusive`] (the held-flock boundary),
    /// split so deterministic genesis fault injection can bracket each step.
    ///
    /// # Errors
    /// GNV-003 when the platform cannot satisfy the durable commit contract, so
    /// no genesis write authority may be minted (AF-WIN-B04); GNV-010/011/013/014
    /// for creation/identity conflicts, GNV-003 for sandbox containment
    /// failures, mapped I/O failures otherwise.
    pub fn establish(root: &Path, record: WriterLockRecord) -> Result<Self, GenesisError> {
        // AF-WIN-B04 admission, before the `O_EXCL` lock object is created:
        // genesis establishes the write authority for a fresh namespace, and a
        // namespace whose commit sequence can never sync a directory must not
        // receive that authority. GNV-003 is this family's existing
        // admission-not-approved code; the round reuses it rather than
        // renumbering the GNV family for one new condition.
        //
        // AF-WIN-05-CLOSURE: the decision comes from the declared platform
        // capability contract rather than from the single directory-open probe
        // (see `platform_authority`). The probe stays as a second guard.
        crate::platform_authority::require_durable_execution_admission()
            .map_err(|_| GenesisError::Gnv(GNV::SandboxAdmissionNotApproved))?;
        crate::platform::require_directory_durability(root)
            .map_err(|_| GenesisError::Gnv(GNV::SandboxAdmissionNotApproved))?;

        let (_canonical, lock_path, file, establishment) = Self::create_object(root, &record)?;
        Self::acquire_exclusive(lock_path, file, record, establishment)
    }

    /// Phase one: open-or-create the stable lock object with `O_EXCL`
    /// semantics, taking no flock yet. A second creator receives
    /// `AlreadyExists` and may only reuse a same-namespace object.
    ///
    /// # Errors
    /// GNV-010/011 on creation/identity conflict, GNV-003 on containment.
    pub(crate) fn create_object(
        root: &Path,
        record: &WriterLockRecord,
    ) -> Result<(PathBuf, PathBuf, File, GenesisLockEstablishment), GenesisError> {
        // AF-WIN-05-CLOSURE: this function *is* the `O_EXCL` boundary, so the
        // platform capability contract is enforced here as well as in
        // [`Self::establish`]. The reason is a measured bypass: the
        // fault-injection entry point `initialize_store_genesis` composes
        // `create_object` + `acquire_exclusive` directly and never calls
        // `establish`, so a gate only in `establish` would let that path create
        // a lock object and a candidate and only fail later inside `sync_dir` —
        // authority issued, then work abandoned. Placing the check on the
        // boundary itself means every composer inherits it.
        crate::platform_authority::require_durable_execution_admission()
            .map_err(|_| GenesisError::Gnv(GNV::SandboxAdmissionNotApproved))?;

        let canonical =
            std::fs::canonicalize(root).map_err(|_| GNV::SandboxAdmissionNotApproved)?;
        let lock_path = canonical.join(WRITER_LOCK_NAME);
        crate::durable::store::ensure_within(&canonical, &lock_path)?;

        // O_EXCL first creation. Success means this process is the creator.
        let create_result = OpenOptions::new()
            .write(true)
            .read(true)
            .create_new(true)
            .open(&lock_path);

        let (file, establishment) = match create_result {
            Ok(file) => (file, GenesisLockEstablishment::Created),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // AlreadyExists is never interpreted as success. Open the
                // existing object without create and validate its identity.
                let existing = OpenOptions::new()
                    .write(true)
                    .read(true)
                    .create(false)
                    .truncate(false)
                    .open(&lock_path)
                    .map_err(|_| GNV::LockObjectAlreadyExists)?;
                let persisted = std::fs::read_to_string(&lock_path)
                    .map_err(|_| GNV::LockObjectAlreadyExists)?;
                if persisted.trim().is_empty() {
                    // An empty lock object has no provable owner: fail closed
                    // rather than adopt or overwrite it.
                    return Err(GNV::LockObjectReuseIdentityMismatch.into());
                }
                let same_namespace = matches!(
                    WriterLockRecord::decode(&persisted),
                    Ok(prior) if prior.store_identity() == record.store_identity()
                );
                if !same_namespace {
                    return Err(GNV::LockObjectReuseIdentityMismatch.into());
                }
                (existing, GenesisLockEstablishment::ReusedExisting)
            }
            Err(_) => return Err(GNV::GenesisCandidateWriteFailed.into()),
        };
        Ok((canonical, lock_path, file, establishment))
    }

    /// Phase two: take the exclusive non-blocking `flock`, verify the held
    /// descriptor against the path inode and persist the ownership record.
    ///
    /// # Errors
    /// GNV-037 on contention, GNV-013 on inode drift, mapped I/O failures.
    pub(crate) fn acquire_exclusive(
        lock_path: PathBuf,
        file: File,
        record: WriterLockRecord,
        establishment: GenesisLockEstablishment,
    ) -> Result<Self, GenesisError> {
        // Exclusive non-blocking flock over the retained descriptor.
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(GNV::ConcurrentInitializerExcluded.into());
            }
            Err(std::fs::TryLockError::Error(_)) => return Err(GNV::GenesisFileSyncFailed.into()),
        }

        // Held-descriptor identity must equal the path object identity.
        let fd_metadata = file.metadata().map_err(|_| GNV::LockInodeMismatch)?;
        let identity = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        let path_metadata = std::fs::metadata(&lock_path).map_err(|_| GNV::LockInodeMismatch)?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if identity.device() != path_identity.device() || identity.inode() != path_identity.inode()
        {
            let _ = file.unlock();
            return Err(GNV::LockInodeMismatch.into());
        }

        // Persist the ownership record under the held exclusive lock. On a
        // reused object the record already matches the store namespace; we
        // refresh only the run/epoch framing, never the object identity.
        let mut writable = &file;
        writable
            .set_len(0)
            .map_err(|_| GNV::GenesisFileSyncFailed)?;
        writable
            .write_all(record.encode().as_bytes())
            .map_err(|_| GNV::GenesisFileSyncFailed)?;
        writable
            .sync_all()
            .map_err(|_| GNV::GenesisFileSyncFailed)?;

        Ok(Self {
            file: Some(file),
            lock_path,
            identity,
            record,
            establishment,
            released: false,
        })
    }

    /// Re-validates that the held descriptor still names the lock path object,
    /// closing the validate → lose-lock → still-publish window.
    ///
    /// # Errors
    /// GNV-013 when the lock object was replaced or the descriptor is gone.
    pub fn revalidate_identity(&self) -> Result<(), GenesisError> {
        let Some(file) = self.file.as_ref() else {
            return Err(GNV::LockObjectMissingForRecovery.into());
        };
        let fd_metadata = file.metadata().map_err(|_| GNV::LockInodeMismatch)?;
        let current = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        if current.device() != self.identity.device() || current.inode() != self.identity.inode() {
            return Err(GNV::LockInodeMismatch.into());
        }
        let path_metadata =
            std::fs::metadata(&self.lock_path).map_err(|_| GNV::LockInodeMismatch)?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if path_identity.device() != self.identity.device()
            || path_identity.inode() != self.identity.inode()
        {
            return Err(GNV::LockInodeMismatch.into());
        }
        Ok(())
    }

    /// Verified identity of the held lock object.
    #[must_use]
    pub const fn identity(&self) -> &VerifiedLocalLockIdentity {
        &self.identity
    }

    /// Whether this guard created or reused the lock object.
    #[must_use]
    pub const fn establishment(&self) -> GenesisLockEstablishment {
        self.establishment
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

    /// Whether the exclusive advisory lock is still held.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.file.is_some() && !self.released
    }

    /// Releases the advisory lock while retaining the lock object on disk.
    pub fn release(mut self) -> Result<(), GenesisError> {
        self.release_internal()
    }

    fn release_internal(&mut self) -> Result<(), GenesisError> {
        if self.released {
            return Ok(());
        }
        if let Some(file) = self.file.take() {
            // Unlock only; the stable lock object is intentionally not unlinked.
            file.unlock().map_err(|_| GNV::GenesisFileSyncFailed)?;
        }
        self.released = true;
        Ok(())
    }
}

impl Drop for GenesisLockGuard {
    fn drop(&mut self) {
        // Best-effort unlock; descriptor close releases the flock regardless.
        // The lock file is deliberately retained (GNV-016).
        let _ = self.release_internal();
    }
}
