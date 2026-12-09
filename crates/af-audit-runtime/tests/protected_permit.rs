//! P28/P29 protected permit provenance tests (INV-P28-01, INV-P29-01):
//! no string-only factory, every permit is operation/stream/material-bound,
//! TEST_ONLY permits cannot elevate to production authority and the
//! consumption ledger enforces the full binding at the append point.

mod common;

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::resolver::AuthoritySnapshot;
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};

fn stream(label: &str) -> AuditStream {
    AuditStream::new(AuditStreamKey::new("boundary-p29", label, "retain-standard").unwrap())
}

fn source() -> TestAuthoritySourceRegistry {
    let mut source = TestAuthoritySourceRegistry::new("p29-permit-source");
    source.publish(AuthoritySnapshot::new(1));
    source
}

fn backfill_core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn correction_core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_CORRECTION".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "correction:1:amends".to_string(),
        idempotency_key: key.to_string(),
    }
}

#[test]
fn test_permit_requires_a_registry_handle() {
    // PAV-001: the public string factory no longer exists; the only public
    // TEST_ONLY constructor needs a sealed registry handle and a material
    // binding (P29 PCV-016).
    let stream = stream("handle-required");
    let source = source();
    let handle = source.issue_handle(None).unwrap();
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "op-1",
        "test-only:op-1",
        &stream.key().identity_material(),
        1,
        "test-fixture-record-binding",
        &handle,
    );
    assert!(permit.is_test_only());
    assert_eq!(permit.operation(), ProtectedOperation::RepairBackfill);
    assert_eq!(
        permit.binding().stream_identity(),
        stream.key().identity_material()
    );
    assert_eq!(
        permit.binding().record_binding(),
        "test-fixture-record-binding"
    );
}

#[test]
fn authority_issued_permits_are_distinguished_from_test_only() {
    // PAV-002/006: provenance is observable and cannot be conflated.
    let stream = stream("provenance");
    let source = source();
    let handle = source.issue_handle(None).unwrap();
    let test_permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::PreActionDurable,
        "op-2",
        "test-only:op-2",
        &stream.key().identity_material(),
        1,
        "test-fixture-record-binding",
        &handle,
    );
    assert!(test_permit.is_test_only());
    assert_eq!(
        test_permit.provenance(),
        af_audit_runtime::stream::ProtectedPermitProvenance::TestOnlyHandle
    );
}

#[test]
fn permit_category_mismatch_is_rejected_at_consumption() {
    // PC-01 / PCV-013: a repair permit cannot drive a correction record;
    // the operation enum mismatch stops it before the mechanical append
    // (PCV-014 covers a caller-supplied operation/category disagreement).
    let mut stream = stream("category-mismatch");
    let source = source();
    let handle = source.issue_handle(None).unwrap();
    let core = correction_core("c1");
    let repair_permit = common::material_permit(
        &source,
        &handle,
        &stream,
        ProtectedOperation::RepairBackfill,
        "op-3",
        "test-only:op-3",
        1,
        &backfill_core("b-foreign"),
    );
    let error = common::consume_test(
        &mut stream,
        None,
        "writer",
        core,
        &repair_permit,
        &source,
        &handle,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PCV-013");
    assert_eq!(stream.len(), 0);
}

#[test]
fn foreign_stream_permit_is_rejected_at_consumption() {
    // PC-05 / PCV-020: a permit bound to stream A cannot append to stream B.
    let mut target = stream("target-stream");
    let foreign = stream("foreign-stream");
    let source = source();
    let handle = source.issue_handle(None).unwrap();
    let foreign_permit = common::material_permit(
        &source,
        &handle,
        &foreign,
        ProtectedOperation::RepairBackfill,
        "op-4",
        "test-only:op-4",
        1,
        &backfill_core("b1"),
    );
    let error = common::consume_test(
        &mut target,
        None,
        "writer",
        backfill_core("b1"),
        &foreign_permit,
        &source,
        &handle,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PCV-020");
    assert_eq!(target.len(), 0);
}

#[test]
fn general_append_still_rejects_protected_categories() {
    // INV-P28-04: the general entry never accepts protected records.
    let mut stream = stream("general-entry");
    let error = stream
        .append(None, "writer", backfill_core("b2"))
        .unwrap_err();
    assert_eq!(error.code(), "TBV-018");
}

#[test]
fn operation_binding_fields_are_sealed_and_readable() {
    // PAV-007/009: the permit carries the full operation binding including
    // the P29 record material binding.
    let stream = stream("binding-fields");
    let source = source();
    let handle = source.issue_handle(None).unwrap();
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::Correction,
        "correction-op-7",
        "test-only:correction-authority-7",
        &stream.key().identity_material(),
        7,
        "test-fixture-record-binding",
        &handle,
    );
    assert_eq!(permit.binding().operation_id(), "correction-op-7");
    assert_eq!(permit.binding().authority_revision(), 7);
    assert_eq!(permit.category(), "AUDIT_CORRECTION");
    assert_eq!(
        ProtectedOperation::from_category("AUDIT_CORRECTION"),
        Some(ProtectedOperation::Correction)
    );
    assert_eq!(ProtectedOperation::from_category("SEED"), None);
}

#[test]
fn matching_permit_consumes_and_idempotent_redelivery_works() {
    // Happy path through the consumption ledger plus idempotent redelivery:
    // the same material returns the same record without a second append.
    let mut stream = stream("happy-path");
    let source = source();
    let handle = source.issue_handle(None).unwrap();
    let core = backfill_core("b3");
    let permit = common::material_permit(
        &source,
        &handle,
        &stream,
        ProtectedOperation::RepairBackfill,
        "op-8",
        "test-only:op-8",
        1,
        &core,
    );
    let first = common::consume_test(
        &mut stream,
        None,
        "audit-repair",
        core.clone(),
        &permit,
        &source,
        &handle,
    )
    .unwrap();
    assert_eq!(
        first.domain(),
        af_audit_runtime::capability::ProtectedCapabilityDomain::TestOnly
    );
    let head = stream.head().unwrap();
    let again = common::consume_test(
        &mut stream,
        Some(&head),
        "audit-repair",
        core,
        &permit,
        &source,
        &handle,
    )
    .unwrap();
    assert_eq!(first.seq(), again.seq());
    assert_eq!(stream.len(), 1);
}
