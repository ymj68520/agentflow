//! P20 experiment A: action-bound authority proofs (checklist A, items 1-14).
//!
//! Covers issuance, the object-resolved vs action-authorized distinction,
//! every replay dimension (action/run/epoch/scope/intent/revision/fence),
//! revocation, single-use registry, lifecycle rules and the rule that a
//! proof never mints grant/delegation authority.

use af_audit_runtime::binding::{
    AuthorityProofContext, AuthorityProofIssuer, EVIDENCE_CONTEXT_MATRIX, GrantRevisionState,
    MODEL_REVISION_BINDING_VERIFIED, OperationAuthorizationLevel,
    PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED, ProofBindingError, ProofLifecycleCandidate,
    ProofUseRegistry, TEST_ONLY_PROOF_PROVENANCE, reject_proof_escalation_claim,
};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};

fn ref_hex(seed: &str) -> String {
    frame_hash("p20-ref", seed.as_bytes()).as_hex().to_string()
}

fn make_ref(seed: &str) -> PrimaryEvidenceRef {
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &ref_hex(seed)).unwrap()
}

fn intent(seed: &str) -> af_audit_runtime::integrity::DraftAuditDigest {
    frame_hash("p20-intent", seed.as_bytes())
}

fn object(identity: &str, state: AuthorityObjectState) -> AuthorityObject {
    AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: identity.to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: ref_hex(identity),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state,
    }
}

fn snapshot() -> AuthoritySnapshot {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(object("g1", AuthorityObjectState::Active));
    snapshot
}

fn context(action_id: &str) -> AuthorityProofContext {
    AuthorityProofContext::new(
        "EffectGrant",
        "g1",
        "g1",
        7,
        "run-h",
        1,
        "scope-1",
        action_id,
        intent(action_id),
        "EXECUTE",
        "resource-1",
        2,
        "policy/p1",
        1,
    )
}

#[test]
fn a01_valid_issuance_reaches_action_authorization() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    assert_eq!(
        proof.level(),
        OperationAuthorizationLevel::ActionAuthorizationVerified
    );
    assert_eq!(proof.action_id(), "action-1");
    assert_eq!(proof.provenance(), TEST_ONLY_PROOF_PROVENANCE);
    assert_eq!(proof.issuance_snapshot_revision(), 1);
    assert!(proof.proof_id().len() == 64);
}

#[test]
fn a02_well_formed_but_unknown_object_rejected() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let mut missing = context("action-1");
    missing.evidence_identity = "g9".to_string();
    missing.authority_object_identity = "g9".to_string();
    let error = issuer.issue(&make_ref("g9"), &missing).unwrap_err();
    assert_eq!(error.code(), "PBV-001");
}

#[test]
fn a03_proof_has_no_public_constructor() {
    // Compile-time enforcement lives in tools/release-probe (E0451) and the
    // crate compile_fail doctests. Here we assert the vocabulary boundary:
    // only the top operation level authorizes an action.
    assert!(OperationAuthorizationLevel::ActionAuthorizationVerified.action_authorized());
    assert!(!OperationAuthorizationLevel::AuthorityContextVerified.action_authorized());
    assert!(!OperationAuthorizationLevel::ObjectIntegrityVerified.action_authorized());
    assert!(!OperationAuthorizationLevel::ObjectExistenceVerified.action_authorized());
}

#[test]
fn a04_object_resolved_is_not_action_authorized() {
    // A context whose scope differs still resolves the object's existence
    // but cannot produce an action-bound proof.
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let mut wrong = context("action-1");
    wrong.required_scope = "scope-other".to_string();
    let error = issuer.issue(&make_ref("g1"), &wrong).unwrap_err();
    assert_eq!(error.code(), "PBV-005");
}

#[test]
fn a05_cross_action_replay_rejected() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    let mut other = context("action-2");
    other.exact_intent_digest = intent("action-1");
    let error = proof.check_replay(&other).unwrap_err();
    assert_eq!(error.code(), "PBV-003");
}

#[test]
fn a06_cross_run_rejected() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    let mut other = context("action-1");
    other.run_id = "run-other".to_string();
    let error = proof.check_replay(&other).unwrap_err();
    assert_eq!(error.code(), "PBV-004");
}

#[test]
fn a07_cross_epoch_rejected() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    let mut other = context("action-1");
    other.execution_epoch = 2;
    let error = proof.check_replay(&other).unwrap_err();
    assert_eq!(error.code(), "PBV-004");
}

#[test]
fn a08_cross_scope_rejected() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    let mut other = context("action-1");
    other.required_scope = "scope-write".to_string();
    let error = proof.check_replay(&other).unwrap_err();
    assert_eq!(error.code(), "PBV-005");
}

#[test]
fn a09_different_intent_digest_rejected() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    let mut other = context("action-1");
    other.exact_intent_digest = intent("different-parameters");
    let error = proof.check_replay(&other).unwrap_err();
    assert_eq!(error.code(), "PBV-005");
}

#[test]
fn a10_stale_revision_rejected_at_revalidation() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    let mut advanced = AuthoritySnapshot::new(2);
    advanced.register(object("g1", AuthorityObjectState::Active));
    let mut current = context("action-1");
    current.snapshot_revision = 2;
    let error = proof.revalidate(&current, &advanced).unwrap_err();
    assert_eq!(error.code(), "PBV-006");
}

#[test]
fn a11_revoked_authority_rejected() {
    let mut revoked_snapshot = AuthoritySnapshot::new(1);
    revoked_snapshot.register(object("g2", AuthorityObjectState::Revoked));
    let issuer = AuthorityProofIssuer::new(&revoked_snapshot);
    let mut context = context("action-1");
    context.evidence_identity = "g2".to_string();
    context.authority_object_identity = "g2".to_string();
    let error = issuer.issue(&make_ref("g2"), &context).unwrap_err();
    assert_eq!(error.code(), "PBV-006");
}

#[test]
fn a12_stale_fence_rejected() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    let mut current = context("action-1");
    current.owner_generation = 3;
    let error = proof.revalidate(&current, &snapshot).unwrap_err();
    assert_eq!(error.code(), "PBV-007");
}

#[test]
fn a13_proof_never_mints_grant_or_delegation() {
    let error = reject_proof_escalation_claim(true, false, false, false).unwrap_err();
    assert_eq!(error.code(), "PBV-002");
    let error = reject_proof_escalation_claim(false, true, false, false).unwrap_err();
    assert_eq!(error.code(), "PBV-002");
    let error = reject_proof_escalation_claim(false, false, true, false).unwrap_err();
    assert_eq!(error.code(), "PBV-002");
    let error = reject_proof_escalation_claim(false, false, false, true).unwrap_err();
    assert_eq!(error.code(), "PBV-002");
    reject_proof_escalation_claim(false, false, false, false).unwrap();
}

#[test]
fn a14_single_use_registry_and_lifecycle() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let proof = issuer.issue(&make_ref("g1"), &context("action-1")).unwrap();
    let mut registry = ProofUseRegistry::new();
    registry.record_use(&proof, "action-1").unwrap();
    // Redelivery of the same action may re-present the proof.
    registry.record_use(&proof, "action-1").unwrap();
    // A second action cannot consume it.
    let error = registry.record_use(&proof, "action-2").unwrap_err();
    assert_eq!(error.code(), "PBV-003");
    assert_eq!(registry.used_by(proof.proof_id()), Some("action-1"));

    // Lifecycle: valid at start when nothing moved.
    let valid = ProofLifecycleCandidate {
        proof_id: proof.proof_id().to_string(),
        issued_authority_revision: 7,
        current_authority_revision: 7,
        issued_owner_generation: 2,
        current_owner_generation: 2,
        grant_state: GrantRevisionState::Active,
        current_policy_revision: 3,
        issued_policy_revision: 3,
        safety_overlay_narrowed: false,
        consumed_elsewhere: false,
    };
    valid.evaluate().unwrap();
    let mut stale = valid.clone();
    stale.current_authority_revision = 8;
    assert_eq!(stale.evaluate().unwrap_err().code(), "PBV-006");
    let mut fenced = valid.clone();
    fenced.current_owner_generation = 3;
    assert_eq!(fenced.evaluate().unwrap_err().code(), "PBV-007");
    let mut consumed = valid.clone();
    consumed.consumed_elsewhere = true;
    assert_eq!(consumed.evaluate().unwrap_err().code(), "PBV-003");
    let mut narrowed = valid;
    narrowed.safety_overlay_narrowed = true;
    assert_eq!(narrowed.evaluate().unwrap_err().code(), "PBV-005");

    // TOCTOU claim boundary.
    assert_eq!(
        MODEL_REVISION_BINDING_VERIFIED,
        "MODEL_REVISION_BINDING_VERIFIED"
    );
    assert_eq!(
        PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED,
        "PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED"
    );
}

#[test]
fn a15_unsourced_context_fields_are_explicit_blockers() {
    let context = context("action-1");
    assert_eq!(
        context.unsourced_fields(),
        vec!["safety_overlay_reference", "baseline_reference"]
    );
}

#[test]
fn a16_evidence_context_matrix_is_complete_and_blocked_where_required() {
    assert_eq!(EVIDENCE_CONTEXT_MATRIX.len(), 11);
    for row in EVIDENCE_CONTEXT_MATRIX {
        for cell in [
            row.source_type,
            row.authority_plane,
            row.object_identity,
            row.run_binding,
            row.epoch_binding,
            row.scope_binding,
            row.intent_binding,
            row.revision_binding,
            row.fence_binding,
            row.commit_durability,
            row.required_for_action,
            row.proof_eligibility,
            row.unresolved_source,
        ] {
            assert!(
                !cell.is_empty(),
                "empty matrix cell for {}",
                row.evidence_kind
            );
        }
    }
    let admission = EVIDENCE_CONTEXT_MATRIX
        .iter()
        .find(|row| row.evidence_kind == "RunAdmissionRecord")
        .unwrap();
    assert_eq!(
        admission.unresolved_source,
        "MISSING_PRIMARY_EVIDENCE_SOURCE"
    );
    assert!(admission.proof_eligibility.contains("INELIGIBLE"));
}

#[test]
fn a17_evidence_identity_mismatch_cannot_issue() {
    let snapshot = snapshot();
    let issuer = AuthorityProofIssuer::new(&snapshot);
    let mut context = context("action-1");
    context.evidence_identity = "g-other".to_string();
    let error = issuer.issue(&make_ref("g1"), &context).unwrap_err();
    assert!(matches!(
        error,
        ProofBindingError::ProofConstructionUnrestricted { .. }
    ));
    assert_eq!(error.code(), "PBV-002");
}
