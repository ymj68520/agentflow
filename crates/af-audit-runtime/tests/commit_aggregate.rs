//! P30 commit fact / domain / index aggregate tests (INV-P30-02, CF-01..CF-12).
//!
//! Public-surface cases: healthy aggregate, generation alignment, conflict
//! rules, protected witness guard, recovery views and pre-publication fault
//! injection. Corruption-only cases (CF-02/03/05/11/12) live in the
//! `witness` crate-internal unit tests because their hooks are `pub(crate)`.

mod common;

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::commit_binding::VerifiedCommitTarget;
use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::precommit_gate::VerifiedPreCommitRecord;
use af_audit_runtime::protected_transaction::TransactionFaultStage;
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::tiv::TransactionIntegrityError;
use af_audit_runtime::witness::{
    ModelCommitReceipt, ModelCommitRequest, TestCommitAuthority, WitnessBindingRequest,
};

const ACTION: &str = "action-aggregate";

struct Harness {
    stream: AuditStream,
    authority: TestCommitAuthority,
    source: TestAuthoritySourceRegistry,
    binding: PreCommitActionBinding,
    verified: VerifiedPreCommitRecord,
    key: AuditStreamKey,
}

impl Harness {
    fn new(seed: &str) -> Self {
        let append = format!("append-{seed}");
        let key = AuditStreamKey::new("boundary-p30c", seed, "retain-standard").unwrap();
        let mut stream = AuditStream::new(key.clone());
        let binding = common::precommit_binding(ACTION, &append);
        let identity = ValidatedAppendIdentity::new(&append).unwrap();
        let verified = VerifiedPreCommitRecord::verify(
            &binding,
            &identity,
            "PRE_ACTION_DURABLE",
            &format!("protected:{ACTION}"),
            vec![common::make_ref("g1")],
        )
        .unwrap();
        common::protected_append(&mut stream, None, "writer-c", verified.as_core());
        let source = common::test_source(seed);
        let authority = TestCommitAuthority::new();
        Self {
            stream,
            authority,
            source,
            binding,
            verified,
            key,
        }
    }

    fn handle(&self) -> af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle {
        self.source.issue_handle(None).unwrap()
    }

    fn target(&self, transaction: &str) -> VerifiedCommitTarget {
        VerifiedCommitTarget::verify(
            &self.stream,
            AuditSeq::first(),
            &self.verified,
            &self.binding,
            self.source.current_revision().raw(),
            transaction,
        )
        .unwrap()
    }

    fn domain(
        &self,
    ) -> (
        af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
        af_audit_runtime::capability::VerifiedPermitDomain,
    ) {
        let handle = self.handle();
        let material =
            af_audit_runtime::consumption::record_material_fingerprint(&self.verified.as_core());
        let permit = af_audit_runtime::stream::ProtectedAppendPermit::for_test_with_handle(
            af_audit_runtime::stream::ProtectedOperation::PreActionDurable,
            ACTION,
            "test-only:aggregate",
            &self.stream.key().identity_material(),
            self.source.current_revision().raw(),
            &material,
            &handle,
        );
        let domain =
            af_audit_runtime::capability::verify_test_permit_domain(&permit, &self.source, &handle)
                .unwrap();
        (handle, domain)
    }

    fn request_for<'a>(
        key: &'a AuditStreamKey,
        verified: &'a VerifiedPreCommitRecord,
    ) -> ModelCommitRequest<'a> {
        ModelCommitRequest {
            stream: key,
            seq: AuditSeq::first(),
            audit_append_identity: verified.idempotency_key(),
        }
    }

    fn commit(
        &mut self,
        transaction: &str,
        injection: Option<TransactionFaultStage>,
    ) -> Result<ModelCommitReceipt, TransactionIntegrityError> {
        let target = self.target(transaction);
        let (handle, domain) = self.domain();
        self.authority.commit_authorization_record(
            &self.stream,
            &Self::request_for(&self.key, &self.verified),
            &target,
            &domain,
            transaction,
            &self.source,
            &handle,
            injection,
        )
    }

    fn witness_binding() -> WitnessBindingRequest {
        WitnessBindingRequest {
            action_id: ACTION.to_string(),
            exact_intent_digest: common::intent(ACTION),
            authority_proof_reference: "proof-aggregate".to_string(),
            authority_revision: 1,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        }
    }
}

#[test]
fn cf01_cf04_healthy_commit_aligns_fact_domain_and_index() {
    let mut h = Harness::new("healthy");
    h.authority.accept_append(h.verified.idempotency_key());
    let receipt = h.commit("tx-1", None).unwrap();
    assert_eq!(h.authority.facts().len(), 1);
    assert_eq!(
        h.authority.fact_domain(receipt.commit_generation),
        Some(af_audit_runtime::capability::ProtectedCapabilityDomain::TestOnly)
    );
    h.authority.verify_aggregate_integrity().unwrap();
    // The recovery view resolves the transaction to the same generation.
    let view = h.authority.commit_recovery_view("tx-1");
    assert_eq!(view.as_str(), "COMMITTED_IN_MODEL");
    assert_eq!(
        view,
        af_audit_runtime::witness::ProtectedCommitRecoveryState::CommittedInModel {
            generation: receipt.commit_generation
        }
    );
}

#[test]
fn cf06_same_transaction_with_conflicting_material_is_rejected() {
    let mut h = Harness::new("cf06");
    h.authority.accept_append(h.verified.idempotency_key());
    h.commit("tx-1", None).unwrap();
    // A second transaction identity against the same record must not mint a
    // second fact: the target itself pins tx-1, so reusing it as tx-2 fails
    // the cross-transaction check before any write.
    let target = h.target("tx-1");
    let (handle, domain) = h.domain();
    let error = h
        .authority
        .commit_authorization_record(
            &h.stream,
            &Harness::request_for(&h.key, &h.verified),
            &target,
            &domain,
            "tx-2",
            &h.source,
            &handle,
            None,
        )
        .unwrap_err();
    assert_eq!(error.code(), "PCV-021");
    assert_eq!(h.authority.facts().len(), 1);
    h.authority.verify_aggregate_integrity().unwrap();
}

#[test]
fn cf07_redelivery_with_another_domain_keeps_the_original() {
    let mut h = Harness::new("cf07");
    h.authority.accept_append(h.verified.idempotency_key());
    let first = h.commit("tx-1", None).unwrap();
    // Redelivery goes through the idempotency index and returns the same
    // generation; the second domain object cannot overwrite the first.
    let redelivered = h.commit("tx-1", None).unwrap();
    assert_eq!(redelivered.commit_generation, first.commit_generation);
    assert_eq!(h.authority.facts().len(), 1);
    assert_eq!(
        h.authority.fact_domain(first.commit_generation),
        Some(af_audit_runtime::capability::ProtectedCapabilityDomain::TestOnly)
    );
}

#[test]
fn cf08_protected_witness_requires_the_domain_entry() {
    let mut h = Harness::new("cf08");
    h.authority.accept_append(h.verified.idempotency_key());
    let receipt = h.commit("tx-1", None).unwrap();
    let witness = h
        .authority
        .issue_protected_test_witness(&receipt, &Harness::witness_binding())
        .unwrap();
    assert_eq!(witness.commit_generation(), receipt.commit_generation);
    // A receipt for an unknown generation fails closed (TIV-015), never with
    // a defaulted domain.
    let mut unknown = receipt.clone();
    unknown.commit_generation = 999;
    let error = h
        .authority
        .issue_protected_test_witness(&unknown, &Harness::witness_binding())
        .unwrap_err();
    assert_eq!(error.code(), "TIV-015");
}

#[test]
fn cf09_ack_loss_uses_the_recovery_query_without_reexecution() {
    let mut h = Harness::new("cf09");
    h.authority.accept_append(h.verified.idempotency_key());
    h.commit("tx-ack", None).unwrap();
    assert_eq!(
        h.authority.commit_recovery_view("tx-ack").as_str(),
        "COMMITTED_IN_MODEL"
    );
    assert_eq!(
        h.authority.commit_recovery_view("never-sent").as_str(),
        "OUTCOME_UNKNOWN"
    );
}

#[test]
fn cf01_faults_before_publication_create_no_fact() {
    for stage in [
        TransactionFaultStage::BuildCommitFact,
        TransactionFaultStage::UpdateIndex,
        TransactionFaultStage::PublishModelState,
    ] {
        let mut h = Harness::new("cf-fault");
        h.authority.accept_append(h.verified.idempotency_key());
        let error = h.commit("tx-1", Some(stage)).unwrap_err();
        assert_eq!(error.code(), "TIV-014", "stage {stage:?}");
        assert!(h.authority.facts().is_empty());
        assert_eq!(h.authority.generation(), 0);
        h.authority.verify_aggregate_integrity().unwrap();
    }
}

#[test]
fn aggregate_integrity_scan_is_clean_for_general_and_protected_mix() {
    let mut h = Harness::new("mix");
    h.authority.accept_append(h.verified.idempotency_key());
    h.commit("tx-1", None).unwrap();
    // A general commit shares the fact log but never touches protected
    // indexes/domains; the aggregate scan must stay clean.
    let general_core = af_audit_runtime::stream::AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        primary_evidence_refs: vec![common::make_ref("g2")],
        narrative_category: "projection".to_string(),
        idempotency_key: "general-1".to_string(),
    };
    let head = h.stream.head();
    h.stream
        .append(head.as_ref(), "writer-c", general_core)
        .unwrap();
    h.authority.accept_append("general-1");
    let general_request = ModelCommitRequest {
        stream: &h.key,
        seq: af_audit_runtime::stream::AuditSeq(2),
        audit_append_identity: "general-1",
    };
    h.authority
        .commit_in_model(&h.stream, &general_request)
        .unwrap();
    h.authority.verify_aggregate_integrity().unwrap();
    // General facts carry no capability domain by design.
    assert!(h.authority.fact_domain(2).is_none());
}
