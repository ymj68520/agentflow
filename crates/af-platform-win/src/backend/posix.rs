//! POSIX backend: the existing `0600` file / `0700` directory contract.
//!
//! This backend is not a new capability. It exists so a shared caller has exactly one
//! API while the Windows path is added, and so the unix rule the product already relied
//! on keeps being enforced by the same call site. Behaviour is deliberately identical to
//! the pre-AR-02A code: files are `0600`, directories are `0700`, and a read-time check
//! rejects any object whose group or other bits grant something.

use std::fs;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use crate::error::PrivateMaterialError;
use crate::report::{Grant, GrantRole, ObjectKind, Report};

pub(crate) const BACKEND_ID: &str = "posix_mode";
pub(crate) const CONTRACT_ID: &str = "af-private-material/1:posix_mode:owner-only";

const FILE_MODE: u32 = 0o600;
const DIR_MODE: u32 = 0o700;
/// Bits that grant something to group or other.
const NON_OWNER_BITS: u32 = 0o077;

fn grant_for(mode: u32) -> Grant {
    Grant::new(
        "uid:process_owner",
        GrantRole::FilesystemOwner,
        mode,
        false,
    )
}

fn report_for(
    path: &Path,
    kind: ObjectKind,
    owner: String,
    mode: u32,
    bytes: u64,
) -> Report {
    let protected = (mode & NON_OWNER_BITS) == 0;
    Report::new(
        kind,
        BACKEND_ID,
        CONTRACT_ID,
        path.to_path_buf(),
        owner,
        protected,
        vec![grant_for(mode)],
        bytes,
        Some(mode),
    )
}

fn owner_label(metadata: &fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt as _;
    format!("uid:{}", metadata.uid())
}

/// Create one protected directory level and verify it immediately.
fn create_one(path: &Path) -> Result<Report, PrivateMaterialError> {
    fs::create_dir(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            PrivateMaterialError::AlreadyExists {
                path: path.to_path_buf(),
            }
        } else {
            PrivateMaterialError::io("create_private_dir", path, error)
        }
    })?;
    let outcome = (|| {
        fs::set_permissions(path, fs::Permissions::from_mode(DIR_MODE))
            .map_err(|error| PrivateMaterialError::io("chmod_private_dir", path, error))?;
        verify_private_dir(path)
    })();
    if outcome.is_err() {
        // Fail closed: an unprotected level must not survive to be used as a parent.
        let _ = fs::remove_dir(path);
    }
    outcome
}

pub(crate) fn create_private_file(
    path: &Path,
) -> Result<(fs::File, Report), PrivateMaterialError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(FILE_MODE);
    let file = options.open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            PrivateMaterialError::AlreadyExists {
                path: path.to_path_buf(),
            }
        } else {
            PrivateMaterialError::io("create_private_file", path, error)
        }
    })?;
    // The creation mode is masked by the process umask, which can only remove bits, but
    // the product contract is the exact mode, so assert it and verify the read-back.
    let verified = (|| {
        fs::set_permissions(path, fs::Permissions::from_mode(FILE_MODE))
            .map_err(|error| PrivateMaterialError::io("chmod_private_file", path, error))?;
        let report = verify_private_file(path, u64::MAX)?;
        Ok(report)
    })();
    match verified {
        Ok(report) => Ok((file, report)),
        Err(error) => {
            drop(file);
            let _ = fs::remove_file(path);
            Err(error)
        }
    }
}

pub(crate) fn create_private_dir_all(path: &Path) -> Result<Report, PrivateMaterialError> {
    let mut current = PathBuf::new();
    let mut last = None;
    for component in path.components() {
        // Only a Normal component names an object that can be created; the root
        // component is path syntax.
        if !matches!(component, std::path::Component::Normal(_)) {
            current.push(component);
            continue;
        }
        current.push(component);
        if fs::symlink_metadata(&current).is_ok() {
            // An existing level is never re-permissioned here; it is only accepted if it
            // already satisfies the rule, and the leaf must not exist at all.
            let metadata = fs::symlink_metadata(&current)
                .map_err(|error| PrivateMaterialError::io("stat_private_dir", &current, error))?;
            if !metadata.file_type().is_dir() {
                return Err(PrivateMaterialError::unsupported(
                    &current,
                    "an ancestor of the requested directory exists and is not a directory",
                ));
            }
            if current == path {
                return Err(PrivateMaterialError::AlreadyExists {
                    path: path.to_path_buf(),
                });
            }
            continue;
        }
        last = Some(create_one(&current)?);
    }
    last.ok_or_else(|| {
        PrivateMaterialError::AlreadyExists {
            path: path.to_path_buf(),
        }
    })
}

pub(crate) fn ensure_private_dir_all(path: &Path) -> Result<Report, PrivateMaterialError> {
    let mut current = PathBuf::new();
    let mut last = None;
    for component in path.components() {
        // Only a Normal component names an object that can be created; the root
        // component is path syntax.
        if !matches!(component, std::path::Component::Normal(_)) {
            current.push(component);
            continue;
        }
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if !metadata.file_type().is_dir() {
                    return Err(PrivateMaterialError::unsupported(
                        &current,
                        "an existing component is not a directory",
                    ));
                }
                let mode = metadata.permissions().mode() & 0o777;
                if current == path && (mode & NON_OWNER_BITS) != 0 {
                    return Err(PrivateMaterialError::NotPrivate {
                        path: current.clone(),
                        expected: format!("mode {DIR_MODE:04o} (nothing for group or other)"),
                        observed: format!("mode {mode:04o}"),
                        offending: vec![format!("group/other bits 0o{:03o}", mode & NON_OWNER_BITS)],
                    });
                }
            }
            Err(_) => {
                last = Some(create_one(&current)?);
            }
        }
    }
    match last {
        Some(report) => Ok(report),
        None => verify_private_dir(path),
    }
}

pub(crate) fn harden_private_dir(path: &Path) -> Result<Report, PrivateMaterialError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| PrivateMaterialError::io("stat_private_dir", path, error))?;
    if !metadata.file_type().is_dir() {
        return Err(PrivateMaterialError::unsupported(
            path,
            "the object to harden is not a directory",
        ));
    }
    fs::set_permissions(path, fs::Permissions::from_mode(DIR_MODE))
        .map_err(|error| PrivateMaterialError::io("chmod_private_dir", path, error))?;
    verify_private_dir(path)
}

pub(crate) fn verify_private_file(
    path: &Path,
    max_bytes: u64,
) -> Result<Report, PrivateMaterialError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| PrivateMaterialError::io("stat_private_file", path, error))?;
    if !metadata.file_type().is_file() {
        return Err(PrivateMaterialError::unsupported(
            path,
            "not a regular file (a symlink, device or directory is refused)",
        ));
    }
    if metadata.len() > max_bytes {
        return Err(PrivateMaterialError::SizeExceeded {
            path: path.to_path_buf(),
            bytes: metadata.len(),
            max_bytes,
        });
    }
    let mode = metadata.permissions().mode() & 0o777;
    if (mode & NON_OWNER_BITS) != 0 {
        return Err(PrivateMaterialError::NotPrivate {
            path: path.to_path_buf(),
            expected: format!("mode {FILE_MODE:04o} (nothing for group or other)"),
            observed: format!("mode {mode:04o}"),
            offending: vec![format!("group/other bits 0o{:03o}", mode & NON_OWNER_BITS)],
        });
    }
    Ok(report_for(
        path,
        ObjectKind::File,
        owner_label(&metadata),
        mode,
        metadata.len(),
    ))
}

pub(crate) fn verify_private_dir(path: &Path) -> Result<Report, PrivateMaterialError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| PrivateMaterialError::io("stat_private_dir", path, error))?;
    if !metadata.file_type().is_dir() {
        return Err(PrivateMaterialError::unsupported(
            path,
            "not a directory (a symlink is refused)",
        ));
    }
    let mode = metadata.permissions().mode() & 0o777;
    if (mode & NON_OWNER_BITS) != 0 {
        return Err(PrivateMaterialError::NotPrivate {
            path: path.to_path_buf(),
            expected: format!("mode {DIR_MODE:04o} (nothing for group or other)"),
            observed: format!("mode {mode:04o}"),
            offending: vec![format!("group/other bits 0o{:03o}", mode & NON_OWNER_BITS)],
        });
    }
    Ok(report_for(
        path,
        ObjectKind::Directory,
        owner_label(&metadata),
        mode,
        0,
    ))
}

/// Install the declared rule on a file that already exists.
///
/// The same explicit adoption gate as `harden_private_dir`: material written before
/// the adapter existed carries only the inherited rule, and the product either
/// adopts it deliberately or refuses to read it.
pub(crate) fn harden_private_file(path: &Path) -> Result<Report, PrivateMaterialError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| PrivateMaterialError::io("stat_private_file", path, error))?;
    if !metadata.file_type().is_file() {
        return Err(PrivateMaterialError::unsupported(
            path,
            "the object to harden is not a regular file",
        ));
    }
    fs::set_permissions(path, fs::Permissions::from_mode(FILE_MODE))
        .map_err(|error| PrivateMaterialError::io("chmod_private_file", path, error))?;
    verify_private_file(path, u64::MAX)
}
