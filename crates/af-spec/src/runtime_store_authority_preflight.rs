//! P23 store authority / durable decision validator, independent-oracle
//! runner and draft projections (task section 16).
//!
//! Enforces store-identity provenance, operation-scoped repair
//! authority, commitment canonicalization and the conditional (never
//! production) durable transaction decision.

use af_audit_runtime::commitment_canonical::classify_strict;
use af_audit_runtime::durable_decision::{
    DurableSelectionVerdict, conditional_decision, durable_decision_matrix,
    prototype_admission_contract, reject_durable_overclaim,
};
use af_audit_runtime::sav::StoreAuthorityError;

mod oracle;
mod projection;
pub use oracle::*;
pub use projection::*;

/// Structural validation of the P23 closure model.
#[must_use]
pub fn validate_store_authority_preflight() -> Vec<StoreAuthorityError> {
    let mut errors = Vec::new();

    // Rule 1: SAV vocabulary covers 24 stable codes.
    let probe = [
        StoreAuthorityError::LabelImpersonatesAuthority {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    if probe[0] != "SAV-001" || probe[1] != "SAV-024" {
        errors.push(StoreAuthorityError::UnauthorizedMaturityClaim {
            detail: "SAV vocabulary endpoints shifted".to_string(),
        });
    }

    // Rule 2: store identity label alone is not authority.
    let instance = af_audit_runtime::store_authority::StoreInstanceIdentity::new(
        "validation-label",
        "validation-discriminator",
    );
    if instance.physical_identity_hex().len() != 64 {
        errors.push(StoreAuthorityError::LabelImpersonatesAuthority {
            detail: "physical identity must be full-width 64 hex".to_string(),
        });
    }
    let registry = af_audit_runtime::store_authority::TestStoreAuthorityRegistry::new();
    let verdict = registry.resolve(
        &instance,
        af_audit_runtime::store_authority::StoreGeneration::initial(),
    );
    if verdict.level().is_ownership_verified() {
        errors.push(StoreAuthorityError::LabelImpersonatesAuthority {
            detail: "unregistered instance must not reach ownership verified".to_string(),
        });
    }

    // Rule 3: production store authority is structurally blocked.
    if af_audit_runtime::store_authority::TestStoreAuthorityRegistry::production_level()
        != af_audit_runtime::store_authority::StoreTrustLevel::ProductionBlocked
    {
        errors.push(StoreAuthorityError::DurableCandidateOverclaim {
            detail: "production store authority must be unreachable".to_string(),
        });
    }

    // Rule 4: repair legacy entry is closed; structured proof exists.
    // (Exercised directly in integration tests; here we only confirm the
    // error vocabulary for the closed generic-verdict path.)
    let repair_guard = af_audit_runtime::sav::StoreAuthorityError::RepairProofMissing {
        detail: String::new(),
    };
    if repair_guard.code() != "SAV-010" {
        errors.push(repair_guard);
    }

    // Rule 5: commitment canonicalization rejects legacy/unknown keys.
    let binding = crate::runtime_p21_support::binding_for("sav-check", "append-sav");
    match classify_strict(&binding.bound_idempotency_key()) {
        af_audit_runtime::commitment_canonical::CommitmentKeyClassification::CanonicalV2(_) => {}
        _ => errors.push(StoreAuthorityError::CommitmentNonCanonicalEncoding {
            detail: "V2 key must parse canonically".to_string(),
        }),
    }
    if !matches!(
        classify_strict(&binding.legacy_bound_idempotency_key()),
        af_audit_runtime::commitment_canonical::CommitmentKeyClassification::LegacyTruncated
    ) {
        errors.push(StoreAuthorityError::LegacyCommitmentAuthorization {
            detail: "legacy key classification regressed".to_string(),
        });
    }

    // Rule 6: durable decision is conditional, never a production approval.
    if durable_decision_matrix().len() != 3 {
        errors.push(StoreAuthorityError::ConditionalDecisionMissingEvidence {
            detail: "decision matrix must cover D-A/D-B/D-C".to_string(),
        });
    }
    if conditional_decision() != DurableSelectionVerdict::ConditionallyPreferredDA {
        errors.push(StoreAuthorityError::ConditionalDecisionMissingEvidence {
            detail: "conditional D-A preference regressed".to_string(),
        });
    }
    if reject_durable_overclaim(true, false).is_ok() {
        errors.push(StoreAuthorityError::DurableCandidateOverclaim {
            detail: "production overclaim must be rejected".to_string(),
        });
    }
    if prototype_admission_contract().is_empty() {
        errors.push(StoreAuthorityError::ConditionalDecisionMissingEvidence {
            detail: "prototype admission contract missing".to_string(),
        });
    }

    // Rule 7: frozen vocabulary and P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::FROZEN_OPCODES.len() != 13
    {
        errors.push(StoreAuthorityError::UnauthorizedMaturityClaim {
            detail: "frozen protocol vocabulary changed".to_string(),
        });
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(StoreAuthorityError::ReleaseGateOpened {
            detail: "P17 alignment patch must stay review-only".to_string(),
        });
    }
    errors
}
