//! P23 store authority provenance (INV-P23-01/02).
//!
//! A deterministic store label is *not* authority by itself. Two
//! independent in-process stores can share a label without sharing a
//! consumption ledger. This module separates logical naming, physical
//! instance identity, ownership provenance and store generation, and
//! keeps production authority permanently blocked (no cross-process
//! trust root exists).

use crate::admission::AdmissionStoreIdentity;
use crate::integrity::frame_hash;
use crate::sav::StoreAuthorityError;
use std::collections::BTreeMap;

/// Monotonic store generation. A new generation invalidates permits
/// issued by an earlier one; it is distinct from execution epoch and
/// run owner generation. The inner value is private (P24): a release
/// dependent cannot forge an arbitrary generation with a struct literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoreGeneration(u64);

impl StoreGeneration {
    /// The first generation.
    #[must_use]
    pub const fn initial() -> Self {
        Self(1)
    }

    /// Controlled constructor for an explicit generation. Constructing a
    /// value is not authority by itself; the registry still has to resolve
    /// it against a registered ownership binding.
    #[must_use]
    pub const fn from_raw(value: u64) -> Self {
        Self(value)
    }

    /// Advances the generation deterministically.
    #[must_use]
    pub const fn advance(self) -> Self {
        Self(self.0 + 1)
    }

    /// Numeric value.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Trust marker for a store ownership binding. Production provenance has
/// no constructor in this workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreTrustLevel {
    /// Evidence reaches only the structural label level.
    LabelWellFormed,
    /// A distinct physical model instance is identified.
    InstanceIdentified,
    /// The test registry resolved ownership of the instance.
    OwnershipResolved,
    /// Ownership plus a valid generation are verified.
    AuthorityAndGenerationVerified,
    /// A production trust root would be required; unreachable here.
    ProductionBlocked,
}

impl StoreTrustLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LabelWellFormed => "STORE_LABEL_WELL_FORMED",
            Self::InstanceIdentified => "STORE_INSTANCE_IDENTIFIED",
            Self::OwnershipResolved => "STORE_OWNERSHIP_RESOLVED",
            Self::AuthorityAndGenerationVerified => "STORE_AUTHORITY_AND_GENERATION_VERIFIED",
            Self::ProductionBlocked => "PRODUCTION_STORE_AUTHORITY_BLOCKED",
        }
    }

    /// Whether this level can back store-ownership safety decisions.
    #[must_use]
    pub const fn is_ownership_verified(self) -> bool {
        matches!(self, Self::AuthorityAndGenerationVerified)
    }
}

/// A physical model-instance identity, derived deterministically from the
/// logical label and an explicit instance discriminator. Two stores with
/// the same label but different discriminators get distinct identities.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoreInstanceIdentity {
    logical_label: String,
    instance_discriminator: String,
    physical_identity_hex: String,
}

impl StoreInstanceIdentity {
    /// Derives an instance identity. The discriminator must be supplied
    /// explicitly; the constructor never invents randomness.
    #[must_use]
    pub fn new(logical_label: &str, instance_discriminator: &str) -> Self {
        let material = format!("store-instance:{logical_label}:{instance_discriminator}");
        let physical_identity_hex = frame_hash(
            "af-audit-runtime/store-instance/1-draft",
            material.as_bytes(),
        )
        .as_hex()
        .to_string();
        Self {
            logical_label: logical_label.to_string(),
            instance_discriminator: instance_discriminator.to_string(),
            physical_identity_hex,
        }
    }

    /// Logical label (naming only, never authority).
    #[must_use]
    pub fn logical_label(&self) -> &str {
        &self.logical_label
    }

    /// Explicit instance discriminator.
    #[must_use]
    pub fn instance_discriminator(&self) -> &str {
        &self.instance_discriminator
    }

    /// Full-width derived physical identity (64 hex chars).
    #[must_use]
    pub fn physical_identity_hex(&self) -> &str {
        &self.physical_identity_hex
    }
}

/// An ownership binding between a store identity and a generation, held
/// only by the test authority registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreOwnershipBinding {
    instance: StoreInstanceIdentity,
    generation: StoreGeneration,
    trust_level: StoreTrustLevel,
}

impl StoreOwnershipBinding {
    /// Bound instance identity.
    #[must_use]
    pub fn instance(&self) -> &StoreInstanceIdentity {
        &self.instance
    }
    /// Bound generation.
    #[must_use]
    pub const fn generation(&self) -> StoreGeneration {
        self.generation
    }
    /// Recorded trust level.
    #[must_use]
    pub const fn trust_level(&self) -> StoreTrustLevel {
        self.trust_level
    }
}

/// The authority verdict for one store instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreAuthorityVerdict {
    instance_identity_hex: String,
    level: StoreTrustLevel,
    generation: StoreGeneration,
    error_code: Option<&'static str>,
    reason: String,
}

impl StoreAuthorityVerdict {
    /// Derived instance identity.
    #[must_use]
    pub fn instance_identity_hex(&self) -> &str {
        &self.instance_identity_hex
    }
    /// Achieved trust level.
    #[must_use]
    pub const fn level(&self) -> StoreTrustLevel {
        self.level
    }
    /// Bound generation.
    #[must_use]
    pub const fn generation(&self) -> StoreGeneration {
        self.generation
    }
    /// Stable error code when the verdict is below the required level.
    #[must_use]
    pub fn error_code(&self) -> Option<&'static str> {
        self.error_code
    }
    /// Human-readable reason.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// The currently authoritative ownership issuance for one instance.
/// Only the latest token issuance may back an admission; an earlier
/// issuance is superseded even when the deterministic instance digest
/// is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentOwnership {
    /// Generation bound by the current issuance.
    pub(crate) generation: StoreGeneration,
    /// Unique ledger-owner id minted for the current issuance.
    pub(crate) ledger_owner_id: String,
    /// Monotonic issuance sequence.
    pub(crate) issuance: u64,
    /// Authority revision observed at this issuance (P25 freshness).
    pub(crate) authority_revision: u64,
}

/// Deterministic, test-only store authority registry. A release caller
/// can construct a label but cannot obtain production authority: the
/// registry only ever issues TEST_ONLY-scoped verdicts.
#[derive(Debug, Clone, Default)]
pub struct TestStoreAuthorityRegistry {
    /// Keyed by full-width physical identity, never by label alone.
    bindings: BTreeMap<String, StoreOwnershipBinding>,
    /// Current ownership issuance per instance (P24 enforcement).
    pub(crate) current_owner: BTreeMap<String, CurrentOwnership>,
    /// Monotonic token-issuance counter.
    pub(crate) issuance_counter: u64,
    /// P25: monotonic authority revision. Bumped on every registration
    /// or token issuance, so a prepare-time expectation can prove the
    /// authoritative state did not move before commit.
    pub(crate) authority_revision: u64,
}

impl TestStoreAuthorityRegistry {
    /// Creates an empty test registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Current monotonic authority revision (0 on an empty registry).
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }

    /// P25: current ownership issuance for an instance, if any.
    #[must_use]
    pub fn current_ownership(&self, instance_identity_hex: &str) -> Option<&CurrentOwnership> {
        self.current_owner.get(instance_identity_hex)
    }

    /// Registers an instance at a generation. Re-registering the *same*
    /// physical instance at an advanced generation is a handoff; a
    /// different instance with the same label is tracked separately and
    /// never inherits the first one's authority.
    pub fn register(
        &mut self,
        instance: &StoreInstanceIdentity,
        generation: StoreGeneration,
    ) -> Result<(), StoreAuthorityError> {
        let key = instance.physical_identity_hex().to_string();
        if let Some(existing) = self.bindings.get(&key)
            && generation < existing.generation
        {
            return Err(StoreAuthorityError::StaleStoreGeneration {
                detail: format!(
                    "generation {} regresses from {}",
                    generation.raw(),
                    existing.generation.raw()
                ),
            });
        }
        self.bindings.insert(
            key,
            StoreOwnershipBinding {
                instance: instance.clone(),
                generation,
                trust_level: StoreTrustLevel::OwnershipResolved,
            },
        );
        self.authority_revision += 1;
        Ok(())
    }

    /// Resolves an instance against the registry and checks the presented
    /// generation. A matching label alone is never sufficient.
    pub fn resolve(
        &self,
        instance: &StoreInstanceIdentity,
        presented_generation: StoreGeneration,
    ) -> StoreAuthorityVerdict {
        let key = instance.physical_identity_hex();
        match self.bindings.get(key) {
            None => StoreAuthorityVerdict {
                instance_identity_hex: key.to_string(),
                level: StoreTrustLevel::InstanceIdentified,
                generation: presented_generation,
                error_code: Some("SAV-002"),
                reason: "instance has no resolved ownership binding".to_string(),
            },
            Some(binding) => {
                if presented_generation == binding.generation {
                    StoreAuthorityVerdict {
                        instance_identity_hex: key.to_string(),
                        level: StoreTrustLevel::AuthorityAndGenerationVerified,
                        generation: binding.generation,
                        error_code: None,
                        reason: "test-only ownership and generation verified".to_string(),
                    }
                } else {
                    StoreAuthorityVerdict {
                        instance_identity_hex: key.to_string(),
                        level: StoreTrustLevel::OwnershipResolved,
                        generation: binding.generation,
                        error_code: Some("SAV-004"),
                        reason: format!(
                            "presented generation {} differs from bound {}",
                            presented_generation.raw(),
                            binding.generation.raw()
                        ),
                    }
                }
            }
        }
    }

    /// Number of registered instances.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    /// Whether the registry is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Production authority is structurally unavailable.
    #[must_use]
    pub const fn production_level() -> StoreTrustLevel {
        StoreTrustLevel::ProductionBlocked
    }
}

/// Store ownership lifecycle states (task §5.1). These describe store
/// ownership only and never replace the action lifecycle state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreLifecycleState {
    /// Constructed, no authority bound.
    Created,
    /// Ownership binding registered.
    AuthorityBound,
    /// Resolved and accepting model transitions.
    Active,
    /// A handoff to a new generation is prepared.
    HandoffPrepared,
    /// The owner generation changed.
    OwnerChanged,
    /// Recovery from a model snapshot is in progress.
    Recovering,
    /// Recovery completed with a trusted snapshot.
    Recovered,
    /// The store is retired; its permits stay invalid.
    Retired,
}

impl StoreLifecycleState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "STORE_CREATED",
            Self::AuthorityBound => "STORE_AUTHORITY_BOUND",
            Self::Active => "STORE_ACTIVE",
            Self::HandoffPrepared => "STORE_HANDOFF_PREPARED",
            Self::OwnerChanged => "STORE_OWNER_CHANGED",
            Self::Recovering => "STORE_RECOVERING",
            Self::Recovered => "STORE_RECOVERED",
            Self::Retired => "STORE_RETIRED",
        }
    }
}

/// Recovery evidence levels (task §5.3). Model/test snapshots are the
/// highest reachable evidence in this workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryEvidenceLevel {
    /// Model state is present but lineage is unverified.
    ModelStatePresent,
    /// Model lineage (generation chain) is verified.
    ModelLineageVerified,
    /// A trusted test snapshot is available.
    TrustedRecoverySnapshotAvailable,
    /// Durable cross-process recovery would be required; blocked.
    DurableRecoveryBlocked,
}

impl RecoveryEvidenceLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModelStatePresent => "MODEL_STATE_PRESENT",
            Self::ModelLineageVerified => "MODEL_LINEAGE_VERIFIED",
            Self::TrustedRecoverySnapshotAvailable => "TRUSTED_RECOVERY_SNAPSHOT_AVAILABLE",
            Self::DurableRecoveryBlocked => "DURABLE_RECOVERY_STATE_VERIFIED_BLOCKED",
        }
    }
}

/// Derives the instance identity for an existing store identity label.
#[must_use]
pub fn instance_for(
    store_identity: &AdmissionStoreIdentity,
    instance_discriminator: &str,
) -> StoreInstanceIdentity {
    StoreInstanceIdentity::new(&store_identity.label, instance_discriminator)
}
