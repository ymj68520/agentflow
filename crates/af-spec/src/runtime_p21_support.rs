//! Internal P21 fixture support for oracle runners.
//!
//! Builds real sealed permits through the public mandatory-gate path.
//! This module is an implementation detail of the spec-check runners and
//! is not part of any release API surface.

use af_audit_runtime::action::ProtectedActionIdentity;
use af_audit_runtime::admission::{
    ActionAdmissionPermit, ActionTransitionStore, MandatoryActionGate, MandatoryAdmissionRequest,
};
use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::binding::{AuthorityProofContext, AuthorityProofIssuer, ProofUseRegistry};
use af_audit_runtime::enforcement::{VerifiedStoreOwnershipContext, bind_store_ownership};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::integrity::{DraftAuditDigest, frame_hash};
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::recorder::{PolicyGateDecision, RecorderWritePath};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::store_authority::{
    StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
};
use af_audit_runtime::stream::{
    AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey, ProtectedAppendPermit,
    ProtectedOperation,
};
use af_audit_runtime::witness::{
    ExecutionEnvironment, ModelCommitRequest, TestCommitAuthority, WitnessBindingRequest,
    WitnessVerificationContext,
};

fn ref_hex(seed: &str) -> String {
    frame_hash("p21-spec-ref", seed.as_bytes())
        .as_hex()
        .to_string()
}

fn make_ref(seed: &str) -> PrimaryEvidenceRef {
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &ref_hex(seed)).unwrap()
}

pub(crate) fn ref_for(seed: &str) -> PrimaryEvidenceRef {
    make_ref(seed)
}

/// P29: full protected consumption through the ledger with a live TEST_ONLY
/// registry resolution. Spec runners are external crate consumers, so the
/// now crate-internal mechanical append is unreachable to them; this is
/// the supported fixture entry and exercises the real PCV enforcement path.
pub(crate) fn protected_append_fixture(
    stream: &mut AuditStream,
    writer: &str,
    core: AuditRecordCore,
) -> af_audit_runtime::stream::AuditRecord {
    use af_audit_runtime::consumption::{
        PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
        record_material_fingerprint,
    };
    let mut source = TestAuthoritySourceRegistry::new("spec-fixture-consumption");
    source.publish(AuthoritySnapshot::new(1));
    let handle = source.issue_handle(None).expect("fixture handle");
    let operation = ProtectedOperation::from_category(&core.record_type)
        .expect("fixture only serves protected categories");
    let material = record_material_fingerprint(&core);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        operation,
        "spec-fixture-action",
        "test-only:spec-fixture-authority",
        &stream.key().identity_material(),
        1,
        &material,
        &handle,
    );
    let context = ProtectedOperationContext::for_test_model(
        &source,
        &handle,
        &stream.key().identity_material(),
        None,
        None,
    )
    .expect("fixture registry resolves");
    let append_identity = core.idempotency_key.clone();
    let request = ProtectedAppendRequest {
        operation,
        operation_id: "spec-fixture-action".to_string(),
        authority_reference: "test-only:spec-fixture-authority".to_string(),
        proof_identity: None,
        record: core,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    };
    // P32: the test-only fixture commits through the single aggregate owner,
    // then materializes the committed stream back into the caller's test
    // stream. This is spec-runner scaffolding (pub(crate)), not a release
    // success path; the public two-`&mut` ledger entry rejects protected
    // writes (LSV-001).
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream.clone(),
        PermitConsumptionLedger::new(),
    );
    let result = state
        .commit(writer, &request, &context, &permit, None)
        .expect("fixture aggregate commit succeeds");
    let consumption = result.consumption();
    let (committed_stream, _ledger) = state.into_parts();
    *stream = committed_stream;
    stream
        .records()
        .iter()
        .find(|candidate| candidate.envelope.seq == consumption.seq())
        .cloned()
        .expect("consumption reported a missing record")
}

pub(crate) fn binding_for(action: &str, append_identity: &str) -> PreCommitActionBinding {
    binding(action, append_identity)
}

/// P28: full-binding protected model commit for oracle fixtures. The
/// general `commit_in_model` refuses protected records (PAV-023); this
/// helper runs the canonical pre-commit gate and the target-bound full
/// binding check before the model commit fact exists.
pub(crate) fn commit_protected_fixture(
    authority: &mut TestCommitAuthority,
    stream: &AuditStream,
    binding: &PreCommitActionBinding,
    append_identity: &str,
    narrative: &str,
    evidence: Vec<PrimaryEvidenceRef>,
) -> af_audit_runtime::witness::ModelCommitReceipt {
    use af_audit_runtime::commit_binding::VerifiedCommitTarget;
    use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
    use af_audit_runtime::precommit_gate::VerifiedPreCommitRecord;
    let identity = ValidatedAppendIdentity::new(append_identity).unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        binding,
        &identity,
        "PRE_ACTION_DURABLE",
        narrative,
        evidence,
    )
    .unwrap();
    authority.accept_append(verified.idempotency_key());
    let mut registry = TestAuthoritySourceRegistry::new("spec-fixture-commit-domain");
    registry.publish(AuthoritySnapshot::new(1));
    let handle = registry.issue_handle(None).expect("fixture handle");
    let operation =
        ProtectedOperation::from_category(verified.record_type()).expect("protected record type");
    let material = af_audit_runtime::consumption::record_material_fingerprint(&verified.as_core());
    let permit = ProtectedAppendPermit::for_test_with_handle(
        operation,
        "spec-fixture-action",
        "test-only:spec-fixture-authority",
        &stream.key().identity_material(),
        registry.current_revision().raw(),
        &material,
        &handle,
    );
    let domain =
        af_audit_runtime::capability::verify_test_permit_domain(&permit, &registry, &handle)
            .expect("fixture domain");
    let target = VerifiedCommitTarget::verify(
        stream,
        AuditSeq::first(),
        &verified,
        binding,
        registry.current_revision().raw(),
        append_identity,
    )
    .unwrap();
    let request = ModelCommitRequest {
        stream: stream.key(),
        seq: AuditSeq::first(),
        audit_append_identity: verified.idempotency_key(),
    };
    authority
        .commit_authorization_record(
            stream,
            &request,
            &target,
            &domain,
            append_identity,
            &registry,
            &handle,
            None,
        )
        .unwrap()
}

fn intent(seed: &str) -> DraftAuditDigest {
    frame_hash("p21-spec-intent", seed.as_bytes())
}

fn snapshot() -> AuthoritySnapshot {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: ref_hex("g1"),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    snapshot
}

pub(crate) fn proof_context_for(action: &str) -> AuthorityProofContext {
    proof_context(action)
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

fn binding(action: &str, append_identity: &str) -> PreCommitActionBinding {
    PreCommitActionBinding::new(
        action,
        intent(action),
        "run-h",
        1,
        "scope-1",
        "EXECUTE",
        "resource-1",
        "g1",
        7,
        "policy/p1",
        2,
        append_identity,
    )
}

/// A wired fixture producing one sealed permit for the named action.
pub struct P21Fixture {
    snapshot: AuthoritySnapshot,
    stream: AuditStream,
    key: AuditStreamKey,
    commit_authority: TestCommitAuthority,
    registry: ProofUseRegistry,
    store: ActionTransitionStore,
    gate: MandatoryActionGate,
    witness_context: WitnessVerificationContext,
    precommit: PreCommitActionBinding,
    authority_registry: TestStoreAuthorityRegistry,
    store_authority: VerifiedStoreOwnershipContext,
}

/// P24: builds a registry, ownership token and bound transition store for
/// the deterministic spec-fixture label.
pub(crate) fn spec_owned_store(
    discriminator: &str,
) -> (
    TestStoreAuthorityRegistry,
    VerifiedStoreOwnershipContext,
    ActionTransitionStore,
) {
    let identity = af_audit_runtime::admission::AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, discriminator);
    let mut authority_registry = TestStoreAuthorityRegistry::new();
    authority_registry
        .register(&instance, StoreGeneration::initial())
        .unwrap();
    let token = authority_registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    let mut store = ActionTransitionStore::new();
    bind_store_ownership(&mut store, &token);
    let store_authority = authority_registry.admission_context(&token).unwrap();
    (authority_registry, store_authority, store)
}

impl P21Fixture {
    pub fn new(action: &str) -> Self {
        let snapshot = snapshot();
        let (authority_registry, store_authority, store) =
            spec_owned_store(&format!("p24-spec-fixture-{action}"));
        let key = AuditStreamKey::new("boundary-p21-spec", action, "retain-standard").unwrap();
        let append_identity = format!("append-{action}");
        let precommit = binding(action, &append_identity);
        let mut stream = AuditStream::new(key.clone());
        let core: AuditRecordCore = af_audit_runtime::precommit::bound_record_core(
            &precommit,
            "PRE_ACTION_DURABLE",
            &format!("protected:{action}"),
            vec![make_ref("g1")],
        );
        protected_append_fixture(&mut stream, "writer-p21", core);

        let mut commit_authority = TestCommitAuthority::new();
        commit_protected_fixture(
            &mut commit_authority,
            &stream,
            &precommit,
            &append_identity,
            &format!("protected:{action}"),
            vec![make_ref("g1")],
        );
        let witness_context = WitnessVerificationContext {
            action_id: action.to_string(),
            run_id: "run-h".to_string(),
            execution_epoch: 1,
            exact_intent_digest: intent(action),
            expected_authority_revision: 7,
            environment: ExecutionEnvironment::Test,
        };
        Self {
            snapshot,
            stream,
            key,
            commit_authority,
            registry: ProofUseRegistry::new(),
            store,
            gate: MandatoryActionGate::new(),
            witness_context,
            precommit,
            authority_registry,
            store_authority,
        }
    }

    /// Issues the sealed permit through the mandatory gate.
    pub fn permit(&mut self) -> ActionAdmissionPermit {
        let action = self.precommit.action_id.clone();
        let identity = ProtectedActionIdentity::new(&action, "delivery-1");
        let context = proof_context(&action);
        let proof = AuthorityProofIssuer::new(&self.snapshot)
            .issue(&make_ref("g1"), &context)
            .unwrap();
        let fact = self
            .commit_authority
            .facts()
            .iter()
            .find(|fact| fact.stream == self.key)
            .unwrap()
            .clone();
        let receipt = af_audit_runtime::witness::ModelCommitReceipt {
            stream: fact.stream,
            seq: fact.seq,
            record_digest: fact.record_digest,
            audit_append_identity: fact.audit_append_identity,
            commit_generation: fact.commit_generation,
        };
        let witness_binding = WitnessBindingRequest {
            action_id: action.clone(),
            exact_intent_digest: intent(&action),
            authority_proof_reference: proof.proof_id().to_string(),
            authority_revision: 7,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        };
        let record = self.stream.records()[0].clone();
        let witness = self
            .commit_authority
            .issue_bound_test_witness(&receipt, &witness_binding, &self.precommit, &record)
            .unwrap();
        let mut request = MandatoryAdmissionRequest {
            identity: &identity,
            write_path: RecorderWritePath::PreActionDurable,
            policy: PolicyGateDecision::Permit,
            recorder_available: true,
            proof: &proof,
            witness: Some(&witness),
            proof_context: &context,
            snapshot: &self.snapshot,
            witness_context: &self.witness_context,
            commit_authority: &self.commit_authority,
            stream: &self.stream,
            binding: &self.precommit,
            registry: &mut self.registry,
            store: &mut self.store,
            authority_registry: &self.authority_registry,
            store_authority: &self.store_authority,
        };
        self.gate.admit(&mut request).unwrap()
    }
}
