//! Runtime Incident six-plane classification (P18 task §13, checklist F).

use af_audit_runtime::incident::{
    IncidentDisposition, IncidentEvidence, IncidentProjection, IncidentRecord,
    OperationalConditionKind, ResultPlane, RuntimeIncidentKind, reject_reducer_input_claim,
    reject_workflow_failure_synthesis,
};
use af_audit_runtime::integrity::frame_hash;

fn evidence(sufficient: bool) -> IncidentEvidence {
    IncidentEvidence {
        source: "journal-mismatch-check".to_string(),
        evidence_digest: frame_hash("incident", b"e-1"),
        sufficient,
    }
}

#[test]
fn six_planes_are_distinct_and_incidents_avoid_semantic_failure() {
    let planes = [
        ResultPlane::SemanticFailure,
        ResultPlane::ControlTermination,
        ResultPlane::RecoveryState,
        ResultPlane::OperationalCondition,
        ResultPlane::RuntimeProtocolIncident,
        ResultPlane::PlatformDegradation,
    ];
    let tokens: Vec<&str> = planes.iter().map(|plane| plane.as_str()).collect();
    let unique: std::collections::BTreeSet<&str> = tokens.iter().copied().collect();
    assert_eq!(unique.len(), 6);

    for kind in [
        RuntimeIncidentKind::RuntimeInvariantViolation,
        RuntimeIncidentKind::JournalSemanticMismatch,
        RuntimeIncidentKind::ProtocolConflict,
        RuntimeIncidentKind::CommandConflict,
        RuntimeIncidentKind::ArtifactIntegrityViolation,
        RuntimeIncidentKind::DurabilityInvariantViolation,
        RuntimeIncidentKind::SecurityGateFailure,
        RuntimeIncidentKind::CompatibilityIncident,
        RuntimeIncidentKind::AuditIntegrityIncident,
    ] {
        let record = IncidentRecord::detect(kind, evidence(true)).unwrap();
        assert_ne!(record.plane, ResultPlane::SemanticFailure);
        assert_ne!(record.plane, ResultPlane::ControlTermination);
        assert_eq!(
            record.disposition,
            IncidentDisposition::OperationalGateHalted
        );
    }
    // Storage incidents are platform degradation, still not workflow failure.
    let storage =
        IncidentRecord::detect(RuntimeIncidentKind::StorageIncident, evidence(true)).unwrap();
    assert_eq!(storage.plane, ResultPlane::PlatformDegradation);
}

#[test]
fn operational_conditions_are_not_incidents_or_failures() {
    assert_eq!(
        OperationalConditionKind::RecoveryBlocked.plane(),
        ResultPlane::RecoveryState
    );
    assert_eq!(
        OperationalConditionKind::WaitingQuota.plane(),
        ResultPlane::OperationalCondition
    );
    assert_eq!(
        OperationalConditionKind::RecorderUnavailable.plane(),
        ResultPlane::OperationalCondition
    );
    assert_eq!(
        OperationalConditionKind::WorkerLost.plane(),
        ResultPlane::OperationalCondition
    );
}

#[test]
fn insufficient_evidence_is_recorded_as_uncertainty() {
    let record =
        IncidentRecord::detect(RuntimeIncidentKind::ProtocolConflict, evidence(false)).unwrap();
    assert!(!record.evidence.sufficient);
    // The disposition still halts progression pending investigation.
    assert_eq!(
        record
            .transition(IncidentDisposition::UnderInvestigation)
            .disposition,
        IncidentDisposition::UnderInvestigation
    );
}

#[test]
fn incidents_cannot_become_workflow_failures_or_reducer_inputs() {
    assert_eq!(
        reject_workflow_failure_synthesis(true).unwrap_err().code(),
        "AUV-016"
    );
    assert_eq!(
        reject_reducer_input_claim(true).unwrap_err().code(),
        "AUV-017"
    );
    reject_workflow_failure_synthesis(false).unwrap();
    reject_reducer_input_claim(false).unwrap();
}

#[test]
fn projection_keeps_outcome_conditions_incidents_recovery_separate() {
    let records = vec![
        IncidentRecord::detect(RuntimeIncidentKind::JournalSemanticMismatch, evidence(true))
            .unwrap(),
        IncidentRecord::detect(RuntimeIncidentKind::AuditIntegrityIncident, evidence(true))
            .unwrap(),
    ];
    let conditions = vec![
        OperationalConditionKind::WaitingQuota,
        OperationalConditionKind::RecorderUnavailable,
    ];
    let projection = IncidentProjection::from_records(&records, &conditions);
    assert!(projection.outcomes.is_empty());
    assert_eq!(projection.conditions.len(), 2);
    assert_eq!(projection.incidents.len(), 2);
    assert_eq!(projection.recovery_status.len(), 2);
    // No generic merged error list: the four views stay disjoint.
    assert_ne!(projection.conditions, projection.incidents);
}

#[test]
fn incident_taxonomy_tokens_match_v6_names() {
    assert_eq!(
        RuntimeIncidentKind::JournalSemanticMismatch.as_str(),
        "JournalSemanticMismatch"
    );
    assert_eq!(
        RuntimeIncidentKind::ProtocolConflict.as_str(),
        "ProtocolConflict"
    );
    assert_eq!(
        RuntimeIncidentKind::CommandConflict.as_str(),
        "CommandConflict"
    );
    assert_eq!(
        RuntimeIncidentKind::ArtifactIntegrityViolation.as_str(),
        "ArtifactIntegrityViolation"
    );
    assert_eq!(
        RuntimeIncidentKind::DurabilityInvariantViolation.as_str(),
        "DurabilityInvariantViolation"
    );
    assert_eq!(
        RuntimeIncidentKind::RuntimeInvariantViolation.as_str(),
        "RuntimeInvariantViolation"
    );
}

#[test]
fn incident_cause_starts_unverified_and_needs_resolved_authority() {
    use af_audit_runtime::hardening::{EvidenceResolutionLevel, IncidentCauseLevel};
    use af_audit_runtime::resolver::EvidenceAuthorityVerdict;

    let sufficient = IncidentEvidence {
        source: "probe".to_string(),
        evidence_digest: af_audit_runtime::integrity::frame_hash("i", b"e2"),
        sufficient: true,
    };
    let mut record = IncidentRecord::detect(
        RuntimeIncidentKind::AuditIntegrityIncident,
        sufficient.clone(),
    )
    .unwrap();
    // A well-formed digest never auto-verifies the cause.
    assert_eq!(
        record.cause_level,
        IncidentCauseLevel::IncidentCauseUnverified
    );

    let unresolved = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::DigestSelfConsistent,
        error_code: Some("AHV-003"),
        reason: "no object".to_string(),
        resolved_identity: None,
    };
    // P21: the generic verdict path is closed (MGV-016); identity-bound
    // verification goes through bind_incident_cause + verify_cause_bound.
    let error = record.clone().verify_cause(&unresolved).unwrap_err();
    assert_eq!(error.code(), "MGV-016");

    let resolved = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::AuthorityAndContextVerified,
        error_code: None,
        reason: "resolved".to_string(),
        resolved_identity: Some("g1".to_string()),
    };
    let binding = af_audit_runtime::incident::bind_incident_cause(
        "incident-1",
        &sufficient,
        "pdp",
        "run-h",
        1,
        &resolved,
    )
    .unwrap();
    record = record.verify_cause_bound(&binding).unwrap();
    assert_eq!(
        record.cause_level,
        IncidentCauseLevel::IncidentCauseVerified
    );
}
