//! Shared P21 admission fixtures for integration tests.
//!
//! Builds real sealed permits through the public
//! [`MandatoryActionGate`] path; tests never construct permits or
//! witnesses directly.

#![allow(dead_code)]

use af_audit_runtime::action::ProtectedActionIdentity;
use af_audit_runtime::admission::{
    ActionAdmissionPermit, ActionTransitionStore, AdmissionStoreIdentity, MandatoryActionGate,
    MandatoryAdmissionRequest,
};
use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::binding::ProofUseRegistry;
use af_audit_runtime::binding::{AuthorityProofContext, AuthorityProofIssuer};
use af_audit_runtime::commit_binding::VerifiedCommitTarget;
use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::enforcement::{
    StoreOwnershipToken, TEST_ONLY_STORE_AUTHORITY, VerifiedStoreOwnershipContext,
    bind_store_ownership,
};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::integrity::{DraftAuditDigest, frame_hash};
use af_audit_runtime::pcv::PermitConsumptionError;
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::precommit_gate::VerifiedPreCommitRecord;
use af_audit_runtime::recorder::{PolicyGateDecision, RecorderWritePath};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::store_authority::{
    StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
};
use af_audit_runtime::stream::{
    AuditChainHead, AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey, ProtectedAppendPermit,
    ProtectedOperation,
};
use af_audit_runtime::witness::{
    ExecutionEnvironment, ModelCommitReceipt, ModelCommitRequest, TestCommitAuthority,
    WitnessBindingRequest, WitnessVerificationContext,
};

/// P24: builds a registry, ownership token and bound transition store for
/// the deterministic test label. The returned context is the only way to
/// drive the mandatory gate under the enforced ownership model.
pub fn owned_store(
    discriminator: &str,
) -> (
    TestStoreAuthorityRegistry,
    VerifiedStoreOwnershipContext,
    ActionTransitionStore,
) {
    let identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, discriminator);
    let mut registry = TestStoreAuthorityRegistry::new();
    registry
        .register(&instance, StoreGeneration::initial())
        .unwrap();
    let token = registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    let mut store = ActionTransitionStore::new();
    bind_store_ownership(&mut store, &token);
    let context = registry.admission_context(&token).unwrap();
    assert_eq!(context.provenance(), TEST_ONLY_STORE_AUTHORITY);
    (registry, context, store)
}

/// Like [`owned_store`] but also returns the sealed token so additional
/// stores can be bound to the same current ownership (P24 transaction tests).
pub fn owned_store_with_token(
    discriminator: &str,
) -> (
    TestStoreAuthorityRegistry,
    VerifiedStoreOwnershipContext,
    StoreOwnershipToken,
    ActionTransitionStore,
) {
    let identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, discriminator);
    let mut registry = TestStoreAuthorityRegistry::new();
    registry
        .register(&instance, StoreGeneration::initial())
        .unwrap();
    let token = registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    let mut store = ActionTransitionStore::new();
    bind_store_ownership(&mut store, &token);
    let context = registry.admission_context(&token).unwrap();
    (registry, context, token, store)
}

pub fn ref_hex(seed: &str) -> String {
    frame_hash("p21-ref", seed.as_bytes()).as_hex().to_string()
}

pub fn make_ref(seed: &str) -> PrimaryEvidenceRef {
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &ref_hex(seed)).unwrap()
}

pub fn intent(seed: &str) -> DraftAuditDigest {
    frame_hash("p21-intent", seed.as_bytes())
}

fn authority_object() -> AuthorityObject {
    AuthorityObject {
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
    }
}

pub fn snapshot() -> AuthoritySnapshot {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(authority_object());
    snapshot
}

/// P27: publishes a snapshot inside a fresh TEST_ONLY authority source.
/// Tests mint a current-revision handle from the returned registry.
pub fn authority_source(seed: &str, snapshot: AuthoritySnapshot) -> TestAuthoritySourceRegistry {
    let mut source = TestAuthoritySourceRegistry::new(seed);
    source.publish(snapshot);
    source
}

/// P28/P29: full-binding protected model commit. Runs the canonical
/// pre-commit verification and the target-bound full binding check before
/// any model commit fact exists, then commits through the mandatory
/// authorization entry with a TEST_ONLY capability domain, transaction
/// identity and revision pinning (the general `commit_in_model` refuses
/// protected records with PAV-023).
#[allow(clippy::too_many_arguments)]
pub fn commit_protected(
    authority: &mut TestCommitAuthority,
    stream: &AuditStream,
    binding: &PreCommitActionBinding,
    append_identity: &str,
    record_type: &str,
    narrative: &str,
    evidence: Vec<PrimaryEvidenceRef>,
    seq: AuditSeq,
) -> ModelCommitReceipt {
    let identity = ValidatedAppendIdentity::new(append_identity).unwrap();
    let verified =
        VerifiedPreCommitRecord::verify(binding, &identity, record_type, narrative, evidence)
            .unwrap();
    authority.accept_append(verified.idempotency_key());
    let registry = authority_source("test-fixture-commit-domain", snapshot());
    let handle = registry.issue_handle(None).unwrap();
    let operation = af_audit_runtime::stream::ProtectedOperation::from_category(record_type)
        .expect("protected record type");
    let material = af_audit_runtime::consumption::record_material_fingerprint(&verified.as_core());
    let permit = ProtectedAppendPermit::for_test_with_handle(
        operation,
        "test-fixture-operation",
        "test-only:test-fixture-authority",
        &stream.key().identity_material(),
        registry.current_revision().raw(),
        &material,
        &handle,
    );
    let domain =
        af_audit_runtime::capability::verify_test_permit_domain(&permit, &registry, &handle)
            .unwrap();
    let target = VerifiedCommitTarget::verify(
        stream,
        seq,
        &verified,
        binding,
        registry.current_revision().raw(),
        append_identity,
    )
    .unwrap();
    let request = ModelCommitRequest {
        stream: stream.key(),
        seq,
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

/// P28/P29: TEST_ONLY protected permit minted through a P27 registry handle.
/// An arbitrary string can no longer create write qualification; the
/// permit is permanently `TestOnlyHandle` provenance and bound to the
/// target stream identity. The record binding uses a documented fixture
/// marker; appends must mint a material-bound permit through
/// [`protected_append`] or the consumption ledger directly.
pub fn test_permit(
    stream: &AuditStream,
    operation: af_audit_runtime::stream::ProtectedOperation,
) -> ProtectedAppendPermit {
    let mut source = TestAuthoritySourceRegistry::new("test-fixture-permit-source");
    source.publish(snapshot());
    let handle = source.issue_handle(None).unwrap();
    ProtectedAppendPermit::for_test_with_handle(
        operation,
        "test-fixture-operation",
        "test-only:test-fixture-authority",
        &stream.key().identity_material(),
        1,
        "test-fixture-record-binding",
        &handle,
    )
}

/// P27/P28/P29: protected-category records need a sealed, stream-bound
/// permit; the general append rejects them (TBV-018/PAV). P29 routes the
/// fixture through the consumption ledger, which revalidates the full
/// operation binding against a live TEST_ONLY registry (PCV family).
pub fn protected_append(
    stream: &mut AuditStream,
    head: Option<&af_audit_runtime::stream::AuditChainHead>,
    writer: &str,
    core: AuditRecordCore,
) -> af_audit_runtime::stream::AuditRecord {
    let operation = af_audit_runtime::stream::ProtectedOperation::from_category(&core.record_type)
        .expect("protected_append only serves protected categories");
    let source = authority_source("test-fixture-protected-append", snapshot());
    let handle = source.issue_handle(None).unwrap();
    let material = af_audit_runtime::consumption::record_material_fingerprint(&core);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        operation,
        "test-fixture-operation",
        "test-only:test-fixture-authority",
        &stream.key().identity_material(),
        1,
        &material,
        &handle,
    );
    let context = af_audit_runtime::consumption::ProtectedOperationContext::for_test_model(
        &source,
        &handle,
        &stream.key().identity_material(),
        None,
        None,
    )
    .unwrap();
    let append_identity = core.idempotency_key.clone();
    let request = af_audit_runtime::consumption::ProtectedAppendRequest {
        operation,
        operation_id: "test-fixture-operation".to_string(),
        authority_reference: "test-only:test-fixture-authority".to_string(),
        proof_identity: None,
        record: core,
        expected_head: head,
        run_id: None,
        execution_epoch: None,
        append_identity,
    };
    // P32: test scaffolding commits through the single aggregate owner and
    // materializes the committed stream back into the caller's test stream.
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream.clone(),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    let consumption = state
        .commit(writer, &request, &context, &permit, None)
        .expect("fixture aggregate commit succeeds")
        .consumption()
        .clone();
    let (committed_stream, _ledger) = state.into_parts();
    *stream = committed_stream;
    stream
        .records()
        .iter()
        .find(|candidate| candidate.envelope.seq == consumption.seq())
        .cloned()
        .expect("aggregate reported a missing record")
}

/// P29: TEST_ONLY registry with one published fixture snapshot.
pub fn test_source(seed: &str) -> TestAuthoritySourceRegistry {
    authority_source(seed, snapshot())
}

/// P29: permit minted against the exact material of `core`.
#[allow(clippy::too_many_arguments)]
pub fn material_permit(
    source: &TestAuthoritySourceRegistry,
    handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    stream: &AuditStream,
    operation: ProtectedOperation,
    operation_id: &str,
    authority_reference: &str,
    authority_revision: u64,
    core: &AuditRecordCore,
) -> ProtectedAppendPermit {
    // The registry owns the handle's freshness; the revision read documents
    // that the permit belongs to this source's current publication.
    let _ = source.current_revision();
    let material = af_audit_runtime::consumption::record_material_fingerprint(core);
    ProtectedAppendPermit::for_test_with_handle(
        operation,
        operation_id,
        authority_reference,
        &stream.key().identity_material(),
        authority_revision,
        &material,
        handle,
    )
}

/// P29: runs one protected consumption through a fresh ledger with a live
/// TEST_ONLY context. Tests asserting single-use across calls build their
/// own [`af_audit_runtime::consumption::PermitConsumptionLedger`].
pub fn consume_test(
    stream: &mut AuditStream,
    head: Option<&AuditChainHead>,
    writer: &str,
    core: AuditRecordCore,
    permit: &ProtectedAppendPermit,
    source: &TestAuthoritySourceRegistry,
    handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
) -> Result<af_audit_runtime::consumption::VerifiedOperationConsumption, PermitConsumptionError> {
    let operation = ProtectedOperation::from_category(&core.record_type).unwrap();
    let context = af_audit_runtime::consumption::ProtectedOperationContext::for_test_model(
        source,
        handle,
        &stream.key().identity_material(),
        None,
        None,
    )?;
    let append_identity = core.idempotency_key.clone();
    let request = af_audit_runtime::consumption::ProtectedAppendRequest {
        operation,
        operation_id: permit.binding().operation_id().to_string(),
        authority_reference: permit.binding().authority_reference().to_string(),
        proof_identity: None,
        record: core,
        expected_head: head,
        run_id: None,
        execution_epoch: None,
        append_identity,
    };
    // P32: route through the single aggregate owner. Binding rejections keep
    // their original PCV code via TIV::BindingRejection; structural TIV errors
    // map to the stable unknown-recovery PCV used before the migration.
    let mut state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream.clone(),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    match state.commit(writer, &request, &context, permit, None) {
        Ok(result) => {
            let consumption = result.consumption().clone();
            let (committed_stream, _ledger) = state.into_parts();
            *stream = committed_stream;
            Ok(consumption)
        }
        Err(af_audit_runtime::tiv::TransactionIntegrityError::BindingRejection(pcv)) => Err(pcv),
        Err(other) => Err(map_commit_tiv_to_pcv(&other)),
    }
}

/// Test-only: preserve the pre-migration PCV surface for structural TIV
/// errors produced by the aggregate commit driver (the former `pcv()`
/// mapping). Binding rejections are unwrapped before calling this.
pub(crate) fn map_commit_tiv_to_pcv(
    error: &af_audit_runtime::tiv::TransactionIntegrityError,
) -> PermitConsumptionError {
    use af_audit_runtime::tiv::TransactionIntegrityError as TIV;
    match error {
        TIV::HeadCasConflict => PermitConsumptionError::ForeignStreamOrHead,
        TIV::PermitReuseAcrossTransaction => PermitConsumptionError::AppendIdentityMismatch,
        TIV::PermitReuseAcrossRecord => PermitConsumptionError::DuplicateCommitFactConflict,
        // Structural candidate/publication/corruption errors and any other
        // non-binding TIV all surface as the stable unknown-recovery PCV.
        _ => PermitConsumptionError::UnknownRecoveryVerdictRequired,
    }
}

pub fn proof_context(action: &str) -> AuthorityProofContext {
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

pub fn precommit_binding(action: &str, append_identity: &str) -> PreCommitActionBinding {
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

/// A fully wired admission fixture for one action on the durable path.
pub struct AdmissionFixture {
    pub snapshot: AuthoritySnapshot,
    pub stream: AuditStream,
    pub key: AuditStreamKey,
    pub commit_authority: TestCommitAuthority,
    pub registry: ProofUseRegistry,
    pub store: ActionTransitionStore,
    pub gate: MandatoryActionGate,
    pub context: AuthorityProofContext,
    pub witness_context: WitnessVerificationContext,
    pub binding: PreCommitActionBinding,
    pub append_identity: String,
    /// P24 registry minting the sealed ownership context.
    pub authority_registry: TestStoreAuthorityRegistry,
    /// P24 sealed store-ownership context required by the mandatory gate.
    pub store_authority: VerifiedStoreOwnershipContext,
    /// P24 sealed ownership token for binding additional model stores.
    pub ownership_token: StoreOwnershipToken,
    /// P27 TEST_ONLY authority source publishing the fixture snapshot.
    pub authority_source: TestAuthoritySourceRegistry,
}

impl AdmissionFixture {
    pub fn new(action: &str) -> Self {
        let snapshot = snapshot();
        let (authority_registry, store_authority, ownership_token, store) =
            owned_store_with_token(&format!("p24-fixture-{action}"));
        let key = AuditStreamKey::new("boundary-p21", action, "retain-standard").unwrap();
        let append_identity = format!("append-{action}");
        let mut stream = AuditStream::new(key.clone());
        let binding = precommit_binding(action, &append_identity);
        let core = af_audit_runtime::precommit::bound_record_core(
            &binding,
            "PRE_ACTION_DURABLE",
            &format!("protected:{action}"),
            vec![make_ref("g1")],
        );
        protected_append(&mut stream, None, "writer-p21", core);

        let mut commit_authority = TestCommitAuthority::new();
        let receipt = commit_protected(
            &mut commit_authority,
            &stream,
            &binding,
            &append_identity,
            "PRE_ACTION_DURABLE",
            &format!("protected:{action}"),
            vec![make_ref("g1")],
            AuditSeq::first(),
        );
        let context = proof_context(action);
        let proof = AuthorityProofIssuer::new(&snapshot)
            .issue(&make_ref("g1"), &context)
            .unwrap();
        let witness_binding = WitnessBindingRequest {
            action_id: action.to_string(),
            exact_intent_digest: intent(action),
            authority_proof_reference: proof.proof_id().to_string(),
            authority_revision: 7,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        };
        let record = stream.records()[0].clone();
        let _witness = commit_authority
            .issue_bound_test_witness(&receipt, &witness_binding, &binding, &record)
            .unwrap();
        let witness_context = WitnessVerificationContext {
            action_id: action.to_string(),
            run_id: "run-h".to_string(),
            execution_epoch: 1,
            exact_intent_digest: intent(action),
            expected_authority_revision: 7,
            environment: ExecutionEnvironment::Test,
        };
        let authority_source =
            authority_source(&format!("fixture-source-{action}"), snapshot.clone());
        Self {
            snapshot,
            stream,
            key,
            commit_authority,
            registry: ProofUseRegistry::new(),
            store,
            gate: MandatoryActionGate::new(),
            context,
            witness_context,
            binding,
            append_identity,
            authority_registry,
            store_authority,
            ownership_token,
            authority_source,
        }
    }

    /// Issues a sealed permit through the mandatory gate for the
    /// fixture's bound action.
    pub fn issue_permit(&mut self) -> ActionAdmissionPermit {
        let action = self.binding.action_id.clone();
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
            .unwrap();
        let receipt = af_audit_runtime::witness::ModelCommitReceipt {
            stream: fact.stream.clone(),
            seq: fact.seq,
            record_digest: fact.record_digest.clone(),
            audit_append_identity: fact.audit_append_identity.clone(),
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
            .issue_bound_test_witness(&receipt, &witness_binding, &self.binding, &record)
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
            binding: &self.binding,
            registry: &mut self.registry,
            store: &mut self.store,
            authority_registry: &self.authority_registry,
            store_authority: &self.store_authority,
        };
        self.gate.admit(&mut request).unwrap()
    }

    /// A permit plus the matching context for lifecycle transitions.
    pub fn permit_and_context(&mut self) -> (ActionAdmissionPermit, AuthorityProofContext) {
        let action = self.binding.action_id.clone();
        let permit = self.issue_permit();
        (permit, proof_context(&action))
    }
}
