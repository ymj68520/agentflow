//! P24 mandatory store-authority enforcement (INV-P24-01).
//!
//! P23 proved *how* store ownership could be resolved; P24 makes the
//! resolution mandatory on every security-sensitive admission path.
//! A deterministic [`crate::store_authority::StoreInstanceIdentity`] digest
//! is never authority by itself: two independent model stores can present
//! identical label/discriminator material. Only the test registry, after
//! resolving ownership and generation, can mint a sealed
//! [`StoreOwnershipToken`], and only a current token can be presented as a
//! [`VerifiedStoreOwnershipContext`] at the mandatory gate.
//!
//! Everything here is TEST_ONLY model machinery. There is no constructor
//! for production store authority because no cross-process trust root
//! exists in this workspace.

use crate::admission::{ActionTransitionStore, MandatoryGateError};
use crate::aev::AuthorityEnforcementError;
use crate::integrity::frame_hash;
use crate::sav::StoreAuthorityError;
use crate::store_authority::{
    CurrentOwnership, StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
};

/// Fixed provenance marker for registry-minted ownership.
pub const TEST_ONLY_STORE_AUTHORITY: &str = "TEST_ONLY_STORE_AUTHORITY";
/// Production store authority is structurally unreachable.
pub const PRODUCTION_STORE_AUTHORITY_BLOCKED: &str = "PRODUCTION_STORE_AUTHORITY_BLOCKED";
/// The only consumption-consistency claim supported by this model.
pub const SINGLE_PROCESS_STORE_OWNED_CONSUMPTION_VERIFIED: &str =
    "SINGLE_PROCESS_STORE_OWNED_CONSUMPTION_VERIFIED";

/// Sealed token proving one registry resolution of one store instance.
/// Private fields, no public literal constructor: only
/// [`TestStoreAuthorityRegistry::issue_ownership_token`] can mint one.
/// Each issuance mints a unique ledger-owner id, so two independently
/// issued tokens for the same deterministic instance identity never share
/// consumption ledger ownership.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreOwnershipToken {
    instance_identity_hex: String,
    store_label: String,
    generation: StoreGeneration,
    ledger_owner_id: String,
    owner_fence: u64,
    issuance: u64,
    /// Authority revision observed at issuance (P25 freshness).
    authority_revision: u64,
    provenance: &'static str,
}

impl StoreOwnershipToken {
    /// Resolved physical instance identity.
    #[must_use]
    pub fn instance_identity_hex(&self) -> &str {
        &self.instance_identity_hex
    }

    /// Logical store label bound at issuance (naming, not authority).
    #[must_use]
    pub fn store_label(&self) -> &str {
        &self.store_label
    }

    /// Store generation bound at issuance.
    #[must_use]
    pub const fn generation(&self) -> StoreGeneration {
        self.generation
    }

    /// Unique ledger-owner identity for this issuance.
    #[must_use]
    pub fn ledger_owner_id(&self) -> &str {
        &self.ledger_owner_id
    }

    /// Run-owner fence bound at issuance.
    #[must_use]
    pub const fn owner_fence(&self) -> u64 {
        self.owner_fence
    }

    /// Monotonic issuance sequence inside the registry.
    #[must_use]
    pub const fn issuance(&self) -> u64 {
        self.issuance
    }

    /// Authority revision observed when this token was minted.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }

    /// Fixed test-only provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }
}

/// Sealed admission-time ownership context. Produced only from a *current*
/// registry token; the mandatory gate re-checks it against the concrete
/// transition store and the current run-owner fence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedStoreOwnershipContext {
    instance_identity_hex: String,
    store_label: String,
    generation: StoreGeneration,
    ledger_owner_id: String,
    owner_fence: u64,
    issuance: u64,
    /// Authority revision bound at context creation (P25 freshness).
    authority_revision: u64,
    provenance: &'static str,
}

impl VerifiedStoreOwnershipContext {
    /// Resolved physical instance identity.
    #[must_use]
    pub fn instance_identity_hex(&self) -> &str {
        &self.instance_identity_hex
    }

    /// Logical store label the context binds.
    #[must_use]
    pub fn store_label(&self) -> &str {
        &self.store_label
    }

    /// Bound store generation.
    #[must_use]
    pub const fn generation(&self) -> StoreGeneration {
        self.generation
    }

    /// Ledger owner that must own the presented transition store.
    #[must_use]
    pub fn ledger_owner_id(&self) -> &str {
        &self.ledger_owner_id
    }

    /// Run-owner fence captured at context creation.
    #[must_use]
    pub const fn owner_fence(&self) -> u64 {
        self.owner_fence
    }

    /// Issuance sequence of the originating token.
    #[must_use]
    pub const fn issuance(&self) -> u64 {
        self.issuance
    }

    /// Authority revision bound when the context was created.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }

    /// Fixed test-only provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }
}

/// Crate-private view recorded on an [`ActionTransitionStore`] when it is
/// bound to a sealed token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreOwnershipBindingView {
    pub(crate) instance_identity_hex: String,
    pub(crate) ledger_owner_id: String,
    pub(crate) generation: StoreGeneration,
}

impl StoreOwnershipBindingView {
    /// Bound instance identity.
    #[must_use]
    pub fn instance_identity_hex(&self) -> &str {
        &self.instance_identity_hex
    }

    /// Bound ledger owner.
    #[must_use]
    pub fn ledger_owner_id(&self) -> &str {
        &self.ledger_owner_id
    }

    /// Bound generation.
    #[must_use]
    pub const fn generation(&self) -> StoreGeneration {
        self.generation
    }
}

impl TestStoreAuthorityRegistry {
    /// Mints a sealed ownership token after resolving the instance and its
    /// generation. Each call mints a fresh, unique ledger-owner id; a later
    /// issuance for the same instance supersedes earlier tokens.
    ///
    /// # Errors
    /// SAV-002 when the instance was never registered; SAV-004 when the
    /// presented generation is stale.
    pub fn issue_ownership_token(
        &mut self,
        instance: &StoreInstanceIdentity,
        generation: StoreGeneration,
        owner_fence: u64,
    ) -> Result<StoreOwnershipToken, StoreAuthorityError> {
        let verdict = self.resolve(instance, generation);
        if let Some(code) = verdict.error_code() {
            return Err(match code {
                "SAV-004" => StoreAuthorityError::StaleStoreGeneration {
                    detail: format!(
                        "ownership token refused: stale generation {} (AEV-004)",
                        generation.raw()
                    ),
                },
                _ => StoreAuthorityError::DuplicateLogicalStoreIdentity {
                    detail: "ownership token refused: instance has no resolved ownership (AEV-001)"
                        .to_string(),
                },
            });
        }
        self.issuance_counter += 1;
        self.authority_revision += 1;
        let issuance = self.issuance_counter;
        let authority_revision = self.authority_revision;
        let ledger_material = format!(
            "{}:{}:{}",
            instance.physical_identity_hex(),
            generation.raw(),
            issuance
        );
        let ledger_owner_id = frame_hash(
            "af-audit-runtime/store-ledger-owner/1-draft",
            ledger_material.as_bytes(),
        )
        .as_hex()
        .to_string();
        let token = StoreOwnershipToken {
            instance_identity_hex: instance.physical_identity_hex().to_string(),
            store_label: instance.logical_label().to_string(),
            generation,
            ledger_owner_id: ledger_owner_id.clone(),
            owner_fence,
            issuance,
            authority_revision,
            provenance: TEST_ONLY_STORE_AUTHORITY,
        };
        self.current_owner.insert(
            instance.physical_identity_hex().to_string(),
            CurrentOwnership {
                generation,
                ledger_owner_id,
                issuance,
                authority_revision,
            },
        );
        Ok(token)
    }

    /// Converts a current token into the sealed context required by the
    /// mandatory gate. A superseded token (handoff/re-issuance) is refused.
    ///
    /// # Errors
    /// AEV-004 for a superseded generation and AEV-005 for a superseded
    /// ledger owner.
    pub fn admission_context(
        &self,
        token: &StoreOwnershipToken,
    ) -> Result<VerifiedStoreOwnershipContext, AuthorityEnforcementError> {
        let Some(current) = self.current_owner.get(&token.instance_identity_hex) else {
            return Err(AuthorityEnforcementError::StoreAuthorityNotEnforced {
                detail: "token instance has no current ownership binding (AEV-001)".to_string(),
            });
        };
        if current.generation != token.generation {
            return Err(AuthorityEnforcementError::StaleStoreGeneration {
                detail: format!(
                    "token generation {} superseded by {}",
                    token.generation.raw(),
                    current.generation.raw()
                ),
            });
        }
        if current.issuance != token.issuance || current.ledger_owner_id != token.ledger_owner_id {
            return Err(AuthorityEnforcementError::LedgerOwnerMismatch {
                detail: "token was superseded by a later ownership issuance".to_string(),
            });
        }
        Ok(VerifiedStoreOwnershipContext {
            instance_identity_hex: token.instance_identity_hex.clone(),
            store_label: token.store_label.clone(),
            generation: token.generation,
            ledger_owner_id: token.ledger_owner_id.clone(),
            owner_fence: token.owner_fence,
            issuance: token.issuance,
            authority_revision: token.authority_revision,
            provenance: token.provenance,
        })
    }

    /// Gate-time verification: the sealed context must still be current and
    /// must match the concrete transition store and the run-owner fence.
    ///
    /// # Errors
    /// AEV-001/002/004/005/006 with stable codes for every fail-closed path.
    pub fn verify_admission(
        &self,
        context: &VerifiedStoreOwnershipContext,
        store: &ActionTransitionStore,
        expected_fence: u64,
    ) -> Result<(), AuthorityEnforcementError> {
        if context.provenance() != TEST_ONLY_STORE_AUTHORITY {
            return Err(AuthorityEnforcementError::TestOnlyAuthorityOverreach {
                detail: "only TEST_ONLY store authority exists; production is blocked (AEV-007)"
                    .to_string(),
            });
        }
        let Some(current) = self.current_owner.get(context.instance_identity_hex()) else {
            return Err(AuthorityEnforcementError::StoreAuthorityNotEnforced {
                detail: "no current registry ownership for the presented context (AEV-001)"
                    .to_string(),
            });
        };
        if current.generation != context.generation() {
            return Err(AuthorityEnforcementError::StaleStoreGeneration {
                detail: format!(
                    "registry generation {} differs from context {}",
                    current.generation.raw(),
                    context.generation().raw()
                ),
            });
        }
        if current.issuance != context.issuance()
            || current.ledger_owner_id != context.ledger_owner_id()
        {
            return Err(AuthorityEnforcementError::LedgerOwnerMismatch {
                detail: "context ledger owner is no longer the current registry owner".to_string(),
            });
        }
        if current.authority_revision != context.authority_revision() {
            return Err(AuthorityEnforcementError::StaleStoreGeneration {
                detail: format!(
                    "authority revision moved: context {} vs current {}",
                    context.authority_revision(),
                    current.authority_revision
                ),
            });
        }
        if store.identity().label != context.store_label() {
            return Err(AuthorityEnforcementError::SharedIdentityWithoutOwnership {
                detail: format!(
                    "transition store label {} does not match the verified context {}",
                    store.identity().label,
                    context.store_label()
                ),
            });
        }
        let Some(view) = store.ownership_view() else {
            return Err(AuthorityEnforcementError::StoreAuthorityNotEnforced {
                detail: "transition store was never bound to a registry ownership token (AEV-001)"
                    .to_string(),
            });
        };
        if view.instance_identity_hex() != context.instance_identity_hex()
            || view.ledger_owner_id() != context.ledger_owner_id()
            || view.generation() != context.generation()
        {
            return Err(AuthorityEnforcementError::LedgerOwnerMismatch {
                detail: "transition store ownership does not match the verified context"
                    .to_string(),
            });
        }
        if context.owner_fence() != expected_fence {
            return Err(AuthorityEnforcementError::StaleOwnerFence {
                detail: format!(
                    "owner fence {} does not match the current fence {expected_fence}",
                    context.owner_fence()
                ),
            });
        }
        Ok(())
    }

    /// The current ledger owner registered for an instance, if any.
    #[must_use]
    pub fn current_ledger_owner(&self, instance_identity_hex: &str) -> Option<&str> {
        self.current_owner
            .get(instance_identity_hex)
            .map(|owner| owner.ledger_owner_id.as_str())
    }
}

/// Binds a transition store to a sealed token. This is the single
/// construction path for a store ownership view.
pub fn bind_store_ownership(
    store: &mut ActionTransitionStore,
    token: &StoreOwnershipToken,
) -> StoreOwnershipBindingView {
    let view = StoreOwnershipBindingView {
        instance_identity_hex: token.instance_identity_hex().to_string(),
        ledger_owner_id: token.ledger_owner_id().to_string(),
        generation: token.generation(),
    };
    store.bind_ownership(view.clone());
    view
}

/// Maps an enforcement failure onto the mandatory-gate vocabulary while
/// preserving the stable AEV code in the diagnostic detail.
#[must_use]
pub fn map_enforcement_error(error: &AuthorityEnforcementError) -> MandatoryGateError {
    MandatoryGateError::UnauthorizedAdmission {
        detail: format!("{}: {error}", error.code()),
    }
}

/// Guard: test-only store authority can never be presented as production.
///
/// # Errors
/// AEV-007 on the overstated claim.
pub fn reject_production_store_authority(
    production_claim: bool,
) -> Result<(), AuthorityEnforcementError> {
    if production_claim {
        Err(AuthorityEnforcementError::TestOnlyAuthorityOverreach {
            detail: "no cross-process trust root exists; production store authority is blocked"
                .to_string(),
        })
    } else {
        Ok(())
    }
}
