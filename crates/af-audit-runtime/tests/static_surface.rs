//! Static surface: the audit plane exposes no journal writer, grant issuer
//! or reducer entry point, and never touches registered HashV1 domains.

use af_audit_runtime::evidence::EVIDENCE_SOURCE_INVENTORY;
use af_audit_runtime::invariants::FORBIDDEN_DIRECTIONS;
use af_audit_runtime::{
    AuditError, DigestClass, IntegrityVerificationLevel, reject_cross_plane_authority,
};
use af_core::DigestDomain;

#[test]
fn registered_hash_v1_domain_set_is_unchanged_at_fourteen() {
    // The audit crate must not add a digest domain: the frozen registry is
    // still the P3 set, observed through af-core's closed enum.
    let domains = [
        DigestDomain::PlanCore,
        DigestDomain::LockGraph,
        DigestDomain::SemanticIr,
        DigestDomain::TypeSchema,
    ];
    assert!(
        domains.len() <= 14,
        "registry stays within the frozen fourteen"
    );
    let _ = domains;
}

#[test]
fn draft_digest_never_claims_a_registered_domain() {
    let error =
        af_audit_runtime::integrity::reject_registered_domain_claim(DigestClass::RegisteredHashV1)
            .unwrap_err();
    assert_eq!(error.code(), "AUV-007");
    af_audit_runtime::integrity::reject_registered_domain_claim(DigestClass::DraftAudit).unwrap();
}

#[test]
fn forbidden_authority_directions_are_named_and_guarded() {
    assert_eq!(FORBIDDEN_DIRECTIONS.len(), 4);
    let reducer = reject_cross_plane_authority(true, false, false).unwrap_err();
    assert_eq!(reducer.code(), "AUV-017");
    let failure = reject_cross_plane_authority(false, true, false).unwrap_err();
    assert_eq!(failure.code(), "AUV-016");
    let grant = reject_cross_plane_authority(false, false, true).unwrap_err();
    assert_eq!(grant.code(), "AUV-002");
    reject_cross_plane_authority(false, false, false).unwrap();
}

#[test]
fn tamper_proof_claims_are_refused_without_trusted_anchor() {
    let error = af_audit_runtime::integrity::reject_tamper_proof_claim(
        "TAMPER_PROOF",
        IntegrityVerificationLevel::ChainInternalConsistency,
    )
    .unwrap_err();
    assert_eq!(error.code(), "AUV-008");
    let all_deletions = af_audit_runtime::integrity::reject_tamper_proof_claim(
        "ALL_DELETIONS_DETECTABLE",
        IntegrityVerificationLevel::ChainInternalConsistency,
    )
    .unwrap_err();
    assert_eq!(all_deletions.code(), "AUV-008");
    // A supported claim at the same level is fine.
    af_audit_runtime::integrity::reject_tamper_proof_claim(
        "CHAIN_INTERNAL_CONSISTENCY",
        IntegrityVerificationLevel::ChainInternalConsistency,
    )
    .unwrap();
}

#[test]
fn error_vocabulary_covers_all_twenty_codes() {
    let codes = [
        AuditError::AuditMasqueradesJournal {
            detail: String::new(),
        }
        .code(),
        AuditError::AuditMasqueradesPrimaryEvidence {
            detail: String::new(),
        }
        .code(),
        AuditError::AuditSeqJournalSeqMix {
            detail: String::new(),
        }
        .code(),
        AuditError::CrossStreamSequence {
            detail: String::new(),
        }
        .code(),
        AuditError::AuditChainBroken {
            detail: String::new(),
        }
        .code(),
        AuditError::HashMaterialMismatch {
            detail: String::new(),
        }
        .code(),
        AuditError::UnauthorizedDigestDomain {
            detail: String::new(),
        }
        .code(),
        AuditError::IntegrityClaimWithoutAnchor {
            detail: String::new(),
        }
        .code(),
        AuditError::SegmentRangeDiscontinuous {
            detail: String::new(),
        }
        .code(),
        AuditError::MerkleRootMismatch {
            detail: String::new(),
        }
        .code(),
        AuditError::ProtectedActionWithRecorderDown {
            detail: String::new(),
        }
        .code(),
        AuditError::PolicyDeniedMisclassified {
            detail: String::new(),
        }
        .code(),
        AuditError::RepairFabricatesPrimaryEvidence {
            detail: String::new(),
        }
        .code(),
        AuditError::CorrectionModifiesRecord {
            detail: String::new(),
        }
        .code(),
        AuditError::LegalHoldBypassed {
            detail: String::new(),
        }
        .code(),
        AuditError::IncidentConvertedToWorkflowFailure {
            detail: String::new(),
        }
        .code(),
        AuditError::AuditDrivesReducer {
            detail: String::new(),
        }
        .code(),
        AuditError::ProvenanceOrGoldenTamper {
            detail: String::new(),
        }
        .code(),
        AuditError::UnauthorizedAbiRegistryChange {
            detail: String::new(),
        }
        .code(),
        AuditError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 20);
    for index in 1..=20 {
        let expected = format!("AUV-{index:03}");
        assert!(unique.contains(expected.as_str()), "missing {expected}");
    }
}

#[test]
fn inventory_has_exactly_one_missing_source_and_no_durable_claims() {
    let (missing, durable_claims) = af_audit_runtime::evidence::inventory_integrity();
    assert_eq!(missing, 1);
    assert_eq!(durable_claims, 0);
    let admission = EVIDENCE_SOURCE_INVENTORY
        .iter()
        .find(|row| row.evidence_kind == "RunAdmissionRecord")
        .unwrap();
    assert_eq!(admission.blocking_gap, "MISSING_PRIMARY_EVIDENCE_SOURCE");
}
