//! P41 partial-genesis recovery classification and the forbidden inferences
//! (AF-PHASE-P41-EXECUTION@1 §8).
//!
//! A restarted process must distinguish an unprovisioned namespace from an
//! interrupted initialization. The seven inferences the charter forbids
//! ([`forbidden_inference_codes`]) each map to a concrete GNV rejection, so an
//! empty-looking directory, an available lock, an owner marker, a missing ACK
//! or a prepared candidate can never be promoted into a fresh-rebuild or a
//! committed-genesis conclusion without real evidence.

use super::GenesisError;
use super::admission::{GenesisMaterialObservation, inspect_materials};
use super::identity::{GenesisPhase, GenesisRequest, GenesisRequestIdentity};
use crate::durable::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use crate::durable::store::{GEN_DIR, POINTER_NAME};
use crate::gnv::GenesisNamespaceViolation as GNV;
use std::path::Path;

/// A lock-free genesis state observation: the internal phase plus the raw
/// materials it was derived from. It carries no authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisStateObservation {
    /// Internal genesis phase classification.
    pub phase: GenesisPhase,
    /// The underlying raw material facts.
    pub materials: GenesisMaterialObservation,
}

impl GenesisStateObservation {
    /// Whether a fresh genesis could legally start from this state. Only a
    /// genuinely unprovisioned namespace qualifies; every partial state routes
    /// to recovery or conflict instead (INV-P41-05).
    #[must_use]
    pub const fn permits_fresh_genesis(&self) -> bool {
        matches!(self.phase, GenesisPhase::UnprovisionedNamespace)
    }
}

/// Classifies the genesis state of `root` without taking a lock. The result is
/// observational and never confers initialization authority.
///
/// # Errors
/// GNV-003/005/006 for sandbox containment failures.
pub fn classify_genesis_state(
    root: &Path,
    owner_identity: &str,
) -> Result<GenesisStateObservation, GenesisError> {
    let materials = inspect_materials(root, owner_identity)?;
    let phase = classify_phase(&materials);
    Ok(GenesisStateObservation { phase, materials })
}

/// Maps raw materials onto the internal genesis phase, distinguishing a
/// published genesis, an interrupted preparation and a clean namespace.
fn classify_phase(materials: &GenesisMaterialObservation) -> GenesisPhase {
    if materials.pointer_generation.is_some() {
        // A published pointer: ACK uncertainty is separate from publication.
        return GenesisPhase::GenesisRecoverable;
    }
    if materials.generation_files > 0 {
        // A generation exists without a pointer: publication was interrupted.
        return GenesisPhase::GenesisHistoryUnknown;
    }
    if materials.lock_present && materials.candidate_files > 0 {
        return GenesisPhase::GenesisPrepared;
    }
    if materials.candidate_files > 0 {
        return GenesisPhase::GenesisPreparing;
    }
    if materials.lock_present {
        // Lock established, nothing published: an interrupted initializer.
        return GenesisPhase::GenesisLockEstablished;
    }
    if !materials.unknown_entries.is_empty() {
        return GenesisPhase::GenesisHistoryUnknown;
    }
    GenesisPhase::UnprovisionedNamespace
}

/// The seven forbidden inferences (§8.3) with the GNV code that rejects each.
/// Every entry is exercised by a runtime test proving the inference is refused.
#[must_use]
pub fn forbidden_inference_codes() -> [(&'static str, GNV); 7] {
    [
        (
            "NO_POINTER => NEVER_INITIALIZED",
            GNV::MissingPointerNotNeverInitialized,
        ),
        (
            "LOCK_FILE_EXISTS => GENESIS_COMMITTED",
            GNV::LockExistsNotGenesisCommitted,
        ),
        (
            "LOCK_AVAILABLE => SAFE_TO_INITIALIZE",
            GNV::LockAvailableNotSafeToInitialize,
        ),
        (
            "OWNER_MARKER_EXISTS => AUTHORITY_VALID",
            GNV::OwnerMarkerNotAuthority,
        ),
        (
            "ACK_MISSING => GENESIS_NOT_APPLIED",
            GNV::AckMissingNotNotApplied,
        ),
        (
            "PREPARED_CANDIDATE => EMPTY_NEW_STORE",
            GNV::PreparedCandidateNotEmptyStore,
        ),
        (
            "LEGACY_V0_WITHOUT_INDEX => SAFE_TO_REINITIALIZE",
            GNV::LegacyV0ReinitRejected,
        ),
    ]
}

/// Rejects the inference that a missing pointer proves a store was never
/// initialized (GNV-026). A partial initialization can leave exactly this
/// shape, so only explicit recovery evidence resolves it.
#[must_use]
pub const fn reject_no_pointer_never_initialized() -> GNV {
    GNV::MissingPointerNotNeverInitialized
}

/// Rejects treating a present lock file as proof of a committed genesis
/// (GNV-027).
#[must_use]
pub const fn reject_lock_file_as_committed() -> GNV {
    GNV::LockExistsNotGenesisCommitted
}

/// Rejects treating an available lock as safe-to-initialize authority
/// (GNV-028).
#[must_use]
pub const fn reject_lock_available_as_authority() -> GNV {
    GNV::LockAvailableNotSafeToInitialize
}

/// Rejects treating an owner marker as sufficient authority (GNV-029).
#[must_use]
pub const fn reject_owner_marker_as_authority() -> GNV {
    GNV::OwnerMarkerNotAuthority
}

/// Rejects reading a missing ACK as "genesis not applied" (GNV-030).
#[must_use]
pub const fn reject_ack_missing_as_not_applied() -> GNV {
    GNV::AckMissingNotNotApplied
}

/// Rejects reading a prepared candidate as an empty new store (GNV-031).
#[must_use]
pub const fn reject_prepared_as_empty_store() -> GNV {
    GNV::PreparedCandidateNotEmptyStore
}

/// Rejects reinitializing a legacy V0 store on a missing index (GNV-043).
#[must_use]
pub const fn reject_legacy_v0_reinit() -> GNV {
    GNV::LegacyV0ReinitRejected
}

/// The provenance of an existing committed store relative to a presented
/// genesis request. A legacy store is never silently re-labelled as a verified
/// genesis store (INV-P41-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreProvenance {
    /// No committed pointer: the namespace is unprovisioned.
    Unprovisioned,
    /// Generation-1 binds exactly this request's genesis identity.
    NewlyVerifiedGenesisStore,
    /// A valid V1 store whose generation-1 predates / differs from the request.
    ExistingValidLegacyV1Store,
    /// A V0 head: read-only compatibility, no genesis evidence.
    LegacyV0ReadOnly,
    /// The committed head cannot be decoded: recovery required.
    Corrupted,
}

impl StoreProvenance {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unprovisioned => "STORE_UNPROVISIONED",
            Self::NewlyVerifiedGenesisStore => "NEWLY_VERIFIED_GENESIS_STORE",
            Self::ExistingValidLegacyV1Store => "EXISTING_VALID_LEGACY_STORE",
            Self::LegacyV0ReadOnly => "LEGACY_V0_READ_ONLY",
            Self::Corrupted => "STORE_CORRUPTED",
        }
    }
}

/// Classifies store provenance against `request` without modifying anything.
///
/// # Errors
/// GNV-003 on sandbox containment failure.
pub fn classify_store_provenance(
    root: &Path,
    request: &GenesisRequest,
) -> Result<StoreProvenance, GenesisError> {
    let canonical = std::fs::canonicalize(root).map_err(|_| GNV::SandboxAdmissionNotApproved)?;
    let pointer = canonical.join(POINTER_NAME);
    if !pointer.exists() {
        return Ok(StoreProvenance::Unprovisioned);
    }
    let head = match crate::durable::tx_store::read_pointer(&canonical, &request.store_identity) {
        Ok(Some(head)) => head,
        Ok(None) => return Ok(StoreProvenance::Unprovisioned),
        Err(_) => return Ok(StoreProvenance::Corrupted),
    };
    let gen_path = canonical
        .join(GEN_DIR)
        .join(format!("gen-{}.snap", head.generation));
    let Ok(bytes) = std::fs::read(&gen_path) else {
        return Ok(StoreProvenance::Corrupted);
    };
    if !is_v1_snapshot(&bytes) {
        return Ok(StoreProvenance::LegacyV0ReadOnly);
    }
    let Ok(snapshot) = LocalDurableSnapshotV1::decode(&bytes, &request.store_identity) else {
        return Ok(StoreProvenance::Corrupted);
    };
    let presented = GenesisRequestIdentity::from_request(request);
    if snapshot.transaction_identity == presented.as_hex() {
        Ok(StoreProvenance::NewlyVerifiedGenesisStore)
    } else {
        Ok(StoreProvenance::ExistingValidLegacyV1Store)
    }
}
