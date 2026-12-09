//! P30 commit target freshness tests (INV-P30-03, successor to the P29
//! freshness suite).
//!
//! A verified target pins the authority revision, the transaction identity
//! and the observed head; commit-time revalidation consumes a *sealed*
//! current-revision verdict minted by a live registry resolution, so a
//! moved revision, a foreign transaction or changed material is rejected and
//! one target can never mint two conflicting facts.

mod common;

use af_audit_runtime::authority_source::CurrentAuthorityRevision;
use af_audit_runtime::capability::ProtectedCapabilityDomain;
use af_audit_runtime::commit_binding::VerifiedCommitTarget;
use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::precommit_gate::VerifiedPreCommitRecord;
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::witness::{ModelCommitRequest, TestCommitAuthority};

fn binding(append: &str) -> PreCommitActionBinding {
    common::precommit_binding("action-fresh", append)
}

fn evidence() -> Vec<af_audit_runtime::evidence::PrimaryEvidenceRef> {
    vec![common::make_ref("g1")]
}

struct Fixture {
    stream: AuditStream,
    authority: TestCommitAuthority,
    source: af_audit_runtime::authority_source::TestAuthoritySourceRegistry,
    binding: PreCommitActionBinding,
    verified: VerifiedPreCommitRecord,
    key: AuditStreamKey,
}

impl Fixture {
    fn new(seed: &str, append: &str) -> Self {
        let key = AuditStreamKey::new("boundary-p30f", seed, "retain-standard").unwrap();
        let mut stream = AuditStream::new(key.clone());
        let b = binding(append);
        let identity = ValidatedAppendIdentity::new(append).unwrap();
        let verified = VerifiedPreCommitRecord::verify(
            &b,
            &identity,
            "PRE_ACTION_DURABLE",
            "protected:action-fresh",
            evidence(),
        )
        .unwrap();
        common::protected_append(&mut stream, None, "writer-f", verified.as_core());
        let authority = TestCommitAuthority::new();
        let source = common::test_source(seed);
        Self {
            stream,
            authority,
            source,
            binding: b,
            verified,
            key,
        }
    }

    fn target(&self, revision: u64, transaction: &str) -> VerifiedCommitTarget {
        VerifiedCommitTarget::verify(
            &self.stream,
            AuditSeq::first(),
            &self.verified,
            &self.binding,
            revision,
            transaction,
        )
        .unwrap()
    }

    fn handle(&self) -> af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle {
        self.source.issue_handle(None).unwrap()
    }

    fn current(
        &self,
    ) -> (
        af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
        CurrentAuthorityRevision,
    ) {
        let handle = self.handle();
        let current = self.source.resolve_current_revision(&handle).unwrap();
        (handle, current)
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
            "action-fresh",
            "test-only:fresh",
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
        target: &VerifiedCommitTarget,
        domain: &af_audit_runtime::capability::VerifiedPermitDomain,
        transaction: &str,
        handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    ) -> af_audit_runtime::witness::ModelCommitReceipt {
        self.authority
            .commit_authorization_record(
                &self.stream,
                &Self::request_for(&self.key, &self.verified),
                target,
                domain,
                transaction,
                &self.source,
                handle,
                None,
            )
            .unwrap()
    }

    fn commit_err(
        &mut self,
        target: &VerifiedCommitTarget,
        domain: &af_audit_runtime::capability::VerifiedPermitDomain,
        transaction: &str,
        handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    ) -> af_audit_runtime::tiv::TransactionIntegrityError {
        self.authority
            .commit_authorization_record(
                &self.stream,
                &Self::request_for(&self.key, &self.verified),
                target,
                domain,
                transaction,
                &self.source,
                handle,
                None,
            )
            .unwrap_err()
    }
}

#[test]
fn target_pins_revision_transaction_and_head() {
    let f = Fixture::new("pin", "append-pin");
    let target = f.target(1, "tx-1");
    assert_eq!(target.authority_revision(), 1);
    assert_eq!(target.transaction_identity(), "tx-1");
    assert_eq!(target.observed_head_seq(), Some(1));
}

#[test]
fn revalidate_accepts_the_same_state_and_rejects_changes() {
    let f = Fixture::new("revalidate", "append-rev");
    let target = f.target(1, "tx-1");
    let (_handle, current) = f.current();
    target.revalidate(&f.stream, &current, "tx-1").unwrap();
    // A registry advance produces a sealed verdict at revision 2; the target
    // pinned revision 1 and the move is reported as PCV-022.
    let mut advanced = common::test_source("revalidate-advanced");
    advanced.publish(common::snapshot());
    let advanced_handle = advanced.issue_handle(None).unwrap();
    let advanced_current = advanced.resolve_current_revision(&advanced_handle).unwrap();
    assert_eq!(advanced_current.revision(), 2);
    assert_eq!(
        target
            .revalidate(&f.stream, &advanced_current, "tx-1")
            .unwrap_err()
            .code(),
        "PCV-022"
    );
    assert_eq!(
        target
            .revalidate(&f.stream, &current, "tx-other")
            .unwrap_err()
            .code(),
        "PCV-021"
    );
    // A foreign stream cannot validate the target's material.
    let foreign = AuditStream::new(
        AuditStreamKey::new("boundary-p30f", "foreign", "retain-standard").unwrap(),
    );
    assert_eq!(
        target
            .revalidate(&foreign, &current, "tx-1")
            .unwrap_err()
            .code(),
        "PCV-023"
    );
}

#[test]
fn one_target_creates_exactly_one_fact_and_redelivers_idempotently() {
    let mut f = Fixture::new("idempotent", "append-idem");
    let target = f.target(1, "tx-1");
    let (handle, domain) = f.domain();
    f.authority.accept_append(f.verified.idempotency_key());
    let first = f.commit(&target, &domain, "tx-1", &handle);
    f.authority
        .verify_aggregate_integrity()
        .expect("fresh aggregate is internally consistent");
    // The pre-closure gap (two facts from one target) stays closed.
    let second = f.commit(&target, &domain, "tx-1", &handle);
    assert_eq!(first.commit_generation, second.commit_generation);
    assert_eq!(f.authority.facts().len(), 1);
    assert_eq!(
        f.authority.fact_domain(first.commit_generation),
        Some(ProtectedCapabilityDomain::TestOnly)
    );
}

#[test]
fn cross_transaction_reuse_of_a_target_is_rejected() {
    let mut f = Fixture::new("cross-tx", "append-cross");
    let target = f.target(1, "tx-1");
    let (handle, domain) = f.domain();
    f.authority.accept_append(f.verified.idempotency_key());
    let error = f.commit_err(&target, &domain, "tx-2", &handle);
    assert_eq!(error.code(), "PCV-021");
    assert_eq!(f.authority.facts().len(), 0);
}

#[test]
fn stale_revision_commit_is_rejected() {
    let mut f = Fixture::new("stale-rev", "append-stale");
    let target = f.target(1, "tx-1");
    // Advance the registry after the target was verified at revision 1.
    f.source.publish(common::snapshot());
    let (handle, domain) = f.domain();
    f.authority.accept_append(f.verified.idempotency_key());
    let error = f.commit_err(&target, &domain, "tx-1", &handle);
    assert_eq!(error.code(), "PCV-022");
}

#[test]
fn later_appends_do_not_invalidate_historical_commit_queries() {
    // A normal new append advances the head, but the historical target stays
    // valid and its idempotent redelivery returns the same fact.
    let mut f = Fixture::new("history", "append-history");
    let target = f.target(1, "tx-1");
    let (handle, domain) = f.domain();
    f.authority.accept_append(f.verified.idempotency_key());
    let receipt = f.commit(&target, &domain, "tx-1", &handle);
    // A general (non-protected) record advances the stream head.
    let general = af_audit_runtime::stream::AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        primary_evidence_refs: vec![common::make_ref("g2")],
        narrative_category: "projection".to_string(),
        idempotency_key: "general-2".to_string(),
    };
    let head = f.stream.head();
    f.stream.append(head.as_ref(), "writer-f", general).unwrap();
    assert_eq!(f.stream.len(), 2);
    // The historical target still revalidates against its own seq.
    let (_h, current) = f.current();
    target.revalidate(&f.stream, &current, "tx-1").unwrap();
    let again = f.commit(&target, &domain, "tx-1", &handle);
    assert_eq!(again.commit_generation, receipt.commit_generation);
    assert_eq!(f.authority.facts().len(), 1);
}
