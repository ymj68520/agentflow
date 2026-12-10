//! Cross-platform shims for the two operating-system primitives the durable
//! machinery depends on: filesystem object identity (`st_dev`/`st_ino`) and
//! child termination status.
//!
//! # Linux (`cfg(unix)`)
//!
//! Nothing changes: the shim is a re-export of `std::os::unix::fs::MetadataExt`
//! and `std::os::unix::process::ExitStatusExt`, so every existing call site
//! keeps using the real `lstat` `(device, inode)` pair and real POSIX signal
//! decoding.
//!
//! # Windows
//!
//! `Metadata::volume_serial_number()` and `Metadata::file_index()` — the true
//! Windows analogue of `(st_dev, st_ino)` — are still unstable
//! (`windows_by_handle`, rust-lang/rust#63010, measured with the pinned
//! toolchain: `error[E0658]`). This workspace forbids `unsafe` and does not
//! authorize platform FFI, so the alternative `GetFileInformationByHandle`
//! route is not available either.
//!
//! The stable evidence that *is* available is the object's `creation_time`
//! (100 ns FILETIME, constant for the lifetime of one filesystem object and
//! independent of content writes) together with its `file_attributes`. That
//! pair is used as a surrogate identity:
//!
//! * stable across repeated `lstat`-equivalent calls on the same object;
//! * changes when the name is rebound to a *recreated* object;
//! * unchanged by ordinary content overwrite, so revalidation does not
//!   spuriously reject legitimate in-place writes.
//!
//! Honest limits of the surrogate (documented, never claimed as equivalence):
//!
//! * it is not a volume identity, so it cannot prove two objects share one
//!   filesystem; [`same_filesystem`] therefore returns `None` on Windows and
//!   callers must fail closed;
//! * a delete-and-recreate inside one filesystem timestamp tick can reuse the
//!   same `creation_time`, so replacement detection is probabilistic rather
//!   than guaranteed;
//! * it says nothing about hard links or reparse points beyond the attribute
//!   word, which is why the AF-WIN-03 capability matrix classifies Windows
//!   store authority as weaker than Linux.
//!
//! Windows child termination has no POSIX signal: `TerminateProcess` reports an
//! exit code only. [`ExitStatusExt::signal`] returns `None` instead of
//! fabricating a signal number.

#[cfg(unix)]
pub use std::os::unix::fs::MetadataExt;

#[cfg(unix)]
pub use std::os::unix::process::ExitStatusExt;

#[cfg(windows)]
pub trait MetadataExt {
    /// Object-identity word 0. On Windows this is the attribute word.
    fn dev(&self) -> u64;

    /// Object-identity word 1. On Windows this is the creation timestamp.
    fn ino(&self) -> u64;
}

#[cfg(windows)]
impl MetadataExt for std::fs::Metadata {
    fn dev(&self) -> u64 {
        u64::from(std::os::windows::fs::MetadataExt::file_attributes(self))
    }

    fn ino(&self) -> u64 {
        std::os::windows::fs::MetadataExt::creation_time(self)
    }
}

#[cfg(windows)]
pub trait ExitStatusExt {
    /// POSIX signal number, if the platform reports one.
    fn signal(&self) -> Option<i32>;
}

#[cfg(windows)]
impl ExitStatusExt for std::process::ExitStatus {
    fn signal(&self) -> Option<i32> {
        None
    }
}

/// Whether two metadata handles provably live on one filesystem.
///
/// Linux answers from the device id. Windows returns `None`: safe std exposes
/// no volume identity, and inventing one would turn a premise check into a
/// false claim. Callers treat `None` as "not proven" and fail closed.
#[must_use]
pub fn same_filesystem(a: &std::fs::Metadata, b: &std::fs::Metadata) -> Option<bool> {
    #[cfg(unix)]
    {
        Some(a.dev() == b.dev())
    }
    #[cfg(windows)]
    {
        let _ = (a, b);
        None
    }
}

// ---------------------------------------------------------------------------
// AF-WIN-B04: durable write authority admission (AF-WIN-05A)
// ---------------------------------------------------------------------------

use std::fmt;
use std::path::{Path, PathBuf};

/// Why the platform cannot supply a durable-store prerequisite.
///
/// This is an *admission* refusal, not an I/O failure: the durable store's
/// commit contract requires a directory to be synced before a commit becomes
/// visible, and on a platform where that primitive does not exist the whole
/// commit sequence is unsatisfiable. Refusing the writer authority up front
/// keeps the refusal honest — the alternative is to grant authority, run
/// business work and then fail at step 9 of 19 of the commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurabilityUnavailable {
    /// Directory whose durable-commit primitive was probed.
    pub path: PathBuf,
    /// The operating-system answer, verbatim.
    pub detail: String,
}

impl fmt::Display for DurabilityUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "durable_write_authority_unavailable: {} cannot be used as a syncable directory object: {}",
            self.path.display(),
            self.detail
        )
    }
}

impl std::error::Error for DurabilityUnavailable {}

/// Admission precondition for every durable write authority.
///
/// The store's commit sequence (`durable::store::sync_dir`) opens a directory
/// as a file and syncs it. Before that can ever succeed the platform must be
/// able to address a directory as a file object at all. This function probes
/// exactly that necessary precondition and **does not** call `sync_all`, so on
/// the platforms where the precondition holds it costs one `open`/`close` and
/// changes no existing I/O behaviour.
///
/// Measured result on the two targets of this round:
///
/// * Linux: `File::open(dir)` succeeds, so the gate is a no-op and every
///   durable path behaves exactly as before.
/// * Windows: safe std opens a directory without `FILE_FLAG_BACKUP_SEMANTICS`,
///   so the open is refused by the operating system and the durable write
///   authority is refused here instead of failing later at the first
///   directory sync.
///
/// A path that does not exist is deliberately *not* this gate's refusal: the
/// caller's own open reports it with its historical diagnostic, so the
/// pre-existing missing-root behaviour is unchanged on every platform.
///
/// # Errors
/// [`DurabilityUnavailable`] carrying the operating-system error.
pub fn require_directory_durability(root: &Path) -> Result<(), DurabilityUnavailable> {
    match std::fs::File::open(root) {
        Ok(_directory_handle) => Ok(()),
        // A missing path is not this gate's business: the caller's own open
        // reports it with its historical diagnostic, so the pre-existing
        // missing-root behaviour is identical on every platform.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(DurabilityUnavailable {
            path: root.to_path_buf(),
            detail: error.to_string(),
        }),
    }
}

/// Full probe of the directory-sync primitive, for capability evidence.
///
/// Unlike [`require_directory_durability`] this really attempts
/// `open` + `sync_all` on the directory, which is the exact pair the commit
/// sequence performs. It is used by the AF-WIN-05A capability matrix and its
/// dedicated test rather than on the writer-admission path, because a real
/// `fsync` on every writer acquisition would be a behaviour change on the
/// platforms that already work.
///
/// # Errors
/// [`DurabilityUnavailable`] carrying the operating-system error.
pub fn directory_sync_probe(root: &Path) -> Result<(), DurabilityUnavailable> {
    match std::fs::File::open(root).and_then(|file| file.sync_all()) {
        Ok(()) => Ok(()),
        Err(error) => Err(DurabilityUnavailable {
            path: root.to_path_buf(),
            detail: error.to_string(),
        }),
    }
}
