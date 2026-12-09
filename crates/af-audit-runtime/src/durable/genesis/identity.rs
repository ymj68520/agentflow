//! P41 genesis identity, observational hints and the internal phase state
//! machine (AF-PHASE-P41-EXECUTION@1 §5, §8, §9).
//!
//! Two planes are kept strictly separate:
//!
//! * [`ObservedStoreHint`] / [`GenesisPhase`] are *observational* — derived
//!   lock-free from on-disk artifacts. They carry facts only and have no
//!   constructor that can produce initialization authority (INV-P41-01).
//! * [`GenesisRequestIdentity`] / [`GenesisIdentity`] are *authority-bound*
//!   identities, computed deterministically from an explicit, provenance-
//!   carrying [`GenesisRequest`] inside the admission gate, never from an
//!   observation.
//!
//! All identities are deterministic digests over stable labels: there is no
//! randomness, wall clock or PID in an identity, so the same request with the
//! same material always resolves to the same genesis (INV-P41-06).

use crate::gnv::GenesisNamespaceViolation as GNV;
use crate::integrity::frame_hash;

/// Fixed digest tag for the canonical genesis material binding.
const MATERIAL_TAG: &str = "p41.genesis-material/1-draft";
/// Fixed digest tag for the genesis request identity.
const REQUEST_TAG: &str = "p41.genesis-request/1-draft";
/// Fixed digest tag for the genesis identity bound to the first publication.
const GENESIS_TAG: &str = "p41.genesis-identity/1-draft";
/// The only legal initial generation for a freshly published genesis.
pub const GENESIS_GENERATION: u64 = 1;

/// The explicit, provenance-carrying input to one genesis attempt.
///
/// A caller constructs this directly (it is only a *request*, not authority);
/// the admission gate decides whether the namespace is genuinely fresh and the
/// request is allowed to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisRequest {
    /// Approved store namespace (the canonical sandbox root label).
    pub store_namespace: String,
    /// Store identity to bind to the genesis.
    pub store_identity: String,
    /// Owner identity (must match the admitted owner marker).
    pub owner_identity: String,
    /// Owning test run id (provenance, not wall clock).
    pub test_run_id: String,
    /// Initial writer epoch.
    pub initial_epoch: u64,
    /// Canonical material label identifying the empty genesis state.
    pub canonical_material: String,
}

impl GenesisRequest {
    /// Validates the identity strings: non-empty, no path/control separators.
    ///
    /// # Errors
    /// GNV-035 when a required identity field is missing or malformed.
    pub fn validate(&self) -> Result<(), GNV> {
        let values = [
            self.store_namespace.as_str(),
            self.store_identity.as_str(),
            self.owner_identity.as_str(),
            self.test_run_id.as_str(),
            self.canonical_material.as_str(),
        ];
        for value in values {
            if value.is_empty()
                || value
                    .chars()
                    .any(|ch| matches!(ch, '\0' | '\n' | '\r' | '/'))
            {
                return Err(GNV::GenesisRequestIdentityMissing);
            }
        }
        if self.initial_epoch == 0 {
            return Err(GNV::GenesisRequestIdentityMissing);
        }
        Ok(())
    }

    /// Deterministic bytes all identity digests are derived from.
    fn canonical_binding(&self) -> Vec<u8> {
        format!(
            "{}|{}|{}|{}|{}|{}",
            self.store_namespace,
            self.store_identity,
            self.owner_identity,
            self.test_run_id,
            self.initial_epoch,
            self.canonical_material
        )
        .into_bytes()
    }
}

/// The deterministic identity of one genesis request. Two requests with the
/// same bound material produce the same identity; different material under the
/// same request identity is a conflict (INV-P41-06).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GenesisRequestIdentity {
    digest: String,
    material_digest_hex: String,
}

impl GenesisRequestIdentity {
    /// Computes the request identity and its material digest from a request.
    #[must_use]
    pub fn from_request(request: &GenesisRequest) -> Self {
        let material_digest_hex = frame_hash(MATERIAL_TAG, request.canonical_binding().as_slice())
            .as_hex()
            .to_string();
        let digest = frame_hash(REQUEST_TAG, material_digest_hex.as_bytes())
            .as_hex()
            .to_string();
        Self {
            digest,
            material_digest_hex,
        }
    }

    /// Stable hex request identity.
    #[must_use]
    pub fn as_hex(&self) -> &str {
        &self.digest
    }

    /// Digest of the canonical material this request is bound to.
    #[must_use]
    pub fn material_digest_hex(&self) -> &str {
        &self.material_digest_hex
    }
}

/// The identity of the published genesis itself, bound to the first coherent
/// state transition. Recovered from the generation-1 snapshot on replay.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GenesisIdentity {
    digest: String,
}

impl GenesisIdentity {
    /// Derives the genesis identity from a request identity and the store.
    #[must_use]
    pub fn from_request(
        request: &GenesisRequest,
        request_identity: &GenesisRequestIdentity,
    ) -> Self {
        let binding = format!(
            "{}|{}|{}",
            request.store_identity,
            request_identity.as_hex(),
            GENESIS_GENERATION
        );
        let digest = frame_hash(GENESIS_TAG, binding.as_bytes())
            .as_hex()
            .to_string();
        Self { digest }
    }

    /// Stable hex genesis identity.
    #[must_use]
    pub fn as_hex(&self) -> &str {
        &self.digest
    }
}

/// Lock-free observational hint about the durable materials in a namespace.
///
/// This is deliberately a fact label, not a capability: none of its variants
/// can construct a [`crate::durable::genesis::GenesisAdmission`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservedStoreHint {
    /// No pointer, no candidate, no lock or generation: an empty observation.
    EmptyNoPointer,
    /// A private candidate exists but no pointer was published.
    PreparedOnly,
    /// A lock object exists but no genesis was published.
    LockObjectOnly,
    /// A committed head and a stable lock object are both present.
    ReadyForProtectedBootstrap,
    /// A committed head exists but the stable lock object is absent.
    LockObjectMissing,
    /// Durable materials are internally inconsistent or corrupt.
    SnapshotCorrupted,
    /// Materials exist whose ownership/phase cannot be explained.
    UnknownMaterial,
}

impl ObservedStoreHint {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyNoPointer => "OBSERVED_EMPTY_NO_POINTER",
            Self::PreparedOnly => "OBSERVED_PREPARED_ONLY",
            Self::LockObjectOnly => "OBSERVED_LOCK_OBJECT_ONLY",
            Self::ReadyForProtectedBootstrap => "OBSERVED_READY_FOR_PROTECTED_BOOTSTRAP",
            Self::LockObjectMissing => "OBSERVED_LOCK_OBJECT_MISSING",
            Self::SnapshotCorrupted => "OBSERVED_SNAPSHOT_CORRUPTED",
            Self::UnknownMaterial => "OBSERVED_UNKNOWN_MATERIAL",
        }
    }

    /// Whether this hint could ever, on its own, authorize genesis. The answer
    /// is always no: an observation is never authority (INV-P41-01).
    #[must_use]
    pub const fn grants_genesis_authority(self) -> bool {
        false
    }
}

/// Internal genesis observation/recovery classification (§8.1). These are
/// local states, never formal journal events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenesisPhase {
    /// No initialization material is present.
    UnprovisionedNamespace,
    /// The stable lock object was established and nothing else.
    GenesisLockEstablished,
    /// Genesis candidate preparation is in progress.
    GenesisPreparing,
    /// A full candidate was written but the pointer is not published.
    GenesisPrepared,
    /// The initial pointer was published and synced.
    GenesisPublished,
    /// A published genesis is recoverable through the protected boundary.
    GenesisRecoverable,
    /// The pointer reached publication but the ACK outcome is unknown.
    GenesisAckUnknown,
    /// Two requests/identities conflict over one namespace.
    GenesisConflict,
    /// Persisted genesis material failed integrity checks.
    GenesisCorrupted,
    /// The namespace history cannot be classified and needs recovery.
    GenesisHistoryUnknown,
}

impl GenesisPhase {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnprovisionedNamespace => "UNPROVISIONED_NAMESPACE",
            Self::GenesisLockEstablished => "GENESIS_LOCK_ESTABLISHED",
            Self::GenesisPreparing => "GENESIS_PREPARING",
            Self::GenesisPrepared => "GENESIS_PREPARED",
            Self::GenesisPublished => "GENESIS_PUBLISHED",
            Self::GenesisRecoverable => "GENESIS_RECOVERABLE",
            Self::GenesisAckUnknown => "GENESIS_ACK_UNKNOWN",
            Self::GenesisConflict => "GENESIS_CONFLICT",
            Self::GenesisCorrupted => "GENESIS_CORRUPTED",
            Self::GenesisHistoryUnknown => "GENESIS_HISTORY_UNKNOWN",
        }
    }
}

/// The replay/conflict decision for a genesis request against existing facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenesisConflictVerdict {
    /// No existing genesis: a fresh publication is admissible.
    NoConflictFresh,
    /// The same request and material retried; return the existing genesis.
    IdempotentReplay,
    /// The same request identity is bound to different material.
    SameIdentityDifferentMaterial,
    /// A different request targets an already initialized store.
    DifferentRequestSameStore,
    /// Partial/unknown history requires explicit recovery first.
    RecoveryRequired,
    /// Existing history is a legacy V0/V1 store without genesis evidence.
    LegacyStoreNoGenesis,
}

impl GenesisConflictVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoConflictFresh => "GENESIS_NO_CONFLICT_FRESH",
            Self::IdempotentReplay => "GENESIS_IDEMPOTENT_REPLAY",
            Self::SameIdentityDifferentMaterial => "GENESIS_SAME_IDENTITY_DIFFERENT_MATERIAL",
            Self::DifferentRequestSameStore => "GENESIS_DIFFERENT_REQUEST_SAME_STORE",
            Self::RecoveryRequired => "GENESIS_RECOVERY_REQUIRED",
            Self::LegacyStoreNoGenesis => "GENESIS_LEGACY_STORE_NO_GENESIS",
        }
    }

    /// Whether this verdict permits a brand-new genesis publication.
    #[must_use]
    pub const fn permits_new_genesis(self) -> bool {
        matches!(self, Self::NoConflictFresh)
    }
}

/// Deterministic binding check for two requests targeting the same genesis
/// slot (INV-P41-06): when every identity field except the canonical material
/// matches but the material differs, the derived request identities diverge and
/// the request is a same-genesis/different-material conflict. A fully equal
/// request is an idempotent retry; a different slot is handled elsewhere.
///
/// # Errors
/// GNV-034 on a same-slot/different-material conflict.
pub fn detect_binding_conflict(
    original: &GenesisRequest,
    candidate: &GenesisRequest,
) -> Result<(), GNV> {
    let same_slot = original.store_namespace == candidate.store_namespace
        && original.store_identity == candidate.store_identity
        && original.test_run_id == candidate.test_run_id
        && original.owner_identity == candidate.owner_identity
        && original.initial_epoch == candidate.initial_epoch;
    if same_slot && original.canonical_material != candidate.canonical_material {
        return Err(GNV::SameGenesisDifferentMaterialConflict);
    }
    if same_slot {
        // Identical material in the same slot derives the identical identity,
        // proving the retry cannot mint a second genesis.
        let a = GenesisRequestIdentity::from_request(original);
        let b = GenesisRequestIdentity::from_request(candidate);
        debug_assert_eq!(a, b);
    }
    Ok(())
}
