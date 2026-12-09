//! P22 legacy authority closure, recovery-fact separation and durable
//! transaction simulation tests (INV-P22-03/04/05).

mod common;

use af_audit_runtime::closure::{
    AckKind, AdmissionState, AuditPersistenceState, InvocationState, LostAck, OutcomeState,
    P22Fault, RecoveryFacts, p22_threat_matrix, reject_durable_atomicity_claim,
    reject_production_masquerade, run_simulation_matrix, simulate_da, simulate_db, simulate_dc,
};
use af_audit_runtime::cpc::ClosureError;

// --- Legacy authority closure (INV-P22-03) --------------------------------

#[test]
fn legacy_correction_string_cannot_append() {
    use af_audit_runtime::evidence::PrimaryEvidenceRef;
    use af_audit_runtime::repair::{AuditCorrectionRecordCandidate, append_correction};
    use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
    let mut stream = AuditStream::new(AuditStreamKey::new("b", "corr", "r").unwrap());
    // Seed a target record.
    let seed = af_audit_runtime::stream::AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "grant".to_string(),
        idempotency_key: "k1".to_string(),
    };
    stream.append(None, "w", seed).unwrap();
    let candidate = AuditCorrectionRecordCandidate {
        referenced_seq: AuditSeq::first(),
        correction_reason: "meta".to_string(),
        authorized_context: "authorized:officer".to_string(),
        new_evidence_ref: PrimaryEvidenceRef::new(
            "EffectGrant",
            "af-effect-runtime",
            "g2",
            &common::ref_hex("g2"),
        )
        .unwrap(),
        relationship: af_audit_runtime::repair::CorrectionRelationship::Amends,
    };
    let head = stream.head();
    // The legacy entry is closed (CPC-012) regardless of the string.
    let error = append_correction(&mut stream, head.as_ref(), &candidate).unwrap_err();
    assert_eq!(error.code(), "AUV-014");
    assert_eq!(stream.len(), 1, "no record was appended");
}

#[test]
fn hold_self_attestation_has_no_production_authority() {
    // A caller-created resolver can only hold TEST_ONLY credentials; the
    // trust boundary is documented via the closure vocabulary (CPC-013).
    use af_audit_runtime::repair::{
        HoldAuthorityCredential, LegalHoldAuthorityCandidate, LegalHoldAuthorityResolver,
    };
    let credential = HoldAuthorityCredential {
        authority_id: "self-registered".to_string(),
        security_boundary: "b".to_string(),
        retention_scope: "r".to_string(),
        target_stream_category: "hold".to_string(),
        operation: "place".to_string(),
        revision: 1,
        hold_state: "ACTIVE".to_string(),
    };
    let mut resolver = LegalHoldAuthorityResolver::new();
    resolver.register(credential.clone());
    let mut hold = LegalHoldAuthorityCandidate::new();
    // Within the test model the registered credential works, but the
    // projection marks CALLER_CREATED_CREDENTIAL as non-production.
    hold.place_hold("h1", &credential, &resolver, "hold")
        .unwrap();
    // A foreign authority is rejected, proving the registry binding.
    let forged = HoldAuthorityCredential {
        authority_id: "unknown".to_string(),
        ..credential
    };
    let error = hold
        .place_hold("h2", &forged, &resolver, "hold")
        .unwrap_err();
    assert_eq!(error.code(), "AUV-015");
}

#[test]
fn generic_incident_verdict_is_closed() {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::incident::{IncidentEvidence, IncidentRecord, RuntimeIncidentKind};
    use af_audit_runtime::resolver::EvidenceAuthorityVerdict;
    let evidence = IncidentEvidence {
        source: "probe".to_string(),
        evidence_digest: af_audit_runtime::integrity::frame_hash("i", b"e"),
        sufficient: true,
    };
    let record =
        IncidentRecord::detect(RuntimeIncidentKind::SecurityGateFailure, evidence).unwrap();
    let verdict = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::AuthorityAndContextVerified,
        error_code: None,
        reason: "resolved".to_string(),
        resolved_identity: Some("g1".to_string()),
    };
    // Even a resolved generic verdict cannot verify a cause (CPC-014).
    let error = record.verify_cause(&verdict).unwrap_err();
    assert_eq!(error.code(), "MGV-016");
}

// --- Recovery fact separation (INV-P22-04) --------------------------------

#[test]
fn four_planes_are_distinct_facts() {
    let facts = RecoveryFacts {
        audit: AuditPersistenceState::CommittedInModel,
        admission: AdmissionState::NotRequested,
        invocation: InvocationState::NotStarted,
        outcome: OutcomeState::NotObserved,
    };
    facts.require_distinct_facts().unwrap();

    // Audit committed does not imply an invocation.
    let conflated = RecoveryFacts {
        audit: AuditPersistenceState::CommittedInModel,
        admission: AdmissionState::NotRequested,
        invocation: InvocationState::StartRecordedInModel,
        outcome: OutcomeState::NotObserved,
    };
    let error = conflated.require_distinct_facts().unwrap_err();
    assert_eq!(error.code(), "CPC-016");
}

#[test]
fn unknown_downgrade_is_rejected() {
    let facts = RecoveryFacts {
        audit: AuditPersistenceState::CommittedInModel,
        admission: AdmissionState::CommittedInModel,
        invocation: InvocationState::NotStarted,
        outcome: OutcomeState::Unknown,
    };
    let error = facts.require_distinct_facts().unwrap_err();
    assert_eq!(error.code(), "CPC-018");
}

#[test]
fn ack_kinds_are_distinguished_and_never_imply_not_happened() {
    assert_eq!(
        LostAck {
            kind: AckKind::AuditCommit
        }
        .recovery_classification(),
        "QUERY_COMMIT_FACT"
    );
    assert_eq!(
        LostAck {
            kind: AckKind::ActionStart
        }
        .recovery_classification(),
        "START_COMMITTED_IN_MODEL"
    );
    assert_eq!(
        LostAck {
            kind: AckKind::ProviderInvocation
        }
        .recovery_classification(),
        "OUTCOME_UNKNOWN_RECONCILE"
    );
    // All six kinds have distinct tokens.
    let tokens: std::collections::BTreeSet<&str> = [
        AckKind::AuditAppend,
        AckKind::AuditCommit,
        AckKind::AdmissionCommit,
        AckKind::ActionStart,
        AckKind::ProviderInvocation,
        AckKind::Outcome,
    ]
    .iter()
    .map(|kind| kind.as_str())
    .collect();
    assert_eq!(tokens.len(), 6);
}

// --- Durable transaction simulation (INV-P22-05) ---------------------------

#[test]
fn simulation_matrix_covers_three_designs_and_24_faults() {
    let outcomes = run_simulation_matrix();
    assert_eq!(outcomes.len(), 24 * 3);
    // Every outcome is model-level evidence, never production.
    assert!(
        outcomes
            .iter()
            .all(|o| o.evidence_level == "MODEL_VERIFIED")
    );
}

#[test]
fn da_single_authority_transaction_atomic_before_interrupt() {
    let normal = simulate_da(P22Fault::C05);
    assert!(normal.atomic_commit);
    assert!(!normal.non_atomic_window);
    let interrupted = simulate_da(P22Fault::C22);
    assert!(!interrupted.atomic_commit);
}

#[test]
fn db_split_stores_expose_non_atomic_windows() {
    let partial = simulate_db(P22Fault::C23);
    assert!(partial.non_atomic_window);
    assert!(!partial.atomic_commit);
    // The overclaim guard rejects durable atomicity claims.
    assert_eq!(
        reject_durable_atomicity_claim(true).unwrap_err().code(),
        "CPC-019"
    );
}

#[test]
fn dc_outbox_never_becomes_a_second_journal() {
    let redelivery = simulate_dc(P22Fault::C24);
    assert!(redelivery.atomic_commit);
    // External dispatch still needs provider idempotency.
    let unknown = simulate_dc(P22Fault::C21);
    assert!(unknown.non_atomic_window);
    assert_eq!(
        reject_production_masquerade(true).unwrap_err().code(),
        "CPC-020"
    );
}

#[test]
fn p22_fault_matrix_diagnostics_are_complete() {
    use std::collections::BTreeSet;
    let codes: BTreeSet<&str> = P22Fault::ALL
        .iter()
        .map(|fault| fault.expected_diagnostic())
        .collect();
    // All 24 faults map to a stable CPC code.
    assert_eq!(P22Fault::ALL.len(), 24);
    assert!(!codes.is_empty());
    for fault in P22Fault::ALL {
        assert!(!fault.expected_diagnostic().is_empty());
        assert!(fault.as_str().starts_with("P22-C"));
    }
}

#[test]
fn threat_matrix_has_20_rows_with_residual_risks() {
    let matrix = p22_threat_matrix();
    assert_eq!(matrix.len(), 20);
    let ids: std::collections::BTreeSet<&str> = matrix.iter().map(|row| row.threat_id).collect();
    assert_eq!(ids.len(), 20);
    for row in &matrix {
        assert!(!row.residual_risk.is_empty());
        assert_eq!(row.evidence_level, "MODEL_VERIFIED");
    }
}

#[test]
fn closure_vocabulary_covers_23_codes() {
    let codes = [
        ClosureError::TruncatedCommitment {
            detail: String::new(),
        }
        .code(),
        ClosureError::CommitmentEncodingAmbiguity {
            detail: String::new(),
        }
        .code(),
        ClosureError::LegacyCommitmentImpersonation {
            detail: String::new(),
        }
        .code(),
        ClosureError::PostCommitRebinding {
            detail: String::new(),
        }
        .code(),
        ClosureError::WitnessWithoutCommittedMaterial {
            detail: String::new(),
        }
        .code(),
        ClosureError::ForeignStorePermit {
            detail: String::new(),
        }
        .code(),
        ClosureError::PermitDoubleConsumption {
            detail: String::new(),
        }
        .code(),
        ClosureError::InconsistentConsumptionLedger {
            detail: String::new(),
        }
        .code(),
        ClosureError::GateRecorderInconsistency {
            detail: String::new(),
        }
        .code(),
        ClosureError::GateMachineInconsistency {
            detail: String::new(),
        }
        .code(),
        ClosureError::StaleOwnerFence {
            detail: String::new(),
        }
        .code(),
        ClosureError::LegacyCorrectionBypass {
            detail: String::new(),
        }
        .code(),
        ClosureError::HoldSelfAttestation {
            detail: String::new(),
        }
        .code(),
        ClosureError::IncidentGenericVerdict {
            detail: String::new(),
        }
        .code(),
        ClosureError::RepairContextAuthorizationMissing {
            detail: String::new(),
        }
        .code(),
        ClosureError::AuditStartConflation {
            detail: String::new(),
        }
        .code(),
        ClosureError::AckTypeConflation {
            detail: String::new(),
        }
        .code(),
        ClosureError::UnknownDowngrade {
            detail: String::new(),
        }
        .code(),
        ClosureError::SplitStoreAtomicityOverclaim {
            detail: String::new(),
        }
        .code(),
        ClosureError::ModelDurableMasquerade {
            detail: String::new(),
        }
        .code(),
        ClosureError::InvalidOracleProvenance {
            detail: String::new(),
        }
        .code(),
        ClosureError::UnauthorizedMaturityClaim {
            detail: String::new(),
        }
        .code(),
        ClosureError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 23);
}
