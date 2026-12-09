//! P30 commit-time current authority revision tests (INV-P30-03, AR-01..AR-10).
//!
//! The current revision must be re-resolved from the live registry at the
//! commit point: a caller-supplied number cannot prove freshness, a stale
//! or foreign handle fails closed, and a registry advance invalidates every
//! outstanding handle. AR-09 (store owner takeover) is additionally covered
//! by the storage-contract suite; this file pins the authority-source cases.

mod common;

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::commit_binding::VerifiedCommitTarget;
use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::precommit::PreCommitActionBinding;
use af_audit_runtime::precommit_gate::VerifiedPreCommitRecord;
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::witness::{ModelCommitRequest, TestCommitAuthority};

const ACTION: &str = "action-revision";

fn object_with(state: AuthorityObjectState) -> AuthorityObject {
    let mut object = AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: common::ref_hex("g1"),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    };
    object.state = state;
    object
}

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
        let key = AuditStreamKey::new("boundary-p30a", seed, "retain-standard").unwrap();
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
        common::protected_append(&mut stream, None, "writer-a", verified.as_core());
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

    fn domain(
        &self,
        handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    ) -> af_audit_runtime::capability::VerifiedPermitDomain {
        let material =
            af_audit_runtime::consumption::record_material_fingerprint(&self.verified.as_core());
        let permit = af_audit_runtime::stream::ProtectedAppendPermit::for_test_with_handle(
            af_audit_runtime::stream::ProtectedOperation::PreActionDurable,
            ACTION,
            "test-only:revision",
            &self.stream.key().identity_material(),
            handle.source_revision().raw(),
            &material,
            handle,
        );
        af_audit_runtime::capability::verify_test_permit_domain(&permit, &self.source, handle)
            .unwrap()
    }

    /// Domain minted from a fresh current handle; stale-handle tests pass an
    /// old resolution handle separately while keeping a valid domain object.
    fn fresh_domain(&self) -> af_audit_runtime::capability::VerifiedPermitDomain {
        let handle = self.source.issue_handle(None).unwrap();
        self.domain(&handle)
    }

    /// Domain minted against a foreign registry's own handle; the foreign
    /// identity is what the commit-point resolution must reject.
    fn foreign_domain(
        &self,
        source: &TestAuthoritySourceRegistry,
        handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    ) -> af_audit_runtime::capability::VerifiedPermitDomain {
        let material =
            af_audit_runtime::consumption::record_material_fingerprint(&self.verified.as_core());
        let permit = af_audit_runtime::stream::ProtectedAppendPermit::for_test_with_handle(
            af_audit_runtime::stream::ProtectedOperation::PreActionDurable,
            ACTION,
            "test-only:revision",
            &self.stream.key().identity_material(),
            handle.source_revision().raw(),
            &material,
            handle,
        );
        af_audit_runtime::capability::verify_test_permit_domain(&permit, source, handle).unwrap()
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

    fn publish(&mut self, state: Option<AuthorityObjectState>) {
        let mut snapshot = AuthoritySnapshot::new(1);
        snapshot.register(object_with(state.unwrap_or(AuthorityObjectState::Active)));
        self.source.publish(snapshot);
    }
}

/// Free-function driver over disjoint field borrows, so the mutable
/// authority borrow never overlaps the immutable source/stream borrows.
#[allow(clippy::too_many_arguments)]
fn commit_error(
    authority: &mut TestCommitAuthority,
    stream: &AuditStream,
    request: &ModelCommitRequest<'_>,
    target: &VerifiedCommitTarget,
    source: &TestAuthoritySourceRegistry,
    handle: &af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    domain: &af_audit_runtime::capability::VerifiedPermitDomain,
) -> af_audit_runtime::tiv::TransactionIntegrityError {
    authority
        .commit_authorization_record(
            stream, request, target, domain, "tx-1", source, handle, None,
        )
        .unwrap_err()
}

#[test]
fn ar01_equal_caller_numbers_cannot_prove_freshness_after_advance() {
    let mut h = Harness::new("ar01");
    h.authority.accept_append(h.verified.idempotency_key());
    // Target pins revision 1; the registry then advances to revision 2.
    let target = h.target(1, "tx-1");
    h.publish(None);
    let current_handle = h.source.issue_handle(None).unwrap();
    assert_eq!(current_handle.source_revision().raw(), 2);
    // Even though a caller could write "expected == current == 1" on paper,
    // the live resolution yields revision 2 and the target fails PCV-022.
    let domain = h.domain(&current_handle);
    let request = Harness::request_for(&h.key, &h.verified);
    let error = commit_error(
        &mut h.authority,
        &h.stream,
        &request,
        &target,
        &h.source,
        &current_handle,
        &domain,
    );
    assert_eq!(error.code(), "PCV-022");
    assert!(h.authority.facts().is_empty());
}

#[test]
fn ar02_revoked_grant_after_prepare_fails_closed() {
    let mut h = Harness::new("ar02");
    h.authority.accept_append(h.verified.idempotency_key());
    let old_handle = h.source.issue_handle(None).unwrap();
    h.publish(Some(AuthorityObjectState::Revoked));
    // The old handle is stale at resolution time (TIV-017).
    let target = h.target(1, "tx-1");
    let domain = h.fresh_domain();
    let request = Harness::request_for(&h.key, &h.verified);
    let error = commit_error(
        &mut h.authority,
        &h.stream,
        &request,
        &target,
        &h.source,
        &old_handle,
        &domain,
    );
    assert_eq!(error.code(), "TIV-017");
}

#[test]
fn ar03_narrowed_policy_republishes_and_invalidates_handle() {
    let mut h = Harness::new("ar03");
    h.authority.accept_append(h.verified.idempotency_key());
    let old_handle = h.source.issue_handle(None).unwrap();
    h.publish(Some(AuthorityObjectState::Expired));
    let target = h.target(1, "tx-1");
    let domain = h.fresh_domain();
    let request = Harness::request_for(&h.key, &h.verified);
    let error = commit_error(
        &mut h.authority,
        &h.stream,
        &request,
        &target,
        &h.source,
        &old_handle,
        &domain,
    );
    assert_eq!(error.code(), "TIV-017");
}

#[test]
fn ar04_ar05_foreign_registry_handle_is_rejected_even_at_same_revision() {
    let mut h = Harness::new("ar04");
    h.authority.accept_append(h.verified.idempotency_key());
    let foreign = common::test_source("ar04-foreign");
    let foreign_handle = foreign.issue_handle(None).unwrap();
    // Both registries sit at revision 1, but identities differ.
    assert_eq!(foreign_handle.source_revision().raw(), 1);
    assert_ne!(
        foreign_handle.source_identity().as_str(),
        h.source.identity().as_str()
    );
    let target = h.target(1, "tx-1");
    let domain = h.foreign_domain(&foreign, &foreign_handle);
    let request = Harness::request_for(&h.key, &h.verified);
    let error = commit_error(
        &mut h.authority,
        &h.stream,
        &request,
        &target,
        &h.source,
        &foreign_handle,
        &domain,
    );
    assert_eq!(error.code(), "TIV-018");
}

#[test]
fn ar06_old_handle_with_new_target_is_stale() {
    let mut h = Harness::new("ar06");
    h.authority.accept_append(h.verified.idempotency_key());
    let old_handle = h.source.issue_handle(None).unwrap();
    h.publish(None);
    // A target minted against revision 2 paired with the held revision-1
    // handle still fails at the live resolution.
    let target = h.target(2, "tx-1");
    let domain = h.fresh_domain();
    let request = Harness::request_for(&h.key, &h.verified);
    let error = commit_error(
        &mut h.authority,
        &h.stream,
        &request,
        &target,
        &h.source,
        &old_handle,
        &domain,
    );
    assert_eq!(error.code(), "TIV-017");
}

#[test]
fn ar07_same_revision_different_identity_cannot_resolve() {
    let mut h = Harness::new("ar07");
    h.authority.accept_append(h.verified.idempotency_key());
    let foreign = common::test_source("ar07-foreign");
    let foreign_handle = foreign.issue_handle(None).unwrap();
    let verdict = h.source.resolve_current_revision(&foreign_handle);
    assert_eq!(verdict.unwrap_err().code(), "TBV-006");
    let target = h.target(1, "tx-1");
    let domain = h.foreign_domain(&foreign, &foreign_handle);
    let request = Harness::request_for(&h.key, &h.verified);
    let error = commit_error(
        &mut h.authority,
        &h.stream,
        &request,
        &target,
        &h.source,
        &foreign_handle,
        &domain,
    );
    assert_eq!(error.code(), "TIV-018");
}

#[test]
fn ar08_changed_material_after_guard_revalidates_to_pcv023() {
    let h = Harness::new("ar08");
    let target = h.target(1, "tx-1");
    let (_handle, current) = {
        let handle = h.source.issue_handle(None).unwrap();
        let verdict = h.source.resolve_current_revision(&handle).unwrap();
        (handle, verdict)
    };
    // A foreign stream stands in for changed target material: the live
    // fingerprint no longer matches the pinned record (PCV-023).
    let foreign = AuditStream::new(
        AuditStreamKey::new("boundary-p30a", "ar08-foreign", "retain-standard").unwrap(),
    );
    let error = target.revalidate(&foreign, &current, "tx-1").unwrap_err();
    assert_eq!(error.code(), "PCV-023");
}

#[test]
fn ar10_expired_cas_revision_is_rejected_at_commit() {
    let mut h = Harness::new("ar10");
    h.authority.accept_append(h.verified.idempotency_key());
    let held = h.source.issue_handle(None).unwrap();
    h.publish(None);
    h.publish(None);
    let target = h.target(1, "tx-1");
    let domain = h.fresh_domain();
    let request = Harness::request_for(&h.key, &h.verified);
    let error = commit_error(
        &mut h.authority,
        &h.stream,
        &request,
        &target,
        &h.source,
        &held,
        &domain,
    );
    assert_eq!(error.code(), "TIV-017");
    assert!(h.authority.facts().is_empty());
}

#[test]
fn current_revision_verdict_carries_registry_identity_and_marker() {
    let h = Harness::new("verdict");
    let handle = h.source.issue_handle(None).unwrap();
    let verdict = h.source.resolve_current_revision(&handle).unwrap();
    assert_eq!(verdict.revision(), 1);
    assert_eq!(
        verdict.source_identity().as_str(),
        h.source.identity().as_str()
    );
    assert_eq!(
        verdict.marker(),
        af_audit_runtime::authority_source::TEST_ONLY_AUTHORITY_SOURCE
    );
}
