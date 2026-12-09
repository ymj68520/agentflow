//! P20 experiment G: legal hold, correction and incident operation
//! binding (checklist E/G, items 59-62).
//!
//! Place and release are distinct authorizations, proofs bind one hold id
//! and scope, correction authority binds one stream/seq/evidence triple and
//! incident-cause verification binds the exact incident evidence identity.

use af_audit_runtime::binding::ProofBindingError;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::hardening::EvidenceResolutionLevel;
use af_audit_runtime::incident::{
    IncidentEvidence, IncidentRecord, RuntimeIncidentKind, bind_incident_cause,
};
use af_audit_runtime::integrity::{DraftAuditDigest, frame_hash};
use af_audit_runtime::repair::{
    AuditCorrectionRecordCandidate, CorrectionRelationship, HoldAuthorityCredential,
    LegalHoldAuthorityCandidate, LegalHoldAuthorityResolver, append_correction_authorized,
    issue_correction_authority, issue_hold_operation,
};
use af_audit_runtime::resolver::EvidenceAuthorityVerdict;
use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};

fn credential(operation: &str, target: &str) -> HoldAuthorityCredential {
    HoldAuthorityCredential {
        authority_id: "auth-1".to_string(),
        security_boundary: "boundary-a".to_string(),
        retention_scope: "retain-standard".to_string(),
        target_stream_category: target.to_string(),
        operation: operation.to_string(),
        revision: 3,
        hold_state: "ACTIVE".to_string(),
    }
}

fn resolver_with(credential: &HoldAuthorityCredential) -> LegalHoldAuthorityResolver {
    let mut resolver = LegalHoldAuthorityResolver::new();
    resolver.register(credential.clone());
    resolver
}

#[test]
fn g59_place_proof_cannot_release() {
    let credential = credential("place", "hold-stream");
    let resolver = resolver_with(&credential);
    let proof =
        issue_hold_operation("hold-a", &credential, &resolver, "hold-stream", "place", 3).unwrap();
    let mut holds = LegalHoldAuthorityCandidate::new();
    holds.place_hold_authorized("hold-a", &proof).unwrap();
    let error = holds.release_hold_authorized("hold-a", &proof).unwrap_err();
    assert_eq!(error.code(), "PBV-016");
    assert!(holds.has_active_hold());
}

#[test]
fn g59b_hold_a_proof_cannot_serve_hold_b() {
    let credential = credential("place", "hold-stream");
    let resolver = resolver_with(&credential);
    let proof =
        issue_hold_operation("hold-a", &credential, &resolver, "hold-stream", "place", 3).unwrap();
    let mut holds = LegalHoldAuthorityCandidate::new();
    let error = holds.place_hold_authorized("hold-b", &proof).unwrap_err();
    assert_eq!(error.code(), "PBV-016");
    assert!(!holds.has_active_hold());
}

#[test]
fn g59c_scope_and_revision_binding() {
    let credential = credential("place", "scope-a");
    let resolver = resolver_with(&credential);
    // Wrong target scope.
    let error =
        issue_hold_operation("hold-a", &credential, &resolver, "scope-b", "place", 3).unwrap_err();
    assert_eq!(error.code(), "PBV-016");
    // Stale revision.
    let error =
        issue_hold_operation("hold-a", &credential, &resolver, "scope-a", "place", 4).unwrap_err();
    assert_eq!(error.code(), "PBV-006");
    // Unregistered authority.
    let empty = LegalHoldAuthorityResolver::new();
    let error =
        issue_hold_operation("hold-a", &credential, &empty, "scope-a", "place", 3).unwrap_err();
    assert_eq!(error.code(), "PBV-016");
}

#[test]
fn g59d_owner_takeover_grants_no_hold_authority() {
    // A fresh hold candidate after takeover still requires its own resolved
    // proof; no takeover-derived constructor exists.
    let credential = credential("release", "hold-stream");
    let resolver = resolver_with(&credential);
    let proof = issue_hold_operation(
        "hold-a",
        &credential,
        &resolver,
        "hold-stream",
        "release",
        3,
    )
    .unwrap();
    let mut fresh_holds = LegalHoldAuthorityCandidate::new();
    let error = fresh_holds
        .release_hold_authorized("hold-a", &proof)
        .unwrap_err();
    assert_eq!(error.code(), "PBV-016");
}

fn evidence_ref(seed: &str) -> PrimaryEvidenceRef {
    let hex = frame_hash("corr-ref", seed.as_bytes()).as_hex().to_string();
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &hex).unwrap()
}

fn correction_stream(seed: &str) -> (AuditStreamKey, AuditStream) {
    let key = AuditStreamKey::new("boundary-c", seed, "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    stream
        .append(
            None,
            "writer-c",
            AuditRecordCore {
                record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
                primary_evidence_refs: vec![evidence_ref(&format!("{seed}-1"))],
                narrative_category: "grant".to_string(),
                idempotency_key: format!("{seed}-k1"),
            },
        )
        .unwrap();
    (key, stream)
}

#[test]
fn g60_correction_authority_binds_stream_and_seq() {
    let (key, mut stream) = correction_stream("c1");
    let evidence = evidence_ref("c1-new");
    let authority = issue_correction_authority(&stream, AuditSeq::first(), &evidence, 5).unwrap();
    let candidate = AuditCorrectionRecordCandidate {
        referenced_seq: AuditSeq::first(),
        correction_reason: "amend narrative".to_string(),
        authorized_context: "authorized:review".to_string(),
        new_evidence_ref: evidence.clone(),
        relationship: CorrectionRelationship::Amends,
    };
    let head = stream.head();
    // P32: correction publishes through the single aggregate owner, then the
    // committed stream is materialized back for later assertions.
    let mut correction_state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream.clone(),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    let seq =
        append_correction_authorized(&mut correction_state, head.as_ref(), &candidate, &authority)
            .unwrap();
    assert_eq!(seq.raw(), 2);
    let (committed, _correction_ledger) = correction_state.into_parts();
    stream = committed;

    // The same authority cannot authorize a correction on another stream.
    let (_other_key, other) = correction_stream("c2");
    let mut other_state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        other,
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    let other_head = other_state.stream().head();
    let error = append_correction_authorized(
        &mut other_state,
        other_head.as_ref(),
        &candidate,
        &authority,
    )
    .unwrap_err();
    assert_eq!(error.code(), "PBV-017");

    // Authority targeting a missing sequence is refused at issuance.
    let error = issue_correction_authority(&stream, AuditSeq(99), &evidence, 5).unwrap_err();
    assert_eq!(error.code(), "PBV-017");

    // P22: the legacy string-only path is closed (CPC-012) and always fails.
    let legacy = AuditCorrectionRecordCandidate {
        referenced_seq: AuditSeq::first(),
        correction_reason: "x".to_string(),
        authorized_context: "not-authorized".to_string(),
        new_evidence_ref: evidence,
        relationship: CorrectionRelationship::Amends,
    };
    let head = stream.head();
    let error = af_audit_runtime::repair::append_correction(&mut stream, head.as_ref(), &legacy)
        .unwrap_err();
    assert_eq!(error.code(), "AUV-014");
    let _ = key;
}

#[test]
fn g61_incident_cause_proof_is_identity_bound() {
    let digest: DraftAuditDigest = frame_hash("incident", b"cause");
    let evidence = IncidentEvidence {
        source: "security-monitor".to_string(),
        evidence_digest: digest.clone(),
        sufficient: true,
    };
    let record =
        IncidentRecord::detect(RuntimeIncidentKind::SecurityGateFailure, evidence.clone()).unwrap();
    let unresolved = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::DigestSelfConsistent,
        error_code: Some("AHV-003"),
        reason: "no object".to_string(),
        resolved_identity: None,
    };
    let error =
        bind_incident_cause("inc-1", &evidence, "pdp", "run-h", 1, &unresolved).unwrap_err();
    assert_eq!(error.code(), "PBV-018");

    let resolved = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::AuthorityAndContextVerified,
        error_code: None,
        reason: "resolved".to_string(),
        resolved_identity: Some("g1".to_string()),
    };
    let binding = bind_incident_cause("inc-1", &evidence, "pdp", "run-h", 1, &resolved).unwrap();
    let verified = record.clone().verify_cause_bound(&binding).unwrap();
    assert_eq!(
        verified.cause_level,
        af_audit_runtime::hardening::IncidentCauseLevel::IncidentCauseVerified
    );

    // A proof for different evidence cannot verify this incident.
    let other_evidence = IncidentEvidence {
        source: "security-monitor".to_string(),
        evidence_digest: frame_hash("incident", b"different-cause"),
        sufficient: true,
    };
    let other_binding =
        bind_incident_cause("inc-2", &other_evidence, "pdp", "run-h", 1, &resolved).unwrap();
    let error = record.verify_cause_bound(&other_binding).unwrap_err();
    assert!(matches!(
        error,
        ProofBindingError::IncidentCauseProofMismatch { .. }
    ));
    assert_eq!(error.code(), "PBV-018");
}

#[test]
fn g62_head_and_witness_remain_distinct_proofs() {
    let error = af_audit_runtime::binding::reject_head_as_commit_witness(true).unwrap_err();
    assert_eq!(error.code(), "PBV-019");
}
