//! P28/P29 protected commit identity matrix (INV-P28-03, INV-P29-02):
//! permits, records, commit facts and witnesses never rebind across
//! operations, categories, streams or transactions. P29 moves the negative
//! cases to the consumption ledger vocabulary (PCV-013/020/026).

mod common;

use af_audit_runtime::fact_separation::{
    SecurityFactPlane, SecurityFactTable, reject_audit_as_admission, reject_unknown_as_not_applied,
    require_recovery_evidence,
};
use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey, ProtectedOperation};

fn stream(label: &str) -> AuditStream {
    AuditStream::new(AuditStreamKey::new("boundary-p29m", label, "retain-standard").unwrap())
}

fn core(category: &str, key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: category.to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "protected:matrix".to_string(),
        idempotency_key: key.to_string(),
    }
}

#[test]
fn pc01_repair_permit_cannot_drive_correction() {
    let mut stream = stream("pc01");
    let source = common::test_source("pc01");
    let handle = source.issue_handle(None).unwrap();
    let permit = common::material_permit(
        &source,
        &handle,
        &stream,
        ProtectedOperation::RepairBackfill,
        "op-pc01",
        "test-only:pc01",
        1,
        &core("AUDIT_BACKFILL", "pc01-backfill"),
    );
    let error = common::consume_test(
        &mut stream,
        None,
        "writer",
        core("AUDIT_CORRECTION", "pc01"),
        &permit,
        &source,
        &handle,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PCV-013");
    assert_eq!(stream.len(), 0);
}

#[test]
fn pc02_correction_permit_cannot_drive_pre_action() {
    let mut stream = stream("pc02");
    let source = common::test_source("pc02");
    let handle = source.issue_handle(None).unwrap();
    let permit = common::material_permit(
        &source,
        &handle,
        &stream,
        ProtectedOperation::Correction,
        "op-pc02",
        "test-only:pc02",
        1,
        &core("AUDIT_CORRECTION", "pc02-corr"),
    );
    let error = common::consume_test(
        &mut stream,
        None,
        "writer",
        core("PRE_ACTION_DURABLE", "pc02"),
        &permit,
        &source,
        &handle,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PCV-013");
}

#[test]
fn pc03_pre_action_permit_cannot_drive_repair() {
    let mut stream = stream("pc03");
    let source = common::test_source("pc03");
    let handle = source.issue_handle(None).unwrap();
    let permit = common::material_permit(
        &source,
        &handle,
        &stream,
        ProtectedOperation::PreActionDurable,
        "op-pc03",
        "test-only:pc03",
        1,
        &core("PRE_ACTION_DURABLE", "pc03-pre"),
    );
    let error = common::consume_test(
        &mut stream,
        None,
        "writer",
        core("AUDIT_BACKFILL", "pc03"),
        &permit,
        &source,
        &handle,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PCV-013");
}

#[test]
fn pc05_permit_bound_to_one_stream_fails_on_another() {
    let mut target = stream("pc05-target");
    let foreign = stream("pc05-foreign");
    let source = common::test_source("pc05");
    let handle = source.issue_handle(None).unwrap();
    let permit = common::material_permit(
        &source,
        &handle,
        &foreign,
        ProtectedOperation::RepairBackfill,
        "op-pc05",
        "test-only:pc05",
        1,
        &core("AUDIT_BACKFILL", "pc05"),
    );
    let error = common::consume_test(
        &mut target,
        None,
        "writer",
        core("AUDIT_BACKFILL", "pc05"),
        &permit,
        &source,
        &handle,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PCV-020");
}

#[test]
fn pc10_ack_loss_requires_committed_identity_not_re_issue() {
    // PAV-025/PCV-029: replay consults committed facts; a fresh ledger with
    // the same idempotent material returns the same record, never a second
    // append, and the recovery view stays query-only.
    let mut stream = stream("pc10");
    let source = common::test_source("pc10");
    let handle = source.issue_handle(None).unwrap();
    let record_core = core("AUDIT_BACKFILL", "pc10");
    let permit = common::material_permit(
        &source,
        &handle,
        &stream,
        ProtectedOperation::RepairBackfill,
        "op-pc10",
        "test-only:pc10",
        1,
        &record_core,
    );
    let first = common::consume_test(
        &mut stream,
        None,
        "audit-repair",
        record_core.clone(),
        &permit,
        &source,
        &handle,
    )
    .unwrap();
    let head = stream.head().unwrap();
    let redelivered = common::consume_test(
        &mut stream,
        Some(&head),
        "audit-repair",
        record_core,
        &permit,
        &source,
        &handle,
    )
    .unwrap();
    assert_eq!(first.seq(), redelivered.seq());
    assert_eq!(stream.len(), 1);
}

#[test]
fn pc11_commit_fact_is_not_a_witness_and_pc12_witness_is_not_admission() {
    // PAV-021/022: the seven fact planes stay independently evidenced.
    let mut table = SecurityFactTable::new();
    table
        .record(SecurityFactPlane::AuditRecordCommitted, "audit-1", true)
        .unwrap();
    // Audit alone is never admission.
    assert_eq!(
        reject_audit_as_admission(&table).unwrap_err().code(),
        "TBV-024"
    );
    table
        .record(SecurityFactPlane::CommitWitnessIssued, "witness-1", true)
        .unwrap();
    // Witness alone is still not admission.
    assert!(table.has_observed(SecurityFactPlane::CommitWitnessIssued));
    assert!(!table.has_observed(SecurityFactPlane::AdmissionCommitted));
    table
        .record(SecurityFactPlane::AdmissionCommitted, "tx-1", true)
        .unwrap();
    reject_audit_as_admission(&table).unwrap();
}

#[test]
fn unknown_never_becomes_not_applied_and_recovery_needs_evidence() {
    // PAV-025/024 region: recovery discipline is unchanged.
    assert_eq!(
        reject_unknown_as_not_applied(true, true)
            .unwrap_err()
            .code(),
        "TBV-025"
    );
    assert_eq!(
        require_recovery_evidence(false, false).unwrap_err().code(),
        "TBV-026"
    );
}

#[test]
fn general_records_remain_unaffected_by_protected_closure() {
    // INV-P28-04: primary evidence projections keep the general entry.
    let mut stream = stream("general");
    let general = AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "projection".to_string(),
        idempotency_key: "general-1".to_string(),
    };
    stream.append(None, "writer", general).unwrap();
    assert_eq!(stream.len(), 1);
}
