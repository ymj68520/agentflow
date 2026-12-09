//! P29 TEST_ONLY capability domain isolation tests (INV-P29-01).
//!
//! A TEST_ONLY handle/permit can run the deterministic model end to end, but
//! it can never acquire production authority: domains are derived by sealed
//! verification functions, foreign/stale handles fail at resolution, and the
//! production domain and elevation guards are structurally unreachable.

mod common;

use af_audit_runtime::authority_source::{TEST_ONLY_AUTHORITY_SOURCE, TestAuthoritySourceRegistry};
use af_audit_runtime::capability::{
    ProtectedCapabilityDomain, TestModelAuthorityBoundary, reject_test_capability_elevation,
    verify_test_permit_domain,
};
use af_audit_runtime::pcv::PermitConsumptionError;
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};

fn stream(label: &str) -> AuditStream {
    AuditStream::new(AuditStreamKey::new("boundary-p29d", label, "retain-standard").unwrap())
}

fn core(label: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "backfill".to_string(),
        idempotency_key: label.to_string(),
    }
}

fn permit(
    source: &TestAuthoritySourceRegistry,
    handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    stream: &AuditStream,
    material: &str,
) -> ProtectedAppendPermit {
    ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "op-domain",
        "test-only:domain",
        &stream.key().identity_material(),
        source.current_revision().raw(),
        material,
        handle,
    )
}

#[test]
fn test_domain_is_derived_not_self_declared() {
    let stream = stream("derived");
    let source = common::test_source("domain-derived");
    let handle = source.issue_handle(None).unwrap();
    let material = af_audit_runtime::consumption::record_material_fingerprint(&core("d1"));
    let permit = permit(&source, &handle, &stream, &material);
    let domain = verify_test_permit_domain(&permit, &source, &handle).unwrap();
    assert_eq!(domain.domain(), ProtectedCapabilityDomain::TestOnly);
    assert!(domain.domain().is_test_only());
    assert_eq!(domain.source_revision(), 1);
    assert_eq!(domain.registry_identity(), source.identity().as_str());
    // The sealed boundary token is present but unconstructable externally.
    let _: &TestModelAuthorityBoundary = domain.boundary();
    assert_eq!(
        domain.domain().as_str(),
        af_audit_runtime::capability::TEST_ONLY_CAPABILITY_DOMAIN
    );
}

#[test]
fn foreign_registry_handle_fails_closed() {
    let stream = stream("foreign");
    let source_a = common::test_source("domain-a");
    let source_b = common::test_source("domain-b");
    let handle_b = source_b.issue_handle(None).unwrap();
    let material = af_audit_runtime::consumption::record_material_fingerprint(&core("d2"));
    let permit = permit(&source_b, &handle_b, &stream, &material);
    let error = verify_test_permit_domain(&permit, &source_a, &handle_b).unwrap_err();
    assert_eq!(error.code(), "PCV-007");
}

#[test]
fn stale_handle_fails_after_republish() {
    let stream = stream("stale");
    let mut source = common::test_source("domain-stale");
    let stale_handle = source.issue_handle(None).unwrap();
    source.publish(common::snapshot());
    let material = af_audit_runtime::consumption::record_material_fingerprint(&core("d3"));
    let permit = permit(&source, &stale_handle, &stream, &material);
    let error = verify_test_permit_domain(&permit, &source, &stale_handle).unwrap_err();
    assert_eq!(error.code(), "PCV-008");
}

#[test]
fn authority_issued_permits_are_unreachable_to_external_crates() {
    // The three authority-issued constructors are pub(crate); an external
    // test crate can only ever hold TestOnlyHandle permits. The PCV-005
    // guard itself is covered by the capability module unit test.
    let stream = stream("authority");
    let source = common::test_source("domain-authority");
    let handle = source.issue_handle(None).unwrap();
    let material = af_audit_runtime::consumption::record_material_fingerprint(&core("da"));
    let test_permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "op",
        "test-only:da",
        &stream.key().identity_material(),
        1,
        &material,
        &handle,
    );
    assert!(test_permit.is_test_only());
    let _ = verify_test_permit_domain(&test_permit, &source, &handle).unwrap();
}

#[test]
fn production_elevation_is_always_rejected() {
    assert!(reject_test_capability_elevation(false).is_ok());
    let error = reject_test_capability_elevation(true).unwrap_err();
    assert_eq!(error.code(), "PCV-001");
    let unreachable = af_audit_runtime::capability::claim_production_domain().unwrap_err();
    assert_eq!(unreachable.code(), "PCV-006");
}

#[test]
fn handle_keeps_the_test_only_source_marker() {
    let source = common::test_source("domain-marker");
    let handle = source.issue_handle(None).unwrap();
    assert_eq!(handle.provenance(), TEST_ONLY_AUTHORITY_SOURCE);
}

#[test]
fn capability_fact_planes_require_independent_evidence() {
    use af_audit_runtime::capability::{CapabilityFactPlane, CapabilityFactTable};
    let mut table = CapabilityFactTable::new();
    let error = table
        .record(CapabilityFactPlane::PermitConsumptionFact, "", true)
        .unwrap_err();
    assert_eq!(error.code(), "PCV-027");
    table
        .record(CapabilityFactPlane::CapabilityProvenance, "domain-1", true)
        .unwrap();
    assert!(table.has_observed(CapabilityFactPlane::CapabilityProvenance));
    assert!(!table.has_observed(CapabilityFactPlane::OperationBindingVerdict));
    assert_eq!(CapabilityFactPlane::ALL.len(), 3);
}

#[test]
fn error_vocabulary_is_stable_and_displayable() {
    let error = PermitConsumptionError::TestCapabilityElevation;
    assert_eq!(error.code(), "PCV-001");
    assert_eq!(error.kind(), "test_capability_elevation");
    assert!(error.to_string().contains("PCV-001"));
    let last = PermitConsumptionError::ReleaseGateIncorrectlyOpened;
    assert_eq!(last.code(), "PCV-032");
}
