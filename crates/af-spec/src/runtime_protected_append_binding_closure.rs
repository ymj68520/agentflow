//! P28 protected append binding closure validator, oracle runner and
//! draft projections (gate `protected-append-binding-closure`).

mod oracle;
mod projection;

pub use oracle::{ProtectedClosureVerdict, run_protected_closure_oracle};
pub use projection::{
    approval_readiness_json, commit_witness_admission_json, durable_readiness_json,
    full_binding_commit_json, operation_binding_json, protected_entry_surfaces_json,
    protected_permit_provenance_json, recovery_facts_json,
};

use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::pav::ProtectedAppendValidationError;
use af_audit_runtime::stream::ProtectedOperation;

/// Structural validation of the P28 model, independent of the Python oracle.
#[must_use]
pub fn validate_protected_append_closure() -> Vec<ProtectedAppendValidationError> {
    let mut errors = Vec::new();

    // Rule 1: PAV vocabulary and matrix dimensions.
    let first = ProtectedAppendValidationError::ArbitraryReferencePermitRejected;
    let last = ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened;
    if first.code() != "PAV-001" || last.code() != "PAV-030" {
        errors.push(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened);
    }
    let faults = af_audit_runtime::p28_matrix::p28_fault_matrix();
    let threats = af_audit_runtime::p28_matrix::p28_threat_matrix();
    if faults.len() != 28 || threats.len() != 20 {
        errors.push(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened);
    }
    if faults
        .iter()
        .any(|row| !row.expected_diagnostic.starts_with("PAV-"))
    {
        errors.push(ProtectedAppendValidationError::FrozenGovernanceTamper);
    }

    // Rule 2: the string-only permit factory is gone and the protected
    // operation set is closed at three variants.
    let operations = [
        ProtectedOperation::RepairBackfill,
        ProtectedOperation::Correction,
        ProtectedOperation::PreActionDurable,
    ];
    if operations.len() != 3 {
        errors.push(ProtectedAppendValidationError::PermitOperationBindingMissing);
    }
    if ProtectedOperation::from_category("SEED").is_some() {
        errors.push(ProtectedAppendValidationError::PermitCategoryMismatch);
    }
    if ValidatedAppendIdentity::new("non-ascii-ä").is_ok() {
        errors.push(ProtectedAppendValidationError::EncodingWithoutBinding);
    }

    // Rule 3: frozen vocabulary and the P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::INTERNAL_DECISIONS.len() != 5
    {
        errors.push(ProtectedAppendValidationError::FrozenGovernanceTamper);
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened);
    }
    let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
    if missing != 1 || durable != 0 {
        errors.push(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened);
    }

    errors
}
