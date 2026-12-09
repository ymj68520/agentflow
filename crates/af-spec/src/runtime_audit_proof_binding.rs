//! P20 Authority Proof Binding: read-only draft validator, projections
//! over the proof/witness/gate model and the independent-oracle runner.
//!
//! # Status: PROOF-BINDING DRAFT / NOT A WIRE SCHEMA / NOT PRODUCTION EVIDENCE
//!
//! The cross-contract checker (task §13) encodes twenty explicit rules:
//! authority proofs come only from the trusted issuer, every binding
//! dimension is checked, recorder availability is never a commit, test
//! witnesses never pass the production gate, and all P17/P18/P19 blockers
//! remain in force.

use af_audit_runtime::binding::{
    ActionBoundAuthorityProof, AuthorityProofContext, AuthorityProofIssuer,
    EVIDENCE_CONTEXT_MATRIX, EvidenceContextRow, OperationAuthorizationLevel, ProofBindingError,
    ProofUseRegistry, reject_head_as_commit_witness, reject_proof_escalation_claim,
};
use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::gate::{ActionStartGate, ActionStartRequest};
use af_audit_runtime::hardening::{EvidenceResolutionLevel, HeadAssuranceLevel};
use af_audit_runtime::integrity::{DraftAuditDigest, frame_hash};
use af_audit_runtime::recovery::{
    CrashFaultPoint, P20_FAULT_MATRIX, canonical_inputs, evaluate_recovery,
};
use af_audit_runtime::repair::{HoldAuthorityCredential, LegalHoldAuthorityResolver};
use af_audit_runtime::resolver::{
    AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceAuthorityVerdict,
};
use af_audit_runtime::witness::{
    AuditCommitWitness, CommitStatusLevel, ExecutionEnvironment, TestCommitAuthority,
    WitnessBindingRequest, WitnessVerificationContext, reject_model_commit_as_durable,
    require_committed_status,
};
use std::collections::BTreeSet;

/// Marker recording that production durable commit evidence does not exist.
pub const PRODUCTION_DURABLE_STILL_BLOCKED: &str = "PRODUCTION_DURABLE_COMMIT_BLOCKED";

const PROOF_ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-audit-proof-binding/audit-proof-binding-oracle.json";

// ---------------------------------------------------------------------------
// Cross-contract structural validator (task §13, twenty rules)
// ---------------------------------------------------------------------------

/// The release-reachable P20 API inventory. Forged-construction paths
/// (sealed struct literals, private support modules, production elevation)
/// are absent and separately pinned by the release compile-fail probe.
#[must_use]
pub fn release_proof_api_inventory() -> Vec<&'static str> {
    vec![
        "af_audit_runtime::binding::AuthorityProofContext::new",
        "af_audit_runtime::binding::AuthorityProofIssuer::new",
        "af_audit_runtime::binding::AuthorityProofIssuer::issue",
        "af_audit_runtime::binding::ActionBoundAuthorityProof::revalidate",
        "af_audit_runtime::binding::ProofUseRegistry::record_use",
        "af_audit_runtime::witness::TestCommitAuthority::commit_in_model",
        "af_audit_runtime::witness::TestCommitAuthority::issue_test_witness",
        "af_audit_runtime::witness::TestCommitAuthority::verify_witness",
        "af_audit_runtime::gate::ActionStartGate::admit",
        "af_audit_runtime::repair::issue_hold_operation",
        "af_audit_runtime::repair::issue_correction_authority",
        "af_audit_runtime::incident::bind_incident_cause",
    ]
}

/// Validates the structural invariants of the P20 proof-binding model.
#[must_use]
pub fn validate_audit_proof_binding() -> Vec<ProofBindingError> {
    let mut errors = Vec::new();

    // Rule 1-4: operation authorization levels (object resolved != action
    // authorized).
    let levels = [
        OperationAuthorizationLevel::ObjectExistenceVerified,
        OperationAuthorizationLevel::ObjectIntegrityVerified,
        OperationAuthorizationLevel::AuthorityContextVerified,
        OperationAuthorizationLevel::ActionAuthorizationVerified,
    ];
    if levels.windows(2).any(|pair| pair[0] >= pair[1]) {
        errors.push(ProofBindingError::ProofConstructionUnrestricted {
            detail: "operation authorization levels must be strictly ordered".to_string(),
        });
    }
    let authorized: Vec<_> = levels
        .iter()
        .filter(|level| level.action_authorized())
        .collect();
    if authorized.len() != 1
        || authorized[0] != &OperationAuthorizationLevel::ActionAuthorizationVerified
    {
        errors.push(ProofBindingError::ProofConstructionUnrestricted {
            detail: "only ACTION_AUTHORIZATION_VERIFIED may authorize an action".to_string(),
        });
    }

    // Rules 7-9: commit status separation.
    let commit_levels = [
        CommitStatusLevel::RecorderAvailable,
        CommitStatusLevel::AuditAppendAccepted,
        CommitStatusLevel::AuditCommittedInModel,
        CommitStatusLevel::TestCommitWitnessed,
        CommitStatusLevel::ProductionDurableCommitVerified,
    ];
    if commit_levels.windows(2).any(|pair| pair[0] >= pair[1]) {
        errors.push(ProofBindingError::RecorderAvailableMasqueradesCommit {
            detail: "commit status levels must be strictly ordered".to_string(),
        });
    }
    if require_committed_status(CommitStatusLevel::RecorderAvailable).is_ok()
        || require_committed_status(CommitStatusLevel::AuditAppendAccepted).is_ok()
    {
        errors.push(ProofBindingError::RecorderAvailableMasqueradesCommit {
            detail: "availability/append-accepted cannot be reported as commit".to_string(),
        });
    }
    if reject_model_commit_as_durable(true, CommitStatusLevel::TestCommitWitnessed).is_ok() {
        errors.push(ProofBindingError::ModelCommitMasqueradesDurable {
            detail: "test witness cannot be reported as production durability".to_string(),
        });
    }

    // Rules 12/19: head references cannot replace commit witnesses.
    if reject_head_as_commit_witness(true).is_ok() {
        errors.push(ProofBindingError::TrustedHeadMasqueradesCommit {
            detail: "trusted head must not be usable as a commit witness".to_string(),
        });
    }

    // Rules 13/14: UNKNOWN never auto-retries; ACK loss never implicitly
    // dispatches an action (pinned through the recovery model).
    for fault in CrashFaultPoint::ALL {
        let verdict = evaluate_recovery(fault, &canonical_inputs(fault));
        if matches!(
            fault,
            CrashFaultPoint::C5 | CrashFaultPoint::C6 | CrashFaultPoint::C10 | CrashFaultPoint::C16
        ) && verdict.error_code != Some("PBV-014")
        {
            errors.push(ProofBindingError::UnknownAutoRetried {
                detail: format!("{} must stay UNKNOWN-blocked", fault.as_str()),
            });
        }
    }

    // Rule 15: takeover never reuses old authority.
    let takeover = evaluate_recovery(CrashFaultPoint::C9, &canonical_inputs(CrashFaultPoint::C9));
    if takeover.error_code != Some("PBV-007") {
        errors.push(ProofBindingError::StaleFence {
            detail: "owner takeover must invalidate the old fence proof".to_string(),
        });
    }

    // Rule 19: P17/P18/P19 blocking preservation.
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(ProofBindingError::ReleaseGateOpened {
            detail: "P17 alignment patch must remain unapplied".to_string(),
        });
    }
    let (missing_sources, durable_claims) = af_audit_runtime::evidence::inventory_integrity();
    if missing_sources != 1 || durable_claims != 0 {
        errors.push(ProofBindingError::ReleaseGateOpened {
            detail: "evidence inventory integrity changed".to_string(),
        });
    }

    // Fault matrix: new P20 ids, contiguous, fully mapped.
    if P20_FAULT_MATRIX.len() != 16 {
        errors.push(ProofBindingError::ReleaseGateOpened {
            detail: "P20 fault matrix must contain 16 rows".to_string(),
        });
    }
    for (index, row) in P20_FAULT_MATRIX.iter().enumerate() {
        if row.fault_id != format!("P20-F{:02}", index + 1)
            || row.test_reference.is_empty()
            || row.oracle_reference.is_empty()
        {
            errors.push(ProofBindingError::ReleaseGateOpened {
                detail: format!("invalid P20 matrix row {}", row.fault_id),
            });
        }
    }

    // Evidence context matrix: explicit cells, no default pass.
    if EVIDENCE_CONTEXT_MATRIX.len() != 11 {
        errors.push(ProofBindingError::ProofWithoutSourceAuthority {
            detail: "evidence context matrix must cover 11 inventory kinds".to_string(),
        });
    }
    for row in EVIDENCE_CONTEXT_MATRIX {
        if row.unresolved_source.is_empty() {
            errors.push(ProofBindingError::ProofWithoutSourceAuthority {
                detail: format!("{} lacks an unresolved-source cell", row.evidence_kind),
            });
        }
    }

    // Vocabulary discipline inside af-spec.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::FROZEN_OPCODES.len() != 13
    {
        errors.push(ProofBindingError::ProvenanceOrGoldenMasquerade {
            detail: "frozen protocol vocabulary changed".to_string(),
        });
    }

    // Head assurance top levels stay unreachable: an unpinned authenticated
    // claim and the explicit constructors must both be refused.
    if af_audit_runtime::trust::evaluate_unpinned(HeadAssuranceLevel::AuthenticatedHeadVerified)
        .is_ok()
    {
        errors.push(ProofBindingError::TrustedHeadMasqueradesCommit {
            detail: "authenticated head level must stay unreachable".to_string(),
        });
    }
    let _ = EvidenceResolutionLevel::AuthorityAndContextVerified;
    errors
}

// ---------------------------------------------------------------------------
// Oracle runner
// ---------------------------------------------------------------------------

/// One executed proof-binding oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofOracleVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matched the independent expected.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
    /// Experiment label A-H.
    pub experiment: String,
}

fn ref_hex(seed: &str) -> String {
    frame_hash("p20-spec-ref", seed.as_bytes())
        .as_hex()
        .to_string()
}

fn make_ref(seed: &str) -> PrimaryEvidenceRef {
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &ref_hex(seed)).unwrap()
}

fn intent(seed: &str) -> DraftAuditDigest {
    frame_hash("p20-spec-intent", seed.as_bytes())
}

fn authority_object(identity: &str, state: AuthorityObjectState) -> AuthorityObject {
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
    snapshot.register(authority_object("g1", AuthorityObjectState::Active));
    snapshot
}

fn proof_context(action: &str) -> AuthorityProofContext {
    AuthorityProofContext::new(
        "EffectGrant",
        "g1",
        "g1",
        7,
        "run-h",
        1,
        "scope-1",
        action,
        intent(action),
        "EXECUTE",
        "resource-1",
        2,
        "policy/p1",
        1,
    )
}

fn issued_proof(snapshot: &AuthoritySnapshot, action: &str) -> ActionBoundAuthorityProof {
    AuthorityProofIssuer::new(snapshot)
        .issue(&make_ref("g1"), &proof_context(action))
        .expect("fixture proof issues")
}

fn run_authority_case(case: &serde_json::Value) -> ProofOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let snapshot = snapshot();
    let actual: Option<String> = match check.as_str() {
        "valid_issuance" => {
            let proof = issued_proof(&snapshot, "action-1");
            if proof.level() == OperationAuthorizationLevel::ActionAuthorizationVerified {
                None
            } else {
                Some("PBV-002".to_string())
            }
        }
        "unknown_object" => {
            let mut context = proof_context("action-1");
            context.evidence_identity = "g9".to_string();
            context.authority_object_identity = "g9".to_string();
            AuthorityProofIssuer::new(&snapshot)
                .issue(&make_ref("g9"), &context)
                .err()
                .map(|error| error.code().to_string())
        }
        "cross_action" => {
            let proof = issued_proof(&snapshot, "action-1");
            let mut other = proof_context("action-2");
            other.exact_intent_digest = intent("action-1");
            proof
                .check_replay(&other)
                .err()
                .map(|e| e.code().to_string())
        }
        "cross_run" => {
            let proof = issued_proof(&snapshot, "action-1");
            let mut other = proof_context("action-1");
            other.run_id = "run-other".to_string();
            proof
                .check_replay(&other)
                .err()
                .map(|e| e.code().to_string())
        }
        "cross_epoch" => {
            let proof = issued_proof(&snapshot, "action-1");
            let mut other = proof_context("action-1");
            other.execution_epoch = 2;
            proof
                .check_replay(&other)
                .err()
                .map(|e| e.code().to_string())
        }
        "cross_scope" => {
            let proof = issued_proof(&snapshot, "action-1");
            let mut other = proof_context("action-1");
            other.required_scope = "scope-write".to_string();
            proof
                .check_replay(&other)
                .err()
                .map(|e| e.code().to_string())
        }
        "different_intent" => {
            let proof = issued_proof(&snapshot, "action-1");
            let mut other = proof_context("action-1");
            other.exact_intent_digest = intent("other-params");
            proof
                .check_replay(&other)
                .err()
                .map(|e| e.code().to_string())
        }
        "stale_revision" => {
            let proof = issued_proof(&snapshot, "action-1");
            let mut advanced = AuthoritySnapshot::new(2);
            advanced.register(authority_object("g1", AuthorityObjectState::Active));
            let mut current = proof_context("action-1");
            current.snapshot_revision = 2;
            proof
                .revalidate(&current, &advanced)
                .err()
                .map(|e| e.code().to_string())
        }
        "stale_fence" => {
            let proof = issued_proof(&snapshot, "action-1");
            let mut current = proof_context("action-1");
            current.owner_generation = 3;
            proof
                .revalidate(&current, &snapshot)
                .err()
                .map(|e| e.code().to_string())
        }
        "revoked_authority" => {
            let mut revoked = AuthoritySnapshot::new(1);
            revoked.register(authority_object("g2", AuthorityObjectState::Revoked));
            let mut context = proof_context("action-1");
            context.evidence_identity = "g2".to_string();
            context.authority_object_identity = "g2".to_string();
            AuthorityProofIssuer::new(&revoked)
                .issue(&make_ref("g2"), &context)
                .err()
                .map(|error| error.code().to_string())
        }
        "proof_no_grant_minting" => reject_proof_escalation_claim(true, false, false, false)
            .err()
            .map(|e| e.code().to_string()),
        "single_use_registry" => {
            let proof = issued_proof(&snapshot, "action-1");
            let mut registry = ProofUseRegistry::new();
            registry.record_use(&proof, "action-1").unwrap();
            registry
                .record_use(&proof, "action-2")
                .err()
                .map(|e| e.code().to_string())
        }
        other => return unknown_case(&case_id, other, "A"),
    };
    verdict(case_id, &actual.unwrap_or_default(), &expected, "A")
}

fn stream_and_authority(
    seed: &str,
) -> (
    af_audit_runtime::stream::AuditStreamKey,
    af_audit_runtime::stream::AuditStream,
    TestCommitAuthority,
    String,
) {
    use af_audit_runtime::precommit::PreCommitActionBinding;
    use af_audit_runtime::precommit::bound_record_core;
    use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
    let key = AuditStreamKey::new("boundary-p", seed, "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let identity = format!("append-{seed}");
    // P27: protected records need a canonical key and a sealed append permit.
    let binding = PreCommitActionBinding::new(
        &format!("action-{seed}"),
        intent(seed),
        "run-h",
        1,
        "scope-1",
        "EXECUTE",
        "resource-1",
        "g1",
        7,
        "policy/p1",
        2,
        &identity,
    );
    let core = bound_record_core(
        &binding,
        "PRE_ACTION_DURABLE",
        "protected:proof",
        vec![make_ref(seed)],
    );
    let canonical_identity = core.idempotency_key.clone();
    crate::runtime_p21_support::protected_append_fixture(&mut stream, "writer-p", core);
    let mut authority = TestCommitAuthority::new();
    // P28: full-binding authorization commit (the general entry refuses
    // protected records with PAV-023).
    crate::runtime_p21_support::commit_protected_fixture(
        &mut authority,
        &stream,
        &binding,
        &identity,
        "protected:proof",
        vec![make_ref(seed)],
    );
    (key, stream, authority, canonical_identity)
}

fn witness_for(
    authority: &mut TestCommitAuthority,
    _stream: &af_audit_runtime::stream::AuditStream,
    _key: &af_audit_runtime::stream::AuditStreamKey,
    identity: &str,
    action: &str,
) -> AuditCommitWitness {
    // P28: the fact was created through the full-binding entry inside
    // stream_and_authority; reconstruct its receipt for witness issuance.
    let fact = authority
        .facts()
        .iter()
        .find(|fact| fact.audit_append_identity == identity)
        .expect("committed fact exists");
    let receipt = af_audit_runtime::witness::ModelCommitReceipt {
        stream: fact.stream.clone(),
        seq: fact.seq,
        record_digest: fact.record_digest.clone(),
        audit_append_identity: fact.audit_append_identity.clone(),
        commit_generation: fact.commit_generation,
    };
    authority
        .issue_test_witness(
            &receipt,
            &WitnessBindingRequest {
                action_id: action.to_string(),
                exact_intent_digest: intent(action),
                authority_proof_reference: "proof-1".to_string(),
                authority_revision: 7,
                run_id: "run-h".to_string(),
                execution_epoch: 1,
            },
        )
        .unwrap()
}

fn witness_context(action: &str, environment: ExecutionEnvironment) -> WitnessVerificationContext {
    WitnessVerificationContext {
        action_id: action.to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        exact_intent_digest: intent(action),
        expected_authority_revision: 7,
        environment,
    }
}

fn run_witness_case(case: &serde_json::Value) -> ProofOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: Option<String> = match check.as_str() {
        "available_not_commit" => require_committed_status(CommitStatusLevel::RecorderAvailable)
            .err()
            .map(|e| e.code().to_string()),
        "staged_not_committed" => {
            let mut authority = TestCommitAuthority::new();
            authority.accept_append("staged-only");
            if authority.is_staged_only("staged-only") {
                Some("PBV-011".to_string())
            } else {
                None
            }
        }
        "model_not_durable" => {
            reject_model_commit_as_durable(true, CommitStatusLevel::AuditCommittedInModel)
                .err()
                .map(|e| e.code().to_string())
        }
        "production_constructor_blocked" => {
            let (key, stream, authority, identity) = stream_and_authority("w4");
            // P28: the fact already exists through the full-binding entry.
            let fact = authority
                .facts()
                .iter()
                .find(|fact| fact.audit_append_identity == identity)
                .expect("committed fact exists");
            let receipt = af_audit_runtime::witness::ModelCommitReceipt {
                stream: fact.stream.clone(),
                seq: fact.seq,
                record_digest: fact.record_digest.clone(),
                audit_append_identity: fact.audit_append_identity.clone(),
                commit_generation: fact.commit_generation,
            };
            let _ = (&key, &stream);
            authority
                .production_durable_witness(&receipt)
                .err()
                .map(|e| e.code().to_string())
        }
        "happy_witness" => {
            let (key, stream, mut authority, identity) = stream_and_authority("w5");
            let witness = witness_for(&mut authority, &stream, &key, &identity, "action-1");
            authority
                .verify_witness(
                    &witness,
                    &stream,
                    &witness_context("action-1", ExecutionEnvironment::Test),
                )
                .err()
                .map(|e| e.code().to_string())
        }
        "wrong_stream" => {
            let (key, stream, mut authority, identity) = stream_and_authority("w6");
            let witness = witness_for(&mut authority, &stream, &key, &identity, "action-1");
            let (_foreign_key, foreign, _auth, _id) = stream_and_authority("w6b");
            authority
                .verify_witness(
                    &witness,
                    &foreign,
                    &witness_context("action-1", ExecutionEnvironment::Test),
                )
                .err()
                .map(|e| e.code().to_string())
        }
        "unknown_generation" => {
            let (key, stream, mut authority, identity) = stream_and_authority("w7");
            let witness = witness_for(&mut authority, &stream, &key, &identity, "action-1");
            let independent = TestCommitAuthority::new();
            independent
                .verify_witness(
                    &witness,
                    &stream,
                    &witness_context("action-1", ExecutionEnvironment::Test),
                )
                .err()
                .map(|e| e.code().to_string())
        }
        "production_gate" => {
            let (key, stream, mut authority, identity) = stream_and_authority("w8");
            let witness = witness_for(&mut authority, &stream, &key, &identity, "action-1");
            authority
                .verify_witness(
                    &witness,
                    &stream,
                    &witness_context("action-1", ExecutionEnvironment::Production),
                )
                .err()
                .map(|e| e.code().to_string())
        }
        "wrong_action" => {
            let (key, stream, mut authority, identity) = stream_and_authority("w9");
            let witness = witness_for(&mut authority, &stream, &key, &identity, "action-1");
            authority
                .verify_witness(
                    &witness,
                    &stream,
                    &witness_context("action-2", ExecutionEnvironment::Test),
                )
                .err()
                .map(|e| e.code().to_string())
        }
        "wrong_revision" => {
            let (key, stream, mut authority, identity) = stream_and_authority("w10");
            let witness = witness_for(&mut authority, &stream, &key, &identity, "action-1");
            let mut context = witness_context("action-1", ExecutionEnvironment::Test);
            context.expected_authority_revision = 8;
            authority
                .verify_witness(&witness, &stream, &context)
                .err()
                .map(|e| e.code().to_string())
        }
        other => return unknown_case(&case_id, other, "B"),
    };
    verdict(case_id, &actual.unwrap_or_default(), &expected, "B")
}

struct GateFixture {
    snapshot: AuthoritySnapshot,
    stream: af_audit_runtime::stream::AuditStream,
    authority: TestCommitAuthority,
    registry: ProofUseRegistry,
    proof: ActionBoundAuthorityProof,
    witness: AuditCommitWitness,
    proof_context: AuthorityProofContext,
    witness_context: WitnessVerificationContext,
}

fn gate_fixture(action: &str) -> GateFixture {
    let snapshot = snapshot();
    let (key, stream, mut authority, identity) = stream_and_authority(action);
    let witness = witness_for(&mut authority, &stream, &key, &identity, action);
    let proof_context = proof_context(action);
    let proof = AuthorityProofIssuer::new(&snapshot)
        .issue(&make_ref("g1"), &proof_context)
        .unwrap();
    let witness_context = witness_context(action, ExecutionEnvironment::Test);
    GateFixture {
        snapshot,
        stream,
        authority,
        registry: ProofUseRegistry::new(),
        proof,
        witness,
        proof_context,
        witness_context,
    }
}

fn gate_request<'a>(
    fixture: &'a mut GateFixture,
    identity: &'a af_audit_runtime::action::ProtectedActionIdentity,
) -> ActionStartRequest<'a> {
    use af_audit_runtime::recorder::{PolicyGateDecision, RecorderWritePath};
    ActionStartRequest {
        identity,
        write_path: RecorderWritePath::PreActionDurable,
        policy: PolicyGateDecision::Permit,
        recorder_available: true,
        proof: Some(&fixture.proof),
        witness: Some(&fixture.witness),
        proof_context: &fixture.proof_context,
        snapshot: &fixture.snapshot,
        witness_context: &fixture.witness_context,
        commit_authority: &fixture.authority,
        stream: &fixture.stream,
        current_action_state: None,
        prior_intent_digest: None,
        registry: &mut fixture.registry,
    }
}

fn run_gate_case(case: &serde_json::Value) -> ProofOracleVerdict {
    use af_audit_runtime::action::ProtectedActionIdentity;
    use af_audit_runtime::recorder::{PolicyGateDecision, RecorderWritePath};
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let mut fixture = gate_fixture("action-1");
    let identity = ProtectedActionIdentity::new("action-1", "delivery-1");
    let mut gate = ActionStartGate::new();
    let actual: Option<String> = match check.as_str() {
        "missing_proof" => {
            let mut request = gate_request(&mut fixture, &identity);
            request.proof = None;
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "missing_witness" => {
            let mut request = gate_request(&mut fixture, &identity);
            request.witness = None;
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "policy_deny" => {
            let mut request = gate_request(&mut fixture, &identity);
            request.policy = PolicyGateDecision::Deny;
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "recorder_down" => {
            let mut request = gate_request(&mut fixture, &identity);
            request.recorder_available = false;
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "stale_authority" => {
            let mut advanced = AuthoritySnapshot::new(2);
            advanced.register(authority_object("g1", AuthorityObjectState::Active));
            let mut request = gate_request(&mut fixture, &identity);
            request.snapshot = &advanced;
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "stale_owner" => {
            fixture.proof_context.owner_generation = 3;
            let mut request = gate_request(&mut fixture, &identity);
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "wrong_witness" => {
            fixture.witness_context = witness_context("action-other", ExecutionEnvironment::Test);
            let mut request = gate_request(&mut fixture, &identity);
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "unknown_state" => {
            use af_audit_runtime::action::ActionState;
            let mut request = gate_request(&mut fixture, &identity);
            request.current_action_state = Some(ActionState::ActionOutcomeUnknown);
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "happy_admission" => {
            let mut request = gate_request(&mut fixture, &identity);
            gate.admit(&mut request)
                .ok()
                .filter(|_admission| gate.admitted_count() == 1)
                .map(|_| String::new())
        }
        "conflicting_redelivery" => {
            let conflicting = intent("different-material");
            let mut request = gate_request(&mut fixture, &identity);
            request.prior_intent_digest = Some(&conflicting);
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "production_environment" => {
            fixture.witness_context = witness_context("action-1", ExecutionEnvironment::Production);
            let mut request = gate_request(&mut fixture, &identity);
            gate.admit(&mut request).err().map(|e| e.code.to_string())
        }
        "primary_evidence_path" => {
            let mut request = gate_request(&mut fixture, &identity);
            request.write_path = RecorderWritePath::PrimaryEvidenceSufficient;
            request.witness = None;
            request.recorder_available = false;
            gate.admit(&mut request).ok().map(|_| String::new())
        }
        other => return unknown_case(&case_id, other, "C"),
    };
    verdict(case_id, &actual.unwrap_or_default(), &expected, "C")
}

fn run_crash_case(case: &serde_json::Value) -> ProofOracleVerdict {
    let mapping: BTreeSet<&str> = [
        "c1_no_append",
        "c2_staged",
        "c3_ack_lost",
        "c5_outcome_pending",
        "c6_outcome_ack_lost",
        "c7_redelivery",
        "c8_conflicting",
        "c9_takeover",
        "c11_revoked",
        "c13_witness_reuse",
        "c16_reconciliation",
    ]
    .into_iter()
    .collect();
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    if !mapping.contains(check.as_str()) {
        return unknown_case(&case_id, &check, "D");
    }
    let fault = match check.as_str() {
        "c1_no_append" => CrashFaultPoint::C1,
        "c2_staged" => CrashFaultPoint::C2,
        "c3_ack_lost" => CrashFaultPoint::C3,
        "c5_outcome_pending" => CrashFaultPoint::C5,
        "c6_outcome_ack_lost" => CrashFaultPoint::C6,
        "c7_redelivery" => CrashFaultPoint::C7,
        "c8_conflicting" => CrashFaultPoint::C8,
        "c9_takeover" => CrashFaultPoint::C9,
        "c11_revoked" => CrashFaultPoint::C11,
        "c13_witness_reuse" => CrashFaultPoint::C13,
        _ => CrashFaultPoint::C16,
    };
    let recovery = evaluate_recovery(fault, &canonical_inputs(fault));
    verdict(case_id, recovery.error_code.unwrap_or(""), &expected, "D")
}

fn run_context_case(case: &serde_json::Value) -> ProofOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let passed = match check.as_str() {
        "matrix_completeness" => {
            EVIDENCE_CONTEXT_MATRIX.len() == 11
                && EVIDENCE_CONTEXT_MATRIX
                    .iter()
                    .all(|row: &EvidenceContextRow| !row.proof_eligibility.is_empty())
        }
        "run_admission_blocked" => EVIDENCE_CONTEXT_MATRIX
            .iter()
            .find(|row| row.evidence_kind == "RunAdmissionRecord")
            .is_some_and(|row| row.unresolved_source == "MISSING_PRIMARY_EVIDENCE_SOURCE"),
        "still_unknown_guard" => af_effect_runtime_unknown_guarded(),
        "real_p8_types" => {
            EVIDENCE_CONTEXT_MATRIX
                .iter()
                .any(|row| row.source_type.contains("ExactEffectIntent"))
                && EVIDENCE_CONTEXT_MATRIX
                    .iter()
                    .any(|row| row.source_type.contains("EffectGrant"))
        }
        "owner_epoch_distinct" => EVIDENCE_CONTEXT_MATRIX
            .iter()
            .find(|row| row.evidence_kind == "RunOwnershipAndFenceEvidence")
            .is_some_and(|row| row.fence_binding.contains("JournalWriterFence")),
        other => return unknown_case(&case_id, other, "E"),
    };
    let actual = if passed {
        String::new()
    } else {
        "PBV-021".to_string()
    };
    verdict(case_id, &actual, &expected, "E")
}

fn af_effect_runtime_unknown_guarded() -> bool {
    use af_audit_runtime::hardening::EvidenceResolutionLevel as Level;
    let unresolved = EvidenceAuthorityVerdict {
        level: Level::DigestSelfConsistent,
        error_code: Some("AHV-003"),
        reason: "STILL_UNKNOWN cannot be closed".to_string(),
        resolved_identity: None,
    };
    af_audit_runtime::repair::require_repair_authority(&unresolved).is_err()
}

fn run_trust_case(case: &serde_json::Value) -> ProofOracleVerdict {
    use af_audit_runtime::evidence::PrimaryEvidenceRef as Ref;
    use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
    use af_audit_runtime::trust::TrustedHeadReference;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: Option<String> = match check.as_str() {
        "head_not_witness" => reject_head_as_commit_witness(true)
            .err()
            .map(|e| e.code().to_string()),
        "stale_reference" => {
            let key = AuditStreamKey::new("boundary-f", "t2", "retain-standard").unwrap();
            let mut stream = AuditStream::new(key.clone());
            let hex = frame_hash("f", b"r").as_hex().to_string();
            let reference = Ref::new("EffectReceipt", "af-effect-runtime", "r", &hex).unwrap();
            stream
                .append(
                    None,
                    "w",
                    AuditRecordCore {
                        record_type: "T".to_string(),
                        primary_evidence_refs: vec![reference],
                        narrative_category: "n".to_string(),
                        idempotency_key: "k1".to_string(),
                    },
                )
                .unwrap();
            let head = stream.head().unwrap();
            let reference =
                TrustedHeadReference::new_test_reference(key, head.digest, head.seq, 1).unwrap();
            reference
                .verify_stream_at(&stream, 2)
                .err()
                .map(|e| e.code().to_string())
        }
        "wrong_stream" => {
            let key = AuditStreamKey::new("boundary-f", "t3", "retain-standard").unwrap();
            let mut stream = AuditStream::new(key.clone());
            let hex = frame_hash("f", b"r2").as_hex().to_string();
            let reference = Ref::new("EffectReceipt", "af-effect-runtime", "r2", &hex).unwrap();
            stream
                .append(
                    None,
                    "w",
                    AuditRecordCore {
                        record_type: "T".to_string(),
                        primary_evidence_refs: vec![reference],
                        narrative_category: "n".to_string(),
                        idempotency_key: "k2".to_string(),
                    },
                )
                .unwrap();
            let head = stream.head().unwrap();
            let foreign = AuditStreamKey::new("z", "z", "r").unwrap();
            let pinned =
                TrustedHeadReference::new_test_reference(foreign, head.digest, AuditSeq(1), 1)
                    .unwrap();
            pinned
                .verify_stream(&stream)
                .err()
                .map(|e| e.code().to_string())
        }
        "authenticated_unreachable" => {
            TrustedHeadReference::authenticated(AuditStreamKey::new("z", "z", "r").unwrap())
                .err()
                .map(|e| e.code().to_string())
        }
        "unpinned_claim" => af_audit_runtime::trust::evaluate_unpinned(
            HeadAssuranceLevel::AuthenticatedHeadVerified,
        )
        .err()
        .map(|e| e.code().to_string()),
        other => return unknown_case(&case_id, other, "F"),
    };
    verdict(case_id, &actual.unwrap_or_default(), &expected, "F")
}

fn run_hold_case(case: &serde_json::Value) -> ProofOracleVerdict {
    use af_audit_runtime::hardening::EvidenceResolutionLevel as Level;
    use af_audit_runtime::incident::{IncidentEvidence, IncidentRecord, RuntimeIncidentKind};
    use af_audit_runtime::repair::{
        AuditCorrectionRecordCandidate, CorrectionRelationship, LegalHoldAuthorityCandidate,
        append_correction_authorized, issue_correction_authority, issue_hold_operation,
    };
    use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: Option<String> = match check.as_str() {
        "place_not_release" => {
            let credential = hold_credential("place", "hold-stream");
            let resolver = hold_resolver(&credential);
            let proof =
                issue_hold_operation("hold-a", &credential, &resolver, "hold-stream", "place", 3)
                    .unwrap();
            let mut holds = LegalHoldAuthorityCandidate::new();
            holds.place_hold_authorized("hold-a", &proof).unwrap();
            holds
                .release_hold_authorized("hold-a", &proof)
                .err()
                .map(|e| e.code().to_string())
        }
        "hold_a_not_b" => {
            let credential = hold_credential("place", "hold-stream");
            let resolver = hold_resolver(&credential);
            let proof =
                issue_hold_operation("hold-a", &credential, &resolver, "hold-stream", "place", 3)
                    .unwrap();
            let mut holds = LegalHoldAuthorityCandidate::new();
            holds
                .place_hold_authorized("hold-b", &proof)
                .err()
                .map(|e| e.code().to_string())
        }
        "stale_hold_revision" => {
            let credential = hold_credential("place", "hold-stream");
            let resolver = hold_resolver(&credential);
            issue_hold_operation("hold-a", &credential, &resolver, "hold-stream", "place", 4)
                .err()
                .map(|e| e.code().to_string())
        }
        "correction_cross_stream" => {
            let key = AuditStreamKey::new("boundary-h", "c1", "retain-standard").unwrap();
            let mut stream = AuditStream::new(key.clone());
            stream
                .append(
                    None,
                    "w",
                    AuditRecordCore {
                        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
                        primary_evidence_refs: vec![make_ref("c1-1")],
                        narrative_category: "grant".to_string(),
                        idempotency_key: "c1-k1".to_string(),
                    },
                )
                .unwrap();
            let evidence = make_ref("c1-new");
            let authority =
                issue_correction_authority(&stream, AuditSeq::first(), &evidence, 5).unwrap();
            let candidate = AuditCorrectionRecordCandidate {
                referenced_seq: AuditSeq::first(),
                correction_reason: "amend".to_string(),
                authorized_context: "authorized:review".to_string(),
                new_evidence_ref: evidence,
                relationship: CorrectionRelationship::Amends,
            };
            let other_key = AuditStreamKey::new("boundary-h", "c2", "retain-standard").unwrap();
            let mut other = AuditStream::new(other_key);
            other
                .append(
                    None,
                    "w",
                    AuditRecordCore {
                        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
                        primary_evidence_refs: vec![make_ref("c2-1")],
                        narrative_category: "grant".to_string(),
                        idempotency_key: "c2-k1".to_string(),
                    },
                )
                .unwrap();
            let other_head = other.head();
            // P32: correction runs through the single aggregate owner.
            let mut other_state =
                af_audit_runtime::protected_transaction::ProtectedAppendState::new(
                    other,
                    PermitConsumptionLedger::new(),
                );
            append_correction_authorized(
                &mut other_state,
                other_head.as_ref(),
                &candidate,
                &authority,
            )
            .err()
            .map(|e| e.code().to_string())
        }
        "incident_cause_identity" => {
            let evidence = IncidentEvidence {
                source: "security-monitor".to_string(),
                evidence_digest: frame_hash("inc", b"cause"),
                sufficient: true,
            };
            let record =
                IncidentRecord::detect(RuntimeIncidentKind::SecurityGateFailure, evidence.clone())
                    .unwrap();
            let resolved = resolved_verdict();
            let binding = af_audit_runtime::incident::bind_incident_cause(
                "inc-1", &evidence, "pdp", "run-h", 1, &resolved,
            )
            .unwrap();
            let different = IncidentEvidence {
                source: "security-monitor".to_string(),
                evidence_digest: frame_hash("inc", b"other"),
                sufficient: true,
            };
            let other_binding = af_audit_runtime::incident::bind_incident_cause(
                "inc-2", &different, "pdp", "run-h", 1, &resolved,
            )
            .unwrap();
            // Valid binding verifies; mismatched binding fails PBV-018.
            let ok = record.clone().verify_cause_bound(&binding).is_ok();
            let mismatch = record.verify_cause_bound(&other_binding).is_err();
            if ok && mismatch {
                None
            } else {
                Some("PBV-018".to_string())
            }
        }
        "incident_unresolved" => {
            let evidence = IncidentEvidence {
                source: "security-monitor".to_string(),
                evidence_digest: frame_hash("inc", b"cause2"),
                sufficient: true,
            };
            let unresolved = EvidenceAuthorityVerdict {
                level: Level::DigestSelfConsistent,
                error_code: Some("AHV-003"),
                reason: "no object".to_string(),
                resolved_identity: None,
            };
            af_audit_runtime::incident::bind_incident_cause(
                "inc-3",
                &evidence,
                "pdp",
                "run-h",
                1,
                &unresolved,
            )
            .err()
            .map(|e| e.code().to_string())
        }
        other => return unknown_case(&case_id, other, "G"),
    };
    verdict(case_id, &actual.unwrap_or_default(), &expected, "G")
}

fn hold_credential(operation: &str, target: &str) -> HoldAuthorityCredential {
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

fn hold_resolver(credential: &HoldAuthorityCredential) -> LegalHoldAuthorityResolver {
    let mut resolver = LegalHoldAuthorityResolver::new();
    resolver.register(credential.clone());
    resolver
}

fn resolved_verdict() -> EvidenceAuthorityVerdict {
    EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::AuthorityAndContextVerified,
        error_code: None,
        reason: "resolved".to_string(),
        resolved_identity: Some("g1".to_string()),
    }
}

fn run_governance_case(case: &serde_json::Value) -> ProofOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let passed = match check.as_str() {
        "frozen_vocabulary" => {
            crate::JOURNAL_EVENT_FAMILY.len() == 22
                && crate::RUNTIME_COMMANDS.len() == 11
                && crate::INTERNAL_DECISIONS.len() == 5
                && crate::opcodes::FROZEN_OPCODES.len() == 13
        }
        "inventory_integrity" => {
            let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
            missing == 1 && durable == 0
        }
        "p17_patch_blocked" => {
            !crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied
        }
        "production_durable_blocked" => {
            let authority = TestCommitAuthority::new();
            let key =
                af_audit_runtime::stream::AuditStreamKey::new("boundary-p", "gov4", "r").unwrap();
            // Even with a receipt-shaped value, the production constructor
            // has no implementation and always fails.
            authority
                .production_durable_witness(&af_audit_runtime::witness::ModelCommitReceipt {
                    stream: key,
                    seq: af_audit_runtime::stream::AuditSeq::first(),
                    record_digest: frame_hash("gov", b"x"),
                    audit_append_identity: "never".to_string(),
                    commit_generation: 1,
                })
                .is_err()
        }
        "release_gate_closed" => {
            let inventory = release_proof_api_inventory();
            inventory
                .iter()
                .all(|item| !item.contains("production_durable"))
                && inventory
                    .iter()
                    .all(|item| !item.contains("records_mut") && !item.contains("fault_injection"))
        }
        "no_registered_domain_claim" => {
            af_audit_runtime::integrity::reject_registered_domain_claim(
                af_audit_runtime::integrity::DigestClass::RegisteredHashV1,
            )
            .is_err()
        }
        "proof_escalation_guard" => {
            reject_proof_escalation_claim(false, false, true, false).is_err()
        }
        other => return unknown_case(&case_id, other, "H"),
    };
    let actual = if check == "production_durable_blocked" || check == "proof_escalation_guard" {
        if passed {
            expected.clone()
        } else {
            "PBV-021".to_string()
        }
    } else if passed {
        String::new()
    } else {
        "PBV-021".to_string()
    };
    verdict(case_id, &actual, &expected, "H")
}

// ---------------------------------------------------------------------------
// Corpus loading and shared runner plumbing
// ---------------------------------------------------------------------------

fn case_id(case: &serde_json::Value) -> String {
    case["case_id"].as_str().unwrap_or("<unknown>").to_string()
}

fn check(case: &serde_json::Value) -> String {
    case["input"]["check"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn expected_code(case: &serde_json::Value) -> String {
    case["expected"]["expected_code"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn unknown_case(case_id: &str, check: &str, experiment: &str) -> ProofOracleVerdict {
    ProofOracleVerdict {
        case_id: case_id.to_string(),
        passed: false,
        detail: format!("unknown {experiment} check {check}"),
        experiment: experiment.to_string(),
    }
}

fn verdict(case_id: String, actual: &str, expected: &str, experiment: &str) -> ProofOracleVerdict {
    ProofOracleVerdict {
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected:?}")
        },
        case_id,
        experiment: experiment.to_string(),
    }
}

/// Loads and executes the independently generated proof-binding oracle.
///
/// # Errors
/// Corpus read/parse/provenance failures as [`ProofBindingError`] (PBV-020).
pub fn run_audit_proof_binding_oracle(
    root: &std::path::Path,
) -> Result<Vec<ProofOracleVerdict>, ProofBindingError> {
    let path = root.join(PROOF_ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        ProofBindingError::ProvenanceOrGoldenMasquerade {
            detail: format!("{PROOF_ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        ProofBindingError::ProvenanceOrGoldenMasquerade {
            detail: format!("parse: {error}"),
        }
    })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(ProofBindingError::ProvenanceOrGoldenMasquerade {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(ProofBindingError::ProvenanceOrGoldenMasquerade {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(ProofBindingError::ProvenanceOrGoldenMasquerade {
            detail: "proof-binding corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("audit-proof-binding-oracle.py")
    {
        return Err(ProofBindingError::ProvenanceOrGoldenMasquerade {
            detail: "generator provenance must be the independent Python proof-binding oracle"
                .to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(ProofBindingError::ProvenanceOrGoldenMasquerade {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let verdict = match experiment {
            "A" => run_authority_case(case),
            "B" => run_witness_case(case),
            "C" => run_gate_case(case),
            "D" => run_crash_case(case),
            "E" => run_context_case(case),
            "F" => run_trust_case(case),
            "G" => run_hold_case(case),
            "H" => run_governance_case(case),
            other => unknown_case(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(verdict);
    }
    Ok(verdicts)
}

// ---------------------------------------------------------------------------
// Projections (task §14.1): eight draft exports, previous_draft traces P19
// ---------------------------------------------------------------------------

const AUTHORITY_PROOF_SCHEMA: &str = "agentflow.internal.proof-binding-authority/1-draft";
const EVIDENCE_CONTEXT_SCHEMA: &str = "agentflow.internal.proof-binding-evidence-context/1-draft";
const COMMIT_WITNESS_SCHEMA: &str = "agentflow.internal.proof-binding-commit-witness/1-draft";
const ACTION_GATE_SCHEMA: &str = "agentflow.internal.proof-binding-action-gate/1-draft";
const CRASH_RECOVERY_SCHEMA: &str = "agentflow.internal.proof-binding-crash-recovery/1-draft";
const TRUST_BOUNDARY_SCHEMA: &str = "agentflow.internal.proof-binding-trust-boundary/1-draft";
const CROSS_PLANE_SCHEMA: &str = "agentflow.internal.proof-binding-cross-plane/1-draft";
const APPROVAL_SCHEMA: &str = "agentflow.internal.proof-binding-approval-readiness/1-draft";

fn base(schema: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": schema,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "previous_draft": {
            "phase": "P19",
            "directory": "docs/implementation/drafts/runtime-audit-hardening",
            "relationship": "P20 binds authority to concrete actions and commits; P19 byte-pinned projections remain validated by the audit-hardening gate",
        },
        "ratified": false,
    })
}

/// Renders the authority-proof projection.
#[must_use]
pub fn authority_proof_json() -> String {
    let mut projection = base(AUTHORITY_PROOF_SCHEMA);
    projection["operation_authorization_levels"] = serde_json::json!([
        OperationAuthorizationLevel::ObjectExistenceVerified.as_str(),
        OperationAuthorizationLevel::ObjectIntegrityVerified.as_str(),
        OperationAuthorizationLevel::AuthorityContextVerified.as_str(),
        OperationAuthorizationLevel::ActionAuthorizationVerified.as_str(),
    ]);
    projection["sealed_type"] =
        serde_json::json!("ActionBoundAuthorityProof: private fields, issuer-only construction");
    projection["binding_dimensions"] = serde_json::json!([
        "action_id",
        "run_id",
        "execution_epoch",
        "required_scope",
        "target_resource",
        "exact_intent_digest",
        "authority_revision",
        "owner_generation",
    ]);
    projection["replay_diagnostics"] = serde_json::json!({
        "cross_action": "PBV-003",
        "cross_run_epoch": "PBV-004",
        "cross_scope_intent": "PBV-005",
        "stale_revision": "PBV-006",
        "stale_fence": "PBV-007",
    });
    projection["toctou_claim_boundary"] = serde_json::json!({
        "supported": af_audit_runtime::binding::MODEL_REVISION_BINDING_VERIFIED,
        "blocked": af_audit_runtime::binding::PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED,
    });
    projection["release_reachable_api"] = serde_json::json!(release_proof_api_inventory());
    render(&projection)
}

/// Renders the evidence context matrix projection.
#[must_use]
pub fn evidence_context_json() -> String {
    let rows: Vec<serde_json::Value> = EVIDENCE_CONTEXT_MATRIX
        .iter()
        .map(|row| {
            serde_json::json!({
                "evidence_kind": row.evidence_kind,
                "source_type": row.source_type,
                "authority_plane": row.authority_plane,
                "object_identity": row.object_identity,
                "run_binding": row.run_binding,
                "epoch_binding": row.epoch_binding,
                "scope_binding": row.scope_binding,
                "intent_binding": row.intent_binding,
                "revision_binding": row.revision_binding,
                "fence_binding": row.fence_binding,
                "commit_durability": row.commit_durability,
                "required_for_action": row.required_for_action,
                "proof_eligibility": row.proof_eligibility,
                "unresolved_source": row.unresolved_source,
            })
        })
        .collect();
    let mut projection = base(EVIDENCE_CONTEXT_SCHEMA);
    projection["matrix_rows"] = serde_json::json!(rows.len());
    projection["matrix"] = serde_json::json!(rows);
    projection["no_default_pass"] = serde_json::json!(true);
    render(&projection)
}

/// Renders the commit-witness projection.
#[must_use]
pub fn commit_witness_json() -> String {
    let mut projection = base(COMMIT_WITNESS_SCHEMA);
    projection["commit_status_levels"] = serde_json::json!([
        CommitStatusLevel::RecorderAvailable.as_str(),
        CommitStatusLevel::AuditAppendAccepted.as_str(),
        CommitStatusLevel::AuditCommittedInModel.as_str(),
        CommitStatusLevel::TestCommitWitnessed.as_str(),
        CommitStatusLevel::ProductionDurableCommitVerified.as_str(),
    ]);
    projection["unreachable_level"] =
        serde_json::json!(CommitStatusLevel::ProductionDurableCommitVerified.as_str());
    projection["witness_fields"] = serde_json::json!([
        "stream",
        "seq",
        "record_digest",
        "audit_append_identity",
        "action_id",
        "exact_intent_digest",
        "authority_proof_reference",
        "authority_revision",
        "run_id",
        "execution_epoch",
        "commit_generation",
        "status",
        "provenance",
    ]);
    projection["witness_diagnostics"] = serde_json::json!({
        "missing": "PBV-008",
        "stream_seq_digest_generation": "PBV-009",
        "action_intent_run": "PBV-010",
        "availability_as_commit": "PBV-011",
        "model_as_durable": "PBV-012",
        "test_as_production": "PBV-013",
    });
    projection["production_status"] = serde_json::json!(PRODUCTION_DURABLE_STILL_BLOCKED);
    render(&projection)
}

/// Renders the action start gate projection.
#[must_use]
pub fn action_gate_json() -> String {
    let mut projection = base(ACTION_GATE_SCHEMA);
    projection["dual_proofs"] = serde_json::json!([
        "ActionBoundAuthorityProof",
        "ApplicableAuditCommitWitness (pre_action_durable only)",
    ]);
    projection["write_paths"] = serde_json::json!([
        af_audit_runtime::recorder::RecorderWritePath::PrimaryEvidenceSufficient.as_str(),
        af_audit_runtime::recorder::RecorderWritePath::PreActionDurable.as_str(),
    ]);
    projection["rejection_codes"] = serde_json::json!([
        "AUV-011", "AUV-012", "PBV-001", "PBV-003", "PBV-005", "PBV-006", "PBV-007", "PBV-008",
        "PBV-010", "PBV-013", "PBV-014", "PBV-015",
    ]);
    projection["zero_count_guarantee"] =
        serde_json::json!("every rejection path leaves admitted_count unchanged");
    render(&projection)
}

/// Renders the crash recovery projection with the P20 fault matrix.
#[must_use]
pub fn crash_recovery_json() -> String {
    let rows: Vec<serde_json::Value> = P20_FAULT_MATRIX
        .iter()
        .map(|row| {
            serde_json::json!({
                "fault_id": row.fault_id,
                "precondition": row.precondition,
                "fault_point": row.fault_point,
                "authority_state": row.authority_state,
                "commit_state": row.commit_state,
                "action_state": row.action_state,
                "expected_verdict": row.expected_verdict,
                "forbidden_transition": row.forbidden_transition,
                "recovery_requirement": row.recovery_requirement,
                "test_reference": row.test_reference,
                "oracle_reference": row.oracle_reference,
            })
        })
        .collect();
    let crash_points: Vec<&str> = CrashFaultPoint::ALL
        .iter()
        .map(|point| point.as_str())
        .collect();
    let mut projection = base(CRASH_RECOVERY_SCHEMA);
    projection["crash_fault_points"] = serde_json::json!(crash_points);
    projection["fault_matrix_rows"] = serde_json::json!(P20_FAULT_MATRIX.len());
    projection["fault_matrix"] = serde_json::json!(rows);
    projection["external_effects"] =
        serde_json::json!("none; deterministic in-process injection only");
    render(&projection)
}

/// Renders the trust-boundary projection (head reference vs commit witness).
#[must_use]
pub fn trust_boundary_json() -> String {
    let mut projection = base(TRUST_BOUNDARY_SCHEMA);
    projection["head_assurance_levels"] = serde_json::json!([
        HeadAssuranceLevel::ChainSelfConsistent.as_str(),
        HeadAssuranceLevel::TestReferencePinned.as_str(),
        HeadAssuranceLevel::TestReferenceMatched.as_str(),
        HeadAssuranceLevel::AuthenticatedHeadVerified.as_str(),
        HeadAssuranceLevel::ExternallyAnchoredHeadVerified.as_str(),
    ]);
    projection["proof_separation"] = serde_json::json!({
        "trusted_head_reference": "pins audit-chain history consistency",
        "audit_commit_witness": "proves one action-bound record reached a commit state",
        "substitution_error": "PBV-019",
    });
    projection["unreachable_constructors"] = serde_json::json!([
        "TrustedHeadReference::authenticated (AHV-013)",
        "TrustedHeadReference::external_anchor (AHV-013)",
        "TestCommitAuthority::production_durable_witness (PBV-013)",
    ]);
    projection["trust_boundary"] = serde_json::json!(af_audit_runtime::trust::TRUST_BOUNDARY);
    render(&projection)
}

/// Renders the cross-plane proof projection.
#[must_use]
pub fn cross_plane_proof_json() -> String {
    let mut projection = base(CROSS_PLANE_SCHEMA);
    projection["proof_cannot"] = serde_json::json!([
        "issue an EffectGrant",
        "expand a DelegationGrant ceiling",
        "create a journal fact or drive the reducer",
        "skip an owner/fence check",
        "clear RecoveryBlock or close an Incident",
        "rewrite STILL_UNKNOWN into NOT_APPLIED",
    ]);
    projection["identity_separation"] = serde_json::json!({
        "audit_append_identity": "stream idempotency key",
        "protected_action_identity": "action_id + delivery_id",
        "audit_seq": "per-stream AuditSeq, no journal conversion",
    });
    projection["guards"] = serde_json::json!({
        "proof_escalation": "PBV-002",
        "reducer_input": "AUV-017",
        "synthetic_failure": "AUV-016",
        "grant_issuance": "cross-plane guard",
    });
    render(&projection)
}

/// Renders the approval/readiness projection.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base(APPROVAL_SCHEMA);
    projection["allowed_claims"] = serde_json::json!([
        "AUTHORITY_PROOF_BINDING_MODEL_VERIFIED",
        "AUDIT_COMMIT_WITNESS_MODEL_VERIFIED",
        "ACTION_START_GATE_MODEL_VERIFIED",
        "CRASH_RECOVERY_INVARIANT_VERIFIED",
        "RELEASE_PROOF_API_ISOLATION_VERIFIED",
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_DURABLE_COMMIT_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "CRYPTOGRAPHIC_ANCHOR_VERIFIED",
        "PRODUCTION_SECURITY_CONFORMANCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN",
    ]);
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["production_durable_commit"] = serde_json::json!(PRODUCTION_DURABLE_STILL_BLOCKED);
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}

fn render(projection: &serde_json::Value) -> String {
    let mut rendered =
        serde_json::to_string_pretty(projection).expect("proof-binding projection serializes");
    rendered.push('\n');
    rendered
}
