//! Round32 fenced execution takeover and resumable-run coordination facts.
//!
//! This is an AF-R32-TAKEOVER-GRANT-001 experimental layer over the existing
//! P33-P46 local store, `RunOwnerGeneration`, `JournalWriterFence`, Reference
//! Interpreter and Worker facility. It does not change ExecutionEpoch,
//! Reducer semantics, journal commands/events, AFIDL, ABI or HashV1 domains.
//!
//! The host capability below is a same-UID local experiment, not production
//! authentication. A fresh random host secret separates R32 grants from the
//! publicly recomputable R31 historical checksum. Both processes must use the
//! same canonical approved root and the fixed Owner grant document.

use crate::budget::BudgetLimits;
use crate::durable_codec::{FrameReader, FrameWriter};
use crate::durable_run::{
    DurableRunError, HistoricalAccessBinding, RecoveredFact, fact_digest, store_identity_for,
};
use crate::error::CompositionError;
use crate::execute::{InvocationImplementation, InvocationReply, InvocationRequest};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const R32_CODEC_VERSION: &str = "r32.codec.v1";
pub const R32_GRANT_ID: &str = "AF-R32-TAKEOVER-GRANT-001";
pub const R32_GRANT_BODY_SHA256: &str =
    "0fb24e9bed5d02ef34f746e389ce094f84f6fca138550ea5a8406394450d6976";
pub const R32_GRANT_FILE: &str = "engineering/policies/round32-execution-takeover-grant.md";
pub const R34_GRANT_ID: &str = "AF-R34-DURABLE-COLLABORATION-GRANT-001";
pub const R34_GRANT_BODY_SHA256: &str =
    "1d735d473e634539e9be3193975f4640223ca9006eaf1b0e62d7150630742cfb";
pub const R34_GRANT_FILE: &str = "engineering/policies/round34-durable-collaboration-grant.md";
/// Round39 precise live-provider persistent execution grant (additive to R32).
pub const R39_LIVE_PERSISTENT_GRANT_ID: &str = "AF-R39-LIVE-PERSISTENT-GRANT-001";
pub const R39_LIVE_PERSISTENT_GRANT_BODY_SHA256: &str =
    "41dfccdae34f10019a60ef2d12890d6ff0d08e7e9a700543efa6509167d5abe3";
pub const R39_LIVE_PERSISTENT_GRANT_FILE: &str =
    "engineering/policies/round39-live-persistent-grant.md";
pub const R32_HOST_AUTHORITY_LEAF: &str = ".r32-host-authority.json";
/// Authority record schema identifier (unchanged across record versions).
pub const R32_HOST_AUTHORITY_SCHEMA: &str = "agentflow.r32.host-authority.experimental";
/// Version 2: the authority secret is stored in the record. Written only where
/// the product itself enforces and re-verifies `0600` on the file.
pub const R32_HOST_AUTHORITY_VERSION_PROTECTED: u64 = 2;
/// Version 3: metadata only. No secret is stored; the authority secret lives in
/// memory for the lifetime of the process. Written on a platform whose private
/// file protection is not product-enforced (AF-WIN-SEC §2.4/§2.6).
pub const R32_HOST_AUTHORITY_VERSION_METADATA_ONLY: u64 = 3;
/// Record field naming where the authority secret lives.
pub const R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD: &str = "secret_storage";
/// The only accepted value of [`R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD`] in a
/// metadata-only record.
pub const R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY: &str = "memory_only";
pub const R32_HOST_EXIT_RECEIPT_SCHEMA: &str = "agentflow.r32.host-exit-receipt.experimental";
pub const R34_COLLAB_EXIT_RECEIPT_SCHEMA: &str =
    "agentflow.r34.collab-host-exit-receipt.experimental";

/// Non-secret SHA-256 fingerprints (`fact_digest("agentflow.r34.authority-secret-fingerprint\x1f" + secret_hex)`)
/// of previously disclosed historical Round32 experimental authorities. Those
/// authorities remain historical artifacts only and must never be reused.
const DISCLOSED_AUTHORITY_SECRET_FINGERPRINTS: &[&str] = &[
    "761f3ae70d0d6e0c03ad41b8f54d078a864e404ab6f634c5120a8234c792b50e",
    "314f18061fe6fbb2d57013652eb3a8c60e063d59eda3152f8583116a1327bd0a",
    "7229d49d671fc1b6c1217d347d32c304c7051b4e1e70592d270b2db824f900fa",
    "5932f252917ab0237ec33cd4c1f1ad559a38dae41c29dfa442b8600931a9b4a8",
];

const MAX_AUTHORITY_FILE_BYTES: u64 = 16 * 1024;
const MAX_EXIT_RECEIPT_BYTES: u64 = 64 * 1024;

static NEXT_R32_STAGING_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
pub const FACT_KIND_R32_EXECUTION_SEAL: &str = "r32.execution_seal";
pub const FACT_KIND_R32_OWNER_ACQUIRE: &str = "r32.owner_acquire";
pub const FACT_KIND_R32_OWNER_RELEASE: &str = "r32.owner_release";
pub const FACT_KIND_R32_TURN_AUTHORITY: &str = "r32.turn_authority";
pub const FACT_KIND_R32_CHECKPOINT_AUTHORITY: &str = "r32.checkpoint_authority";
pub const FACT_KIND_R32_EFFECT_OCCUPANCY: &str = "r32.effect_occupancy";
pub const FACT_KIND_R32_EFFECT_DISPATCH: &str = "r32.effect_dispatch";
pub const FACT_KIND_R32_EFFECT_NOT_SENT: &str = "r32.effect_not_sent";
pub const FACT_KIND_R32_EFFECT_RELEASE: &str = "r32.effect_release";
pub const FACT_KIND_R32_EFFECT_RECEIPT: &str = "r32.effect_receipt";

fn r32_error(code: &'static str, detail: impl Into<String>) -> CompositionError {
    CompositionError::new(code, detail)
}

fn durable_error(detail: impl Into<String>) -> DurableRunError {
    DurableRunError::FactContinuity(detail.into())
}

fn finish_writer(writer: FrameWriter) -> Result<String, DurableRunError> {
    writer
        .finish()
        .map_err(|error| DurableRunError::CodecRejected(error.to_string()))
}

fn option_u64(value: Option<u64>) -> String {
    value.map_or_else(|| "none".to_owned(), |number| number.to_string())
}

fn parse_option_u64(value: &str) -> Option<u64> {
    if value == "none" {
        None
    } else {
        value.parse().ok()
    }
}

fn write_optional_usize(writer: &mut FrameWriter, value: Option<usize>) {
    writer.write_str(&value.map_or_else(|| "none".to_owned(), |number| number.to_string()));
}

fn read_optional_usize(reader: &mut FrameReader<'_>) -> Result<Option<usize>, DurableRunError> {
    let value = reader
        .read_str()
        .map_err(|error| DurableRunError::CodecRejected(error.to_string()))?;
    if value == "none" {
        Ok(None)
    } else {
        value
            .parse()
            .map(Some)
            .map_err(|_| durable_error(format!("invalid optional usize {value:?}")))
    }
}

fn read_usize(reader: &mut FrameReader<'_>) -> Result<usize, DurableRunError> {
    let value = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    usize::try_from(value).map_err(|_| durable_error(format!("u64 does not fit usize: {value}")))
}

/// Round38: path of a repository-pinned policy document. An installed
/// package reads the shipped copy under `<install>/runtime/`; a development
/// build keeps the workspace formal contract. Installed operation never
/// reads the development workspace.
fn owner_policy_path(grant_file: &str) -> PathBuf {
    if installed_package_mode()
        && let Ok(root) = installed_package_root()
    {
        return root.join("runtime").join(grant_file);
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(grant_file)
}

/// Verifies the exact Owner grant body persisted in the repository. This never
/// reads provider credentials or any file outside the project policy path.
pub fn verify_fixed_owner_grant() -> Result<(), CompositionError> {
    let path = owner_policy_path(R32_GRANT_FILE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        r32_error(
            "r32_owner_grant_unavailable",
            format!("{}: {error}", path.display()),
        )
    })?;
    let body = text
        .split("<!-- AF-R32-TAKEOVER-GRANT-001-BEGIN -->\n")
        .nth(1)
        .and_then(|tail| {
            tail.split("\n<!-- AF-R32-TAKEOVER-GRANT-001-END -->")
                .next()
        })
        .ok_or_else(|| r32_error("r32_owner_grant_invalid", "grant markers are missing"))?;
    let digest = crate::durable_codec::encode_lower_hex(&af_durability::journal::internal_sha2(
        body.as_bytes(),
    ));
    if digest != R32_GRANT_BODY_SHA256
        || !body.contains("授权编号：AF-R32-TAKEOVER-GRANT-001")
        || !body.contains("决定：APPROVED")
    {
        return Err(r32_error(
            "r32_owner_grant_mismatch",
            format!("Owner grant body digest {digest} does not match the approved grant"),
        ));
    }
    Ok(())
}

/// Verifies the exact Round34 Owner grant body persisted in the repository.
/// This never reads provider credentials or any file outside the policy path.
pub fn verify_round34_owner_grant() -> Result<(), CompositionError> {
    let path = owner_policy_path(R34_GRANT_FILE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        r32_error(
            "r34_owner_grant_unavailable",
            format!("{}: {error}", path.display()),
        )
    })?;
    let body = text
        .split("<!-- AF-R34-DURABLE-COLLABORATION-GRANT-001-BEGIN -->\n")
        .nth(1)
        .and_then(|tail| {
            tail.split("\n<!-- AF-R34-DURABLE-COLLABORATION-GRANT-001-END -->")
                .next()
        })
        .ok_or_else(|| {
            r32_error(
                "r34_owner_grant_invalid",
                "Round34 grant markers are missing",
            )
        })?;
    let digest = crate::durable_codec::encode_lower_hex(&af_durability::journal::internal_sha2(
        body.as_bytes(),
    ));
    if digest != R34_GRANT_BODY_SHA256
        || !body.contains("授权编号：AF-R34-DURABLE-COLLABORATION-GRANT-001")
        || !body.contains("决定：APPROVED")
    {
        return Err(r32_error(
            "r34_owner_grant_mismatch",
            format!("Round34 Owner grant body digest {digest} does not match the approved grant"),
        ));
    }
    Ok(())
}

/// Verifies the exact Round39 live-persistent Owner grant body. This reads only
/// the policy document, never the provider credential file. Installed packages
/// resolve the same digest-pinned copy under `runtime/`.
pub fn verify_round39_live_persistent_grant() -> Result<(), CompositionError> {
    let path = owner_policy_path(R39_LIVE_PERSISTENT_GRANT_FILE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        r32_error(
            "r39_live_persistent_grant_unavailable",
            format!("{}: {error}", path.display()),
        )
    })?;
    let body = text
        .split("<!-- AF-R39-LIVE-PERSISTENT-GRANT-001-BEGIN -->\n")
        .nth(1)
        .and_then(|tail| {
            tail.split("\n<!-- AF-R39-LIVE-PERSISTENT-GRANT-001-END -->")
                .next()
        })
        .ok_or_else(|| {
            r32_error(
                "r39_live_persistent_grant_invalid",
                "Round39 live-persistent grant markers are missing",
            )
        })?;
    let digest = crate::durable_codec::encode_lower_hex(&af_durability::journal::internal_sha2(
        body.as_bytes(),
    ));
    if digest != R39_LIVE_PERSISTENT_GRANT_BODY_SHA256
        || !body.contains("授权编号：AF-R39-LIVE-PERSISTENT-GRANT-001")
        || !body.contains("决定：APPROVED")
    {
        return Err(r32_error(
            "r39_live_persistent_grant_mismatch",
            format!(
                "Round39 live-persistent grant body digest {digest} does not match the approved grant"
            ),
        ));
    }
    Ok(())
}

/// Explicitly separates the single formal host approved root from isolated test
/// sandboxes and the legacy Round31 read-only historical root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostRootClass {
    /// The single canonical workspace formal host root
    /// (`<workspace>/target/agentflow-r32-studio/approved`).
    FormalHost,
    /// An isolated test sandbox strictly inside `std::env::temp_dir()` or
    /// dedicated test target directories (`target/r32-fenced-takeover-tests` /
    /// `target/r34-collaboration-tests`).
    TestSandbox,
    /// Legacy Round31 read-only historical root (`target/agentflow-durable-studio-r31`).
    ReadOnlyR31Root,
    /// The single fixed user-install data root
    /// (`$HOME/.local/share/agentflow/approved`), admitted under the
    /// Owner-approved Round38 user data-root migration contract. Same
    /// authority file, same grant binding, same symlink/escape rejections;
    /// strictly separated from the development workspace Store (an installed
    /// package never opens a development-host path, and a copied install can
    /// never mint a second Grant quota — the root identity binds the store).
    UserInstallRoot,
}

impl HostRootClass {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FormalHost => "formal_host_root",
            Self::TestSandbox => "test_sandbox",
            Self::ReadOnlyR31Root => "readonly_r31_root",
            Self::UserInstallRoot => "user_install_root",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "formal_host_root" => Some(Self::FormalHost),
            "test_sandbox" => Some(Self::TestSandbox),
            "readonly_r31_root" => Some(Self::ReadOnlyR31Root),
            "user_install_root" => Some(Self::UserInstallRoot),
            _ => None,
        }
    }
}

/// The fixed package layout marker. Its presence next to the running
/// executable (or one directory above it, for the `bin/` package layout)
/// switches the process into installed-package mode.
pub const PACKAGE_MANIFEST_LEAF: &str = "agentflow-package.json";

/// Whether this process runs from an installed AgentFlow user package
/// (`agentflow-package.json` beside the executable or its parent directory).
/// Dev builds resolve no marker and keep the development formal root.
#[must_use]
pub fn installed_package_mode() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    if dir.join(PACKAGE_MANIFEST_LEAF).is_file() {
        return true;
    }
    dir.parent()
        .is_some_and(|parent| parent.join(PACKAGE_MANIFEST_LEAF).is_file())
}

/// Canonical install root of the running installed package (the directory
/// holding `agentflow-package.json`). Only meaningful in installed mode.
pub fn installed_package_root() -> Result<PathBuf, CompositionError> {
    let exe = std::env::current_exe().map_err(|error| {
        r32_error(
            "r32_approved_root_unavailable",
            format!("executable path unavailable: {error}"),
        )
    })?;
    let dir = exe.parent().ok_or_else(|| {
        r32_error(
            "r32_approved_root_unavailable",
            "executable has no containing directory",
        )
    })?;
    for candidate in [dir.to_path_buf(), {
        dir.parent()
            .map_or_else(|| dir.to_path_buf(), std::path::Path::to_path_buf)
    }] {
        if candidate.join(PACKAGE_MANIFEST_LEAF).is_file() {
            return Ok(candidate);
        }
    }
    Err(r32_error(
        "r32_approved_root_unavailable",
        "installed package marker not found beside the executable",
    ))
}

/// Canonical base of the running user's local data (`$HOME` on Linux,
/// `%LOCALAPPDATA%` on Windows). Std-only; the platform variable is the only
/// override, so an isolated instance is a process-local environment change.
fn home_dir_canonical() -> Result<PathBuf, CompositionError> {
    crate::platform::canonical_user_base_dir().map_err(|detail| {
        r32_error("r32_approved_root_unavailable", detail)
    })
}

/// Canonical base of the fixed user data directory
/// (`$HOME/.local/share/agentflow` on Linux, `%LOCALAPPDATA%\AgentFlow` on
/// Windows). Projects, config, logs, backups and the user-install approved root
/// live under it; install directories never do.
pub fn user_data_root_path() -> Result<PathBuf, CompositionError> {
    Ok(home_dir_canonical()?.join(crate::platform::user_data_root_leaf()))
}

/// Canonical path of the single fixed user-install approved root.
pub fn user_install_root_path() -> Result<PathBuf, CompositionError> {
    Ok(user_data_root_path()?.join("approved"))
}

/// The one host root this process may open: the fixed user data root in
/// installed-package mode, the development formal root otherwise. Installed
/// mode never resolves a development-host path, and the returned class is
/// enforced by the authority open.
pub fn active_host_root_path() -> Result<(PathBuf, HostRootClass), CompositionError> {
    if installed_package_mode() {
        Ok((user_install_root_path()?, HostRootClass::UserInstallRoot))
    } else {
        Ok((formal_host_root_path()?, HostRootClass::FormalHost))
    }
}

/// The run-store root under the active host root (`<active>/runs`).
pub fn active_host_run_root_path() -> Result<PathBuf, CompositionError> {
    Ok(active_host_root_path()?.0.join("runs"))
}

fn workspace_root_canonical() -> Result<PathBuf, CompositionError> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|error| {
            r32_error(
                "r32_approved_root_unavailable",
                format!("workspace root unavailable: {error}"),
            )
        })
}

/// Canonical path of the single formal host approved root.
pub fn formal_host_root_path() -> Result<PathBuf, CompositionError> {
    Ok(workspace_root_canonical()?.join("target/agentflow-r32-studio/approved"))
}

/// Canonical path of the formal host run store root (`approved/runs`).
pub fn formal_host_run_root_path() -> Result<PathBuf, CompositionError> {
    Ok(formal_host_root_path()?.join("runs"))
}

/// Canonical path of the legacy Round31 read-only durable studio root.
pub fn readonly_r31_root_path() -> Result<PathBuf, CompositionError> {
    Ok(workspace_root_canonical()?.join(crate::durable_run::DURABLE_STUDIO_R31_ROOT))
}

fn secret_fingerprint(secret_hex: &str) -> String {
    let payload = format!("agentflow.r34.authority-secret-fingerprint\x1f{secret_hex}");
    crate::durable_codec::encode_lower_hex(&af_durability::journal::internal_sha2(
        payload.as_bytes(),
    ))
}

/// Resolves a candidate path without creating any directory on disk and rejects
/// symlinks, `..` traversal components, and empty paths.
fn resolve_candidate_path_no_create(path: &Path) -> Result<PathBuf, CompositionError> {
    use std::path::Component;
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| r32_error("r32_approved_root_unavailable", error.to_string()))?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                return Err(r32_error(
                    "r32_root_not_admitted",
                    "parent traversal component '..' is forbidden in authority root path",
                ));
            }
            Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(r32_error(
            "r32_root_not_admitted",
            "authority root path cannot be empty",
        ));
    }
    // Walk existing prefixes to reject symlinks before any directory creation,
    // while canonicalizing the deepest existing prefix (important on hosts
    // where `/tmp` or a parent mount is itself canonicalized).
    let mut existing = normalized.as_path();
    let mut tail = Vec::new();
    while !existing.exists() {
        if existing.symlink_metadata().is_ok() {
            return Err(r32_error(
                "r32_root_not_admitted",
                format!("dangling symlink rejected at {}", existing.display()),
            ));
        }
        let Some(name) = existing.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        let Some(parent) = existing.parent() else {
            break;
        };
        existing = parent;
    }
    if existing.exists() {
        let meta = existing.symlink_metadata().map_err(|error| {
            r32_error(
                "r32_approved_root_unavailable",
                format!("{}: {error}", existing.display()),
            )
        })?;
        if meta.file_type().is_symlink() {
            return Err(r32_error(
                "r32_root_not_admitted",
                format!("symlink root rejected at {}", existing.display()),
            ));
        }
    }
    let mut resolved = existing.canonicalize().map_err(|error| {
        r32_error(
            "r32_approved_root_unavailable",
            format!("{}: {error}", existing.display()),
        )
    })?;
    for segment in tail.into_iter().rev() {
        resolved.push(segment);
    }
    Ok(resolved)
}

fn is_forbidden_repo_or_delivery_path(canonical: &Path, workspace: &Path) -> bool {
    if let Ok(rel) = canonical.strip_prefix(workspace) {
        if let Some(first) = rel.components().next() {
            let name = first.as_os_str().to_string_lossy();
            if name.starts_with(".round")
                || matches!(
                    name.as_ref(),
                    "crates" | "spec" | "engineering" | "docs" | "tools" | ".git"
                )
            {
                return true;
            }
        }
    }
    canonical.components().any(|component| {
        let name = component.as_os_str().to_string_lossy();
        name == "store-samples" || name.starts_with(".round")
    })
}

fn classify_admitted_root(
    resolved: &Path,
    allow_readonly_r31: bool,
) -> Result<HostRootClass, CompositionError> {
    // Installed-package mode admits ONLY the fixed user data root. Every
    // development-host location (formal root, test sandboxes, legacy R31
    // store) is refused, so an installed product can never silently attach
    // to the development Store or mint a second Grant quota there.
    if installed_package_mode() {
        let user_root = user_install_root_path()?;
        if resolved == user_root {
            return Ok(HostRootClass::UserInstallRoot);
        }
        return Err(r32_error(
            "r32_root_not_admitted",
            format!(
                "installed package admits only the fixed user data root {}; \
                 {} is not an admitted host root",
                user_root.display(),
                resolved.display()
            ),
        ));
    }
    let workspace = workspace_root_canonical()?;
    let crate_dir = workspace.join("crates/af-composition");
    let temp_root = std::env::temp_dir()
        .canonicalize()
        .unwrap_or_else(|_| std::env::temp_dir());
    let admitted_sandboxes = [
        workspace.join("target/r32-fenced-takeover-tests"),
        workspace.join("target/r34-collaboration-tests"),
        crate_dir.join("target/r32-fenced-takeover-tests"),
        crate_dir.join("target/r34-collaboration-tests"),
    ];
    if resolved.starts_with(&temp_root) && resolved != temp_root {
        if is_forbidden_repo_or_delivery_path(resolved, &workspace) {
            return Err(r32_error(
                "r32_root_not_admitted",
                format!(
                    "path {} lies inside a forbidden repository or historical archive directory",
                    resolved.display()
                ),
            ));
        }
        return Ok(HostRootClass::TestSandbox);
    }
    if admitted_sandboxes
        .iter()
        .any(|sandbox| resolved.starts_with(sandbox) && resolved != sandbox)
    {
        return Ok(HostRootClass::TestSandbox);
    }
    // The two legacy Round31 read-only roots are EXACT pinned workspace
    // paths (never prefixes), governed by their own weaker read-only class.
    // They are admitted BEFORE the general repository backstop: the backstop
    // shadows arbitrary paths, not these enumerated roots. (Round39 P0 fix —
    // the backstop ordering made this classification unreachable, breaking
    // the legal grant-issuance reopen path on the default durable root.)
    if allow_readonly_r31 {
        let r31_root = readonly_r31_root_path()?;
        let crate_r31_root = crate_dir.join(crate::durable_run::DURABLE_STUDIO_R31_ROOT);
        if resolved == r31_root || resolved == crate_r31_root {
            return Ok(HostRootClass::ReadOnlyR31Root);
        }
    }
    if is_forbidden_repo_or_delivery_path(resolved, &workspace) {
        return Err(r32_error(
            "r32_root_not_admitted",
            format!(
                "path {} lies inside a forbidden repository or historical archive directory",
                resolved.display()
            ),
        ));
    }
    let formal = formal_host_root_path()?;
    if resolved == formal {
        return Ok(HostRootClass::FormalHost);
    }
    if resolved.starts_with(&formal) {
        return Err(r32_error(
            "r32_nested_authority_forbidden",
            format!(
                "path {} is nested inside the formal host root {}; reuse the parent authority",
                resolved.display(),
                formal.display()
            ),
        ));
    }
    // Round38 migration contract (Owner-approved): the fixed user data root
    // is a legitimate host root in development mode too, classified as its
    // own class so the authority file records exactly which store opened.
    if let Ok(user_root) = user_install_root_path()
        && resolved == user_root
    {
        return Ok(HostRootClass::UserInstallRoot);
    }
    Err(r32_error(
        "r32_root_not_admitted",
        format!(
            "root {} is neither the canonical formal host root {}, the fixed user data root, nor an admitted isolated test sandbox",
            resolved.display(),
            formal.display()
        ),
    ))
}

fn check_private_regular_file(
    path: &Path,
    max_bytes: u64,
    code: &'static str,
) -> Result<(), CompositionError> {
    // AF-WIN-NEXT2 N2-02 §4.4: one call site, two mechanisms. POSIX verifies the
    // 0600 mode (unchanged); Windows verifies the protected DACL through the
    // handle that was opened without following a reparse point. The check is no
    // longer a no-op on Windows, which is the whole point of AR-02A.
    match crate::platform::verify_private_host_file_typed(path, max_bytes) {
        Ok(_report) => Ok(()),
        // A rule wider than declared is a possible disclosure: the caller must not
        // read the secret through this object, and the reason is reported as such
        // instead of being folded into a generic validation failure.
        Err(error) if error.is_disclosure_risk() => {
            Err(r32_error("r32_host_authority_disclosed", error.to_string()))
        }
        Err(error) => Err(r32_error(code, error.to_string())),
    }
}

/// Name of a staging file inside `parent`, unique per process and per call.
fn r32_staging_path(parent: &Path) -> std::path::PathBuf {
    parent.join(format!(
        ".r32-tmp-{}-{}",
        std::process::id(),
        NEXT_R32_STAGING_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ))
}

/// Create `staging`, write `bytes` and flush them, with the private rule installed
/// before the first byte is written.
fn stage_private_bytes(
    staging: &Path,
    bytes: &[u8],
    error_code: &'static str,
) -> Result<(), CompositionError> {
    let mut file = crate::platform::create_private_host_file(staging).map_err(|detail| {
        r32_error(error_code, format!("{}: {detail}", staging.display()))
    })?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| r32_error(error_code, error.to_string()))?;
    drop(file);
    Ok(())
}

fn write_private_file_atomic(
    path: &Path,
    bytes: &[u8],
    error_code: &'static str,
) -> Result<(), CompositionError> {
    let parent = path.parent().ok_or_else(|| {
        r32_error(
            error_code,
            format!("{} has no parent directory", path.display()),
        )
    })?;
    let staging = r32_staging_path(parent);
    let outcome = (|| -> Result<(), CompositionError> {
        stage_private_bytes(&staging, bytes, error_code)?;
        // Publication by link: `hard_link` fails if the destination exists, so this
        // primitive can only ever create a record, never overwrite a live one. A
        // caller that needs to replace a record must go through
        // `replace_authority_record`, which states exactly what it preserves.
        std::fs::hard_link(&staging, path)
            .map_err(|error| r32_error(error_code, format!("{}: {error}", path.display())))?;
        let _ = std::fs::remove_file(&staging);
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if outcome.is_err() {
        let _ = std::fs::remove_file(&staging);
    }
    outcome
}

/// Draw a fresh 32-byte authority secret from the platform CSPRNG.
fn fresh_authority_secret() -> Result<String, CompositionError> {
    let mut random = [0u8; 32];
    crate::platform::random_bytes(&mut random).map_err(|error| {
        r32_error(
            "r32_host_authority_unavailable",
            format!("local random capability source failed: {error}"),
        )
    })?;
    Ok(crate::durable_codec::encode_lower_hex(&random))
}

/// Build the authority record for this platform.
///
/// `secret_hex = Some` produces the protected form (version 2) and must only be
/// used where [`crate::platform::may_persist_authority_secret`] holds;
/// `None` produces the metadata-only form (version 3) that never contains a
/// secret.
fn authority_record_value(
    approved_root: &Path,
    root_class: HostRootClass,
    secret_hex: Option<&str>,
) -> Value {
    let mut value = json!({
        "schema": R32_HOST_AUTHORITY_SCHEMA,
        "version": if secret_hex.is_some() {
            R32_HOST_AUTHORITY_VERSION_PROTECTED
        } else {
            R32_HOST_AUTHORITY_VERSION_METADATA_ONLY
        },
        "approved_root": approved_root.to_string_lossy(),
        "root_class": root_class.as_str(),
        "grant_id": R32_GRANT_ID,
        "grant_body_sha256": R32_GRANT_BODY_SHA256,
    });
    match secret_hex {
        Some(secret) => value["secret_hex"] = json!(secret),
        None => {
            value[R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD] =
                json!(R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY);
        }
    }
    value
}

/// Whether a legacy protected-secret authority record may be rewritten
/// automatically in a root of this class.
///
/// N2-02 §4.2: a real store is never migrated on its own. Its record is a
/// historical execution authority that receipts may still reference, so replacing
/// it without an operator's decision would silently change recorded authority. Only
/// a synthetic test sandbox may be declassified automatically.
#[must_use]
pub fn legacy_authority_record_transition_allowed(root_class: HostRootClass) -> bool {
    matches!(root_class, HostRootClass::TestSandbox)
}

/// Replace an existing authority record with `value`.
///
/// Used only to declassify a record an earlier candidate wrote with an unprotected
/// secret, and only for an isolated test sandbox: `open_with_policy` refuses to
/// migrate a real store automatically (N2-02 §4.2).
///
/// # Publication contract (N2-02 §4.3)
///
/// The new record is fully prepared first — created with the private rule already
/// installed, written, flushed — and only then published with a single replace.
/// The replace keeps the destination either the previous record or the new one;
/// it is never absent in between, and a failure removes only the staging file we
/// created.
///
/// The previous implementation retried a failed replace by deleting the live
/// record and renaming the new one into its place. That is a destructive
/// degradation: on any failure after the delete the historical authority fact is
/// gone and no valid record exists. It is removed.
fn replace_authority_record(path: &Path, value: &Value) -> Result<(), CompositionError> {
    let parent = path.parent().ok_or_else(|| {
        r32_error(
            "r32_host_authority_write_failed",
            format!("{} has no parent directory", path.display()),
        )
    })?;
    let staging = r32_staging_path(parent);
    let bytes = value.to_string();
    let outcome = (|| -> Result<(), CompositionError> {
        stage_private_bytes(&staging, bytes.as_bytes(), "r32_host_authority_write_failed")?;
        // `std::fs::rename` is `rename(2)` on unix and `MoveFileEx` with
        // `MOVEFILE_REPLACE_EXISTING` on Windows: both replace an existing
        // destination. What this does not prove is crash durability of the
        // replace, which is AR-01B and stays blocked.
        std::fs::rename(&staging, path).map_err(|error| {
            r32_error(
                "r32_host_authority_write_failed",
                format!("{}: {error}; the previous record is unchanged", path.display()),
            )
        })?;
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if outcome.is_err() {
        // Only the file this call created is removed; the live record is not touched.
        let _ = std::fs::remove_file(&staging);
    }
    outcome
}

/// Opaque proof that a real child process owned by the supervising host exited
/// cleanly with status 0 via `std::process::Child::wait`. Fields are private so
/// no RPC or caller can forge or self-report a PID/exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedChildExit {
    process_id: u32,
    exit_code: i32,
}

impl ObservedChildExit {
    #[must_use]
    pub const fn process_id(&self) -> u32 {
        self.process_id
    }

    #[must_use]
    pub const fn exit_code(&self) -> i32 {
        self.exit_code
    }

    /// Round38: carries the observation of a REAL reap performed by a
    /// supervising host outside this library (the user-package launcher).
    /// The constructor is honest by contract: the caller must have executed
    /// the actual `Child::wait` and observed exactly these values, and every
    /// receipt recorded from it re-verifies the disk owner release and PID
    /// binding, so an observation can never mint a receipt for an owner it
    /// does not match.
    #[must_use]
    pub const fn from_reaped(process_id: u32, exit_code: i32) -> Self {
        Self {
            process_id,
            exit_code,
        }
    }
}

/// Same-UID experimental host authority rooted at one canonical experiment
/// directory. The random secret is never written into run facts or reports.
#[derive(Clone)]
pub struct R32HostAuthority {
    approved_root: PathBuf,
    root_class: HostRootClass,
    secret_hex: String,
}

impl std::fmt::Debug for R32HostAuthority {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("R32HostAuthority")
            .field("approved_root", &self.approved_root)
            .field("root_class", &self.root_class)
            .field("secret_hex", &"[REDACTED]")
            .finish()
    }
}

impl R32HostAuthority {
    /// Opens the single canonical formal host approved root. Strictly refuses
    /// test sandboxes, arbitrary directories, nested roots, and disclosed
    /// authorities.
    pub fn open_formal_host_root(approved_root: &Path) -> Result<Self, CompositionError> {
        let authority =
            Self::open_with_policy(approved_root, Some(HostRootClass::FormalHost), false)?;
        Ok(authority)
    }

    /// Opens THE host root this process is authorized to use: the fixed user
    /// data root in installed-package mode (class `user_install_root`), the
    /// development formal root otherwise. This is the single entry the
    /// product host uses, so an installed package can never open a
    /// development-host Store and a dev process never mistakes the user root
    /// for the formal one.
    pub fn open_active_host_root() -> Result<Self, CompositionError> {
        let (root, class) = active_host_root_path()?;
        Self::open_with_policy(&root, Some(class), false)
    }

    /// Opens an isolated test sandbox authority strictly outside the formal
    /// host approved root.
    pub fn open_test_sandbox(sandbox_root: &Path) -> Result<Self, CompositionError> {
        Self::open_with_policy(sandbox_root, Some(HostRootClass::TestSandbox), false)
    }

    /// Opens an authority for an admitted formal host root OR an isolated test
    /// sandbox. Rejects arbitrary directories, repo/archive paths, symlinks,
    /// nested authorities inside the formal root, and previously disclosed
    /// authorities BEFORE creating any directory.
    pub fn open(approved_root: &Path) -> Result<Self, CompositionError> {
        Self::open_with_policy(approved_root, None, false)
    }

    /// Resolves the authority governing a durable `run_root` without minting a
    /// nested second `.r32-host-authority.json` inside `approved/runs`.
    pub fn open_for_run_root(run_root: &Path) -> Result<Self, CompositionError> {
        let resolved = resolve_candidate_path_no_create(run_root)?;
        if let Some(parent) = resolved.parent()
            && parent.join(R32_HOST_AUTHORITY_LEAF).exists()
        {
            let parent_authority = Self::open_with_policy(parent, None, false)?;
            let _ = parent_authority.contain_run_root(&resolved)?;
            return Ok(parent_authority);
        }
        Self::open_with_policy(&resolved, None, true)
    }

    pub fn open_with_policy(
        approved_root: &Path,
        required_class: Option<HostRootClass>,
        allow_readonly_r31: bool,
    ) -> Result<Self, CompositionError> {
        verify_fixed_owner_grant()?;
        let resolved = resolve_candidate_path_no_create(approved_root)?;
        let root_class = classify_admitted_root(&resolved, allow_readonly_r31)?;
        if let Some(expected) = required_class
            && root_class != expected
        {
            return Err(r32_error(
                "r32_root_class_mismatch",
                format!(
                    "root {} classified as {}, expected {}",
                    resolved.display(),
                    root_class.as_str(),
                    expected.as_str()
                ),
            ));
        }
        std::fs::create_dir_all(&resolved).map_err(|error| {
            r32_error(
                "r32_approved_root_unavailable",
                format!("{}: {error}", resolved.display()),
            )
        })?;
        let approved_root = resolved.canonicalize().map_err(|error| {
            r32_error(
                "r32_approved_root_unavailable",
                format!("{}: {error}", resolved.display()),
            )
        })?;
        let path = approved_root.join(R32_HOST_AUTHORITY_LEAF);
        if path.symlink_metadata().is_ok() {
            check_private_regular_file(
                &path,
                MAX_AUTHORITY_FILE_BYTES,
                "r32_host_authority_invalid",
            )?;
            let text = std::fs::read_to_string(&path).map_err(|error| {
                r32_error(
                    "r32_host_authority_unavailable",
                    format!("{}: {error}", path.display()),
                )
            })?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|error| r32_error("r32_host_authority_invalid", error.to_string()))?;
            let object = value.as_object().ok_or_else(|| {
                r32_error(
                    "r32_host_authority_invalid",
                    "authority file must be JSON object",
                )
            })?;
            let keys: BTreeSet<&str> = object.keys().map(String::as_str).collect();
            let v1_keys: BTreeSet<&str> = [
                "schema",
                "version",
                "approved_root",
                "grant_id",
                "grant_body_sha256",
                "secret_hex",
            ]
            .into_iter()
            .collect();
            let v2_keys: BTreeSet<&str> = [
                "schema",
                "version",
                "approved_root",
                "root_class",
                "grant_id",
                "grant_body_sha256",
                "secret_hex",
            ]
            .into_iter()
            .collect();
            let v3_keys: BTreeSet<&str> = [
                "schema",
                "version",
                "approved_root",
                "root_class",
                "grant_id",
                "grant_body_sha256",
                R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD,
            ]
            .into_iter()
            .collect();
            let valid_version = (keys == v1_keys && value["version"] == 1)
                || (keys == v2_keys && value["version"] == json!(R32_HOST_AUTHORITY_VERSION_PROTECTED))
                || (keys == v3_keys
                    && value["version"] == json!(R32_HOST_AUTHORITY_VERSION_METADATA_ONLY));
            if !valid_version
                || value["schema"] != R32_HOST_AUTHORITY_SCHEMA
                || value["grant_id"] != R32_GRANT_ID
            {
                return Err(r32_error(
                    "r32_host_authority_invalid",
                    "host authority schema, version, grant_id or fields are invalid",
                ));
            }
            if keys == v2_keys || keys == v3_keys {
                let recorded_class = value["root_class"]
                    .as_str()
                    .and_then(HostRootClass::parse)
                    .ok_or_else(|| {
                        r32_error("r32_host_authority_invalid", "invalid root_class field")
                    })?;
                if recorded_class != root_class {
                    return Err(r32_error(
                        "r32_root_class_mismatch",
                        format!(
                            "authority file root_class {} does not match admitted class {}",
                            recorded_class.as_str(),
                            root_class.as_str()
                        ),
                    ));
                }
            }
            let recorded_root = value["approved_root"].as_str().unwrap_or_default();
            if recorded_root != approved_root.to_string_lossy()
                || value["grant_body_sha256"] != R32_GRANT_BODY_SHA256
            {
                return Err(r32_error(
                    "r32_host_authority_invalid",
                    "host authority root or grant is invalid",
                ));
            }
            if keys == v3_keys {
                // Metadata-only record: this platform never persisted a secret,
                // so the authority secret is regenerated in memory. Any receipt
                // signed by an earlier process stays unverifiable and the
                // restore gates remain closed instead of trusting an
                // unprotected key.
                if value[R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD]
                    != json!(R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY)
                {
                    return Err(r32_error(
                        "r32_host_authority_invalid",
                        "secret_storage must be memory_only in a metadata-only authority record",
                    ));
                }
                return Ok(Self {
                    approved_root,
                    root_class,
                    secret_hex: fresh_authority_secret()?,
                });
            }
            // v1/v2 carry the secret on disk. That form is only legitimate
            // where the product enforces the file mode itself.
            let secret_hex = value["secret_hex"].as_str().unwrap_or_default().to_owned();
            if secret_hex.len() != 64 || !secret_hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(r32_error(
                    "r32_host_authority_invalid",
                    "host authority secret encoding is invalid",
                ));
            }
            if !crate::platform::may_persist_authority_secret() {
                // AF-WIN-SEC wrote this secret with no protection basis. It must not
                // be read or trusted here.
                let recorded_version = value["version"].clone();
                if !legacy_authority_record_transition_allowed(root_class) {
                    // N2-02 §4.2. A legacy protected-secret record in a real store is
                    // a historical authority fact. Rewriting it automatically would
                    // silently discard an execution authority that may still be
                    // referenced by receipts, so the host refuses and says what the
                    // operator can do instead. Nothing is read from the secret and
                    // nothing on disk is touched.
                    return Err(r32_error(
                        "r32_host_authority_legacy_record_requires_operator_action",
                        format!(
                            "{} is a version-{} authority record holding an on-disk authority secret, and \
                             this build's private-material basis ({}) does not qualify to protect it. The \
                             record is left exactly as found and its secret is not read. To continue, move \
                             that file aside deliberately — this discards the old authority secret and \
                             invalidates any exit receipt signed with it — or run on a platform whose basis \
                             is product-enforced. The host does not rewrite a live authority record on its \
                             own.",
                            path.display(),
                            recorded_version,
                            crate::platform::private_material_basis_id()
                        ),
                    ));
                }
                // Isolated test sandbox: synthetic state, so declassifying it is
                // legitimate. The publication contract in `replace_authority_record`
                // keeps the record present throughout.
                let replacement = authority_record_value(&approved_root, root_class, None);
                replace_authority_record(&path, &replacement)?;
                return Ok(Self {
                    approved_root,
                    root_class,
                    secret_hex: fresh_authority_secret()?,
                });
            }
            let fingerprint = secret_fingerprint(&secret_hex);
            if DISCLOSED_AUTHORITY_SECRET_FINGERPRINTS.contains(&fingerprint.as_str()) {
                return Err(r32_error(
                    "r32_host_authority_disclosed",
                    "previously disclosed experimental authority must not be reused",
                ));
            }
            return Ok(Self {
                approved_root,
                root_class,
                secret_hex,
            });
        }

        let secret_hex = fresh_authority_secret()?;
        let value = if crate::platform::may_persist_authority_secret() {
            authority_record_value(&approved_root, root_class, Some(&secret_hex))
        } else {
            authority_record_value(&approved_root, root_class, None)
        };
        match write_private_file_atomic(
            &path,
            value.to_string().as_bytes(),
            "r32_host_authority_write_failed",
        ) {
            Ok(()) => {}
            Err(_) if path.exists() => {
                return Self::open_with_policy(&approved_root, required_class, allow_readonly_r31);
            }
            Err(error) => return Err(error),
        }
        Ok(Self {
            approved_root,
            root_class,
            secret_hex,
        })
    }

    #[must_use]
    pub fn approved_root(&self) -> &Path {
        &self.approved_root
    }

    #[must_use]
    pub const fn root_class(&self) -> HostRootClass {
        self.root_class
    }

    /// Non-secret sanitized fingerprint identifying this host authority root
    /// without disclosing `secret_hex`.
    #[must_use]
    pub fn sanitized_identity_digest(&self) -> String {
        fact_digest(&format!(
            "agentflow.r34.authority-id\x1f{}\x1f{}\x1f{}",
            self.root_class.as_str(),
            self.approved_root.to_string_lossy(),
            secret_fingerprint(&self.secret_hex)
        ))
    }

    pub fn contain_run_root(&self, run_root: &Path) -> Result<PathBuf, CompositionError> {
        let resolved = resolve_candidate_path_no_create(run_root)?;
        if !resolved.starts_with(&self.approved_root) || resolved == self.approved_root {
            return Err(r32_error(
                "r32_run_root_not_approved",
                format!(
                    "run root {} is not a strict child of approved root {}",
                    resolved.display(),
                    self.approved_root.display()
                ),
            ));
        }
        std::fs::create_dir_all(&resolved).map_err(|error| {
            r32_error(
                "r32_run_root_unavailable",
                format!("{}: {error}", resolved.display()),
            )
        })?;
        let canonical = resolved.canonicalize().map_err(|error| {
            r32_error(
                "r32_run_root_unavailable",
                format!("{}: {error}", resolved.display()),
            )
        })?;
        if !canonical.starts_with(&self.approved_root) || canonical == self.approved_root {
            return Err(r32_error(
                "r32_run_root_not_approved",
                format!(
                    "run root {} is not a strict child of approved root {}",
                    canonical.display(),
                    self.approved_root.display()
                ),
            ));
        }
        Ok(canonical)
    }

    /// Reaps a real supervised child process via `Child::wait` and requires a
    /// clean zero exit status. Returns an opaque `ObservedChildExit` that can
    /// mint signed exit receipts for all Runs and Collaborations owned by that
    /// exact PID without calling `Child::wait` twice.
    pub fn reap_child(
        &self,
        child: &mut std::process::Child,
    ) -> Result<ObservedChildExit, CompositionError> {
        let process_id = child.id();
        let status = child.wait().map_err(|error| {
            r32_error(
                "r32_host_exit_observation_failed",
                format!("Child::wait failed: {error}"),
            )
        })?;
        let exit_code = status.code().ok_or_else(|| {
            r32_error(
                "r32_takeover_old_process_not_reaped",
                "the old host terminated by signal rather than a controlled zero exit",
            )
        })?;
        if exit_code != 0 {
            return Err(r32_error(
                "r32_takeover_old_process_not_reaped",
                format!("old host exit code {exit_code} is not zero"),
            ));
        }
        Ok(ObservedChildExit {
            process_id,
            exit_code,
        })
    }

    /// Binds a Round31 read-only correlation token to this root's host secret.
    /// This capability never authorizes execution or takeover.
    #[must_use]
    pub fn seal_historical_capability(
        &self,
        run_id: &str,
        access: &HistoricalAccessBinding,
        binding_digest_hex: &str,
        correlation_token: &str,
    ) -> String {
        let mut writer = FrameWriter::new();
        writer.write_str("agentflow.r31.read-only-host-capability");
        writer.write_str(&self.secret_hex);
        writer.write_str(run_id);
        writer.write_str(&access.session_id);
        writer.write_str(&access.project_id);
        writer.write_str(binding_digest_hex);
        writer.write_str(correlation_token);
        fact_digest(&writer.finish().unwrap_or_default())
    }

    /// Seals a versioned Session/Profile projection record for integrity. This
    /// proof is not an execution grant and carries no business authority.
    #[must_use]
    pub fn seal_persistent_record(
        &self,
        kind: &str,
        identity: &str,
        revision: u64,
        record_digest: &str,
    ) -> String {
        let mut writer = FrameWriter::new();
        writer.write_str("agentflow.r33.persistent-projection-integrity");
        writer.write_str(&self.secret_hex);
        writer.write_str(kind);
        writer.write_str(identity);
        writer.write_u64(revision);
        writer.write_str(record_digest);
        fact_digest(&writer.finish().unwrap_or_default())
    }

    /// Verifies a projection integrity proof without granting execution.
    pub fn verify_persistent_record(
        &self,
        kind: &str,
        identity: &str,
        revision: u64,
        record_digest: &str,
        proof: &str,
    ) -> Result<(), CompositionError> {
        if self.seal_persistent_record(kind, identity, revision, record_digest) != proof {
            return Err(r32_error(
                "persistent_projection_integrity_rejected",
                "record kind/identity/revision/digest proof mismatch",
            ));
        }
        Ok(())
    }

    /// Seals an authoritative projection Head pointer tying head revision,
    /// head record digest, and full chain digest to this host authority.
    #[must_use]
    pub fn seal_persistent_head(
        &self,
        kind: &str,
        identity: &str,
        head_revision: u64,
        head_digest: &str,
        chain_digest: &str,
    ) -> String {
        let mut writer = FrameWriter::new();
        writer.write_str("agentflow.r34.persistent-projection-head");
        writer.write_str(&self.secret_hex);
        writer.write_str(self.approved_root.to_string_lossy().as_ref());
        writer.write_str(kind);
        writer.write_str(identity);
        writer.write_u64(head_revision);
        writer.write_str(head_digest);
        writer.write_str(chain_digest);
        fact_digest(&writer.finish().unwrap_or_default())
    }

    /// Verifies an authoritative projection Head pointer proof.
    pub fn verify_persistent_head(
        &self,
        kind: &str,
        identity: &str,
        head_revision: u64,
        head_digest: &str,
        chain_digest: &str,
        proof: &str,
    ) -> Result<(), CompositionError> {
        if self.seal_persistent_head(kind, identity, head_revision, head_digest, chain_digest)
            != proof
        {
            return Err(r32_error(
                "persistent_record_head_invalid",
                "projection head proof mismatch",
            ));
        }
        Ok(())
    }

    /// Mints a fresh nonsemantic owner label bound to this host, process and a
    /// process-local monotonic sequence. It is not an ExecutionEpoch or a
    /// publicly chosen Session/Project identity.
    #[must_use]
    pub fn new_owner_id(&self, role: &str) -> String {
        static NEXT_OWNER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let sequence = NEXT_OWNER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let digest = fact_digest(&format!(
            "r32.owner-id\x1f{}\x1f{}\x1f{}\x1f{sequence}",
            self.secret_hex,
            role,
            std::process::id()
        ));
        format!(
            "r32-{role}-{}-{sequence}-{}",
            std::process::id(),
            &digest[..24]
        )
    }

    pub fn issue_grant(
        &self,
        run_root: &Path,
        run_id: &str,
        access: &HistoricalAccessBinding,
        scope: &str,
        new_owner_id: &str,
    ) -> Result<R32ExecutionGrant, CompositionError> {
        if !matches!(scope, "execute_initial" | "execution_takeover") {
            return Err(r32_error(
                "r32_execution_grant_scope_rejected",
                format!("unsupported R32 grant scope {scope:?}"),
            ));
        }
        let run_root = self.contain_run_root(run_root)?;
        let mut grant = R32ExecutionGrant {
            grant_id: R32_GRANT_ID.to_owned(),
            grant_body_sha256: R32_GRANT_BODY_SHA256.to_owned(),
            scope: scope.to_owned(),
            run_id: run_id.to_owned(),
            store_identity: store_identity_for(run_id),
            approved_root: self.approved_root.to_string_lossy().into_owned(),
            run_root: run_root.to_string_lossy().into_owned(),
            session_id: access.session_id.clone(),
            project_id: access.project_id.clone(),
            new_owner_id: new_owner_id.to_owned(),
            capability: String::new(),
        };
        grant.capability = self.derive_capability(&grant);
        Ok(grant)
    }

    fn derive_capability(&self, grant: &R32ExecutionGrant) -> String {
        let mut writer = FrameWriter::new();
        writer.write_str("agentflow.r32.execution-grant-capability");
        writer.write_str(R32_CODEC_VERSION);
        writer.write_str(&self.secret_hex);
        for field in grant.binding_fields() {
            writer.write_str(&field);
        }
        let material = writer.finish().unwrap_or_default();
        fact_digest(&material)
    }

    pub fn verify_grant(
        &self,
        grant: &R32ExecutionGrant,
        run_root: &Path,
        run_id: &str,
        access: &HistoricalAccessBinding,
        scope: &str,
        new_owner_id: &str,
    ) -> Result<(), CompositionError> {
        let canonical_root = run_root
            .canonicalize()
            .map_err(|error| r32_error("r32_run_root_unavailable", error.to_string()))?;
        let expected = R32ExecutionGrant {
            grant_id: R32_GRANT_ID.to_owned(),
            grant_body_sha256: R32_GRANT_BODY_SHA256.to_owned(),
            scope: scope.to_owned(),
            run_id: run_id.to_owned(),
            store_identity: store_identity_for(run_id),
            approved_root: self.approved_root.to_string_lossy().into_owned(),
            run_root: canonical_root.to_string_lossy().into_owned(),
            session_id: access.session_id.clone(),
            project_id: access.project_id.clone(),
            new_owner_id: new_owner_id.to_owned(),
            capability: grant.capability.clone(),
        };
        if grant.grant_id != expected.grant_id
            || grant.grant_body_sha256 != expected.grant_body_sha256
            || grant.scope != expected.scope
            || grant.run_id != expected.run_id
            || grant.store_identity != expected.store_identity
            || grant.approved_root != expected.approved_root
            || grant.run_root != expected.run_root
            || grant.session_id != expected.session_id
            || grant.project_id != expected.project_id
            || grant.new_owner_id != expected.new_owner_id
        {
            return Err(r32_error(
                "r32_execution_grant_binding_mismatch",
                "grant run/store/root/session/project/scope/owner binding mismatch",
            ));
        }
        let expected_capability = self.derive_capability(&expected);
        if grant.capability != expected_capability {
            return Err(r32_error(
                "r32_execution_grant_forge_detected",
                "grant capability was not issued by this approved host authority",
            ));
        }
        Ok(())
    }
}

/// Host-originated proof that the previous owner process was actually waited
/// for and exited successfully. The signature is an experimental capability:
/// it must never be returned by Studio RPC or included in delivery archives.
#[derive(Clone, PartialEq, Eq)]
pub struct R32HostExitReceipt {
    pub run_id: String,
    pub store_identity: String,
    pub run_root: String,
    pub owner_generation: u64,
    pub owner_id: String,
    pub process_id: u32,
    pub exit_code: i32,
    pub previous_release_digest: String,
    pub observation: String,
    pub signature: String,
}

impl std::fmt::Debug for R32HostExitReceipt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("R32HostExitReceipt")
            .field("run_id", &self.run_id)
            .field("store_identity", &self.store_identity)
            .field("run_root", &self.run_root)
            .field("owner_generation", &self.owner_generation)
            .field("owner_id", &self.owner_id)
            .field("process_id", &self.process_id)
            .field("exit_code", &self.exit_code)
            .field("previous_release_digest", &self.previous_release_digest)
            .field("observation", &self.observation)
            .field("signature", &"[REDACTED]")
            .finish()
    }
}

impl R32HostExitReceipt {
    fn binding_fields(&self) -> [String; 9] {
        [
            self.run_id.clone(),
            self.store_identity.clone(),
            self.run_root.clone(),
            self.owner_generation.to_string(),
            self.owner_id.clone(),
            self.process_id.to_string(),
            self.exit_code.to_string(),
            self.previous_release_digest.clone(),
            self.observation.clone(),
        ]
    }

    fn to_json(&self) -> Value {
        json!({
            "schema": R32_HOST_EXIT_RECEIPT_SCHEMA,
            "version": 1,
            "run_id": self.run_id,
            "store_identity": self.store_identity,
            "run_root": self.run_root,
            "owner_generation": self.owner_generation,
            "owner_id": self.owner_id,
            "process_id": self.process_id,
            "exit_code": self.exit_code,
            "previous_release_digest": self.previous_release_digest,
            "observation": self.observation,
            "signature": self.signature,
        })
    }

    fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            r32_error("r32_host_exit_receipt_invalid", "receipt must be an object")
        })?;
        let expected: BTreeSet<&str> = [
            "schema",
            "version",
            "run_id",
            "store_identity",
            "run_root",
            "owner_generation",
            "owner_id",
            "process_id",
            "exit_code",
            "previous_release_digest",
            "observation",
            "signature",
        ]
        .into_iter()
        .collect();
        if object.keys().map(String::as_str).collect::<BTreeSet<_>>() != expected
            || value["schema"] != R32_HOST_EXIT_RECEIPT_SCHEMA
            || value["version"] != 1
        {
            return Err(r32_error(
                "r32_host_exit_receipt_invalid",
                "receipt schema, version or fields are invalid",
            ));
        }
        let text = |name: &str| {
            value[name]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| r32_error("r32_host_exit_receipt_invalid", name))
        };
        Ok(Self {
            run_id: text("run_id")?,
            store_identity: text("store_identity")?,
            run_root: text("run_root")?,
            owner_generation: value["owner_generation"]
                .as_u64()
                .ok_or_else(|| r32_error("r32_host_exit_receipt_invalid", "owner_generation"))?,
            owner_id: text("owner_id")?,
            process_id: value["process_id"]
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .filter(|number| *number != 0)
                .ok_or_else(|| r32_error("r32_host_exit_receipt_invalid", "process_id"))?,
            exit_code: value["exit_code"]
                .as_i64()
                .and_then(|number| i32::try_from(number).ok())
                .ok_or_else(|| r32_error("r32_host_exit_receipt_invalid", "exit_code"))?,
            previous_release_digest: text("previous_release_digest")?,
            observation: text("observation")?,
            signature: text("signature")?,
        })
    }
}

/// Host-observed Child::wait exit proof bound to one durable collaboration
/// instance's latest committed Owner and OwnerRelease.
#[derive(Clone, PartialEq, Eq)]
pub struct CollabHostExitReceipt {
    pub instance_id: String,
    pub outer_session: String,
    pub project: String,
    pub approved_root: String,
    pub owner_generation: u64,
    pub owner_id: String,
    pub owner_fact_digest: String,
    pub previous_release_digest: String,
    pub process_id: u32,
    pub exit_code: i32,
    pub observation: String,
    pub signature: String,
}

impl std::fmt::Debug for CollabHostExitReceipt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CollabHostExitReceipt")
            .field("instance_id", &self.instance_id)
            .field("outer_session", &self.outer_session)
            .field("project", &self.project)
            .field("owner_generation", &self.owner_generation)
            .field("owner_id", &self.owner_id)
            .field("process_id", &self.process_id)
            .field("exit_code", &self.exit_code)
            .field("observation", &self.observation)
            .field("signature", &"[REDACTED]")
            .finish_non_exhaustive()
    }
}

impl CollabHostExitReceipt {
    fn binding_fields(&self) -> [String; 11] {
        [
            self.instance_id.clone(),
            self.outer_session.clone(),
            self.project.clone(),
            self.approved_root.clone(),
            self.owner_generation.to_string(),
            self.owner_id.clone(),
            self.owner_fact_digest.clone(),
            self.previous_release_digest.clone(),
            self.process_id.to_string(),
            self.exit_code.to_string(),
            self.observation.clone(),
        ]
    }

    fn to_json(&self) -> Value {
        json!({
            "schema": R34_COLLAB_EXIT_RECEIPT_SCHEMA,
            "version": 1,
            "instance_id": self.instance_id,
            "outer_session": self.outer_session,
            "project": self.project,
            "approved_root": self.approved_root,
            "owner_generation": self.owner_generation,
            "owner_id": self.owner_id,
            "owner_fact_digest": self.owner_fact_digest,
            "previous_release_digest": self.previous_release_digest,
            "process_id": self.process_id,
            "exit_code": self.exit_code,
            "observation": self.observation,
            "signature": self.signature,
        })
    }

    fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            r32_error(
                "r34_collab_exit_receipt_invalid",
                "collaboration exit receipt must be an object",
            )
        })?;
        let expected: BTreeSet<&str> = [
            "schema",
            "version",
            "instance_id",
            "outer_session",
            "project",
            "approved_root",
            "owner_generation",
            "owner_id",
            "owner_fact_digest",
            "previous_release_digest",
            "process_id",
            "exit_code",
            "observation",
            "signature",
        ]
        .into_iter()
        .collect();
        if object.keys().map(String::as_str).collect::<BTreeSet<_>>() != expected
            || value["schema"] != R34_COLLAB_EXIT_RECEIPT_SCHEMA
            || value["version"] != 1
        {
            return Err(r32_error(
                "r34_collab_exit_receipt_invalid",
                "collaboration exit receipt schema, version or fields are invalid",
            ));
        }
        let text = |name: &str| {
            value[name]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| r32_error("r34_collab_exit_receipt_invalid", name))
        };
        Ok(Self {
            instance_id: text("instance_id")?,
            outer_session: text("outer_session")?,
            project: text("project")?,
            approved_root: text("approved_root")?,
            owner_generation: value["owner_generation"]
                .as_u64()
                .ok_or_else(|| r32_error("r34_collab_exit_receipt_invalid", "owner_generation"))?,
            owner_id: text("owner_id")?,
            owner_fact_digest: text("owner_fact_digest")?,
            previous_release_digest: text("previous_release_digest")?,
            process_id: value["process_id"]
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .filter(|number| *number != 0)
                .ok_or_else(|| r32_error("r34_collab_exit_receipt_invalid", "process_id"))?,
            exit_code: value["exit_code"]
                .as_i64()
                .and_then(|number| i32::try_from(number).ok())
                .ok_or_else(|| r32_error("r34_collab_exit_receipt_invalid", "exit_code"))?,
            observation: text("observation")?,
            signature: text("signature")?,
        })
    }
}

impl R32HostAuthority {
    fn verify_disk_owner_release(
        canonical_run_root: &Path,
        owner: &R32OwnerFact,
        release: &R32OwnerReleaseFact,
    ) -> Result<(String, String, String), CompositionError> {
        let view = crate::durable_run::DurableRunStore::open_view_from_store(
            canonical_run_root,
            &owner.run_id,
        )
        .map_err(DurableRunError::into_composition_error)?;
        let state = verify_r32_facts(&owner.run_id, view.facts())
            .map_err(DurableRunError::into_composition_error)?;
        let disk_owner = state.current_owner().ok_or_else(|| {
            r32_error(
                "r32_host_exit_store_mismatch",
                "run store has no committed R32 owner",
            )
        })?;
        let disk_release = state
            .releases
            .iter()
            .find(|row| row.owner_generation == disk_owner.owner_generation)
            .ok_or_else(|| {
                r32_error(
                    "r32_host_exit_store_mismatch",
                    "run store has no committed R32 owner release",
                )
            })?;
        let seal = state.execution_seal.as_ref().ok_or_else(|| {
            r32_error(
                "r32_host_exit_store_mismatch",
                "run store has no committed R32 execution seal",
            )
        })?;
        let owner_digest = owner
            .digest()
            .map_err(|error| r32_error("r32_owner_facts_invalid", error.detail().to_owned()))?;
        let disk_owner_digest = disk_owner
            .digest()
            .map_err(|error| r32_error("r32_owner_facts_invalid", error.detail().to_owned()))?;
        let release_digest = release
            .digest()
            .map_err(|error| r32_error("r32_owner_facts_invalid", error.detail().to_owned()))?;
        let disk_release_digest = disk_release
            .digest()
            .map_err(|error| r32_error("r32_owner_facts_invalid", error.detail().to_owned()))?;
        let expected_root_digest = fact_digest(&canonical_run_root.to_string_lossy());
        if owner_digest != disk_owner_digest
            || release_digest != disk_release_digest
            || owner.store_identity != store_identity_for(&owner.run_id)
            || owner.root_identity_digest != expected_root_digest
            || release.run_id != owner.run_id
            || release.owner_generation != owner.owner_generation
            || release.owner_id != owner.owner_id
            || release.epoch != owner.epoch
        {
            return Err(r32_error(
                "r32_host_exit_store_mismatch",
                "supplied owner/release does not match latest committed disk Store state",
            ));
        }
        Ok((owner_digest, release_digest, seal.closure_digest.clone()))
    }

    fn exit_signature_bound(
        &self,
        receipt: &R32HostExitReceipt,
        owner_fact_digest: &str,
        closure_digest: &str,
        epoch: u64,
    ) -> String {
        let mut writer = FrameWriter::new();
        writer.write_str("agentflow.r34.host-exit-receipt-v2");
        writer.write_str(&self.secret_hex);
        writer.write_str(self.approved_root.to_string_lossy().as_ref());
        writer.write_u64(epoch);
        writer.write_str(owner_fact_digest);
        writer.write_str(closure_digest);
        for field in receipt.binding_fields() {
            writer.write_str(&field);
        }
        fact_digest(&writer.finish().unwrap_or_default())
    }

    fn collab_exit_signature(&self, receipt: &CollabHostExitReceipt) -> String {
        let mut writer = FrameWriter::new();
        writer.write_str("agentflow.r34.collab-host-exit-receipt-v1");
        writer.write_str(&self.secret_hex);
        for field in receipt.binding_fields() {
            writer.write_str(&field);
        }
        fact_digest(&writer.finish().unwrap_or_default())
    }

    fn exit_receipt_path(&self, run_root: &Path, run_id: &str, owner_generation: u64) -> PathBuf {
        let default_runs = self.approved_root.join("runs");
        if run_root == default_runs {
            let run_key = fact_digest(run_id);
            self.approved_root.join(format!(
                ".r32-host-exit-{}-{owner_generation}.json",
                &run_key[..16]
            ))
        } else {
            let scoped_key = fact_digest(&format!(
                "{}\x1f{run_id}\x1f{owner_generation}",
                run_root.to_string_lossy()
            ));
            self.approved_root.join(format!(
                ".r32-host-exit-{}-{owner_generation}.json",
                &scoped_key[..32]
            ))
        }
    }

    fn collab_exit_receipt_path(
        &self,
        outer_session: &str,
        project: &str,
        instance_id: &str,
        owner_generation: u64,
    ) -> PathBuf {
        let key = fact_digest(&format!(
            "agentflow.r34.collab-exit\x1f{outer_session}\x1f{project}\x1f{instance_id}\x1f{owner_generation}"
        ));
        self.approved_root.join(format!(
            ".r34-collab-exit-{}-{owner_generation}.json",
            &key[..32]
        ))
    }

    /// Records a signed Run exit receipt from a real reaped `ObservedChildExit`
    /// after verifying the committed on-disk Store's latest Owner and Release.
    pub fn record_exit_receipt_from_reaped(
        &self,
        run_root: &Path,
        owner: &R32OwnerFact,
        release: &R32OwnerReleaseFact,
        exited: &ObservedChildExit,
    ) -> Result<R32HostExitReceipt, CompositionError> {
        let canonical = self.contain_run_root(run_root)?;
        if exited.process_id != owner.process_id || exited.exit_code != 0 {
            return Err(r32_error(
                "r32_host_exit_identity_mismatch",
                format!(
                    "reaped child PID {} (code {}) does not match R32 owner PID {} (generation {})",
                    exited.process_id, exited.exit_code, owner.process_id, owner.owner_generation
                ),
            ));
        }
        let (owner_fact_digest, release_digest, closure_digest) =
            Self::verify_disk_owner_release(&canonical, owner, release)?;
        let mut receipt = R32HostExitReceipt {
            run_id: owner.run_id.clone(),
            store_identity: owner.store_identity.clone(),
            run_root: canonical.to_string_lossy().into_owned(),
            owner_generation: owner.owner_generation,
            owner_id: owner.owner_id.clone(),
            process_id: owner.process_id,
            exit_code: exited.exit_code,
            previous_release_digest: release_digest,
            observation: "child_wait_zero_exit".to_owned(),
            signature: String::new(),
        };
        receipt.signature =
            self.exit_signature_bound(&receipt, &owner_fact_digest, &closure_digest, owner.epoch);
        let path = self.exit_receipt_path(&canonical, &receipt.run_id, receipt.owner_generation);
        write_private_file_atomic(
            &path,
            receipt.to_json().to_string().as_bytes(),
            "r32_host_exit_receipt_write_failed",
        )?;
        Ok(receipt)
    }

    /// Waits for and reaps a real child of this supervising host, then records
    /// a signed receipt under the fixed approved root after re-verifying the
    /// committed disk Store. No PID/exit assertion is accepted from an RPC or
    /// browser caller.
    pub fn observe_child_exit(
        &self,
        run_root: &Path,
        owner: &R32OwnerFact,
        release: &R32OwnerReleaseFact,
        child: &mut std::process::Child,
    ) -> Result<R32HostExitReceipt, CompositionError> {
        let _canonical = self.contain_run_root(run_root)?;
        if child.id() != owner.process_id {
            return Err(r32_error(
                "r32_host_exit_identity_mismatch",
                format!(
                    "supervised child PID {} differs from current R32 owner PID {} (generation {})",
                    child.id(),
                    owner.process_id,
                    owner.owner_generation
                ),
            ));
        }
        let exited = self.reap_child(child)?;
        self.record_exit_receipt_from_reaped(run_root, owner, release, &exited)
    }

    /// Round38 user-package supervision (goal §六): after the supervising
    /// launcher REALLY reaped the product host with the observed PID and a
    /// zero exit code, record run exit receipts for every committed run
    /// owner in `run_root` that names that PID and has no receipt yet.
    /// Each receipt re-verifies the disk Owner/OwnerRelease and the PID
    /// binding, so only genuinely-supervised clean exits mint evidence.
    /// Returns the recorded run ids. Owners of other processes, owners
    /// without a release, and owners that already have receipts are left
    /// untouched.
    pub fn record_run_exit_receipts_from_supervised_exit(
        &self,
        run_root: &Path,
        process_id: u32,
        exit_code: i32,
    ) -> Result<Vec<String>, CompositionError> {
        if exit_code != 0 {
            return Err(r32_error(
                "r32_host_exit_identity_mismatch",
                format!("refusing to mint exit receipts for nonzero exit {exit_code}"),
            ));
        }
        let canonical = self.contain_run_root(run_root)?;
        let exited = ObservedChildExit::from_reaped(process_id, exit_code);
        let mut recorded = Vec::new();
        let entries = match std::fs::read_dir(&canonical) {
            Ok(entries) => entries,
            Err(error) => {
                return Err(r32_error(
                    "r32_approved_root_unavailable",
                    format!("{}: {error}", canonical.display()),
                ));
            }
        };
        for entry in entries.flatten() {
            let run_id = entry.file_name().to_string_lossy().into_owned();
            let Ok(view) =
                crate::durable_run::DurableRunStore::open_view_from_store(&canonical, &run_id)
            else {
                continue;
            };
            let Ok(facts) = verify_r32_facts(&run_id, view.facts()) else {
                continue;
            };
            let Some(owner) = facts.current_owner() else {
                continue;
            };
            if owner.process_id != process_id {
                continue;
            }
            let Some(release) = facts
                .releases
                .iter()
                .find(|row| row.owner_generation == owner.owner_generation)
            else {
                continue;
            };
            if self.load_exit_receipt(&canonical, owner, release).is_ok() {
                continue;
            }
            self.record_exit_receipt_from_reaped(&canonical, owner, release, &exited)?;
            recorded.push(run_id);
        }
        Ok(recorded)
    }

    /// Records a signed collaboration exit receipt from a real reaped
    /// `ObservedChildExit`, bound to the collaboration's latest Owner and
    /// OwnerRelease digests on disk.
    #[allow(clippy::too_many_arguments)]
    pub fn record_collab_exit_receipt_from_reaped(
        &self,
        outer_session: &str,
        project: &str,
        instance_id: &str,
        owner_generation: u64,
        owner_id: &str,
        owner_process_id: u32,
        owner_fact_digest: &str,
        previous_release_digest: &str,
        exited: &ObservedChildExit,
    ) -> Result<CollabHostExitReceipt, CompositionError> {
        if exited.process_id != owner_process_id || exited.exit_code != 0 {
            return Err(r32_error(
                "r34_collab_exit_identity_mismatch",
                format!(
                    "reaped child PID {} (code {}) does not match collaboration owner PID {} (generation {})",
                    exited.process_id, exited.exit_code, owner_process_id, owner_generation
                ),
            ));
        }
        let mut receipt = CollabHostExitReceipt {
            instance_id: instance_id.to_owned(),
            outer_session: outer_session.to_owned(),
            project: project.to_owned(),
            approved_root: self.approved_root.to_string_lossy().into_owned(),
            owner_generation,
            owner_id: owner_id.to_owned(),
            owner_fact_digest: owner_fact_digest.to_owned(),
            previous_release_digest: previous_release_digest.to_owned(),
            process_id: owner_process_id,
            exit_code: exited.exit_code,
            observation: "child_wait_zero_exit".to_owned(),
            signature: String::new(),
        };
        receipt.signature = self.collab_exit_signature(&receipt);
        let path =
            self.collab_exit_receipt_path(outer_session, project, instance_id, owner_generation);
        write_private_file_atomic(
            &path,
            receipt.to_json().to_string().as_bytes(),
            "r34_collab_exit_receipt_write_failed",
        )?;
        Ok(receipt)
    }

    /// Loads and verifies the signed collaboration exit receipt for the latest
    /// Owner/OwnerRelease of one collaboration instance.
    #[allow(clippy::too_many_arguments)]
    pub fn load_collab_exit_receipt(
        &self,
        outer_session: &str,
        project: &str,
        instance_id: &str,
        owner_generation: u64,
        owner_id: &str,
        owner_process_id: u32,
        owner_fact_digest: &str,
        previous_release_digest: &str,
    ) -> Result<CollabHostExitReceipt, CompositionError> {
        let path =
            self.collab_exit_receipt_path(outer_session, project, instance_id, owner_generation);
        if path.symlink_metadata().is_err() {
            return Err(r32_error(
                "r34_collab_exit_receipt_required",
                "no host-observed Child::wait receipt exists for the collaboration Owner",
            ));
        }
        check_private_regular_file(
            &path,
            MAX_EXIT_RECEIPT_BYTES,
            "r34_collab_exit_receipt_invalid",
        )?;
        let text = std::fs::read_to_string(&path).map_err(|_| {
            r32_error(
                "r34_collab_exit_receipt_required",
                "collaboration host exit receipt is unreadable",
            )
        })?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| r32_error("r34_collab_exit_receipt_invalid", error.to_string()))?;
        let receipt = CollabHostExitReceipt::from_json(&value)?;
        if receipt.instance_id != instance_id
            || receipt.outer_session != outer_session
            || receipt.project != project
            || receipt.approved_root != self.approved_root.to_string_lossy()
            || receipt.owner_generation != owner_generation
            || receipt.owner_id != owner_id
            || receipt.owner_fact_digest != owner_fact_digest
            || receipt.previous_release_digest != previous_release_digest
            || receipt.process_id != owner_process_id
            || receipt.exit_code != 0
            || receipt.observation != "child_wait_zero_exit"
            || receipt.signature != self.collab_exit_signature(&receipt)
        {
            return Err(r32_error(
                "r34_collab_exit_receipt_rejected",
                "collaboration exit receipt binding or signature is invalid or stale",
            ));
        }
        Ok(receipt)
    }

    /// Loads and verifies the only admissible exit proof for the latest Owner.
    pub fn load_exit_receipt(
        &self,
        run_root: &Path,
        owner: &R32OwnerFact,
        release: &R32OwnerReleaseFact,
    ) -> Result<R32HostExitReceipt, CompositionError> {
        let canonical = self.contain_run_root(run_root)?;
        let path = self.exit_receipt_path(&canonical, &owner.run_id, owner.owner_generation);
        if path.symlink_metadata().is_err() {
            return Err(r32_error(
                "r32_trusted_exit_receipt_required",
                "no host-observed Child::wait receipt exists for the latest Owner; recovery remains read-only",
            ));
        }
        check_private_regular_file(
            &path,
            MAX_EXIT_RECEIPT_BYTES,
            "r32_host_exit_receipt_invalid",
        )?;
        let text = std::fs::read_to_string(&path).map_err(|_| {
            r32_error(
                "r32_trusted_exit_receipt_required",
                "no host-observed Child::wait receipt exists for the latest Owner; recovery remains read-only",
            )
        })?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| r32_error("r32_host_exit_receipt_invalid", error.to_string()))?;
        let receipt = R32HostExitReceipt::from_json(&value)?;
        let (owner_fact_digest, release_digest, closure_digest) =
            Self::verify_disk_owner_release(&canonical, owner, release)?;
        if receipt.run_id != owner.run_id
            || receipt.store_identity != owner.store_identity
            || receipt.run_root != canonical.to_string_lossy()
            || receipt.owner_generation != owner.owner_generation
            || receipt.owner_id != owner.owner_id
            || receipt.process_id != owner.process_id
            || receipt.exit_code != 0
            || receipt.previous_release_digest != release_digest
            || receipt.observation != "child_wait_zero_exit"
            || receipt.signature
                != self.exit_signature_bound(
                    &receipt,
                    &owner_fact_digest,
                    &closure_digest,
                    owner.epoch,
                )
        {
            return Err(r32_error(
                "r32_host_exit_receipt_rejected",
                "exit receipt root/Store/Owner/Release/PID/signature binding is invalid or stale",
            ));
        }
        Ok(receipt)
    }

    /// Validates the logical one-shot consumption binding BEFORE the new Owner
    /// is persisted. Once that OwnerGeneration is durable, this receipt is stale
    /// for every later takeover; no fallible file rename follows the CAS.
    pub fn consume_exit_receipt(
        &self,
        receipt: &R32HostExitReceipt,
        new_owner: &R32OwnerFact,
    ) -> Result<(), CompositionError> {
        if new_owner.run_id != receipt.run_id
            || new_owner.store_identity != receipt.store_identity
            || new_owner.previous_owner_generation != receipt.owner_generation
            || new_owner.previous_owner_id.as_deref() != Some(receipt.owner_id.as_str())
            || new_owner.previous_release_digest.as_deref()
                != Some(receipt.previous_release_digest.as_str())
            || new_owner.old_exit_pid != Some(receipt.process_id)
            || new_owner.old_exit_code != Some(receipt.exit_code)
        {
            return Err(r32_error(
                "r32_host_exit_receipt_rejected",
                "replacement Owner does not consume the supplied receipt",
            ));
        }
        Ok(())
    }
}

/// Explicit R32 execution grant. It is deliberately a different type and scope
/// from Round31 `HistoricalAccessGrant` read-only replay authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct R32ExecutionGrant {
    pub grant_id: String,
    pub grant_body_sha256: String,
    pub scope: String,
    pub run_id: String,
    pub store_identity: String,
    pub approved_root: String,
    pub run_root: String,
    pub session_id: String,
    pub project_id: String,
    pub new_owner_id: String,
    pub capability: String,
}

impl R32ExecutionGrant {
    fn binding_fields(&self) -> [String; 10] {
        [
            self.grant_id.clone(),
            self.grant_body_sha256.clone(),
            self.scope.clone(),
            self.run_id.clone(),
            self.store_identity.clone(),
            self.approved_root.clone(),
            self.run_root.clone(),
            self.session_id.clone(),
            self.project_id.clone(),
            self.new_owner_id.clone(),
        ]
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "grant_id": self.grant_id,
            "grant_body_sha256": self.grant_body_sha256,
            "scope": self.scope,
            "run_id": self.run_id,
            "store_identity": self.store_identity,
            "approved_root": self.approved_root,
            "run_root": self.run_root,
            "session_id": self.session_id,
            "project_id": self.project_id,
            "new_owner_id": self.new_owner_id,
            "capability": self.capability,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            r32_error("r32_execution_grant_invalid", "grant must be a JSON object")
        })?;
        let expected: BTreeSet<&str> = [
            "grant_id",
            "grant_body_sha256",
            "scope",
            "run_id",
            "store_identity",
            "approved_root",
            "run_root",
            "session_id",
            "project_id",
            "new_owner_id",
            "capability",
        ]
        .into_iter()
        .collect();
        if object.keys().map(String::as_str).collect::<BTreeSet<_>>() != expected {
            return Err(r32_error(
                "r32_execution_grant_invalid",
                "grant fields are missing, duplicated or unknown",
            ));
        }
        let field = |name: &str| -> Result<String, CompositionError> {
            object
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| {
                    r32_error(
                        "r32_execution_grant_invalid",
                        format!("grant field {name} must be a string"),
                    )
                })
        };
        Ok(Self {
            grant_id: field("grant_id")?,
            grant_body_sha256: field("grant_body_sha256")?,
            scope: field("scope")?,
            run_id: field("run_id")?,
            store_identity: field("store_identity")?,
            approved_root: field("approved_root")?,
            run_root: field("run_root")?,
            session_id: field("session_id")?,
            project_id: field("project_id")?,
            new_owner_id: field("new_owner_id")?,
            capability: field("capability")?,
        })
    }

    #[must_use]
    pub fn capability_digest(&self) -> String {
        fact_digest(&self.capability)
    }
}

/// Versioned execution dependency closure captured at R32 genesis. The current
/// handler must reproduce the exact nonsecret adapter/profile/tool policy JSON;
/// absent seals can never fall back to `deterministic-simulator` identity.
#[derive(Debug, Clone)]
pub struct R32ExecutionSeal {
    pub run_id: String,
    pub store_identity: String,
    pub root_identity_digest: String,
    pub session_id: String,
    pub project_id: String,
    pub handler_closure: Value,
    pub budgets: BudgetLimits,
    pub closure_digest: String,
}

impl R32ExecutionSeal {
    pub fn new(
        run_root: &Path,
        run_id: &str,
        access: &HistoricalAccessBinding,
        handler_closure: Value,
        budgets: BudgetLimits,
    ) -> Result<Self, CompositionError> {
        let canonical = run_root
            .canonicalize()
            .map_err(|error| r32_error("r32_run_root_unavailable", error.to_string()))?;
        if handler_closure["schema"] != "agentflow.r32.execution-closure"
            || handler_closure["version"] != 1
        {
            return Err(r32_error(
                "r32_execution_closure_missing",
                "typed handler did not provide the R32 execution closure",
            ));
        }
        let mut seal = Self {
            run_id: run_id.to_owned(),
            store_identity: store_identity_for(run_id),
            root_identity_digest: fact_digest(canonical.to_string_lossy().as_ref()),
            session_id: access.session_id.clone(),
            project_id: access.project_id.clone(),
            handler_closure,
            budgets,
            closure_digest: String::new(),
        };
        seal.closure_digest = fact_digest(
            &seal
                .closure_material()
                .map_err(|error| r32_error("r32_execution_closure_invalid", error.detail()))?,
        );
        Ok(seal)
    }

    fn closure_material(&self) -> Result<String, DurableRunError> {
        let mut writer = FrameWriter::new();
        writer.write_str("r32.execution-closure-material");
        writer.write_str(R32_CODEC_VERSION);
        writer.write_str(&self.run_id);
        writer.write_str(&self.store_identity);
        writer.write_str(&self.root_identity_digest);
        writer.write_str(&self.session_id);
        writer.write_str(&self.project_id);
        writer.write_str(&self.handler_closure.to_string());
        write_optional_usize(&mut writer, self.budgets.model_calls);
        write_optional_usize(&mut writer, self.budgets.tool_calls);
        write_optional_usize(&mut writer, self.budgets.invocations);
        write_optional_usize(&mut writer, self.budgets.loop_iterations);
        write_optional_usize(&mut writer, self.budgets.retry_occurrences);
        writer.write_str(&option_u64(self.budgets.advance_turns));
        write_optional_usize(&mut writer, self.budgets.context_bytes);
        write_optional_usize(&mut writer, self.budgets.output_bytes);
        finish_writer(writer)
    }

    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut writer = FrameWriter::new();
        writer.write_str("r32.execution-seal-fact");
        writer.write_str(R32_CODEC_VERSION);
        writer.write_str(&self.closure_material()?);
        writer.write_str(&self.closure_digest);
        finish_writer(writer)
    }

    #[must_use]
    pub fn identity(&self) -> String {
        fact_digest(&format!(
            "r32.execution-seal-identity\x1f{}\x1f{}",
            self.run_id, self.store_identity
        ))
    }

    pub fn parse(material: &str) -> Result<Self, DurableRunError> {
        let mut reader = FrameReader::new(material)
            .map_err(|error| DurableRunError::CodecRejected(error.to_string()))?;
        if reader.read_str().ok() != Some("r32.execution-seal-fact") {
            return Err(durable_error("invalid R32 execution seal marker"));
        }
        if reader.read_str().ok() != Some(R32_CODEC_VERSION) {
            return Err(durable_error("unsupported R32 execution seal codec"));
        }
        let closure_material = reader
            .read_string()
            .map_err(|error| DurableRunError::CodecRejected(error.to_string()))?;
        let closure_digest = reader
            .read_string()
            .map_err(|error| DurableRunError::CodecRejected(error.to_string()))?;
        reader
            .finish()
            .map_err(|error| DurableRunError::CodecRejected(error.to_string()))?;
        if fact_digest(&closure_material) != closure_digest {
            return Err(durable_error("R32 execution closure digest mismatch"));
        }
        Self::parse_closure_material(&closure_material, closure_digest)
    }

    fn parse_closure_material(
        material: &str,
        closure_digest: String,
    ) -> Result<Self, DurableRunError> {
        let mut reader = FrameReader::new(material)
            .map_err(|error| DurableRunError::CodecRejected(error.to_string()))?;
        if reader.read_str().ok() != Some("r32.execution-closure-material") {
            return Err(durable_error("invalid R32 closure material marker"));
        }
        if reader.read_str().ok() != Some(R32_CODEC_VERSION) {
            return Err(durable_error("unsupported R32 closure codec"));
        }
        let run_id = reader
            .read_string()
            .map_err(|e| durable_error(e.to_string()))?;
        let store_identity = reader
            .read_string()
            .map_err(|e| durable_error(e.to_string()))?;
        let root_identity_digest = reader
            .read_string()
            .map_err(|e| durable_error(e.to_string()))?;
        let session_id = reader
            .read_string()
            .map_err(|e| durable_error(e.to_string()))?;
        let project_id = reader
            .read_string()
            .map_err(|e| durable_error(e.to_string()))?;
        let handler_json = reader
            .read_string()
            .map_err(|e| durable_error(e.to_string()))?;
        let handler_closure: Value = serde_json::from_str(&handler_json)
            .map_err(|error| durable_error(format!("invalid handler closure JSON: {error}")))?;
        let model_calls = read_optional_usize(&mut reader)?;
        let tool_calls = read_optional_usize(&mut reader)?;
        let invocations = read_optional_usize(&mut reader)?;
        let loop_iterations = read_optional_usize(&mut reader)?;
        let retry_occurrences = read_optional_usize(&mut reader)?;
        let advance_turns = parse_option_u64(
            reader
                .read_str()
                .map_err(|e| durable_error(e.to_string()))?,
        );
        let context_bytes = read_optional_usize(&mut reader)?;
        let output_bytes = read_optional_usize(&mut reader)?;
        reader
            .finish()
            .map_err(|error| DurableRunError::CodecRejected(error.to_string()))?;
        if store_identity != store_identity_for(&run_id) {
            return Err(durable_error("R32 execution seal store identity mismatch"));
        }
        Ok(Self {
            run_id,
            store_identity,
            root_identity_digest,
            session_id,
            project_id,
            handler_closure,
            budgets: BudgetLimits {
                model_calls,
                tool_calls,
                invocations,
                loop_iterations,
                retry_occurrences,
                advance_turns,
                context_bytes,
                output_bytes,
            },
            closure_digest,
        })
    }

    pub fn verify_current_handler(&self, current_closure: &Value) -> Result<(), CompositionError> {
        if &self.handler_closure != current_closure {
            return Err(r32_error(
                "historical_dependency_digest_mismatch",
                "current Adapter/Profile/Tool/Worker closure differs from R32 genesis",
            ));
        }
        Ok(())
    }

    /// Rejects a copied store lineage whose internally consistent facts still
    /// name another root, Run, Store or historical owner. Grant verification
    /// alone is insufficient because a fresh Authority can sign a new root.
    pub fn verify_recovery_binding(
        &self,
        run_root: &Path,
        run_id: &str,
        access: &HistoricalAccessBinding,
    ) -> Result<(), CompositionError> {
        let canonical = run_root
            .canonicalize()
            .map_err(|error| r32_error("r32_run_root_unavailable", error.to_string()))?;
        let current_root_digest = fact_digest(canonical.to_string_lossy().as_ref());
        if self.run_id != run_id
            || self.store_identity != store_identity_for(run_id)
            || self.root_identity_digest != current_root_digest
            || self.session_id != access.session_id
            || self.project_id != access.project_id
        {
            return Err(r32_error(
                "r32_recovery_store_binding_mismatch",
                "genesis Run/Store/root/Session/Project binding differs from the current recovery target",
            ));
        }
        Ok(())
    }
}

/// One R32 owner acquisition. ExecutionEpoch stays unchanged; the existing
/// RunOwnerGeneration is the transfer counter.
#[derive(Debug, Clone)]
pub struct R32OwnerFact {
    pub run_id: String,
    pub epoch: u64,
    pub owner_generation: u64,
    pub previous_owner_generation: u64,
    pub owner_id: String,
    pub previous_owner_id: Option<String>,
    pub store_identity: String,
    pub root_identity_digest: String,
    pub base_disk_generation: u64,
    pub base_turn_no: u64,
    pub base_state_version: u64,
    pub execution_closure_digest: String,
    pub grant_id: String,
    pub grant_capability_digest: String,
    pub phase: String,
    pub previous_release_digest: Option<String>,
    pub old_exit_pid: Option<u32>,
    pub old_exit_code: Option<i32>,
    pub process_id: u32,
}

impl R32OwnerFact {
    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut writer = FrameWriter::new();
        writer.write_str("r32.owner-acquire");
        writer.write_str(R32_CODEC_VERSION);
        writer.write_str(&self.run_id);
        writer.write_u64(self.epoch);
        writer.write_u64(self.owner_generation);
        writer.write_u64(self.previous_owner_generation);
        writer.write_str(&self.owner_id);
        writer.write_str(self.previous_owner_id.as_deref().unwrap_or(""));
        writer.write_str(&self.store_identity);
        writer.write_str(&self.root_identity_digest);
        writer.write_u64(self.base_disk_generation);
        writer.write_u64(self.base_turn_no);
        writer.write_u64(self.base_state_version);
        writer.write_str(&self.execution_closure_digest);
        writer.write_str(&self.grant_id);
        writer.write_str(&self.grant_capability_digest);
        writer.write_str(&self.phase);
        writer.write_str(self.previous_release_digest.as_deref().unwrap_or(""));
        writer.write_str(
            &self
                .old_exit_pid
                .map_or_else(|| "none".to_owned(), |v| v.to_string()),
        );
        writer.write_str(
            &self
                .old_exit_code
                .map_or_else(|| "none".to_owned(), |v| v.to_string()),
        );
        writer.write_u64(u64::from(self.process_id));
        finish_writer(writer)
    }

    #[must_use]
    pub fn identity(&self) -> String {
        fact_digest(&format!(
            "r32.owner-identity\x1f{}\x1f{}",
            self.run_id, self.owner_generation
        ))
    }

    pub fn digest(&self) -> Result<String, DurableRunError> {
        self.canonical_material()
            .map(|material| fact_digest(&material))
    }
}

/// Controlled old-owner release evidence. A release with active resources is
/// invalid by construction; a fresh process additionally requires OS exit proof.
#[derive(Debug, Clone)]
pub struct R32OwnerReleaseFact {
    pub run_id: String,
    pub epoch: u64,
    pub owner_generation: u64,
    pub owner_id: String,
    pub execution_closure_digest: String,
    pub active_workers: usize,
    pub active_dispatches: usize,
    pub unknown_effects: usize,
    pub released_unsent_occupancies: usize,
    pub close_mode: String,
}

impl R32OwnerReleaseFact {
    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut writer = FrameWriter::new();
        writer.write_str("r32.owner-release");
        writer.write_str(R32_CODEC_VERSION);
        writer.write_str(&self.run_id);
        writer.write_u64(self.epoch);
        writer.write_u64(self.owner_generation);
        writer.write_str(&self.owner_id);
        writer.write_str(&self.execution_closure_digest);
        writer.write_u64(self.active_workers as u64);
        writer.write_u64(self.active_dispatches as u64);
        writer.write_u64(self.unknown_effects as u64);
        writer.write_u64(self.released_unsent_occupancies as u64);
        writer.write_str(&self.close_mode);
        finish_writer(writer)
    }

    #[must_use]
    pub fn identity(&self) -> String {
        fact_digest(&format!(
            "r32.owner-release-identity\x1f{}\x1f{}\x1f{}",
            self.run_id, self.owner_generation, self.owner_id
        ))
    }

    pub fn digest(&self) -> Result<String, DurableRunError> {
        self.canonical_material()
            .map(|material| fact_digest(&material))
    }
}

/// Owner/fence witness atomically committed beside each complete R31 turn.
#[derive(Debug, Clone)]
pub struct R32TurnAuthorityFact {
    pub run_id: String,
    pub turn_no: u64,
    pub epoch: u64,
    pub owner_generation: u64,
    pub owner_id: String,
    pub base_state_version: u64,
    pub turn_commit_digest_hex: String,
    pub turn_fact_digest_hex: String,
    pub execution_closure_digest: String,
    pub grant_id: String,
}

impl R32TurnAuthorityFact {
    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut writer = FrameWriter::new();
        writer.write_str("r32.turn-authority");
        writer.write_str(R32_CODEC_VERSION);
        writer.write_str(&self.run_id);
        writer.write_u64(self.turn_no);
        writer.write_u64(self.epoch);
        writer.write_u64(self.owner_generation);
        writer.write_str(&self.owner_id);
        writer.write_u64(self.base_state_version);
        writer.write_str(&self.turn_commit_digest_hex);
        writer.write_str(&self.turn_fact_digest_hex);
        writer.write_str(&self.execution_closure_digest);
        writer.write_str(&self.grant_id);
        finish_writer(writer)
    }

    #[must_use]
    pub fn identity(&self) -> String {
        fact_digest(&format!(
            "r32.turn-authority-identity\x1f{}\x1f{}",
            self.run_id, self.turn_no
        ))
    }
}

/// Full immutable effect binding shared by occupancy, dispatch, no-send and
/// receipt facts. The logical CommandId remains stable across ownership.
#[derive(Debug, Clone)]
pub struct R32EffectFact {
    pub phase: String,
    pub run_id: String,
    pub epoch: u64,
    pub owner_generation: u64,
    pub owner_id: String,
    pub command_dispatch_generation: u64,
    pub attempt_execution_generation: u64,
    pub occupancy_ordinal: u64,
    pub delivery_id: u64,
    pub occurrence: String,
    pub attempt: u32,
    pub invocation_id: String,
    pub command_id_hex: String,
    pub command_payload_digest_hex: String,
    pub request_digest_hex: String,
    pub adapter_id: String,
    pub implementation_digest: String,
    pub profile_digest: String,
    pub policy_digest: String,
    pub execution_grant_id: String,
    pub execution_closure_digest: String,
    pub occupancy_digest_hex: String,
    pub dispatch_digest_hex: String,
    pub outcome: String,
    pub output: Option<String>,
    pub failure: Option<String>,
    pub completion_digest_hex: String,
    pub completion_source: String,
    pub detail: String,
}

impl R32EffectFact {
    #[allow(clippy::too_many_arguments)]
    pub fn from_request(
        phase: &str,
        owner: &R32OwnerFact,
        command_dispatch_generation: u64,
        attempt_execution_generation: u64,
        occupancy_ordinal: u64,
        delivery_id: u64,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command_id_hex: String,
        command_payload_digest_hex: String,
        policy_digest: String,
        execution_closure_digest: String,
    ) -> Self {
        Self {
            phase: phase.to_owned(),
            run_id: owner.run_id.clone(),
            epoch: owner.epoch,
            owner_generation: owner.owner_generation,
            owner_id: owner.owner_id.clone(),
            command_dispatch_generation,
            attempt_execution_generation,
            occupancy_ordinal,
            delivery_id,
            occurrence: request.occurrence.clone(),
            attempt: request.attempt,
            invocation_id: crate::adapter::invocation_key(&[
                &request.occurrence,
                &request.node_id,
                &request.attempt.to_string(),
            ]),
            command_id_hex,
            command_payload_digest_hex,
            request_digest_hex: crate::adapter::request_digest(&request.inputs),
            adapter_id: implementation.adapter_id.clone(),
            implementation_digest: implementation.implementation_digest.clone(),
            profile_digest: implementation.profile_digest.clone().unwrap_or_default(),
            policy_digest,
            execution_grant_id: owner.grant_id.clone(),
            execution_closure_digest,
            occupancy_digest_hex: String::new(),
            dispatch_digest_hex: String::new(),
            outcome: String::new(),
            output: None,
            failure: None,
            completion_digest_hex: String::new(),
            completion_source: String::new(),
            detail: String::new(),
        }
    }

    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut writer = FrameWriter::new();
        writer.write_str("r32.effect");
        writer.write_str(R32_CODEC_VERSION);
        writer.write_str(&self.phase);
        writer.write_str(&self.run_id);
        writer.write_u64(self.epoch);
        writer.write_u64(self.owner_generation);
        writer.write_str(&self.owner_id);
        writer.write_u64(self.command_dispatch_generation);
        writer.write_u64(self.attempt_execution_generation);
        writer.write_u64(self.occupancy_ordinal);
        writer.write_u64(self.delivery_id);
        writer.write_str(&self.occurrence);
        writer.write_u64(u64::from(self.attempt));
        writer.write_str(&self.invocation_id);
        writer.write_str(&self.command_id_hex);
        writer.write_str(&self.command_payload_digest_hex);
        writer.write_str(&self.request_digest_hex);
        writer.write_str(&self.adapter_id);
        writer.write_str(&self.implementation_digest);
        writer.write_str(&self.profile_digest);
        writer.write_str(&self.policy_digest);
        writer.write_str(&self.execution_grant_id);
        writer.write_str(&self.execution_closure_digest);
        writer.write_str(&self.occupancy_digest_hex);
        writer.write_str(&self.dispatch_digest_hex);
        writer.write_str(&self.outcome);
        writer.write_bool(self.output.is_some());
        writer.write_str(self.output.as_deref().unwrap_or(""));
        writer.write_bool(self.failure.is_some());
        writer.write_str(self.failure.as_deref().unwrap_or(""));
        writer.write_str(&self.completion_digest_hex);
        writer.write_str(&self.completion_source);
        writer.write_str(&self.detail);
        finish_writer(writer)
    }

    #[must_use]
    pub fn identity(&self) -> String {
        let kind = match self.phase.as_str() {
            "occupancy" => "occupancy",
            "dispatch" | "not_sent" => "dispatch",
            "release" => "release",
            "receipt" => "receipt",
            _ => "invalid",
        };
        let ordinal = match self.phase.as_str() {
            "occupancy" | "release" => self.occupancy_ordinal,
            _ => self.delivery_id,
        };
        fact_digest(&format!(
            "r32.effect-identity\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}",
            kind,
            self.run_id,
            self.occurrence,
            self.attempt,
            self.occupancy_ordinal,
            ordinal,
            self.phase
        ))
    }

    pub fn digest(&self) -> Result<String, DurableRunError> {
        self.canonical_material()
            .map(|material| fact_digest(&material))
    }

    pub fn fact_kind(&self) -> Result<&'static str, DurableRunError> {
        match self.phase.as_str() {
            "occupancy" => Ok(FACT_KIND_R32_EFFECT_OCCUPANCY),
            "dispatch" => Ok(FACT_KIND_R32_EFFECT_DISPATCH),
            "not_sent" => Ok(FACT_KIND_R32_EFFECT_NOT_SENT),
            "release" => Ok(FACT_KIND_R32_EFFECT_RELEASE),
            "receipt" => Ok(FACT_KIND_R32_EFFECT_RECEIPT),
            _ => Err(durable_error(format!(
                "unknown R32 effect phase {:?}",
                self.phase
            ))),
        }
    }

    pub fn bind_reply(&mut self, reply: &InvocationReply, source: &str) {
        match reply {
            InvocationReply::Succeeded { output } => {
                "SUCCEEDED".clone_into(&mut self.outcome);
                self.output = Some(output.clone());
            }
            InvocationReply::Failed { failure } => {
                "FAILED".clone_into(&mut self.outcome);
                self.failure.clone_from(failure);
            }
        }
        self.completion_digest_hex = fact_digest(&format!(
            "r32.completion\x1f{}\x1f{:?}",
            self.invocation_id, reply
        ));
        source.clone_into(&mut self.completion_source);
    }
}

/// Current R32 ownership/effect state derived from verified disk facts.
#[derive(Debug, Clone, Default)]
pub struct R32FactState {
    pub execution_seal: Option<R32ExecutionSeal>,
    pub owners: Vec<R32OwnerFact>,
    pub releases: Vec<R32OwnerReleaseFact>,
    pub turn_authority: BTreeMap<u64, R32TurnAuthorityFact>,
    pub effects: Vec<R32EffectFact>,
}

impl R32FactState {
    #[must_use]
    pub fn current_owner(&self) -> Option<&R32OwnerFact> {
        self.owners.last()
    }

    #[must_use]
    pub fn current_owner_released(&self) -> bool {
        let Some(owner) = self.current_owner() else {
            return false;
        };
        self.releases
            .iter()
            .any(|release| release.owner_generation == owner.owner_generation)
    }

    #[must_use]
    pub fn unknown_effects(&self) -> Vec<&R32EffectFact> {
        self.effects
            .iter()
            .filter(|dispatch| {
                dispatch.phase == "dispatch"
                    && !self.effects.iter().any(|candidate| {
                        candidate.phase == "receipt"
                            && candidate.occupancy_ordinal == dispatch.occupancy_ordinal
                            && candidate.delivery_id == dispatch.delivery_id
                            && candidate.occurrence == dispatch.occurrence
                            && candidate.attempt == dispatch.attempt
                    })
                    && !self.effects.iter().any(|candidate| {
                        candidate.phase == "not_sent"
                            && candidate.occupancy_ordinal == dispatch.occupancy_ordinal
                            && candidate.delivery_id == dispatch.delivery_id
                            && candidate.occurrence == dispatch.occurrence
                            && candidate.attempt == dispatch.attempt
                    })
            })
            .collect()
    }

    #[must_use]
    pub fn next_occupancy_ordinal(&self, occurrence: &str, attempt: u32) -> u64 {
        self.effects
            .iter()
            .filter(|fact| {
                fact.phase == "occupancy"
                    && fact.occurrence == occurrence
                    && fact.attempt == attempt
            })
            .map(|fact| fact.occupancy_ordinal)
            .max()
            .map_or(1, |ordinal| ordinal.saturating_add(1))
    }

    #[must_use]
    pub fn next_delivery_id(&self, occurrence: &str, attempt: u32, occupancy_ordinal: u64) -> u64 {
        self.effects
            .iter()
            .filter(|fact| {
                fact.phase == "dispatch"
                    && fact.occurrence == occurrence
                    && fact.attempt == attempt
                    && fact.occupancy_ordinal == occupancy_ordinal
            })
            .map(|fact| fact.delivery_id)
            .max()
            .map_or(1, |delivery| delivery.saturating_add(1))
    }
}

/// Extracts R32 facts without weakening R31 parsing. Actual relation checks are
/// completed by `verify_r32_fact_state` in the store pre-commit path.
pub fn recover_r32_state(facts: &[RecoveredFact]) -> Result<R32FactState, DurableRunError> {
    let mut state = R32FactState::default();
    for fact in facts {
        match fact.fact_kind.as_str() {
            FACT_KIND_R32_EXECUTION_SEAL => {
                let seal = R32ExecutionSeal::parse(&fact.material)?;
                let expected_identity = seal.identity();
                if fact.identity != expected_identity {
                    return Err(durable_error("R32 execution seal identity mismatch"));
                }
                if state.execution_seal.is_some() {
                    return Err(durable_error("duplicate R32 execution seal"));
                }
                state.execution_seal = Some(seal);
            }
            FACT_KIND_R32_OWNER_ACQUIRE => {
                let owner = parse_owner(&fact.material)?;
                if fact.identity != owner.identity() {
                    return Err(durable_error("R32 owner identity mismatch"));
                }
                state.owners.push(owner);
            }
            FACT_KIND_R32_OWNER_RELEASE => {
                let release = parse_release(&fact.material)?;
                if fact.identity != release.identity() {
                    return Err(durable_error("R32 owner release identity mismatch"));
                }
                state.releases.push(release);
            }
            FACT_KIND_R32_TURN_AUTHORITY => {
                let authority = parse_turn_authority(&fact.material)?;
                if fact.identity != authority.identity()
                    || state
                        .turn_authority
                        .insert(authority.turn_no, authority)
                        .is_some()
                {
                    return Err(durable_error("duplicate/invalid R32 turn authority"));
                }
            }
            FACT_KIND_R32_EFFECT_OCCUPANCY
            | FACT_KIND_R32_EFFECT_DISPATCH
            | FACT_KIND_R32_EFFECT_NOT_SENT
            | FACT_KIND_R32_EFFECT_RELEASE
            | FACT_KIND_R32_EFFECT_RECEIPT => {
                let effect = parse_effect(&fact.material)?;
                if fact.identity != effect.identity() || fact.fact_kind != effect.fact_kind()? {
                    return Err(durable_error("R32 effect identity/kind mismatch"));
                }
                state.effects.push(effect);
            }
            FACT_KIND_R32_CHECKPOINT_AUTHORITY => {
                return Err(durable_error(
                    "R32 checkpoint authority is reserved but not admitted in this experiment",
                ));
            }
            _ => {}
        }
    }
    Ok(state)
}

fn parse_owner(material: &str) -> Result<R32OwnerFact, DurableRunError> {
    let mut reader = FrameReader::new(material).map_err(|e| durable_error(e.to_string()))?;
    if reader.read_str().ok() != Some("r32.owner-acquire")
        || reader.read_str().ok() != Some(R32_CODEC_VERSION)
    {
        return Err(durable_error("invalid R32 owner marker/codec"));
    }
    let run_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let epoch = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let owner_generation = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let previous_owner_generation = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let owner_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let previous_owner_id = match reader
        .read_str()
        .map_err(|e| durable_error(e.to_string()))?
    {
        "" => None,
        value => Some(value.to_owned()),
    };
    let store_identity = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let root_identity_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let base_disk_generation = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let base_turn_no = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let base_state_version = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let execution_closure_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let grant_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let grant_capability_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let phase = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let previous_release_digest = match reader
        .read_str()
        .map_err(|e| durable_error(e.to_string()))?
    {
        "" => None,
        value => Some(value.to_owned()),
    };
    let old_exit_pid = match reader
        .read_str()
        .map_err(|e| durable_error(e.to_string()))?
    {
        "none" => None,
        value => Some(
            value
                .parse()
                .map_err(|_| durable_error("invalid old exit pid"))?,
        ),
    };
    let old_exit_code = match reader
        .read_str()
        .map_err(|e| durable_error(e.to_string()))?
    {
        "none" => None,
        value => Some(
            value
                .parse()
                .map_err(|_| durable_error("invalid old exit code"))?,
        ),
    };
    let process_id = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    reader.finish().map_err(|e| durable_error(e.to_string()))?;
    let process_id = u32::try_from(process_id).map_err(|_| durable_error("owner pid overflow"))?;
    if store_identity != store_identity_for(&run_id)
        || !matches!(phase.as_str(), "initial" | "takeover")
        || owner_generation == 0
    {
        return Err(durable_error("invalid R32 owner identity/phase"));
    }
    Ok(R32OwnerFact {
        run_id,
        epoch,
        owner_generation,
        previous_owner_generation,
        owner_id,
        previous_owner_id,
        store_identity,
        root_identity_digest,
        base_disk_generation,
        base_turn_no,
        base_state_version,
        execution_closure_digest,
        grant_id,
        grant_capability_digest,
        phase,
        previous_release_digest,
        old_exit_pid,
        old_exit_code,
        process_id,
    })
}

fn parse_release(material: &str) -> Result<R32OwnerReleaseFact, DurableRunError> {
    let mut reader = FrameReader::new(material).map_err(|e| durable_error(e.to_string()))?;
    if reader.read_str().ok() != Some("r32.owner-release")
        || reader.read_str().ok() != Some(R32_CODEC_VERSION)
    {
        return Err(durable_error("invalid R32 owner release marker/codec"));
    }
    let run_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let epoch = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let owner_generation = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let owner_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let execution_closure_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let active_workers = read_usize(&mut reader)?;
    let active_dispatches = read_usize(&mut reader)?;
    let unknown_effects = read_usize(&mut reader)?;
    let released_unsent_occupancies = read_usize(&mut reader)?;
    let close_mode = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    reader.finish().map_err(|e| durable_error(e.to_string()))?;
    if active_workers != 0
        || active_dispatches != 0
        || !matches!(
            close_mode.as_str(),
            "controlled_run_close" | "controlled_repository_close"
        )
    {
        return Err(durable_error(
            "R32 owner release has active resources or illegal close mode",
        ));
    }
    Ok(R32OwnerReleaseFact {
        run_id,
        epoch,
        owner_generation,
        owner_id,
        execution_closure_digest,
        active_workers,
        active_dispatches,
        unknown_effects,
        released_unsent_occupancies,
        close_mode,
    })
}

fn parse_turn_authority(material: &str) -> Result<R32TurnAuthorityFact, DurableRunError> {
    let mut reader = FrameReader::new(material).map_err(|e| durable_error(e.to_string()))?;
    if reader.read_str().ok() != Some("r32.turn-authority")
        || reader.read_str().ok() != Some(R32_CODEC_VERSION)
    {
        return Err(durable_error("invalid R32 turn authority marker/codec"));
    }
    let run_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let turn_no = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let epoch = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let owner_generation = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let owner_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let base_state_version = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let turn_commit_digest_hex = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let turn_fact_digest_hex = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let execution_closure_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let grant_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    reader.finish().map_err(|e| durable_error(e.to_string()))?;
    Ok(R32TurnAuthorityFact {
        run_id,
        turn_no,
        epoch,
        owner_generation,
        owner_id,
        base_state_version,
        turn_commit_digest_hex,
        turn_fact_digest_hex,
        execution_closure_digest,
        grant_id,
    })
}

fn parse_effect(material: &str) -> Result<R32EffectFact, DurableRunError> {
    let mut reader = FrameReader::new(material).map_err(|e| durable_error(e.to_string()))?;
    if reader.read_str().ok() != Some("r32.effect")
        || reader.read_str().ok() != Some(R32_CODEC_VERSION)
    {
        return Err(durable_error("invalid R32 effect marker/codec"));
    }
    let phase = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let run_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let epoch = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let owner_generation = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let owner_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let command_dispatch_generation = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let attempt_execution_generation = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let occupancy_ordinal = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let delivery_id = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let occurrence = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let attempt = reader
        .read_u64()
        .map_err(|e| durable_error(e.to_string()))?;
    let invocation_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let command_id_hex = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let command_payload_digest_hex = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let request_digest_hex = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let adapter_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let implementation_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let profile_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let policy_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let execution_grant_id = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let execution_closure_digest = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let occupancy_digest_hex = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let dispatch_digest_hex = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let outcome = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let output = if reader
        .read_bool()
        .map_err(|e| durable_error(e.to_string()))?
    {
        Some(
            reader
                .read_string()
                .map_err(|e| durable_error(e.to_string()))?,
        )
    } else {
        reader
            .read_str()
            .map_err(|e| durable_error(e.to_string()))?;
        None
    };
    let failure = if reader
        .read_bool()
        .map_err(|e| durable_error(e.to_string()))?
    {
        Some(
            reader
                .read_string()
                .map_err(|e| durable_error(e.to_string()))?,
        )
    } else {
        reader
            .read_str()
            .map_err(|e| durable_error(e.to_string()))?;
        None
    };
    let completion_digest_hex = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let completion_source = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    let detail = reader
        .read_string()
        .map_err(|e| durable_error(e.to_string()))?;
    reader.finish().map_err(|e| durable_error(e.to_string()))?;
    let attempt =
        u32::try_from(attempt).map_err(|_| durable_error("R32 effect attempt overflow"))?;
    if adapter_id.is_empty()
        || implementation_digest.is_empty()
        || adapter_id == "deterministic-simulator"
        || occupancy_ordinal == 0
    {
        return Err(durable_error(
            "R32 effect lacks a real adapter/occupancy seal",
        ));
    }
    Ok(R32EffectFact {
        phase,
        run_id,
        epoch,
        owner_generation,
        owner_id,
        command_dispatch_generation,
        attempt_execution_generation,
        occupancy_ordinal,
        delivery_id,
        occurrence,
        attempt,
        invocation_id,
        command_id_hex,
        command_payload_digest_hex,
        request_digest_hex,
        adapter_id,
        implementation_digest,
        profile_digest,
        policy_digest,
        execution_grant_id,
        execution_closure_digest,
        occupancy_digest_hex,
        dispatch_digest_hex,
        outcome,
        output,
        failure,
        completion_digest_hex,
        completion_source,
        detail,
    })
}

/// JSON-safe recovery/Studio observation derived only from verified facts.
#[must_use]
pub fn recovery_view_json(state: &R32FactState) -> Value {
    let current = state.current_owner();
    json!({
        "schema": "agentflow.r32.recovery-view.experimental",
        "execution_closure_present": state.execution_seal.is_some(),
        "execution_closure_digest": state.execution_seal.as_ref().map(|seal| seal.closure_digest.clone()),
        "owner": current.map(|owner| owner.owner_id.clone()),
        "owner_generation": current.map(|owner| owner.owner_generation),
        "epoch": current.map(|owner| owner.epoch),
        "owner_released": state.current_owner_released(),
        "owners": state.owners.iter().map(|owner| json!({
            "owner_id": owner.owner_id,
            "owner_generation": owner.owner_generation,
            "previous_owner_generation": owner.previous_owner_generation,
            "phase": owner.phase,
            "process_id": owner.process_id,
            "base_disk_generation": owner.base_disk_generation,
            "base_turn_no": owner.base_turn_no,
            "base_state_version": owner.base_state_version,
            "grant_id": owner.grant_id,
            "old_exit_code": owner.old_exit_code,
        })).collect::<Vec<_>>(),
        "unknown_effects": state.unknown_effects().iter().map(|fact| json!({
            "occurrence": fact.occurrence,
            "attempt": fact.attempt,
            "command_id_hex": fact.command_id_hex,
            "dispatch_digest_hex": fact.dispatch_digest_hex,
            "owner_generation": fact.owner_generation,
            "recovery": "RecoveryBlocked_NO_AUTOMATIC_RETRY",
        })).collect::<Vec<_>>(),
        "effect_fact_counts": {
            "occupancy": state.effects.iter().filter(|fact| fact.phase == "occupancy").count(),
            "dispatch": state.effects.iter().filter(|fact| fact.phase == "dispatch").count(),
            "receipt": state.effects.iter().filter(|fact| fact.phase == "receipt").count(),
            "not_sent": state.effects.iter().filter(|fact| fact.phase == "not_sent").count(),
            "release": state.effects.iter().filter(|fact| fact.phase == "release").count(),
        },
        "execution_epoch_migration": "UNCHANGED_NO_MIGRATION_APPLIED_CONTRACT",
        "cross_process_execution_restore": if state.current_owner_released() { "TAKEOVER_PRECONDITION_ONLY" } else { "ACTIVE_OR_UNRELEASED_OWNER" },
    })
}

/// Worker-pickup revalidator tied to one persisted R32 dispatch permit. The
/// independent Store handle is opened at dispatch, then every pickup revalidates
/// under P35 rather than racing a P39 shared bootstrap against a Turn writer.
#[derive(Debug)]
pub struct R32JobAuthority {
    pub store: std::sync::Mutex<crate::durable_run::DurableRunStore>,
    pub owner_generation: u64,
    pub owner_id: String,
    pub dispatch_digest_hex: String,
    pub execution_closure_digest: String,
    pub shared_budget_check: Option<(R32HostAuthority, String, String, String)>,
}

impl crate::worker::JobExecutionAuthority for R32JobAuthority {
    fn validate(&self) -> Result<(), String> {
        let mut store = self
            .store
            .lock()
            .map_err(|_| "r32_worker_authority_store_poisoned".to_owned())?;
        store
            .validate_r32_job_authority(
                self.owner_generation,
                &self.owner_id,
                &self.dispatch_digest_hex,
                &self.execution_closure_digest,
            )
            .map_err(|error| format!("r32_worker_authority_rejected:{error}"))?;
        if let Some((host_authority, outer_session, project, reservation_id)) =
            &self.shared_budget_check
        {
            let mut budget_store = crate::durable_budget::DurableSharedBudgetStore::open(
                host_authority,
                outer_session,
                project,
            )
            .map_err(|error| format!("r34_shared_budget_worker_rejected:{error}"))?;
            budget_store
                .verify_worker_dispatched(reservation_id, &self.dispatch_digest_hex)
                .map_err(|error| format!("r34_shared_budget_worker_rejected:{error}"))?;
        }
        Ok(())
    }
}

fn same_effect_binding(left: &R32EffectFact, right: &R32EffectFact) -> bool {
    left.run_id == right.run_id
        && left.epoch == right.epoch
        && left.owner_generation == right.owner_generation
        && left.owner_id == right.owner_id
        && left.command_dispatch_generation == right.command_dispatch_generation
        && left.attempt_execution_generation == right.attempt_execution_generation
        && left.occupancy_ordinal == right.occupancy_ordinal
        && left.delivery_id == right.delivery_id
        && left.occurrence == right.occurrence
        && left.attempt == right.attempt
        && left.invocation_id == right.invocation_id
        && left.command_id_hex == right.command_id_hex
        && left.command_payload_digest_hex == right.command_payload_digest_hex
        && left.request_digest_hex == right.request_digest_hex
        && left.adapter_id == right.adapter_id
        && left.implementation_digest == right.implementation_digest
        && left.profile_digest == right.profile_digest
        && left.policy_digest == right.policy_digest
        && left.execution_grant_id == right.execution_grant_id
        && left.execution_closure_digest == right.execution_closure_digest
}

fn owner_is_active_at(
    state: &R32FactState,
    owner_sequences: &BTreeMap<u64, u64>,
    release_sequences: &BTreeMap<u64, u64>,
    owner_generation: u64,
    sequence: u64,
) -> bool {
    let Some(acquired) = owner_sequences.get(&owner_generation) else {
        return false;
    };
    if *acquired >= sequence {
        return false;
    }
    if release_sequences
        .get(&owner_generation)
        .is_some_and(|released| *released < sequence)
    {
        return false;
    }
    state
        .owners
        .iter()
        .rfind(|owner| {
            owner_sequences
                .get(&owner.owner_generation)
                .is_some_and(|owner_seq| *owner_seq < sequence)
        })
        .is_some_and(|owner| owner.owner_generation == owner_generation)
}

/// Verifies all R32 relations against the complete candidate R31/R32 stream.
/// Called before every protected disk commit and on every fresh reopen.
pub fn verify_r32_facts(
    run_id: &str,
    facts: &[RecoveredFact],
) -> Result<R32FactState, DurableRunError> {
    let state = recover_r32_state(facts)?;
    let has_r32 = facts.iter().any(|fact| fact.fact_kind.starts_with("r32."));
    if !has_r32 {
        return Ok(state);
    }
    let seal = state
        .execution_seal
        .as_ref()
        .ok_or_else(|| durable_error("R32 store has no genesis execution dependency seal"))?;
    if seal.run_id != run_id {
        return Err(durable_error("R32 execution seal run mismatch"));
    }
    for fact in facts {
        if matches!(
            fact.fact_kind.as_str(),
            crate::durable_run::FACT_KIND_R31_CHECKPOINT
                | crate::durable_run::FACT_KIND_R31_EFFECT_DISPATCH
                | crate::durable_run::FACT_KIND_R31_EFFECT_RECEIPT
        ) {
            return Err(durable_error(format!(
                "R32 store rejects unowned/post-hoc fact kind {}",
                fact.fact_kind
            )));
        }
    }

    let mut owner_sequences = BTreeMap::new();
    let mut release_sequences = BTreeMap::new();
    let mut effect_sequences = BTreeMap::new();
    for fact in facts {
        match fact.fact_kind.as_str() {
            FACT_KIND_R32_OWNER_ACQUIRE => {
                let owner = parse_owner(&fact.material)?;
                owner_sequences.insert(owner.owner_generation, fact.stream_seq);
            }
            FACT_KIND_R32_OWNER_RELEASE => {
                let release = parse_release(&fact.material)?;
                release_sequences.insert(release.owner_generation, fact.stream_seq);
            }
            kind if kind.starts_with("r32.effect_") => {
                effect_sequences.insert(fact.identity.clone(), fact.stream_seq);
            }
            _ => {}
        }
    }

    let mut used_grant_capabilities = BTreeSet::new();
    for (index, owner) in state.owners.iter().enumerate() {
        if !used_grant_capabilities.insert(owner.grant_capability_digest.clone()) {
            return Err(durable_error(
                "r32_takeover_grant_replayed: one execution grant capability may acquire only one owner generation",
            ));
        }
        if owner.run_id != run_id
            || owner.epoch != 0
            || owner.store_identity != seal.store_identity
            || owner.root_identity_digest != seal.root_identity_digest
            || owner.execution_closure_digest != seal.closure_digest
            || owner.grant_id != R32_GRANT_ID
            || owner.process_id == 0
        {
            return Err(durable_error("R32 owner/seal/grant binding mismatch"));
        }
        let owner_sequence = owner_sequences
            .get(&owner.owner_generation)
            .copied()
            .ok_or_else(|| durable_error("R32 owner sequence missing"))?;
        let turns_before = facts
            .iter()
            .filter(|fact| {
                fact.stream_seq < owner_sequence
                    && fact.fact_kind == crate::durable_run::FACT_KIND_R31_TURN
            })
            .count() as u64;
        if owner.base_turn_no != turns_before {
            return Err(durable_error(format!(
                "R32 owner {} base turn {} != committed {turns_before}",
                owner.owner_generation, owner.base_turn_no
            )));
        }
        if index == 0 {
            if owner.owner_generation != 1
                || owner.previous_owner_generation != 0
                || owner.previous_owner_id.is_some()
                || owner.phase != "initial"
                || owner.previous_release_digest.is_some()
                || owner.old_exit_pid.is_some()
                || owner.old_exit_code.is_some()
                || owner.base_turn_no != 0
            {
                return Err(durable_error("invalid initial R32 owner acquisition"));
            }
            continue;
        }
        let previous = &state.owners[index - 1];
        if owner.owner_generation != previous.owner_generation.saturating_add(1)
            || owner.previous_owner_generation != previous.owner_generation
            || owner.previous_owner_id.as_deref() != Some(previous.owner_id.as_str())
            || owner.phase != "takeover"
            || owner.old_exit_pid != Some(previous.process_id)
            || owner.old_exit_code != Some(0)
            || owner.base_disk_generation <= previous.base_disk_generation
        {
            return Err(durable_error(
                "illegal R32 owner generation/exit transition",
            ));
        }
        let release = state
            .releases
            .iter()
            .find(|release| release.owner_generation == previous.owner_generation)
            .ok_or_else(|| durable_error("R32 takeover lacks previous owner release"))?;
        if release.owner_id != previous.owner_id
            || release.epoch != previous.epoch
            || release.execution_closure_digest != seal.closure_digest
            || release_sequences
                .get(&release.owner_generation)
                .is_none_or(|sequence| *sequence >= owner_sequence)
            || owner.previous_release_digest.as_deref() != Some(release.digest()?.as_str())
        {
            return Err(durable_error(
                "R32 takeover previous-release binding mismatch",
            ));
        }
        let last_state_version = facts
            .iter()
            .filter(|fact| {
                fact.stream_seq < owner_sequence
                    && fact.fact_kind == crate::durable_run::FACT_KIND_R31_TURN
            })
            .filter_map(|fact| crate::durable_run::parse_r31_turn(&fact.material).ok())
            .map(|turn| turn.state_version)
            .max()
            .unwrap_or(0);
        if owner.base_state_version <= last_state_version {
            return Err(durable_error(
                "R32 takeover does not advance canonical owner state version",
            ));
        }
    }

    for release in &state.releases {
        let owner = state
            .owners
            .iter()
            .find(|owner| owner.owner_generation == release.owner_generation)
            .ok_or_else(|| durable_error("R32 release references unknown owner"))?;
        if release.run_id != run_id
            || release.epoch != owner.epoch
            || release.owner_id != owner.owner_id
            || release.execution_closure_digest != seal.closure_digest
        {
            return Err(durable_error("R32 release/owner binding mismatch"));
        }
        let release_sequence = release_sequences
            .get(&release.owner_generation)
            .copied()
            .ok_or_else(|| durable_error("R32 release sequence missing"))?;
        if owner_sequences
            .get(&owner.owner_generation)
            .is_none_or(|sequence| *sequence >= release_sequence)
        {
            return Err(durable_error("R32 release precedes owner acquisition"));
        }
        let prefix = R32FactState {
            execution_seal: state.execution_seal.clone(),
            owners: state.owners.clone(),
            releases: Vec::new(),
            turn_authority: state.turn_authority.clone(),
            effects: state
                .effects
                .iter()
                .filter(|effect| {
                    effect_sequences
                        .get(&effect.identity())
                        .is_some_and(|sequence| *sequence < release_sequence)
                })
                .cloned()
                .collect(),
        };
        if release.unknown_effects != prefix.unknown_effects().len()
            || release.released_unsent_occupancies
                != prefix
                    .effects
                    .iter()
                    .filter(|effect| {
                        effect.phase == "release"
                            && effect.owner_generation == owner.owner_generation
                    })
                    .count()
        {
            return Err(durable_error(
                "R32 release resource/Unknown accounting mismatch",
            ));
        }
    }

    let mut turns = BTreeMap::new();
    for fact in facts {
        if fact.fact_kind != crate::durable_run::FACT_KIND_R31_TURN {
            continue;
        }
        let turn = crate::durable_run::parse_r31_turn(&fact.material)?;
        let authority = state.turn_authority.get(&turn.turn_no).ok_or_else(|| {
            durable_error(format!(
                "R31 turn {} lacks R32 owner authority",
                turn.turn_no
            ))
        })?;
        if fact.stream_seq < owner_sequences.values().min().copied().unwrap_or(u64::MAX)
            || authority.run_id != run_id
            || authority.epoch != turn.epoch
            || authority.turn_commit_digest_hex != turn.commit_digest_hex
            || authority.turn_fact_digest_hex != fact_digest(&fact.material)
            || authority.execution_closure_digest != seal.closure_digest
            || authority.grant_id != R32_GRANT_ID
            || authority.base_state_version >= turn.state_version
            || !owner_is_active_at(
                &state,
                &owner_sequences,
                &release_sequences,
                authority.owner_generation,
                fact.stream_seq,
            )
        {
            return Err(durable_error(format!(
                "R32 turn {} authority/fence/digest mismatch",
                turn.turn_no
            )));
        }
        let owner = state
            .owners
            .iter()
            .find(|owner| {
                owner.owner_generation == authority.owner_generation
                    && owner.owner_id == authority.owner_id
            })
            .ok_or_else(|| durable_error("R32 turn references foreign owner"))?;
        if owner.epoch != turn.epoch {
            return Err(durable_error("R32 turn epoch differs from owner"));
        }
        turns.insert((turn.turn_no, fact.stream_seq), turn);
    }

    let mut commands = BTreeMap::new();
    for ((_, _), turn) in &turns {
        for command in &turn.commands {
            if let af_reference_interpreter::CommandPayload::ScheduleTaskAttempt {
                occurrence,
                attempt,
            } = &command.payload
            {
                commands.insert(
                    (occurrence.key(), *attempt),
                    (
                        command.command_id.hex(),
                        crate::durable_run::bytes_digest_hex(&command.payload_digest),
                    ),
                );
            }
        }
    }

    let mut processed: Vec<R32EffectFact> = Vec::new();
    for effect in &state.effects {
        let sequence = effect_sequences
            .get(&effect.identity())
            .copied()
            .ok_or_else(|| durable_error("R32 effect sequence missing"))?;
        if effect.run_id != run_id
            || effect.epoch != 0
            || effect.execution_closure_digest != seal.closure_digest
            || effect.execution_grant_id != R32_GRANT_ID
            || commands.get(&(effect.occurrence.clone(), effect.attempt))
                != Some(&(
                    effect.command_id_hex.clone(),
                    effect.command_payload_digest_hex.clone(),
                ))
            || !owner_is_active_at(
                &state,
                &owner_sequences,
                &release_sequences,
                effect.owner_generation,
                sequence,
            )
        {
            return Err(durable_error(
                "R32 effect command/owner/grant binding mismatch",
            ));
        }
        let adapter_sealed = seal.handler_closure["adapter_snapshot"]["bindings"]
            .as_array()
            .is_some_and(|bindings| {
                bindings.iter().any(|binding| {
                    binding["adapter_id"] == effect.adapter_id
                        && binding["implementation_digest"] == effect.implementation_digest
                })
            });
        if !adapter_sealed {
            return Err(durable_error(
                "R32 effect adapter seal is absent from genesis closure",
            ));
        }
        match effect.phase.as_str() {
            "occupancy" => {
                if effect.delivery_id != 0
                    || !effect.occupancy_digest_hex.is_empty()
                    || !effect.dispatch_digest_hex.is_empty()
                {
                    return Err(durable_error(
                        "invalid R32 occupancy delivery/digest fields",
                    ));
                }
                let expected = processed
                    .iter()
                    .filter(|candidate| {
                        candidate.phase == "occupancy"
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    })
                    .map(|candidate| candidate.occupancy_ordinal)
                    .max()
                    .map_or(1, |ordinal| ordinal.saturating_add(1));
                if effect.occupancy_ordinal != expected {
                    return Err(durable_error("R32 occupancy ordinal is not continuous"));
                }
                if let Some(previous) = processed.iter().rfind(|candidate| {
                    candidate.phase == "occupancy"
                        && candidate.occurrence == effect.occurrence
                        && candidate.attempt == effect.attempt
                }) {
                    let closed = processed.iter().any(|candidate| {
                        (candidate.phase == "release" || candidate.phase == "not_sent")
                            && candidate.occupancy_ordinal == previous.occupancy_ordinal
                    });
                    if !closed {
                        return Err(durable_error(
                            "previous occupied/dispatched effect is not provably not-sent; automatic retry refused",
                        ));
                    }
                }
            }
            "dispatch" => {
                if effect.delivery_id == 0 || !effect.dispatch_digest_hex.is_empty() {
                    return Err(durable_error("invalid R32 dispatch delivery/digest fields"));
                }
                let occupancy = processed
                    .iter()
                    .find(|candidate| {
                        candidate.phase == "occupancy"
                            && candidate.occupancy_ordinal == effect.occupancy_ordinal
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    })
                    .ok_or_else(|| durable_error("R32 dispatch has no durable occupancy"))?;
                let occupancy_digest = occupancy.digest()?;
                let mut occupancy = occupancy.clone();
                occupancy.delivery_id = effect.delivery_id;
                if !same_effect_binding(effect, &occupancy)
                    || effect.occupancy_digest_hex != occupancy_digest
                {
                    return Err(durable_error("R32 dispatch/occupancy binding mismatch"));
                }
                if processed.iter().any(|candidate| {
                    candidate.phase == "release"
                        && candidate.occupancy_ordinal == effect.occupancy_ordinal
                        && candidate.occurrence == effect.occurrence
                        && candidate.attempt == effect.attempt
                }) {
                    return Err(durable_error("R32 dispatch follows a released occupancy"));
                }
                let expected_delivery = processed
                    .iter()
                    .filter(|candidate| {
                        candidate.phase == "dispatch"
                            && candidate.occupancy_ordinal == effect.occupancy_ordinal
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    })
                    .map(|candidate| candidate.delivery_id)
                    .max()
                    .map_or(1, |delivery| delivery.saturating_add(1));
                if effect.delivery_id != expected_delivery {
                    return Err(durable_error("R32 dispatch delivery is not continuous"));
                }
                if processed
                    .iter()
                    .filter(|candidate| {
                        candidate.phase == "dispatch"
                            && candidate.occupancy_ordinal == effect.occupancy_ordinal
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    })
                    .any(|dispatch| {
                        !processed.iter().any(|candidate| {
                            candidate.phase == "not_sent"
                                && candidate.delivery_id == dispatch.delivery_id
                                && candidate.occupancy_ordinal == dispatch.occupancy_ordinal
                                && candidate.occurrence == dispatch.occurrence
                                && candidate.attempt == dispatch.attempt
                        })
                    })
                {
                    return Err(durable_error(
                        "R32 duplicate dispatch while prior outcome is not provably not-sent",
                    ));
                }
                if processed.iter().any(|candidate| {
                    candidate.phase == "dispatch"
                        && candidate.occurrence == effect.occurrence
                        && candidate.attempt == effect.attempt
                        && candidate.attempt_execution_generation
                            >= effect.attempt_execution_generation
                }) {
                    return Err(durable_error(
                        "R32 attempt execution generation is not monotonic",
                    ));
                }
            }
            "not_sent" | "receipt" => {
                let dispatch = processed
                    .iter()
                    .find(|candidate| {
                        candidate.phase == "dispatch"
                            && candidate.occupancy_ordinal == effect.occupancy_ordinal
                            && candidate.delivery_id == effect.delivery_id
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    })
                    .ok_or_else(|| {
                        durable_error("R32 completion/no-send has no actual dispatch")
                    })?;
                if !same_effect_binding(effect, dispatch)
                    || effect.occupancy_digest_hex != dispatch.occupancy_digest_hex
                    || effect.dispatch_digest_hex != dispatch.digest()?
                    || processed.iter().any(|candidate| {
                        candidate.phase == "not_sent"
                            && candidate.occupancy_ordinal == effect.occupancy_ordinal
                            && candidate.delivery_id == effect.delivery_id
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    })
                {
                    return Err(durable_error(
                        "R32 completion/no-send dispatch binding mismatch",
                    ));
                }
                if effect.phase == "not_sent" {
                    if effect.outcome != "NOT_SENT" || effect.detail.is_empty() {
                        return Err(durable_error("R32 not-sent proof lacks refusal detail"));
                    }
                } else {
                    if processed.iter().any(|candidate| {
                        candidate.phase == "receipt"
                            && candidate.occupancy_ordinal == effect.occupancy_ordinal
                            && candidate.delivery_id == effect.delivery_id
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    }) {
                        return Err(durable_error("duplicate R32 effect receipt"));
                    }
                    let reply = match effect.outcome.as_str() {
                        "SUCCEEDED" => InvocationReply::Succeeded {
                            output: effect.output.clone().ok_or_else(|| {
                                durable_error("R32 successful receipt lacks output")
                            })?,
                        },
                        "FAILED" => InvocationReply::Failed {
                            failure: effect.failure.clone(),
                        },
                        _ => return Err(durable_error("invalid R32 receipt outcome")),
                    };
                    let expected_digest = fact_digest(&format!(
                        "r32.completion\x1f{}\x1f{:?}",
                        effect.invocation_id, reply
                    ));
                    if effect.completion_digest_hex != expected_digest
                        || effect.completion_source.is_empty()
                    {
                        return Err(durable_error(
                            "R32 receipt completion digest/source mismatch",
                        ));
                    }
                }
            }
            "release" => {
                let occupancy = processed
                    .iter()
                    .find(|candidate| {
                        candidate.phase == "occupancy"
                            && candidate.occupancy_ordinal == effect.occupancy_ordinal
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    })
                    .ok_or_else(|| durable_error("R32 release has no occupancy"))?;
                let occupancy_digest = occupancy.digest()?;
                let mut occupancy = occupancy.clone();
                occupancy.delivery_id = effect.delivery_id;
                if !same_effect_binding(effect, &occupancy)
                    || effect.occupancy_digest_hex != occupancy_digest
                    || processed.iter().any(|candidate| {
                        candidate.phase == "dispatch"
                            && candidate.occupancy_ordinal == effect.occupancy_ordinal
                            && candidate.occurrence == effect.occurrence
                            && candidate.attempt == effect.attempt
                    })
                {
                    return Err(durable_error("R32 release does not prove unsent occupancy"));
                }
            }
            other => return Err(durable_error(format!("unknown R32 effect phase {other:?}"))),
        }
        processed.push(effect.clone());
    }
    Ok(state)
}
