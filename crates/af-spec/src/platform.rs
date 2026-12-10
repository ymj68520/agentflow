//! Platform shims for the `af-spec` runtime **oracle** modules.
//!
//! These modules are Linux gate oracles: they stage fixtures in a real
//! filesystem and read Linux permission bits, `lstat` identity and POSIX
//! symlinks as the evidence they judge. Nothing in the shipped product path
//! reaches them (`af-composition` only uses [`crate::opcodes`]), but they are
//! part of the `af-spec` library, so they must still compile on every host the
//! product is built for.
//!
//! # Linux
//!
//! The shims are plain re-exports: `std::os::unix::fs::MetadataExt`,
//! `std::os::unix::fs::PermissionsExt` and `std::os::unix::fs::symlink`, so the
//! oracle semantics are exactly what they always were.
//!
//! # Windows
//!
//! * `(st_dev, st_ino)` has no stable std equivalent (`volume_serial_number` /
//!   `file_index` are still unstable: `windows_by_handle`,
//!   rust-lang/rust#63010) and FFI/unsafe is forbidden here, so the same
//!   attribute-word plus creation-timestamp surrogate used by
//!   `af-audit-runtime::platform` is applied.
//! * Unix mode bits are **not** reproduced. [`PermissionsExt::from_mode`] maps
//!   the owner-write bit onto the Windows read-only attribute and ignores the
//!   rest; [`PermissionsExt::mode`] reports the lossy inverse. This is a
//!   compile-level adaptation only: an oracle case that distinguishes
//!   `0o400` from `0o000`, or that relies on a directory mode denying unlink,
//!   is a Linux-only case and is **not** claimed to pass on Windows. The
//!   AF-WIN-03 capability matrix records that as
//!   `LINUX_ONLY_NOT_REQUIRED = oracle gates are not executed on Windows`.
//! * `symlink` maps to `std::os::windows::fs::symlink_file`; creating one may
//!   still require Developer Mode or elevation, which is one more reason the
//!   symlink-escape oracle cases stay Linux-only.

#[cfg(unix)]
pub(crate) use std::os::unix::fs::PermissionsExt;

// `symlink` is provided below as a pair of cfg-gated functions; re-exporting
// `std::os::unix::fs::symlink` here as well gives the module two definitions of
// the same name on unix (E0255), which is exactly what the Linux rebuild found.

/// File identity evidence, shared with the durable machinery so both crates use
/// exactly one Windows surrogate instead of two drifting copies.
pub(crate) use af_audit_runtime::platform::MetadataExt;

#[cfg(windows)]
#[allow(dead_code)]
pub(crate) trait PermissionsExt {
    /// Lossy inverse: `0o444` when read-only, else `0o644`.
    fn mode(&self) -> u32;

    /// Lossy mapping of the owner-write bit onto read-only.
    fn set_mode(&mut self, mode: u32);
}

#[cfg(windows)]
impl PermissionsExt for std::fs::Permissions {
    fn mode(&self) -> u32 {
        if self.readonly() { 0o444 } else { 0o644 }
    }

    fn set_mode(&mut self, mode: u32) {
        self.set_readonly(mode & 0o200 == 0);
    }
}

/// Apply `mode` to `path`.
///
/// Linux sets the real mode bits. Windows can only express the owner-write bit
/// (as the read-only attribute); the remaining bits are dropped, so this helper
/// never pretends to provide Unix permissions on Windows.
///
/// # Errors
/// Propagates the metadata and permission-setting errors of the platform.
#[cfg(unix)]
pub(crate) fn set_mode(path: &std::path::Path, mode: u32) -> std::io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(mode);
    std::fs::set_permissions(path, permissions)
}

/// Apply `mode` to `path`.
///
/// Linux sets the real mode bits. Windows can only express the owner-write bit
/// (as the read-only attribute); the remaining bits are dropped, so this helper
/// never pretends to provide Unix permissions on Windows.
///
/// # Errors
/// Propagates the metadata and permission-setting errors of the platform.
#[cfg(windows)]
pub(crate) fn set_mode(path: &std::path::Path, mode: u32) -> std::io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_readonly(mode & 0o200 == 0);
    std::fs::set_permissions(path, permissions)
}

/// Create a symbolic link at `link` pointing at `original`.
///
/// # Errors
/// Propagates the platform error, including the Windows privilege requirement.
#[cfg(unix)]
pub(crate) fn symlink<P: AsRef<std::path::Path>, Q: AsRef<std::path::Path>>(
    original: P,
    link: Q,
) -> std::io::Result<()> {
    std::os::unix::fs::symlink(original, link)
}

/// Create a file symbolic link at `link` pointing at `original`.
///
/// # Errors
/// Propagates the platform error, including the Windows privilege requirement.
#[cfg(windows)]
pub(crate) fn symlink<P: AsRef<std::path::Path>, Q: AsRef<std::path::Path>>(
    original: P,
    link: Q,
) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(original, link)
}
