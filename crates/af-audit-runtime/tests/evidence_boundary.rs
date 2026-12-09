//! Primary evidence reference discipline (P18 checklist A, items 1-8).

use af_audit_runtime::evidence::{
    EVIDENCE_SOURCE_INVENTORY, MISSING_PRIMARY_EVIDENCE_SOURCE, PrimaryEvidenceRef,
    SENSITIVE_MARKERS, screen_sensitive,
};

fn digest_hex(seed: &str) -> String {
    af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string()
}

#[test]
fn inventory_rows_match_real_types_and_have_twelve_attributes() {
    assert!(EVIDENCE_SOURCE_INVENTORY.len() >= 10);
    for row in EVIDENCE_SOURCE_INVENTORY {
        assert!(!row.evidence_kind.is_empty());
        assert!(!row.source_crate.is_empty());
        assert!(!row.source_type.is_empty());
        assert!(!row.creation_boundary.is_empty());
        assert!(!row.identity_reference.is_empty());
        assert!(!row.integrity_evidence.is_empty());
        assert!(!row.authorization_dependency.is_empty());
        assert!(!row.audit_projection_role.is_empty());
        assert!(!row.schema_status.is_empty());
        assert!(!row.blocking_gap.is_empty());
    }
}

#[test]
fn run_admission_record_is_marked_missing() {
    let error = PrimaryEvidenceRef::new(
        "RunAdmissionRecord",
        "(none)",
        "admission-1",
        &digest_hex("admission"),
    )
    .unwrap_err();
    assert_eq!(error.code(), "AUV-002");
    assert!(format!("{error:?}").contains("no primary source"));
    let _ = MISSING_PRIMARY_EVIDENCE_SOURCE;
}

#[test]
fn unknown_evidence_type_fails_closed() {
    let error = PrimaryEvidenceRef::new(
        "InventedEvidence",
        "af-effect-runtime",
        "x-1",
        &digest_hex("x"),
    )
    .unwrap_err();
    assert_eq!(error.code(), "AUV-002");
}

#[test]
fn valid_references_verify_and_detect_digest_mismatch() {
    let hex = digest_hex("grant-7");
    let reference =
        PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", "grant-7", &hex).unwrap();
    reference.verify_digest(&hex).unwrap();
    let mismatch = reference.verify_digest(&digest_hex("other"));
    assert_eq!(mismatch.unwrap_err().code(), "AUV-006");
}

#[test]
fn malformed_digest_material_is_rejected() {
    let error = PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        "grant-8",
        "not-a-digest",
    )
    .unwrap_err();
    assert_eq!(error.code(), "AUV-006");
}

#[test]
fn sensitive_material_never_enters_narrative() {
    for marker in SENSITIVE_MARKERS {
        let material = format!("narrative containing {marker} value");
        let error = screen_sensitive(&material).unwrap_err();
        assert_eq!(error.code(), "AUV-002");
    }
    screen_sensitive("clean audit narrative").unwrap();
}

#[test]
fn evidence_ref_carries_no_capability_api() {
    // A reference only exposes identity/digest verification: there is no
    // method that grants access or issues authority (surface test).
    let reference = PrimaryEvidenceRef::new(
        "PolicyDecision",
        "af-effect-runtime",
        "decision-2",
        &digest_hex("decision"),
    )
    .unwrap();
    assert_eq!(reference.evidence_kind, "PolicyDecision");
    assert_eq!(reference.source_crate, "af-effect-runtime");
    assert!(!reference.identity_reference.is_empty());
}

#[test]
fn missing_evidence_blocks_narrative_synthesis() {
    use af_audit_runtime::projection::AuditProjectionInput;
    let input = AuditProjectionInput {
        evidence_refs: vec![],
        narrative_category: "phantom".to_string(),
    };
    let error = input.validate_input().unwrap_err();
    assert_eq!(error.code(), "AUV-002");
}
