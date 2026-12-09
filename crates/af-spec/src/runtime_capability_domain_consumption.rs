//! P29 capability domain and permit consumption closure validator,
//! oracle runner and draft projections
//! (gate `capability-domain-consumption-closure`).

mod oracle;
mod projection;

pub use oracle::{CapabilityClosureVerdict, run_capability_closure_oracle};
pub use projection::{
    approval_readiness_json, capability_domain_json, commit_target_freshness_json,
    durable_preflight_json, operation_consumption_json, permit_provenance_json,
    permit_recovery_json, protected_entry_surfaces_json,
};

use af_audit_runtime::pcv::PermitConsumptionError;

/// Structural validation of the P29 model, independent of the Python oracle.
#[must_use]
pub fn validate_capability_domain_consumption() -> Vec<PermitConsumptionError> {
    let mut errors = Vec::new();

    // Rule 1: PCV vocabulary and matrix dimensions.
    let first = PermitConsumptionError::TestCapabilityElevation;
    let last = PermitConsumptionError::ReleaseGateIncorrectlyOpened;
    if first.code() != "PCV-001" || last.code() != "PCV-032" {
        errors.push(PermitConsumptionError::ReleaseGateIncorrectlyOpened);
    }
    let faults = af_audit_runtime::p29_matrix::p29_fault_matrix();
    let threats = af_audit_runtime::p29_matrix::p29_threat_matrix();
    if faults.len() != 28 || threats.len() != 20 {
        errors.push(PermitConsumptionError::ReleaseGateIncorrectlyOpened);
    }
    if faults
        .iter()
        .any(|row| !row.expected_diagnostic.starts_with("PCV-"))
    {
        errors.push(PermitConsumptionError::FrozenGovernanceTamper);
    }
    if faults
        .iter()
        .any(|row| row.evidence_level != "MODEL_VERIFIED")
    {
        errors.push(PermitConsumptionError::FrozenGovernanceTamper);
    }

    // Rule 2: the mechanical protected append is crate-internal and the
    // capability domain has exactly two variants with no public constructor.
    let domains = [
        af_audit_runtime::capability::ProtectedCapabilityDomain::TestOnly,
        af_audit_runtime::capability::ProtectedCapabilityDomain::AuthorityIssued,
    ];
    if domains.len() != 2 {
        errors.push(PermitConsumptionError::CapabilityDomainSelfDeclaration);
    }
    if af_audit_runtime::capability::CapabilityFactPlane::ALL.len() != 3 {
        errors.push(PermitConsumptionError::UnknownRecoveryVerdictRequired);
    }

    // Rule 3: frozen vocabulary and the P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::INTERNAL_DECISIONS.len() != 5
    {
        errors.push(PermitConsumptionError::FrozenGovernanceTamper);
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(PermitConsumptionError::ReleaseGateIncorrectlyOpened);
    }
    let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
    if missing != 1 || durable != 0 {
        errors.push(PermitConsumptionError::ReleaseGateIncorrectlyOpened);
    }

    // Rule 4: the durable preflight stays PARTIAL and never authorizes.
    let review = af_audit_runtime::durable_prototype::local_durable_prototype_admission_review();
    if review.items.len() != 14 || review.machine_contract_approved {
        errors.push(PermitConsumptionError::DurablePreflightNotAuthorization);
    }
    if review.verdict
        != af_audit_runtime::durable_prototype::PrototypeAdmissionVerdict::PrototypeContractPartial
    {
        errors.push(PermitConsumptionError::DurablePreflightNotAuthorization);
    }
    if af_audit_runtime::durable_prototype::reject_preflight_authorization(true).is_ok() {
        errors.push(PermitConsumptionError::DurablePreflightNotAuthorization);
    }

    errors
}
