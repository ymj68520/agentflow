//! P41 fresh-namespace admission and the sealed genesis authority
//! (AF-PHASE-P41-EXECUTION@1 §4, §5).
//!
//! The security property is structural: an observational hint
//! ([`crate::durable::genesis::ObservedStoreHint`]) has no path that produces a
//! [`GenesisAdmission`]. Authority is minted only by
//! [`admit_fresh_genesis`], after (1) an explicit provenance-carrying
//! [`GenesisRequest`], (2) a full inspection of every durable material in the
//! namespace, and (3) establishing the single stable lock object and
//! re-inspecting under it. A directory that merely looks empty is not fresh
//! when it holds an orphan lock, a candidate, a generation, a foreign owner
//! marker or any unexplained file (INV-P41-01/05).

use super::GenesisError;
use super::identity::{
    GenesisConflictVerdict, GenesisIdentity, GenesisPhase, GenesisRequest, GenesisRequestIdentity,
    ObservedStoreHint,
};
use super::lock::GenesisLockGuard;
use crate::durable::crash::writer::{WRITER_LOCK_NAME, WriterLockRecord};
use crate::durable::store::{GEN_DIR, OWNER_MARKER, POINTER_NAME, TMP_DIR, ensure_within};
use crate::gnv::GenesisNamespaceViolation as GNV;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Fixed provenance marker on a sealed fresh-namespace token.
pub const FRESH_NAMESPACE_PROVENANCE: &str = "TEST_ONLY_VERIFIED_FRESH_NAMESPACE";

/// The lock-free owner-marker observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerMarkerObservation {
    /// No owner marker is present.
    Missing,
    /// The marker names exactly the requesting owner.
    Matches,
    /// The marker names a different owner.
    Foreign,
}

/// Raw, authority-free facts about every durable material in one namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisMaterialObservation {
    /// Owner marker state.
    pub owner_marker: OwnerMarkerObservation,
    /// Generation named by the committed pointer, if one is published.
    pub pointer_generation: Option<u64>,
    /// Number of `gen-*.snap` files under the generations directory.
    pub generation_files: usize,
    /// Number of private candidate files under the tmp directory.
    pub candidate_files: usize,
    /// Whether the stable lock object exists.
    pub lock_present: bool,
    /// Inode of the lock object when present.
    pub lock_inode: Option<u64>,
    /// Root-level entries that are not part of the known sandbox layout.
    pub unknown_entries: Vec<String>,
}

impl GenesisMaterialObservation {
    /// Whether the namespace is genuinely unused: no committed head, no
    /// candidate, no lock, no generation and no unknown material. An empty or
    /// matching owner marker and the standard empty directories are allowed.
    #[must_use]
    pub fn is_genuinely_fresh(&self) -> bool {
        self.pointer_generation.is_none()
            && self.generation_files == 0
            && self.candidate_files == 0
            && !self.lock_present
            && self.unknown_entries.is_empty()
            && self.owner_marker != OwnerMarkerObservation::Foreign
    }

    /// The authority-free observational hint for these materials.
    #[must_use]
    pub fn hint(&self) -> ObservedStoreHint {
        if self.pointer_generation.is_some() {
            if self.lock_present {
                ObservedStoreHint::ReadyForProtectedBootstrap
            } else {
                ObservedStoreHint::LockObjectMissing
            }
        } else if self.generation_files > 0 || !self.unknown_entries.is_empty() {
            ObservedStoreHint::UnknownMaterial
        } else if self.lock_present {
            ObservedStoreHint::LockObjectOnly
        } else if self.candidate_files > 0 {
            ObservedStoreHint::PreparedOnly
        } else {
            ObservedStoreHint::EmptyNoPointer
        }
    }

    /// The internal genesis phase classification for these materials.
    #[must_use]
    pub fn phase(&self) -> GenesisPhase {
        if self.pointer_generation.is_some() {
            return GenesisPhase::GenesisRecoverable;
        }
        if self.generation_files > 0 || !self.unknown_entries.is_empty() {
            return GenesisPhase::GenesisHistoryUnknown;
        }
        if self.lock_present && self.candidate_files > 0 {
            return GenesisPhase::GenesisPrepared;
        }
        if self.lock_present {
            return GenesisPhase::GenesisLockEstablished;
        }
        if self.candidate_files > 0 {
            return GenesisPhase::GenesisPreparing;
        }
        GenesisPhase::UnprovisionedNamespace
    }
}

/// Inspects every durable material in `root` without taking a lock. The result
/// is observational only: it never confers initialization authority.
///
/// # Errors
/// GNV-003/005/006 for sandbox containment failures.
pub fn inspect_materials(
    root: &Path,
    owner_identity: &str,
) -> Result<GenesisMaterialObservation, GenesisError> {
    let canonical = std::fs::canonicalize(root).map_err(|_| GNV::SandboxAdmissionNotApproved)?;
    if !canonical.is_dir() {
        return Err(GNV::SandboxAdmissionNotApproved.into());
    }

    // Owner marker.
    let marker = canonical.join(OWNER_MARKER);
    ensure_within(&canonical, &marker)?;
    let owner_marker = if marker.exists() {
        let observed =
            std::fs::read_to_string(&marker).map_err(|_| GNV::SandboxAdmissionNotApproved)?;
        if observed.trim() == owner_identity {
            OwnerMarkerObservation::Matches
        } else {
            OwnerMarkerObservation::Foreign
        }
    } else {
        OwnerMarkerObservation::Missing
    };

    // Committed pointer.
    let pointer = canonical.join(POINTER_NAME);
    ensure_within(&canonical, &pointer)?;
    let pointer_generation = if pointer.exists() {
        let raw = std::fs::read_to_string(&pointer)
            .map_err(|_| GNV::GenesisHistoryUnknownRecoveryRequired)?;
        raw.lines()
            .nth(1)
            .and_then(|value| value.parse::<u64>().ok())
    } else {
        None
    };

    // Generation files.
    let gen_dir = canonical.join(GEN_DIR);
    ensure_within(&canonical, &gen_dir)?;
    let generation_files = count_files(&gen_dir, "snap");

    // Private candidates.
    let tmp_dir = canonical.join(TMP_DIR);
    ensure_within(&canonical, &tmp_dir)?;
    let candidate_files = count_files(&tmp_dir, "tmp");

    // Lock object.
    let lock_path = canonical.join(WRITER_LOCK_NAME);
    ensure_within(&canonical, &lock_path)?;
    let (lock_present, lock_inode) = if lock_path.exists() {
        let metadata = std::fs::symlink_metadata(&lock_path).map_err(|_| GNV::LockInodeMismatch)?;
        if metadata.file_type().is_symlink() {
            return Err(GNV::SymlinkEscapeRejected.into());
        }
        (true, Some(metadata.ino()))
    } else {
        (false, None)
    };

    // Unknown root-level material (anything outside the known sandbox layout).
    let mut unknown_entries = Vec::new();
    for entry in std::fs::read_dir(&canonical).map_err(|_| GNV::SandboxAdmissionNotApproved)? {
        let entry = entry.map_err(|_| GNV::SandboxAdmissionNotApproved)?;
        let name = entry.file_name().to_string_lossy().to_string();
        let known = name == OWNER_MARKER
            || name == POINTER_NAME
            || name == GEN_DIR
            || name == TMP_DIR
            || name == WRITER_LOCK_NAME;
        if !known {
            unknown_entries.push(name);
        }
    }
    unknown_entries.sort();

    Ok(GenesisMaterialObservation {
        owner_marker,
        pointer_generation,
        generation_files,
        candidate_files,
        lock_present,
        lock_inode,
        unknown_entries,
    })
}

fn count_files(dir: &Path, extension: &str) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(&format!(".{extension}"))
        })
        .count()
}

/// A sealed token proving the namespace was verified fresh. It has no public
/// constructor and no conversion from an observational hint; only
/// [`admit_fresh_genesis`] can mint one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedFreshNamespace {
    canonical_root: PathBuf,
    store_namespace: String,
    owner_identity: String,
    test_run_id: String,
    provenance: &'static str,
}

impl VerifiedFreshNamespace {
    /// Crate-internal constructor: the admission gate is the sole producer.
    pub(crate) fn new(canonical_root: PathBuf, request: &GenesisRequest) -> Self {
        Self {
            canonical_root,
            store_namespace: request.store_namespace.clone(),
            owner_identity: request.owner_identity.clone(),
            test_run_id: request.test_run_id.clone(),
            provenance: FRESH_NAMESPACE_PROVENANCE,
        }
    }

    /// Canonical, contained sandbox root.
    #[must_use]
    pub fn canonical_root(&self) -> &Path {
        &self.canonical_root
    }
    /// Approved store namespace.
    #[must_use]
    pub fn store_namespace(&self) -> &str {
        &self.store_namespace
    }
    /// Bound owner.
    #[must_use]
    pub fn owner_identity(&self) -> &str {
        &self.owner_identity
    }
    /// Owning run.
    #[must_use]
    pub fn test_run_id(&self) -> &str {
        &self.test_run_id
    }
    /// Fixed provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        FRESH_NAMESPACE_PROVENANCE
    }
}

/// The sealed genesis authority. It bundles the verified fresh namespace, the
/// deterministic request/genesis identities and the exclusively held stable
/// lock guard that protects the whole admission → publication boundary.
#[derive(Debug)]
pub struct GenesisAdmission {
    fresh: VerifiedFreshNamespace,
    request: GenesisRequest,
    request_identity: GenesisRequestIdentity,
    genesis_identity: GenesisIdentity,
    guard: GenesisLockGuard,
}

impl GenesisAdmission {
    /// The fresh-namespace token.
    #[must_use]
    pub fn fresh(&self) -> &VerifiedFreshNamespace {
        &self.fresh
    }
    /// The admitted request.
    #[must_use]
    pub fn request(&self) -> &GenesisRequest {
        &self.request
    }
    /// Deterministic request identity.
    #[must_use]
    pub fn request_identity(&self) -> &GenesisRequestIdentity {
        &self.request_identity
    }
    /// Deterministic genesis identity.
    #[must_use]
    pub fn genesis_identity(&self) -> &GenesisIdentity {
        &self.genesis_identity
    }
    /// Verified identity of the held stable lock object.
    #[must_use]
    pub fn lock_identity(&self) -> &crate::kernel_writer::VerifiedLocalLockIdentity {
        self.guard.identity()
    }
    /// Whether the lock object was created or reused by this admission.
    #[must_use]
    pub fn lock_establishment(&self) -> super::lock::GenesisLockEstablishment {
        self.guard.establishment()
    }
    /// Consumes the admission, returning the held lock guard.
    pub(crate) fn into_guard(self) -> GenesisLockGuard {
        self.guard
    }
    /// Releases the held lock, retaining the lock object on disk.
    pub fn release(self) -> Result<(), GenesisError> {
        self.guard.release()
    }
}

/// Classifies a request against existing materials without granting authority.
///
/// # Errors
/// GNV-038 on a foreign owner marker; otherwise returns the conflict verdict.
pub fn classify_conflict(
    observation: &GenesisMaterialObservation,
    _request: &GenesisRequest,
) -> Result<GenesisConflictVerdict, GenesisError> {
    if observation.owner_marker == OwnerMarkerObservation::Foreign {
        return Err(GNV::ForeignOwnerMarkerRejected.into());
    }
    if observation.is_genuinely_fresh() {
        return Ok(GenesisConflictVerdict::NoConflictFresh);
    }
    if observation.pointer_generation.is_some() {
        // A committed head already exists: distinguish a verified genesis from
        // a legacy V0/V1 store by whether generation-1 carries genesis material.
        return Ok(GenesisConflictVerdict::DifferentRequestSameStore);
    }
    if observation.generation_files > 0
        || observation.lock_present
        || !observation.unknown_entries.is_empty()
    {
        // Partial or unexplained history: never a fresh rebuild.
        return Ok(GenesisConflictVerdict::RecoveryRequired);
    }
    // Only candidates remain: preparation happened without publication.
    Ok(GenesisConflictVerdict::RecoveryRequired)
}

/// The single authority-minting entry. Establishes the stable lock object and
/// returns a sealed [`GenesisAdmission`] only for a genuinely fresh, owned
/// namespace; every partial, committed, legacy or unknown state is rejected
/// with a GNV code rather than reinitialized.
///
/// # Errors
/// The matching [`GenesisNamespaceViolation`](GNV) for any failed admission.
pub fn admit_fresh_genesis(
    root: &Path,
    request: &GenesisRequest,
    writer_record: WriterLockRecord,
) -> Result<GenesisAdmission, GenesisError> {
    request.validate()?;
    let canonical = std::fs::canonicalize(root).map_err(|_| GNV::SandboxAdmissionNotApproved)?;
    if !canonical.is_dir() {
        return Err(GNV::SandboxAdmissionNotApproved.into());
    }

    // 1. Lock-free material inspection and conflict classification.
    let before = inspect_materials(&canonical, &request.owner_identity)?;
    // Unexplained root-level material is its own rejection: never silently
    // treated as fresh or overwritten during initialization (INV-P41-01/05).
    if !before.unknown_entries.is_empty() {
        return Err(GNV::UnknownDurableMaterialPresent.into());
    }
    let conflict = classify_conflict(&before, request)?;
    if conflict != GenesisConflictVerdict::NoConflictFresh {
        return Err(match conflict {
            GenesisConflictVerdict::LegacyStoreNoGenesis => GNV::LegacyV0ReinitRejected,
            GenesisConflictVerdict::DifferentRequestSameStore => {
                GNV::DifferentRequestSameStoreConflict
            }
            GenesisConflictVerdict::SameIdentityDifferentMaterial => {
                GNV::SameGenesisDifferentMaterialConflict
            }
            GenesisConflictVerdict::IdempotentReplay => GNV::DuplicateGenesisIdentity,
            GenesisConflictVerdict::RecoveryRequired => GNV::PartialGenesisNotFresh,
            GenesisConflictVerdict::NoConflictFresh => unreachable!("fresh handled above"),
        }
        .into());
    }

    // 2. Establish the single stable lock object (O_EXCL + held flock).
    let guard = GenesisLockGuard::establish(&canonical, writer_record)?;

    // 3. Re-inspect under the exclusive lock to close the check-then-create
    //    window. A pointer, candidate, generation or unknown material that
    //    appeared concurrently means another initializer won; fail closed.
    let after = inspect_materials(&canonical, &request.owner_identity)?;
    if after.pointer_generation.is_some()
        || after.generation_files > 0
        || after.candidate_files > 0
        || !after.unknown_entries.is_empty()
        || after.owner_marker == OwnerMarkerObservation::Foreign
    {
        return Err(GNV::ConcurrentInitializerExcluded.into());
    }

    let request_identity = GenesisRequestIdentity::from_request(request);
    let genesis_identity = GenesisIdentity::from_request(request, &request_identity);
    let fresh = VerifiedFreshNamespace::new(canonical, request);
    Ok(GenesisAdmission {
        fresh,
        request: request.clone(),
        request_identity,
        genesis_identity,
        guard,
    })
}
