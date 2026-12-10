//! Windows/Linux platform boundary for the installed-product host.
//!
//! The Linux product resolves three OS facilities directly: `/dev/urandom` for
//! security-purpose random bytes, `$HOME/.local/share/agentflow` for the single
//! fixed user data root, and an extension-less `bin/af-bridge` executable name.
//! Windows has no equivalent for any of the three, so they are isolated here
//! instead of being scattered through the launcher and the host authority.
//!
//! Nothing in this module weakens a decision: it only supplies the platform
//! form of an input the product already needed.
//!
//! # Randomness (AF-WIN-B03)
//!
//! Callers of [`random_bytes`] are all security callers: the loopback access
//! token, the host supervision key that signs exit receipts, the host authority
//! secret and the owner identity recorded in the launch lock. Each needs
//! *unpredictability*, not merely uniqueness, so each needs a cryptographic
//! random source with a stated contract.
//!
//! Linux keeps the exact `/dev/urandom` read; that is the platform CSPRNG
//! device and no behaviour changes.
//!
//! Windows: this workspace forbids `unsafe` and does not authorise platform
//! FFI, and safe std exposes no raw CSPRNG handle. The approved source is the
//! one already inside the locked dependency closure: `rustls` is a direct
//! dependency of this crate (the Round24 live-provider transport, `ring`
//! backend), and `rustls::crypto::ring::default_provider().secure_random` is a
//! documented `SecureRandom` implementation whose `fill` is
//! `ring::rand::SystemRandom::fill`. Ring 0.17.14 delegates that to
//! `getrandom::getrandom`, which on `x86_64-pc-windows-msvc` calls
//! `BCryptGenRandom(BCRYPT_USE_SYSTEM_PREFERRED_RNG)`.
//!
//! That chain is recorded as
//! `OS_RANDOM_SOURCE_ID = "windows.bcryptgenrandom.via.rustls_ring"` and it
//! adds **no** dependency edge and **no** `Cargo.lock` change.
//!
//! The AF-WIN-00..05 implementation used std's `RandomState` plus SipHash-1-3.
//! That construction has no CSPRNG contract: `RandomState` keys are seeded once
//! per thread for hash-table collision resistance, the per-call entropy was one
//! cached 128-bit key rather than the claimed 256 bits of operating-system
//! entropy, and the interface documented neither an output length contract nor
//! a failure contract. It has been removed rather than documented around.
//!
//! # Failure contract
//!
//! A failed source must never yield a token. [`random_bytes`] returns the error
//! to the caller and every caller aborts the operation it was about to
//! authorise; there is no fallback, no zero fill presented as success and no
//! degraded hash path. [`fill_from_source`] additionally zeroes the buffer on
//! failure so that a partially written buffer cannot be mistaken for a result
//! by a caller that mishandles the error.
//!
//! # User data root
//!
//! Linux: `$HOME/.local/share/agentflow` (unchanged).
//! Windows: `%LOCALAPPDATA%\AgentFlow`, canonicalised like the Linux base so
//! the store identity binds one real root. Installation files and runtime data
//! stay separate, and process-local `LOCALAPPDATA` is the supported way to run
//! an isolated instance without touching the user's real data.
//!
//! # Executable names
//!
//! [`BRIDGE_BINARY_NAME`] is the only place that knows the platform suffix.

#[cfg(unix)]
use std::io::Read;
use std::path::{Path, PathBuf};

/// File name of the supervised bridge inside the installed package.
#[cfg(windows)]
pub const BRIDGE_BINARY_NAME: &str = "af-bridge.exe";

/// File name of the supervised bridge inside the installed package.
#[cfg(unix)]
pub const BRIDGE_BINARY_NAME: &str = "af-bridge";

/// Identifier of the compiled-in secure byte source behind [`random_bytes`].
///
/// The value names the operating-system primitive, not a placeholder: a
/// reviewer can confirm it from the shipped PE import table (see the AF-WIN-05A
/// `af-win-b03-pe-imports-AFTER.json` evidence).
#[cfg(unix)]
pub const OS_RANDOM_SOURCE_ID: &str = "unix.dev_urandom";

/// Identifier of the compiled-in secure byte source behind [`random_bytes`].
#[cfg(windows)]
pub const OS_RANDOM_SOURCE_ID: &str = "windows.bcryptgenrandom.via.rustls_ring";

/// Fill `output` with operating-system random bytes.
///
/// # Errors
/// Propagates the platform entropy failure; a caller must never fall back to a
/// predictable value.
pub fn random_bytes(output: &mut [u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open("/dev/urandom")?.read_exact(output)
    }
    #[cfg(windows)]
    {
        fill_from_source(output, os_random_fill).map_err(|detail| {
            std::io::Error::other(format!("{OS_RANDOM_SOURCE_ID}: {detail}"))
        })
    }
}

/// Apply the secure byte source's failure contract to `output`.
///
/// On success the whole buffer is written. On failure the buffer is zeroed and
/// the source's diagnostic is returned, so a caller that ignores the error still
/// cannot use a partially filled buffer as a token.
///
/// This is deliberately *not* a way to select a weak source in the product:
/// [`random_bytes`] is the only function that binds the operating-system
/// source, and no product path calls this with anything else. It exists so the
/// dedicated contract test (`af-win05a_secure_random_contract`) can drive the
/// failure branch, which cannot be provoked from a real CSPRNG.
///
/// # Errors
/// The source's own diagnostic.
pub fn fill_from_source(
    output: &mut [u8],
    mut source: impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<(), String> {
    match source(output) {
        Ok(()) => Ok(()),
        Err(detail) => {
            output.fill(0);
            Err(detail)
        }
    }
}

/// Fill from the Windows operating-system CSPRNG.
///
/// `secure_random` is already a `&dyn SecureRandom`, so `fill` resolves on the
/// trait object without importing the trait.
#[cfg(windows)]
fn os_random_fill(output: &mut [u8]) -> Result<(), String> {
    ring_provider()
        .secure_random
        .fill(output)
        .map_err(|_| "the platform CSPRNG reported failure".to_owned())
}

/// The `ring`-backed provider, built once per process.
///
/// `default_provider()` copies two static tables; caching it keeps the token
/// path allocation-free after the first call without introducing a second
/// randomness authority — the provider is `rustls`'s own, unchanged.
#[cfg(windows)]
fn ring_provider() -> &'static rustls::crypto::CryptoProvider {
    static PROVIDER: std::sync::OnceLock<rustls::crypto::CryptoProvider> =
        std::sync::OnceLock::new();
    PROVIDER.get_or_init(rustls::crypto::ring::default_provider)
}

/// Canonical platform base directory of the running user's local data.
///
/// # Errors
/// The base variable is absent, empty, or not resolvable.
pub fn canonical_user_base_dir() -> Result<PathBuf, String> {
    #[cfg(unix)]
    let (variable, base) = ("HOME", std::env::var("HOME"));
    #[cfg(windows)]
    let (variable, base) = ("LOCALAPPDATA", std::env::var("LOCALAPPDATA"));

    let base = base.map_err(|_| format!("{variable} is not set: the fixed user data root cannot be resolved"))?;
    if base.trim().is_empty() {
        return Err(format!(
            "{variable} is empty: the fixed user data root cannot be resolved"
        ));
    }
    std::path::Path::new(&base).canonicalize().map_err(|error| {
        format!("{variable} {base} unavailable: {error}")
    })
}

/// Leaf path of the fixed user data root below the canonical base.
#[cfg(unix)]
#[must_use]
pub fn user_data_root_leaf() -> PathBuf {
    PathBuf::from(".local/share/agentflow")
}

/// Leaf path of the fixed user data root below the canonical base.
#[cfg(windows)]
#[must_use]
pub fn user_data_root_leaf() -> PathBuf {
    PathBuf::from("AgentFlow")
}

/// How this platform protects a file that carries host-private material.
///
/// This is the *declared* basis for every host file the product writes. It is
/// derived from the measured platform capability contract in
/// [`af_audit_runtime::platform_authority`], not asserted locally, so the
/// launcher cannot claim a protection the audited declaration does not grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateMaterialBasis {
    /// The product itself sets and re-verifies POSIX mode bits (`0600` files,
    /// `0700` directories) and refuses a file whose mode is group/world
    /// accessible.
    ProductEnforcedMode,
    /// AR-02A: the product itself sets and re-verifies a Windows DACL through
    /// `crates/af-platform-win` — a protected DACL with exactly the current
    /// user, `S-1-5-18` and `S-1-5-32-544`, installed at creation and read back
    /// on the same handle.
    ///
    /// This is a real, product-enforced basis, so host lifecycle evidence may
    /// rely on it. It is **not** a durable-authority basis: it carries no object
    /// identity (AR-01A), no durable publication (AR-01B), no owner control or
    /// owner-generation fence (AR-02B) and no process identity (AR-03).
    /// [`may_persist_authority_secret`] therefore stays false on this basis —
    /// see the note there.
    ProductEnforcedWindowsDacl,
    /// The product creates the file inside the fixed per-user data root and
    /// relies on the ACL the operating system already applies to that profile
    /// directory. The product cannot read or re-verify that ACL.
    ///
    /// Because nothing is verified by the product, this basis is only accepted
    /// for **lifecycle evidence** (the supervision key and exit receipts whose
    /// forgery requires write access to the same directory anyway). An
    /// **authority-bearing secret is never persisted** under this basis: see
    /// [`may_persist_authority_secret`].
    ProfileAclInherited,
}

/// The protection basis this build of the product actually has.
///
/// The answer is derived from the audited platform capability contract, and the
/// `Surrogate` row is only promoted to a product-enforced basis when the
/// mechanism that backs it is actually compiled into this build. A declared
/// surrogate with no adapter behind it must not be reported as enforced.
#[must_use]
pub fn private_material_basis() -> PrivateMaterialBasis {
    use af_audit_runtime::platform_authority::{Capability, Support, support_of};
    match support_of(Capability::PrivateFileProtection) {
        Support::Available => PrivateMaterialBasis::ProductEnforcedMode,
        Support::Surrogate => {
            if af_platform_win::backend_id() == "windows_dacl" {
                PrivateMaterialBasis::ProductEnforcedWindowsDacl
            } else {
                PrivateMaterialBasis::ProfileAclInherited
            }
        }
        // `Absent` and `Unverified` mean "the product cannot enforce this"; an
        // unverifiable basis must never be reported as product-enforced.
        Support::Absent | Support::Unverified => PrivateMaterialBasis::ProfileAclInherited,
    }
}

/// Stable identifier of [`private_material_basis`] for evidence documents.
#[must_use]
pub fn private_material_basis_id() -> &'static str {
    match private_material_basis() {
        PrivateMaterialBasis::ProductEnforcedMode => "product_enforced_posix_mode",
        PrivateMaterialBasis::ProductEnforcedWindowsDacl => "product_enforced_windows_dacl",
        PrivateMaterialBasis::ProfileAclInherited => "inherited_per_user_profile_acl",
    }
}

/// Stable identifier of the mechanism that backs [`private_material_basis`].
///
/// `"windows_dacl"` when the Win32 ACL adapter is compiled in, `"posix_mode"`
/// otherwise. Recorded alongside the basis so an evidence document names the
/// mechanism, not only its classification.
#[must_use]
pub fn private_material_mechanism_id() -> &'static str {
    af_platform_win::backend_id()
}

/// Whether this platform can sync a directory handle.
///
/// Derived from the audited capability table rather than probed at runtime. Windows
/// refuses `File::open(directory)` with access denied, which is precisely why
/// `directory_durability` is declared `absent` there; Linux declares it `available`
/// because `File::open(dir).sync_all()` is reachable.
#[must_use]
pub fn supports_directory_durability() -> bool {
    use af_audit_runtime::platform_authority::{Capability, Support, support_of};
    matches!(
        support_of(Capability::DirectoryDurability),
        Support::Available
    )
}

/// Sync the directory that contains `path`, where the platform can express it.
///
/// This exists because of AF-WIN-B13: a record writer asserted directory durability as a
/// post-condition, and on Windows the assertion itself failed, turning a successful write
/// into `persistent_record_write_failed`. The distinction the helper encodes is:
///
/// * a platform that supports directory sync must sync, and a failing sync is a real
///   durability failure that propagates;
/// * a platform that cannot sync a directory returns `Ok(false)` — the fact is reported,
///   never silently upgraded to "durable". `WINDOWS_DURABLE_EXECUTION` stays BLOCKED.
///
/// # Errors
/// Only when the platform supports directory sync and the sync itself fails.
pub fn sync_parent_directory(path: &Path) -> std::io::Result<bool> {
    if !supports_directory_durability() {
        return Ok(false);
    }
    let Some(parent) = path.parent() else {
        return Ok(false);
    };
    std::fs::File::open(parent)?.sync_all()?;
    Ok(true)
}

/// Whether a secret that authorizes an action may be written to a file.
///
/// Only the POSIX basis qualifies. AR-02A changed what the product can *protect*
/// on Windows but deliberately did not change this answer:
///
/// * the Windows host authority stays the version-3 metadata-only form, so no
///   authority secret exists at rest there. `B06` closed a real
///   plain-text-secret-on-disk defect and this round keeps that direction
///   (N2-02 §4.1: the secret-minimisation decision stands even now that a DACL
///   can be installed);
/// * rotating an existing version-2 record would require replacing a live
///   authority file, and the replace primitive's crash behaviour is exactly the
///   thing AR-01B has not established.
///
/// A caller that needs to persist an authority secret therefore still has to
/// fail closed here rather than downgrade to a weakly protected file.
#[must_use]
pub fn may_persist_authority_secret() -> bool {
    matches!(
        private_material_basis(),
        PrivateMaterialBasis::ProductEnforcedMode
    )
}

/// Enforces that `root` really is `<base>/<user data root leaf>` after both
/// paths are fully resolved.
///
/// The product may only keep host material inside a directory the operating
/// system already confines to this user. Resolution (not the string form) is
/// what is compared, so a pre-planted directory junction or symlink that makes
/// `<base>/AgentFlow` point somewhere else is refused instead of silently
/// relocating the data root to a directory with weaker access rules.
///
/// # Errors
/// Either path cannot be resolved, or `root` resolves somewhere other than the
/// one fixed per-user data root below `base`.
pub fn enforce_confinement_under(base: &Path, root: &Path) -> Result<PathBuf, String> {
    let canonical_base = base
        .canonicalize()
        .map_err(|error| format!("base {}: {error}", base.display()))?;
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("data root {}: {error}", root.display()))?;
    let expected = canonical_base.join(user_data_root_leaf());
    if canonical_root != expected {
        return Err(format!(
            "data root {} resolves to {}, which is not the fixed per-user data root {}",
            root.display(),
            canonical_root.display(),
            expected.display()
        ));
    }
    Ok(canonical_root)
}

/// Same check against the canonical user base the process actually resolves.
///
/// # Errors
/// The base is unresolvable, or [`enforce_confinement_under`] refuses `root`.
pub fn enforce_user_data_root_confinement(root: &Path) -> Result<PathBuf, String> {
    let base = canonical_user_base_dir()?;
    enforce_confinement_under(Path::new(&base), root)
}

/// Whether the canonical user base is the platform's own per-user profile
/// location rather than an operator override.
///
/// The plain-host protection claim rests on the access rules the operating
/// system applies to a user profile. An operator may point the base somewhere
/// else to run an isolated instance; that is legitimate, but the host material
/// then inherits the override directory's rules, which the product cannot
/// evaluate. Reporting which case applies keeps the basis auditable per
/// generation instead of implied.
///
/// This is a location check, not an access-control check: it cannot detect a
/// hostile environment, only an override.
#[must_use]
pub fn base_is_default_profile() -> bool {
    let Ok(base) = canonical_user_base_dir() else {
        return false;
    };
    #[cfg(windows)]
    {
        let Ok(profile) = std::env::var("USERPROFILE") else {
            return false;
        };
        if profile.trim().is_empty() {
            return false;
        }
        let expected = Path::new(&profile).join("AppData").join("Local");
        expected.canonicalize().is_ok_and(|expected| expected == base)
    }
    #[cfg(unix)]
    {
        // POSIX protection is the product-enforced file mode, so the location of
        // the base does not decide the basis.
        let _ = base;
        true
    }
}

/// A host directory whose private-material rule the product has established and
/// verified.
#[derive(Debug, Clone)]
pub struct PrivateHostDirectory {
    summary: String,
    hardened: bool,
}

impl PrivateHostDirectory {
    /// The observed rule, in a stable form suitable for a log line or evidence.
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// Whether the rule had to be installed on a directory that already existed.
    ///
    /// `true` means the product adopted an existing directory of its own; the
    /// caller is expected to say so out loud rather than hide it.
    #[must_use]
    pub fn hardened(&self) -> bool {
        self.hardened
    }
}

/// Create `path` and every missing level with the declared private rule, or verify
/// it if it already exists.
///
/// `adopt_existing` decides what happens when the leaf already exists with a
/// weaker rule. The caller may only pass `true` when it has already established
/// that the directory is one the product manages — for the host that means a leaf
/// derived from its own fixed data-root layout whose resolution the confinement
/// check has just accepted. Adoption is never implicit.
///
/// # Errors
/// Any failure of the platform mechanism, including a refusal to adopt when
/// `adopt_existing` is `false`, and including a directory that still fails
/// verification after hardening.
pub fn ensure_private_host_directory(
    path: &Path,
    adopt_existing: bool,
) -> Result<PrivateHostDirectory, String> {
    match af_platform_win::ensure_private_dir_all(path) {
        Ok(directory) => Ok(PrivateHostDirectory {
            summary: directory.report().summary(),
            hardened: false,
        }),
        Err(error) if adopt_existing && error.kind() == "not_private" => {
            let hardened = af_platform_win::harden_private_dir(path)
                .map_err(|error| error.to_string())?;
            Ok(PrivateHostDirectory {
                summary: hardened.summary(),
                hardened: true,
            })
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Re-verify an existing directory against the declared private rule.
///
/// # Errors
/// The directory is missing, is not a directory, or carries a rule other than the
/// declared one.
pub fn verify_private_host_directory(path: &Path) -> Result<String, String> {
    af_platform_win::verify_private_dir(path)
        .map(|report| report.summary())
        .map_err(|error| error.to_string())
}

/// Create a private host file whose rule is installed before the first byte is
/// written.
///
/// The returned handle is the one the rule was verified through, so the file that
/// is written is the file that was proven.
///
/// # Errors
/// The object already exists, or the rule could not be installed and verified. In
/// either case no weakly protected file is left behind.
pub fn create_private_host_file(
    path: &Path,
) -> Result<af_platform_win::PrivateFile, String> {
    af_platform_win::PrivateFile::create(path).map_err(|error| error.to_string())
}

/// Re-verify an existing file against the declared private rule and a size bound.
///
/// # Errors
/// The object is missing, is a reparse point, is not a regular file, exceeds
/// `max_bytes`, or carries a rule other than the declared one.
pub fn verify_private_host_file(path: &Path, max_bytes: u64) -> Result<String, String> {
    af_platform_win::verify_private_file(path, max_bytes)
        .map(|report| report.summary())
        .map_err(|error| error.to_string())
}

/// Install the declared private rule on an existing host file.
///
/// # Ownership gate
///
/// The caller must have established that the file is one the product manages. This is
/// the migration path for material written before the adapter existed; it must never be
/// applied to a file the product did not derive itself, and it is not a repair for a
/// rule that someone widened on purpose — a widening shows up as an extra principal and
/// still fails verification after hardening only if the owner is wrong.
///
/// # Errors
/// The rule could not be installed, or the read-back still does not match.
pub fn harden_private_host_file(path: &Path, max_bytes: u64) -> Result<String, String> {
    af_platform_win::harden_private_file(path)
        .map(|report| report.summary())
        .map_err(|error| error.to_string())?;
    verify_private_host_file(path, max_bytes)
}

/// The typed failure of the private-material mechanism.
///
/// Re-exported so a caller that has to react differently to a possible disclosure
/// than to an environmental failure does not have to match on message text.
pub use af_platform_win::PrivateMaterialError;

/// Re-verify an existing file, preserving the typed failure.
///
/// # Errors
/// See [`verify_private_host_file`]; the failure keeps its classification so the
/// caller can distinguish `not_private` / `owner_not_admitted` from a platform or
/// I/O error.
pub fn verify_private_host_file_typed(
    path: &Path,
    max_bytes: u64,
) -> Result<String, PrivateMaterialError> {
    af_platform_win::verify_private_file(path, max_bytes).map(|report| report.summary())
}
