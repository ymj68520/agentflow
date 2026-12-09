//! P29 matrix structural tests (INV-P29-01..06): 28 faults with 17
//! attributes, 20 threats, stable PCV diagnostics and full MODEL_VERIFIED
//! evidence.

mod common;

use af_audit_runtime::p29_matrix::{p29_fault_matrix, p29_threat_matrix};
use af_audit_runtime::pcv::PermitConsumptionError;

#[test]
fn fault_matrix_has_28_rows_with_17_attributes_and_pcv_codes() {
    let faults = p29_fault_matrix();
    assert_eq!(faults.len(), 28);
    let mut seen = std::collections::BTreeSet::new();
    for (index, row) in faults.iter().enumerate() {
        assert_eq!(row.fault_id, format!("P29-F{:02}", index + 1));
        assert!(row.expected_diagnostic.starts_with("PCV-"));
        assert_eq!(row.evidence_level, "MODEL_VERIFIED");
        assert!(!row.test_reference.is_empty());
        assert!(!row.oracle_reference.is_empty());
        assert!(!row.committed_facts.is_empty());
        assert!(!row.recovery_requirement.is_empty());
        assert!(seen.insert(row.fault_id));
    }
}

#[test]
fn threat_matrix_has_20_rows_and_keeps_t20_in_scope_honesty() {
    let threats = p29_threat_matrix();
    assert_eq!(threats.len(), 20);
    let mut seen = std::collections::BTreeSet::new();
    for (index, row) in threats.iter().enumerate() {
        assert_eq!(row.threat_id, format!("P29-T{:02}", index + 1));
        assert_eq!(row.evidence_level, "MODEL_VERIFIED");
        assert!(!row.mitigation.is_empty());
        assert!(seen.insert(row.threat_id));
    }
    // T20 honestly states in-process code execution is outside the model.
    assert!(threats[19].residual_risk.contains("outside the model"));
}

#[test]
fn every_fault_diagnostic_is_a_real_pcv_variant() {
    let faults = p29_fault_matrix();
    let valid: std::collections::BTreeSet<&str> = [
        PermitConsumptionError::TestCapabilityElevation,
        PermitConsumptionError::TestPermitOutsideTestOwner,
        PermitConsumptionError::TestRegistryResolutionRequired,
        PermitConsumptionError::CapabilityDomainSelfDeclaration,
        PermitConsumptionError::TestFactMasqueradesAuthority,
        PermitConsumptionError::ProductionDomainUnreachable,
        PermitConsumptionError::ForeignRegistryHandle,
        PermitConsumptionError::StaleAuthorityHandle,
        PermitConsumptionError::PermitProvenanceUnknown,
        PermitConsumptionError::AuthorityReferenceMismatch,
        PermitConsumptionError::IssuerStateOwnerMismatch,
        PermitConsumptionError::HandleRegistryBindingMissing,
        PermitConsumptionError::OperationIdentityMismatch,
        PermitConsumptionError::OperationCategoryMismatch,
        PermitConsumptionError::ForeignProofIdentity,
        PermitConsumptionError::RecordMaterialMismatch,
        PermitConsumptionError::StaleAuthorityRevision,
        PermitConsumptionError::RunEpochMismatch,
        PermitConsumptionError::AppendIdentityMismatch,
        PermitConsumptionError::ForeignStreamOrHead,
        PermitConsumptionError::CommitTargetReusedAcrossTransaction,
        PermitConsumptionError::CommitTargetRevisionMoved,
        PermitConsumptionError::CommitTargetMaterialChanged,
        PermitConsumptionError::DuplicateCommitFactConflict,
        PermitConsumptionError::CommitTargetHeadAdvanced,
        PermitConsumptionError::PermitReplayWithoutLedger,
        PermitConsumptionError::UnknownRecoveryVerdictRequired,
        PermitConsumptionError::VolatileStateLost,
        PermitConsumptionError::AckLostQueryOnly,
        PermitConsumptionError::DurablePreflightNotAuthorization,
        PermitConsumptionError::FrozenGovernanceTamper,
        PermitConsumptionError::ReleaseGateIncorrectlyOpened,
    ]
    .iter()
    .map(af_audit_runtime::pcv::PermitConsumptionError::code)
    .collect();
    for row in &faults {
        assert!(valid.contains(row.expected_diagnostic), "{}", row.fault_id);
    }
}

#[test]
fn capability_and_recovery_helpers_remain_public_and_stable() {
    use af_audit_runtime::consumption::{PermitConsumptionLedger, PermitRecoveryVerdict};
    let ledger = PermitConsumptionLedger::new();
    assert!(ledger.is_empty());
    assert!(matches!(
        ledger.recovery_view("absent"),
        PermitRecoveryVerdict::OutcomeUnknown(_)
    ));
    assert!(matches!(
        ledger.ack_lost_view("absent"),
        PermitRecoveryVerdict::RecoveryRequired(_)
    ));
    assert!(matches!(
        PermitConsumptionLedger::volatile_state_lost("absent"),
        PermitRecoveryVerdict::VolatileStateLost(_)
    ));
    let _ = common::snapshot;
}
