//! Platform private-material protection, as an independent adapter.
//!
//! # Why this crate exists
//!
//! On POSIX the product protects a private file by calling `chmod 0600` and a private
//! directory by calling `chmod 0700`, and it re-asserts the mode on every read. On
//! Windows the same hooks were empty no-ops: `std::fs::Permissions` there maps to the
//! read-only *file attribute*, and `std` exposes no security-descriptor API at all, so
//! the product neither set nor re-verified any access rule for the material it
//! classified as private (`host/supervision.key`, `host/host-state.json`,
//! `host/exit-receipts/*.json`). AR-02A closes that hole under a limited grant.
//!
//! # Scope of the grant
//!
//! This crate is the whole of AR-02A. It creates private objects, re-verifies private
//! objects, and reports what it proved. It does **not** provide:
//!
//! * file or volume object identity (AR-01A),
//! * durable publication or directory durability guarantees (AR-01B),
//! * durable owner/fence or owner generation (AR-02B),
//! * process identity or exit authority (AR-03).
//!
//! A successful call here proves exactly one thing: *the object this handle names
//! carries the declared access rule, verified by reading the rule back*. It is not a
//! claim about crash consistency, object identity over time, or resistance to a
//! principal that already holds system-level control.
//!
//! # The declared rule
//!
//! Three principals get full control, and nothing else gets anything:
//!
//! | principal | why it is admitted |
//! |---|---|
//! | the current process user | the operator who owns the data |
//! | `BUILTIN\Administrators` | recovery of an operator's own data root, backup agents, and elevated maintenance; without it an elevated repair session could not read the store it owns |
//! | `NT AUTHORITY\SYSTEM` | operating-system maintenance and the services that host backup and anti-malware scanning |
//!
//! The rule is installed as a *protected* DACL (`SE_DACL_PROTECTED`), so an inheritable
//! ACE added to a parent directory later cannot widen it. There is no `Everyone`, no
//! `Authenticated Users`, no `Users` and no local `Administrator` (RID 500) entry: the
//! measured inherited rule of the previous round granted exactly those, which is the
//! gap this crate closes.
//!
//! # What is *not* claimed
//!
//! A principal holding `SeTakeOwnershipPrivilege` or `SeRestorePrivilege` can still take
//! the object. No file ACL in Windows defends against that, and this crate does not
//! pretend otherwise. The claim is narrower and checkable: the object carries no access
//! rule beyond the declared three, and the product reads that rule back before it
//! writes or trusts a secret.
//!
//! # Backends
//!
//! * **Windows** (`windows`): Win32 ACL construction and read-back verification. The
//!   effective DACL is compared as an ACE set — SID bytes plus mask plus inheritance
//!   flags — because canonical SDDL ordering is not guaranteed and a string comparison
//!   would be a false proof.
//! * **POSIX** (`posix`): the existing `0600` file / `0700` directory contract, kept in
//!   this crate so a shared caller has exactly one API and Linux behaviour cannot drift
//!   while the Windows path is added.
//!
//! # Failure contract
//!
//! Every failure is a typed error. Creation fails closed: if the rule cannot be
//! installed and verified, the object is removed and no caller can reach it, so no
//! sensitive byte is ever written under a weaker rule and no authority is published on
//! top of an unverified object.

#![deny(unsafe_op_in_unsafe_fn)]
#![warn(missing_docs)]

mod error;
mod report;

#[cfg(unix)]
#[path = "backend/posix.rs"]
mod backend;
#[cfg(windows)]
#[path = "backend/windows.rs"]
mod backend;

pub use error::PrivateMaterialError;
pub use report::{Grant, GrantRole, ObjectKind, Report};

use std::path::{Path, PathBuf};

/// Stable identifier of the backend compiled into this build.
///
/// `"windows_dacl"` when the Win32 ACL backend is active, `"posix_mode"` otherwise.
/// Evidence documents record this value so a report cannot be attributed to the wrong
/// mechanism.
#[must_use]
pub fn backend_id() -> &'static str {
    backend::BACKEND_ID
}

/// Identifier of the private-material contract this build enforces.
///
/// The identifier changes if the admitted principal set or the mask changes, so an
/// old evidence document cannot be mistaken for a statement about a newer rule.
#[must_use]
pub fn contract_id() -> &'static str {
    backend::CONTRACT_ID
}

/// An exclusively created file whose protection was installed before any byte was
/// written and then read back.
///
/// The handle is the one used to install and verify the rule, so the object that was
/// verified is the object that will be written: a path re-resolution between the check
/// and the write cannot substitute a different object.
pub struct PrivateFile {
    file: std::fs::File,
    path: PathBuf,
    report: Report,
}

impl PrivateFile {
    /// Create `path` exclusively and install the declared private rule before returning.
    ///
    /// Fails if the path already exists, if the rule cannot be installed, or if the
    /// read-back does not match the declaration. On failure the partially created
    /// object is removed, so a caller never receives a handle to a weakly protected
    /// file.
    pub fn create(path: &Path) -> Result<Self, PrivateMaterialError> {
        let (file, report) = backend::create_private_file(path)?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
            report,
        })
    }

    /// Append bytes to the protected file.
    ///
    /// The rule is already installed and verified, so this cannot widen access.
    pub fn write_all(&mut self, bytes: &[u8]) -> Result<(), PrivateMaterialError> {
        use std::io::Write as _;
        self.file.write_all(bytes).map_err(|error| {
            PrivateMaterialError::io("write_private_file", &self.path, error)
        })
    }

    /// Flush the file's data to the device.
    ///
    /// This is an ordinary `fsync`/`FlushFileBuffers`. It is *not* a directory
    /// durability guarantee; that belongs to AR-01B and remains blocked.
    pub fn sync_all(&mut self) -> Result<(), PrivateMaterialError> {
        self.file
            .sync_all()
            .map_err(|error| PrivateMaterialError::io("sync_private_file", &self.path, error))
    }

    /// The verified report produced when the object was created.
    ///
    /// This is a snapshot of the verified state *at creation*, so its size is zero for a
    /// file the caller has not written yet. Re-verifying with [`verify_private_file`]
    /// produces a report for the current state.
    #[must_use]
    pub fn report(&self) -> &Report {
        &self.report
    }

    /// The path the object was created at.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl std::fmt::Debug for PrivateFile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PrivateFile")
            .field("path", &self.path)
            .field("contract", &self.report.contract_id())
            .finish_non_exhaustive()
    }
}

/// A directory whose protection was installed at creation and then read back.
///
/// Only directories this crate created can appear here, so a caller cannot use this
/// type to re-permission a directory the product does not own.
#[derive(Debug)]
pub struct PrivateDirectory {
    path: PathBuf,
    report: Report,
}

impl PrivateDirectory {
    /// The verified report produced when the directory was created.
    #[must_use]
    pub fn report(&self) -> &Report {
        &self.report
    }

    /// The path the directory was created at.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Create `path` and every missing ancestor, protecting each directory this call
/// creates and verifying each one immediately.
///
/// Ancestors that already exist are **not** modified and **not** re-permissioned: the
/// product does not own `%LOCALAPPDATA%` and must not touch its access rule. Only the
/// components created by this call are protected, and each is verified before the next
/// level is created.
///
/// If `path` already exists as a directory, the call returns an error rather than
/// silently adopting an object whose rule it did not install. Use
/// [`ensure_private_dir_all`] when the caller must tolerate a second run.
pub fn create_private_dir_all(path: &Path) -> Result<PrivateDirectory, PrivateMaterialError> {
    let report = backend::create_private_dir_all(path)?;
    Ok(PrivateDirectory {
        path: path.to_path_buf(),
        report,
    })
}

/// Create the missing levels of `path` and protect them; for levels that already exist,
/// verify instead of changing.
///
/// This is the idempotent form the product needs: the first host start creates the
/// directory with the declared rule, a later start re-proves the same rule, and a
/// directory that fails verification is refused rather than silently repaired. Repairing
/// an existing rule is a separate, explicit decision — see [`harden_private_dir`].
pub fn ensure_private_dir_all(path: &Path) -> Result<PrivateDirectory, PrivateMaterialError> {
    let report = backend::ensure_private_dir_all(path)?;
    Ok(PrivateDirectory {
        path: path.to_path_buf(),
        report,
    })
}

/// Install the declared rule on a directory that already exists.
///
/// # Ownership gate
///
/// The caller must first establish that the directory is one the product manages — for
/// the host that means a leaf it derived from its own fixed data-root layout and already
/// confirmed by resolution. This function is deliberately separate from
/// [`ensure_private_dir_all`] exactly so that adopting a foreign directory is a
/// conscious, auditable step and never a side effect of starting the host.
///
/// Existing children keep whatever rule they already carry; only the directory itself and
/// children created afterwards are governed by the declared rule.
pub fn harden_private_dir(path: &Path) -> Result<Report, PrivateMaterialError> {
    backend::harden_private_dir(path)
}

/// Install the declared rule on a file that already exists.
///
/// # Ownership gate
///
/// The same gate as [`harden_private_dir`]: the caller must first establish that the
/// file is one the product manages. Material written before this adapter existed
/// carries only the inherited profile rule, so the product either adopts it
/// deliberately — and says so — or refuses to read it. It never reads a secret through
/// a rule it has not verified.
pub fn harden_private_file(path: &Path) -> Result<Report, PrivateMaterialError> {
    backend::harden_private_file(path)
}

/// Re-verify an existing object as a private regular file.
///
/// Used before the product reads or trusts material it classified as private. The object
/// is opened without following a reparse point, so the checked object is the object that
/// would be read.
///
/// `max_bytes` bounds the file size the caller is willing to read; a larger file is
/// refused rather than truncated.
pub fn verify_private_file(
    path: &Path,
    max_bytes: u64,
) -> Result<Report, PrivateMaterialError> {
    backend::verify_private_file(path, max_bytes)
}

/// Re-verify an existing object as a private directory.
pub fn verify_private_dir(path: &Path) -> Result<Report, PrivateMaterialError> {
    backend::verify_private_dir(path)
}
