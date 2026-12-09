//! P27 security fact separation tests (INV-P27-04): the seven fact
//! planes need independent evidence and cannot be inferred from each
//! other (TBV-024..026).

use af_audit_runtime::fact_separation::{
    SecurityFactPlane, SecurityFactTable, reject_audit_as_admission, reject_unknown_as_not_applied,
    require_recovery_evidence,
};

#[test]
fn seven_planes_are_distinct_and_complete() {
    assert_eq!(SecurityFactPlane::ALL.len(), 7);
    let tokens: std::collections::BTreeSet<&str> = SecurityFactPlane::ALL
        .iter()
        .map(|plane| plane.as_str())
        .collect();
    assert_eq!(tokens.len(), 7);
    assert!(tokens.contains("AUDIT_RECORD_COMMITTED"));
    assert!(tokens.contains("ADMISSION_COMMITTED"));
    assert!(tokens.contains("PROVIDER_INVOCATION"));
}

#[test]
fn facts_require_independent_evidence_references() {
    let mut table = SecurityFactTable::new();
    let error = table
        .record(SecurityFactPlane::AuditRecordCommitted, "", true)
        .unwrap_err();
    assert_eq!(error.code(), "TBV-026");
    table
        .record(SecurityFactPlane::AuditRecordCommitted, "audit-seq-1", true)
        .unwrap();
    assert!(table.has_observed(SecurityFactPlane::AuditRecordCommitted));
    assert!(!table.has_observed(SecurityFactPlane::AdmissionCommitted));
}

#[test]
fn audit_commit_does_not_become_admission() {
    // CB-06 / TBV-024.
    let mut table = SecurityFactTable::new();
    table
        .record(SecurityFactPlane::AuditRecordCommitted, "audit-seq-1", true)
        .unwrap();
    let error = reject_audit_as_admission(&table).unwrap_err();
    assert_eq!(error.code(), "TBV-024");
    table
        .record(SecurityFactPlane::AdmissionCommitted, "tx-1", true)
        .unwrap();
    reject_audit_as_admission(&table).unwrap();
}

#[test]
fn unknown_outcome_is_never_downgraded_to_not_applied() {
    // TBV-025.
    let error = reject_unknown_as_not_applied(true, true).unwrap_err();
    assert_eq!(error.code(), "TBV-025");
    reject_unknown_as_not_applied(true, false).unwrap();
    reject_unknown_as_not_applied(false, true).unwrap();
}

#[test]
fn missing_receipt_requires_recovery_evidence() {
    // TBV-026: UNKNOWN stays UNKNOWN, never NOT_APPLIED.
    let error = require_recovery_evidence(false, false).unwrap_err();
    assert_eq!(error.code(), "TBV-026");
    require_recovery_evidence(true, false).unwrap();
    require_recovery_evidence(false, true).unwrap();
}

#[test]
fn witness_and_provider_planes_are_independent() {
    // A witness proves a commit fact, not a provider invocation.
    let mut table = SecurityFactTable::new();
    table
        .record(SecurityFactPlane::CommitWitnessIssued, "witness-1", true)
        .unwrap();
    assert!(table.has_observed(SecurityFactPlane::CommitWitnessIssued));
    assert!(!table.has_observed(SecurityFactPlane::ProviderInvocation));
    assert!(!table.has_observed(SecurityFactPlane::OutcomeObservedOrUnknown));
}
