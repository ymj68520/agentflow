//! P27 trusted authority source tests (INV-P27-01): self-attested
//! snapshots cannot authorize protected commits; only a registry-issued,
//! current-revision [`VerifiedAuthoritySnapshotHandle`] can.

mod common;

use af_audit_runtime::authority_source::{
    AuthorityProvenanceLevel, ProductionAuthorityRoot, TestAuthoritySourceRegistry,
};
use af_audit_runtime::freshness::{
    CommitAuthorityExpectation, CommitAuthorityGuard, GrantAuthorityBinding,
};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::tbv::TrustedBoundaryError;

fn active_snapshot() -> AuthoritySnapshot {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "p27-source".to_string(),
        revision: 7,
        material_digest_hex: common::ref_hex("g1"),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    snapshot
}

fn revoked_snapshot() -> AuthoritySnapshot {
    let mut snapshot = AuthoritySnapshot::new(2);
    let mut object = AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "p27-source".to_string(),
        revision: 7,
        material_digest_hex: common::ref_hex("g1"),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    };
    object.state = AuthorityObjectState::Revoked;
    snapshot.register(object);
    snapshot
}

#[test]
fn four_provenance_levels_have_strict_ordering() {
    let levels = [
        AuthorityProvenanceLevel::CallerSuppliedSnapshot,
        AuthorityProvenanceLevel::SnapshotSelfConsistent,
        AuthorityProvenanceLevel::TestAuthoritySourceResolved,
        AuthorityProvenanceLevel::CurrentAuthorityRevisionVerified,
    ];
    for (index, level) in levels.iter().enumerate() {
        assert_eq!(
            level.is_commit_authoritative(),
            *level == AuthorityProvenanceLevel::CurrentAuthorityRevisionVerified,
            "level {index}"
        );
    }
    assert!(levels.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn caller_supplied_snapshot_is_untrusted() {
    // AS-01: a self-built snapshot is material, not authority.
    let snapshot = active_snapshot();
    let level = TestAuthoritySourceRegistry::classify_caller_snapshot(&snapshot);
    assert_eq!(level, AuthorityProvenanceLevel::SnapshotSelfConsistent);
    assert!(!level.is_commit_authoritative());
    let empty = AuthoritySnapshot::new(1);
    assert_eq!(
        TestAuthoritySourceRegistry::classify_caller_snapshot(&empty),
        AuthorityProvenanceLevel::CallerSuppliedSnapshot
    );
}

#[test]
fn unregistered_snapshot_cannot_get_a_handle() {
    // AS-03 / TBV-003.
    let source = TestAuthoritySourceRegistry::new("empty");
    let error = source.issue_handle(None).unwrap_err();
    assert_eq!(error.code(), "TBV-003");
    assert_eq!(source.current_revision().raw(), 0);
}

#[test]
fn publish_and_current_handle_resolve_the_trusted_snapshot() {
    let mut source = TestAuthoritySourceRegistry::new("happy");
    source.publish(active_snapshot());
    assert_eq!(source.current_revision().raw(), 1);
    let handle = source.issue_handle(None).unwrap();
    assert_eq!(
        handle.provenance(),
        af_audit_runtime::authority_source::TEST_ONLY_AUTHORITY_SOURCE
    );
    let snapshot = source.resolve_current(&handle).unwrap();
    assert_eq!(snapshot.revision, 1);
    assert_eq!(snapshot.object_count(), 1);
}

#[test]
fn stale_handle_after_republish_is_rejected() {
    // AS-04/AS-05: an old handle cannot bypass a later revocation.
    let mut source = TestAuthoritySourceRegistry::new("stale");
    source.publish(active_snapshot());
    let old_handle = source.issue_handle(None).unwrap();
    source.publish(revoked_snapshot());
    assert_eq!(source.current_revision().raw(), 2);
    let error = source.resolve_current(&old_handle).unwrap_err();
    assert_eq!(error.code(), "TBV-005");
    // A fresh handle resolves the revoked current snapshot.
    let fresh = source.issue_handle(None).unwrap();
    let snapshot = source.resolve_current(&fresh).unwrap();
    assert_eq!(snapshot.revision, 2);
}

#[test]
fn foreign_registry_handle_is_rejected() {
    // AS-09 / TBV-006.
    let mut registry_a = TestAuthoritySourceRegistry::new("a");
    registry_a.publish(active_snapshot());
    let registry_b = TestAuthoritySourceRegistry::new("b");
    let handle_a = registry_a.issue_handle(None).unwrap();
    let error = registry_b.resolve_current(&handle_a).unwrap_err();
    assert_eq!(error.code(), "TBV-006");
}

#[test]
fn production_authority_root_is_unreachable() {
    // AS-07 / TBV-007: no production value can be constructed.
    let error = ProductionAuthorityRoot::claim().unwrap_err();
    assert_eq!(error.code(), "TBV-007");
}

#[test]
fn store_binding_mismatch_is_rejected() {
    // AS-11 / TBV-010.
    let mut source = TestAuthoritySourceRegistry::new("store-bound");
    source.bind_store_instance("instance-1");
    source.publish(active_snapshot());
    let handle = source.issue_handle(Some("instance-1")).unwrap();
    source
        .verify_store_binding(&handle, "instance-2")
        .unwrap_err();
    source
        .verify_store_binding(&handle, "instance-1")
        .expect("matching binding must pass");
    // An unbound store cannot be named on issuance either.
    let foreign = source.issue_handle(Some("instance-x")).unwrap_err();
    assert_eq!(foreign.code(), "TBV-010");
}

#[test]
fn untrusted_binding_fails_the_source_guard_even_when_self_consistent() {
    // AS-01/AS-02: matching self-made fields do not make authority.
    let (registry, context, _token, _store) = common::owned_store_with_token("p27-guard");
    let mut source = TestAuthoritySourceRegistry::new("guard-source");
    source.bind_store_instance(context.instance_identity_hex());
    source.publish(active_snapshot());
    let handle = source
        .issue_handle(Some(context.instance_identity_hex()))
        .unwrap();
    // The untrusted binding is internally consistent but carries caller
    // provenance, so verify_source rejects it before the ECV checks run.
    let grant =
        GrantAuthorityBinding::untrusted_caller_supplied("EffectGrant", "g1", 7, "scope-1", 1);
    let expectation = CommitAuthorityExpectation::for_context(
        &registry,
        &context,
        "run-h",
        1,
        "action-p27",
        "a".repeat(64).as_str(),
        "proof-1",
        "policy/p1",
        0,
        grant,
    );
    let error = CommitAuthorityGuard::verify_source(&source, &handle, &expectation).unwrap_err();
    assert_eq!(error.code(), "TBV-001");
}

#[test]
fn trusted_binding_passes_the_source_guard() {
    let (registry, context, _token, _store) = common::owned_store_with_token("p27-guard-ok");
    let mut source = TestAuthoritySourceRegistry::new("guard-source-ok");
    source.bind_store_instance(context.instance_identity_hex());
    source.publish(active_snapshot());
    let handle = source
        .issue_handle(Some(context.instance_identity_hex()))
        .unwrap();
    let grant =
        GrantAuthorityBinding::for_trusted_source(&handle, "EffectGrant", "g1", 7, "scope-1");
    let expectation = CommitAuthorityExpectation::for_context(
        &registry,
        &context,
        "run-h",
        1,
        "action-p27-ok",
        "a".repeat(64).as_str(),
        "proof-1",
        "policy/p1",
        0,
        grant,
    );
    let snapshot = CommitAuthorityGuard::verify_source(&source, &handle, &expectation).unwrap();
    assert_eq!(snapshot.object_count(), 1);
}

#[test]
fn binding_revision_self_bump_diverges_from_the_current_source() {
    // AS-08/AS-10: a caller revision number cannot follow the source.
    let (registry, context, _token, _store) = common::owned_store_with_token("p27-rev");
    let mut source = TestAuthoritySourceRegistry::new("rev-source");
    source.bind_store_instance(context.instance_identity_hex());
    source.publish(active_snapshot());
    let handle = source
        .issue_handle(Some(context.instance_identity_hex()))
        .unwrap();
    // The trusted constructor pins the revision to the handle; a binding
    // claiming a newer revision can only be built through the untrusted path.
    let bumped =
        GrantAuthorityBinding::untrusted_caller_supplied("EffectGrant", "g1", 7, "scope-1", 99);
    assert_eq!(bumped.snapshot_revision(), 99);
    let expectation = CommitAuthorityExpectation::for_context(
        &registry,
        &context,
        "run-h",
        1,
        "action-rev",
        "a".repeat(64).as_str(),
        "proof-1",
        "policy/p1",
        0,
        bumped,
    );
    let error = CommitAuthorityGuard::verify_source(&source, &handle, &expectation).unwrap_err();
    assert!(
        matches!(
            error,
            TrustedBoundaryError::CallerSuppliedSnapshotNotTrusted { .. }
                | TrustedBoundaryError::CurrentRevisionAdvanced { .. }
        ),
        "unexpected code {}",
        error.code()
    );
}
