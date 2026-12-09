//! P21 mandatory security gate: unique admission boundary, sealed
//! permits and legacy-bypass closure (task §3/§4/§9, checklist A).

mod common;

use af_audit_runtime::admission::{MandatoryActionGate, MandatoryGateError, TransitionState};
use af_audit_runtime::recorder::{PolicyGateDecision, RecorderWritePath};
use common::AdmissionFixture;

#[test]
fn happy_path_admits_once_and_commits_the_transition() {
    let mut fixture = AdmissionFixture::new("action-happy");
    let permit = fixture.issue_permit();
    assert_eq!(fixture.gate.admitted_count(), 1);
    assert_eq!(fixture.gate.rejected_count(), 0);
    assert_eq!(
        permit.provenance(),
        af_audit_runtime::admission::TEST_ONLY_ADMISSION_PERMIT_PROVENANCE
    );
    let track = fixture.store.record("action-happy").unwrap();
    assert_eq!(track.state, TransitionState::StartAuthorized);
    assert_eq!(track.permit_id.as_deref(), Some(permit.permit_id()));
    assert_eq!(track.cas_version, 1);
}

#[test]
fn permit_cannot_serve_another_action() {
    let mut fixture = AdmissionFixture::new("action-a");
    let permit = fixture.issue_permit();
    let other = af_audit_runtime::action::ProtectedActionIdentity::new("action-b", "d1");
    let other_context = common::proof_context("action-b");
    let error = permit.require_binding(&other, &other_context).unwrap_err();
    assert_eq!(error.code(), "MGV-004");
}

#[test]
fn permit_double_consumption_is_rejected() {
    use af_audit_runtime::admission::consume_permit_for_start;
    let mut fixture = AdmissionFixture::new("action-consume");
    let (permit, context) = fixture.permit_and_context();
    let identity =
        af_audit_runtime::action::ProtectedActionIdentity::new("action-consume", "delivery-1");
    let first = consume_permit_for_start(&permit, &identity, &context, &mut fixture.store);
    assert_eq!(first.unwrap(), TransitionState::InvocationStarted);
    let second = consume_permit_for_start(&permit, &identity, &context, &mut fixture.store);
    assert_eq!(second.unwrap_err().code(), "MGV-005");
}

#[test]
fn policy_denial_keeps_admission_count_at_zero() {
    let mut fixture = AdmissionFixture::new("action-deny");
    let identity =
        af_audit_runtime::action::ProtectedActionIdentity::new("action-deny", "delivery-1");
    let context = common::proof_context("action-deny");
    let proof = af_audit_runtime::binding::AuthorityProofIssuer::new(&fixture.snapshot)
        .issue(&common::make_ref("g1"), &context)
        .unwrap();
    let fact = fixture.commit_authority.facts()[0].clone();
    let receipt = af_audit_runtime::witness::ModelCommitReceipt {
        stream: fact.stream,
        seq: fact.seq,
        record_digest: fact.record_digest,
        audit_append_identity: fact.audit_append_identity,
        commit_generation: fact.commit_generation,
    };
    let witness_binding = af_audit_runtime::witness::WitnessBindingRequest {
        action_id: "action-deny".to_string(),
        exact_intent_digest: common::intent("action-deny"),
        authority_proof_reference: proof.proof_id().to_string(),
        authority_revision: 7,
        run_id: "run-h".to_string(),
        execution_epoch: 1,
    };
    let record = fixture.stream.records()[0].clone();
    let witness = fixture
        .commit_authority
        .issue_bound_test_witness(&receipt, &witness_binding, &fixture.binding, &record)
        .unwrap();
    let mut registry = af_audit_runtime::binding::ProofUseRegistry::new();
    let (authority_registry, store_authority, mut store) =
        common::owned_store("mandatory-policy-deny");
    let mut gate = MandatoryActionGate::new();
    let mut request = af_audit_runtime::admission::MandatoryAdmissionRequest {
        identity: &identity,
        write_path: RecorderWritePath::PreActionDurable,
        policy: PolicyGateDecision::Deny,
        recorder_available: true,
        proof: &proof,
        witness: Some(&witness),
        proof_context: &context,
        snapshot: &fixture.snapshot,
        witness_context: &fixture.witness_context,
        commit_authority: &fixture.commit_authority,
        stream: &fixture.stream,
        binding: &fixture.binding,
        registry: &mut registry,
        store: &mut store,
        authority_registry: &authority_registry,
        store_authority: &store_authority,
    };
    let error = gate.admit(&mut request).unwrap_err();
    assert_eq!(error.code(), "MGV-002");
    assert_eq!(gate.admitted_count(), 0);
    assert!(store.record("action-deny").is_none());
}

#[test]
fn unknown_track_blocks_new_admission() {
    let mut fixture = AdmissionFixture::new("action-unknown");
    // First admission commits the track.
    fixture.issue_permit();
    // Move the track to OUTCOME_UNKNOWN.
    let identity =
        af_audit_runtime::action::ProtectedActionIdentity::new("action-unknown", "delivery-1");
    af_audit_runtime::admission::record_outcome(&identity, true, &mut fixture.store).unwrap();
    // A second admission must fail with MGV-012.
    let context = common::proof_context("action-unknown");
    let proof = af_audit_runtime::binding::AuthorityProofIssuer::new(&fixture.snapshot)
        .issue(&common::make_ref("g1"), &context)
        .unwrap();
    let mut registry = af_audit_runtime::binding::ProofUseRegistry::new();
    let fact = fixture.commit_authority.facts()[0].clone();
    let receipt = af_audit_runtime::witness::ModelCommitReceipt {
        stream: fact.stream,
        seq: fact.seq,
        record_digest: fact.record_digest,
        audit_append_identity: fact.audit_append_identity,
        commit_generation: fact.commit_generation,
    };
    let witness_binding = af_audit_runtime::witness::WitnessBindingRequest {
        action_id: "action-unknown".to_string(),
        exact_intent_digest: common::intent("action-unknown"),
        authority_proof_reference: proof.proof_id().to_string(),
        authority_revision: 7,
        run_id: "run-h".to_string(),
        execution_epoch: 1,
    };
    let record = fixture.stream.records()[0].clone();
    let witness = fixture
        .commit_authority
        .issue_bound_test_witness(&receipt, &witness_binding, &fixture.binding, &record)
        .unwrap();
    let mut gate = MandatoryActionGate::new();
    let mut request = af_audit_runtime::admission::MandatoryAdmissionRequest {
        identity: &identity,
        write_path: RecorderWritePath::PreActionDurable,
        policy: PolicyGateDecision::Permit,
        recorder_available: true,
        proof: &proof,
        witness: Some(&witness),
        proof_context: &context,
        snapshot: &fixture.snapshot,
        witness_context: &fixture.witness_context,
        commit_authority: &fixture.commit_authority,
        stream: &fixture.stream,
        binding: &fixture.binding,
        registry: &mut registry,
        store: &mut fixture.store,
        authority_registry: &fixture.authority_registry,
        store_authority: &fixture.store_authority,
    };
    let error = gate.admit(&mut request).unwrap_err();
    assert_eq!(error.code(), "MGV-012");
    assert_eq!(gate.admitted_count(), 0);
}

#[test]
fn primary_evidence_path_needs_no_witness() {
    let fixture = AdmissionFixture::new("action-primary");
    let identity =
        af_audit_runtime::action::ProtectedActionIdentity::new("action-primary", "delivery-1");
    let context = common::proof_context("action-primary");
    let proof = af_audit_runtime::binding::AuthorityProofIssuer::new(&fixture.snapshot)
        .issue(&common::make_ref("g1"), &context)
        .unwrap();
    let mut registry = af_audit_runtime::binding::ProofUseRegistry::new();
    let (authority_registry, store_authority, mut store) = common::owned_store("mandatory-primary");
    let mut gate = MandatoryActionGate::new();
    let mut request = af_audit_runtime::admission::MandatoryAdmissionRequest {
        identity: &identity,
        write_path: RecorderWritePath::PrimaryEvidenceSufficient,
        policy: PolicyGateDecision::Permit,
        recorder_available: false,
        proof: &proof,
        witness: None,
        proof_context: &context,
        snapshot: &fixture.snapshot,
        witness_context: &fixture.witness_context,
        commit_authority: &fixture.commit_authority,
        stream: &fixture.stream,
        binding: &fixture.binding,
        registry: &mut registry,
        store: &mut store,
        authority_registry: &authority_registry,
        store_authority: &store_authority,
    };
    let permit = gate.admit(&mut request).unwrap();
    assert_eq!(permit.commit_generation(), None);
    assert_eq!(gate.admitted_count(), 1);
}

#[test]
fn mgv_vocabulary_covers_twenty_one_codes() {
    let codes = [
        MandatoryGateError::LegacyStartBypass {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::UnauthorizedAdmission {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::PermitForged {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::PermitCrossAction {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::PermitDoubleConsumption {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::IncompletePreCommitBinding {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::PostCommitRebinding {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::CommitWitnessBindingMismatch {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::ConsumptionAdmissionInconsistency {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::AdmissionMachineInconsistency {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::StaleOwnerFence {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::UnknownAutoRetried {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::CommitAckLossMisclassified {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::UntrustedRecoveryState {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::LegacyCorrectionBypass {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::LegacyIncidentBypass {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::LegacyHoldBypass {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::TestCommitMasqueradesDurable {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::ModelAtomicityMasqueradesDurable {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::UnauthorizedMaturityClaim {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 21);
}
