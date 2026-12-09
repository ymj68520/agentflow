//! P45 file and directory identity contract (INV-P45-04/05).
//!
//! A path string, an opened file description and a parent directory are
//! distinct identities. This module expresses identity as the Linux
//! `(device, inode)` pair from `lstat` (`symlink_metadata`), the same
//! evidence the kernel writer guard already uses for the lock object.
//! `lstat` is used deliberately: a symlink reports its own inode rather than
//! its target's, so an identity capture never silently follows an alias.
//!
//! The revalidation helpers are cooperative-process safety only. Re-checking
//! an inode immediately before `unlink` closes accidental and cooperative
//! replacement bugs, but a hostile same-UID process can still win the race
//! between the check and the syscall; full hostile-process protection needs
//! OS mandatory controls and remains a documented non-claim (CPV-054).

use crate::cpv::CleanupProvenanceViolation as CPV;
use crate::dlv::DurableLocalViolation as DLV;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The verified identity of a filesystem object, taken from `lstat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    device: u64,
    inode: u64,
}

impl FileIdentity {
    /// Device id of the object.
    #[must_use]
    pub const fn device(&self) -> u64 {
        self.device
    }

    /// Inode of the object.
    #[must_use]
    pub const fn inode(&self) -> u64 {
        self.inode
    }
}

/// Captures the `lstat` identity of `path` without following symlinks.
///
/// # Errors
/// Propagates an I/O error when the object cannot be inspected.
pub fn identity_of(path: &Path) -> std::io::Result<FileIdentity> {
    let metadata = fs::symlink_metadata(path)?;
    Ok(FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    })
}

/// Captures the identity of the directory holding `path`.
///
/// # Errors
/// Propagates an I/O error when the parent cannot be inspected.
pub fn parent_identity_of(path: &Path) -> std::io::Result<FileIdentity> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no parent")
    })?;
    identity_of(parent)
}

/// Identity captured for one cleanup candidate at planning time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedIdentity {
    /// The candidate path (already containment-checked).
    pub path: PathBuf,
    /// `lstat` identity of the candidate itself.
    pub file_identity: FileIdentity,
    /// `lstat` identity of the candidate's parent directory.
    pub parent_identity: FileIdentity,
}

impl PlannedIdentity {
    /// Captures a planning-time identity pair for `path`.
    ///
    /// # Errors
    /// Propagates an I/O error from either `lstat` call.
    pub fn capture(path: &Path) -> std::io::Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            file_identity: identity_of(path)?,
            parent_identity: parent_identity_of(path)?,
        })
    }
}

/// Revalidates a planned candidate immediately before the unlink.
///
/// The check fails closed when the path no longer exists as the same object,
/// when either identity changed, or when the object became a symlink. The
/// containment predicate is re-applied by the caller against the admitted
/// sandbox root; this function never performs the mutation itself.
///
/// # Errors
/// CPV-027 target inode change, CPV-028 parent directory inode change,
/// CPV-029 symlink replacement, CPV-025 when the object vanished.
pub fn revalidate_candidate(root: &Path, planned: &PlannedIdentity) -> Result<(), DLV> {
    let Ok(metadata) = fs::symlink_metadata(&planned.path) else {
        return Err(DLV::CleanupProvenanceEntry(
            CPV::PathIdentityDistinctFromFileIdentity,
        ));
    };
    if metadata.file_type().is_symlink() {
        return Err(DLV::CleanupProvenanceEntry(
            CPV::TargetBecameSymlinkRejected,
        ));
    }
    let current = FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    };
    if current != planned.file_identity {
        return Err(DLV::CleanupProvenanceEntry(CPV::TargetInodeChangedRejected));
    }
    let parent = parent_identity_of(&planned.path)
        .map_err(|_| DLV::CleanupProvenanceEntry(CPV::ParentDirectoryInodeChangedRejected))?;
    if parent != planned.parent_identity {
        return Err(DLV::CleanupProvenanceEntry(
            CPV::ParentDirectoryInodeChangedRejected,
        ));
    }
    if !planned.path.starts_with(root) {
        return Err(DLV::PathEscapesSandbox);
    }
    Ok(())
}

/// True when `path` is a symlink according to `lstat` (fail-closed on error).
#[must_use]
pub fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sandbox(run: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("p45-identity-{run}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(&dir).unwrap()
    }

    #[test]
    fn identity_stable_across_stat_calls_and_detects_inode_replacement() {
        let root = sandbox("ub01");
        let target = root.join("gen-2.snap");
        fs::write(&target, b"first").unwrap();
        let planned = PlannedIdentity::capture(&target).unwrap();
        assert_eq!(identity_of(&target).unwrap(), planned.file_identity);
        // Rename a distinct inode over the name (the old inode stays alive
        // until the rename, so the replacement inode is provably different and
        // the test does not rely on immediate unlink/create inode recycling).
        let replacement = root.join("gen-2.replacement.snap");
        fs::write(&replacement, b"second").unwrap();
        fs::rename(&replacement, &target).unwrap();
        let err = revalidate_candidate(&root, &planned).unwrap_err();
        assert_eq!(err.code(), "CPV-027");
    }

    #[test]
    fn symlink_replacement_fails_closed_without_following_target() {
        let root = sandbox("ub03");
        let target = root.join("gen-3.snap");
        fs::write(&target, b"frame").unwrap();
        let planned = PlannedIdentity::capture(&target).unwrap();
        fs::remove_file(&target).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), &target).unwrap();
        let err = revalidate_candidate(&root, &planned).unwrap_err();
        assert_eq!(err.code(), "CPV-029");
        assert!(is_symlink(&target));
    }
}
