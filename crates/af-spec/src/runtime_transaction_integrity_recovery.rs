//! P30 transaction integrity and recovery closure validator, oracle
//! runner and draft projections
//! (gate `transaction-integrity-recovery-closure`).

mod oracle;
mod projection;

pub use oracle::{TransactionIntegrityVerdict, run_transaction_integrity_oracle};
pub use projection::{
    approval_readiness_json, authority_revision_freshness_json, commit_fact_integrity_json,
    fault_injection_json, protected_append_atomicity_json, recovery_lineage_json,
    storage_contract_json, transaction_state_ownership_json,
};

use af_audit_runtime::protected_transaction::TransactionFaultStage;
use af_audit_runtime::storage_contract::{
    DurabilityClaim, InMemoryTransactionStateStore, StoreDurabilityClass, TransactionStateStore,
};
use af_audit_runtime::tiv::TransactionIntegrityError as TIV;

/// Structural validation of the P30 model, independent of the Python oracle.
#[must_use]
pub fn validate_transaction_integrity_recovery() -> Vec<TIV> {
    let mut errors = Vec::new();

    // Rule 1: TIV vocabulary and matrix dimensions.
    if TIV::ConsumptionWithoutAppend.code() != "TIV-001"
        || TIV::ReleaseReadinessIncorrectlyOpened.code() != "TIV-036"
    {
        errors.push(TIV::FrozenSurfaceModified);
    }
    let faults = af_audit_runtime::p30_matrix::p30_fault_matrix();
    let threats = af_audit_runtime::p30_matrix::p30_threat_matrix();
    if faults.len() != 32 || threats.len() != 20 {
        errors.push(TIV::FrozenSurfaceModified);
    }
    if faults
        .iter()
        .any(|row| row.evidence_level != "MODEL_VERIFIED")
    {
        errors.push(TIV::FrozenSurfaceModified);
    }

    // Rule 2: the deterministic fault pipeline has ten stages and only the
    // ACK stage may leave committed state behind.
    if TransactionFaultStage::ALL.len() != 10 {
        errors.push(TIV::CandidateValidationFailed);
    }
    if TransactionFaultStage::ALL[..9]
        .iter()
        .any(|stage| stage.fault_may_commit())
        || !TransactionFaultStage::ReturnAck.fault_may_commit()
    {
        errors.push(TIV::ModelStatePublicationRejected);
    }

    // Rule 3: storage capability matrix implements exactly two classes and
    // every production durability claim is rejected.
    let implemented = [
        StoreDurabilityClass::PureInMemory,
        StoreDurabilityClass::DeterministicSnapshotSimulation,
    ]
    .into_iter()
    .all(StoreDurabilityClass::is_implemented);
    let blocked = [
        StoreDurabilityClass::LocalFileDurableCandidate,
        StoreDurabilityClass::SqlTransactionCandidate,
        StoreDurabilityClass::MultiProcessAuthorityCandidate,
    ]
    .into_iter()
    .all(|class| !class.is_implemented());
    if !implemented || !blocked {
        errors.push(TIV::DurableCapabilityUnsupported);
    }
    let store = InMemoryTransactionStateStore::new_in_memory("gate-validation");
    for claim in [
        DurabilityClaim::FsyncSucceeded,
        DurabilityClaim::DurableCommitAck,
        DurabilityClaim::ProcessRestartRecovered,
        DurabilityClaim::ProductionLinearizationVerified,
    ] {
        if store.durability_claim(claim).is_ok() {
            errors.push(TIV::InMemoryCommitMasqueradesDurable);
        }
    }

    // Rule 4: the durable prototype review stays PARTIAL and the P30
    // environment candidate can never be reported as an approval.
    let review = af_audit_runtime::durable_prototype::local_durable_prototype_admission_review();
    if review.items.len() != 14 || review.machine_contract_approved {
        errors.push(TIV::DurableBackendApprovalOverclaim);
    }
    if review.verdict
        != af_audit_runtime::durable_prototype::PrototypeAdmissionVerdict::PrototypeContractPartial
    {
        errors.push(TIV::DurableBackendApprovalOverclaim);
    }
    if af_audit_runtime::durable_prototype::reject_environment_candidate_overclaim(true).is_ok() {
        errors.push(TIV::DurableBackendApprovalOverclaim);
    }

    // Rule 5: frozen P17/P29 surfaces remain intact.
    if crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::opcodes::RUNTIME_COMMANDS.len() != 11
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::opcodes::INTERNAL_DECISIONS.len() != 5
    {
        errors.push(TIV::FrozenSurfaceModified);
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(TIV::ReleaseReadinessIncorrectlyOpened);
    }

    // Rule 6: recovery lineage vocabulary completeness.
    if af_audit_runtime::recovery_lineage::LineageEvidenceLevel::ProcessLocalModel.as_str()
        != "PROCESS_LOCAL_MODEL"
        || af_audit_runtime::recovery_lineage::LineageEvidenceLevel::TestOnlySnapshot.as_str()
            != "TEST_ONLY_SNAPSHOT"
        || af_audit_runtime::recovery_lineage::LineageEvidenceLevel::VolatileStateLost.as_str()
            != "VOLATILE_STATE_LOST"
        || af_audit_runtime::recovery_lineage::LineageEvidenceLevel::ProductionDurableUnverified
            .as_str()
            != "PRODUCTION_DURABLE_UNVERIFIED"
    {
        errors.push(TIV::RecoveryEvidenceInsufficient);
    }

    errors
}
