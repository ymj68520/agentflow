//! P41 store genesis authority, empty-state provenance and atomic
//! initialization (AF-PHASE-P41-EXECUTION@1).
//!
//! This subsystem closes the first-creation boundary that P40 deliberately left
//! open: the lock-free observational entries (`classify_*_static`, empty
//! `open`) can report "no pointer / empty / prepared" but can never authorize
//! initializing a store. Genesis authority is minted only by
//! [`admission::admit_fresh_genesis`], which requires an explicit provenance-
//! carrying [`identity::GenesisRequest`], proves the namespace is genuinely
//! unused, and establishes one stable lock object before any authoritative
//! state is published.
//!
//! Module map:
//! - [`identity`]: request/genesis identities, observational hints, phases and
//!   conflict verdicts (authority-free observations vs sealed identities);
//! - [`lock`]: the `O_EXCL` + held-flock + inode-checked stable lock object;
//! - [`admission`]: material inspection and the sealed fresh-namespace gate;
//! - [`publication`]: the single coherent genesis transaction, 20 deterministic
//!   fault points and the ACK boundary;
//! - [`recovery`]: partial-genesis classification and the forbidden inferences.
//!
//! Everything stays TEST_ONLY / LOCAL_PROTOTYPE: a local genesis identity and a
//! SHA-256 content check are neither production trust, hostile same-UID
//! isolation nor power-loss durability (GNV-054..056).

pub mod admission;
pub mod handoff;
pub mod identity;
pub mod lineage;
pub mod lock;
pub mod publication;
pub mod recovery;
pub mod replay;
pub mod resolution;

use crate::dlv::DurableLocalViolation as DLV;
use crate::ghv::GenesisHandoffViolation as GHV;
use crate::gnv::GenesisNamespaceViolation as GNV;

pub use admission::{
    GenesisAdmission, GenesisMaterialObservation, OwnerMarkerObservation, VerifiedFreshNamespace,
    admit_fresh_genesis, classify_conflict, inspect_materials,
};
pub use handoff::{
    GenesisHandoffReceipt, VerifiedGenesisHandoff, commit_first_ordinary_transaction,
    verify_genesis_handoff,
};
pub use identity::{
    GenesisConflictVerdict, GenesisIdentity, GenesisPhase, GenesisRequest, GenesisRequestIdentity,
    ObservedStoreHint, detect_binding_conflict,
};
pub use lineage::{
    GenesisLineage, GenesisReceiptQuery, assert_genesis_unlink_safe, genesis_proof_generation,
    genesis_proof_relative_path, guard_plan_for_genesis, is_genesis_proof_path,
    replay_genesis_lineage, verify_genesis_lineage, verify_plan_preserves_genesis,
};
pub use lock::{GenesisLockEstablishment, GenesisLockGuard};
pub use publication::{
    GenesisAckStage, GenesisFaultPoint, GenesisInitializationOutcome, LocalGenesisReceipt,
    initialize_store_genesis,
};
pub use recovery::{
    GenesisStateObservation, StoreProvenance, classify_genesis_state, classify_store_provenance,
    forbidden_inference_codes,
};
pub use replay::{GenesisReplayOutcome, replay_genesis};
pub use resolution::{
    GenesisResolutionVerdict, PartialGenesisResolution, classify_partial_resolution, forward_resume,
};

/// Error union for the genesis subsystem. Genesis rules use the GNV family;
/// P42 handoff/lineage/retention rules use the GHV family; sandbox containment
/// and modeled I/O failures keep their historical DLV codes so no earlier
/// diagnostic is renumbered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GenesisError {
    /// GNV: genesis admission, lock, publication, replay or governance rule.
    Gnv(GNV),
    /// GHV: P42 handoff, lineage, retention-root or partial-resolution rule.
    Handoff(GHV),
    /// DLV: sandbox containment or modeled I/O failure.
    Dlv(DLV),
}

impl GenesisError {
    /// Stable machine code of the underlying diagnostic.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Gnv(gnv) => gnv.code(),
            Self::Handoff(ghv) => ghv.code(),
            Self::Dlv(dlv) => dlv.code(),
        }
    }

    /// The GNV code when this is a genesis-rule failure.
    #[must_use]
    pub fn gnv(&self) -> Option<GNV> {
        match self {
            Self::Gnv(gnv) => Some(*gnv),
            _ => None,
        }
    }

    /// The GHV code when this is a P42 handoff/lineage rule failure.
    #[must_use]
    pub fn ghv(&self) -> Option<GHV> {
        match self {
            Self::Handoff(ghv) => Some(*ghv),
            _ => None,
        }
    }
}

impl From<GNV> for GenesisError {
    fn from(value: GNV) -> Self {
        Self::Gnv(value)
    }
}

impl From<GHV> for GenesisError {
    fn from(value: GHV) -> Self {
        Self::Handoff(value)
    }
}

impl From<DLV> for GenesisError {
    fn from(value: DLV) -> Self {
        Self::Dlv(value)
    }
}

impl std::fmt::Display for GenesisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for GenesisError {}
