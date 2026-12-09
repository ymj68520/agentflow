//! P26 mandatory execution closure tests (INV-P26-01..04): prove that no
//! release-reachable protected commit can bypass freshness, the single
//! repair transaction path or canonical commitment enforcement.

mod common;

use af_audit_runtime::admission::{ActionTransitionStore, AdmissionStoreIdentity};
use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::enforcement::bind_store_ownership;
use af_audit_runtime::freshness::{
    CommitAuthorityExpectation, CommitAuthorityGuard, GrantAuthorityBinding,
};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::store_authority::{
    StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
};

fn active_grant() -> AuthorityObject {
    AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "p26-closure".to_string(),
        revision: 7,
        material_digest_hex: "g1".to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    }
}

fn grant_binding() -> GrantAuthorityBinding {
    // P27: sealed; the P26 guard tests use the explicit untrusted material,
    // while trusted-provenance coverage lives in trusted_authority.rs.
    GrantAuthorityBinding::untrusted_caller_supplied("EffectGrant", "g1", 7, "scope-1", 1)
}

/// INV-P26-01: the request type carries a mandatory expectation; there is
/// no `None` field a caller can exploit to skip commit-time validation.
#[test]
fn freshness_field_is_mandatory_in_the_request_type() {
    // Compile-time closure: AdmissionTransactionRequest.freshness is
    // `&CommitAuthorityExpectation`, not `Option<_>`. Assert the guard also
    // rejects when the snapshot lacks the bound grant at runtime.
    let identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, "p26-mandatory");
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
    let expectation = CommitAuthorityExpectation::for_context(
        &registry,
        &context,
        "run-h",
        1,
        "action-p26",
        "a".repeat(64).as_str(),
        "proof-1",
        "policy/p1",
        0,
        grant_binding(),
    );
    let empty = AuthoritySnapshot::new(1);
    let error =
        CommitAuthorityGuard::check(&registry, &store, &expectation, 2, &empty).unwrap_err();
    assert_eq!(error.code(), "ECV-007");
}

/// INV-P26-01: a live active grant and matching revisions pass the full
/// commit-time check, proving the mandatory path is usable.
#[test]
fn mandatory_freshness_path_succeeds_with_live_grant() {
    let identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, "p26-happy");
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
    let expectation = CommitAuthorityExpectation::for_context(
        &registry,
        &context,
        "run-h",
        1,
        "action-happy",
        "a".repeat(64).as_str(),
        "proof-1",
        "policy/p1",
        0,
        grant_binding(),
    );
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(active_grant());
    let verdict =
        CommitAuthorityGuard::check(&registry, &store, &expectation, 2, &snapshot).unwrap();
    assert_eq!(verdict.observed.grant_state, AuthorityObjectState::Active);
}

/// INV-P26-03: every legal append identity seals through the validated
/// type; illegal raw material cannot even reach a canonical key.
#[test]
fn raw_illegal_identity_cannot_reach_canonical_commitment() {
    for raw in ["", "with space", "tab\tx", "non-ascii-ä", &"a".repeat(257)] {
        let error = ValidatedAppendIdentity::new(raw).unwrap_err();
        assert_eq!(error.code(), "FTV-016");
    }
    // A legal identity still seals and round-trips.
    let sealed = ValidatedAppendIdentity::new("append:with:colon").unwrap();
    assert_eq!(sealed.as_str(), "append:with:colon");
}

/// INV-P26-04: a revoked grant observed at commit fails closed with a
/// distinct ECV-008 diagnostic, independent of store-revision checks.
#[test]
fn grant_revocation_is_observable_at_commit_not_just_simulated() {
    let identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, "p26-revoke");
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
    let expectation = CommitAuthorityExpectation::for_context(
        &registry,
        &context,
        "run-h",
        1,
        "action-revoke",
        "a".repeat(64).as_str(),
        "proof-1",
        "policy/p1",
        0,
        grant_binding(),
    );
    let mut revoked_snapshot = AuthoritySnapshot::new(1);
    let mut revoked = active_grant();
    revoked.state = AuthorityObjectState::Revoked;
    revoked_snapshot.register(revoked);
    let error = CommitAuthorityGuard::check(&registry, &store, &expectation, 2, &revoked_snapshot)
        .unwrap_err();
    assert_eq!(error.code(), "ECV-008");
}

/// ECV vocabulary covers 24 stable codes in the documented ranges.
#[test]
fn ecv_vocabulary_endpoints_are_stable() {
    let first = af_audit_runtime::ecv::ExecutionClosureError::MissingCommitFreshness {
        detail: String::new(),
    };
    let last = af_audit_runtime::ecv::ExecutionClosureError::ReleaseGateIncorrectlyOpened {
        detail: String::new(),
    };
    assert_eq!(first.code(), "ECV-001");
    assert_eq!(last.code(), "ECV-024");
}

/// P26 fault and threat matrix dimensions are fixed.
#[test]
fn p26_matrices_have_stable_dimensions_and_ecv_diagnostics() {
    let faults = af_audit_runtime::p26_matrix::p26_fault_matrix();
    let threats = af_audit_runtime::p26_matrix::p26_threat_matrix();
    assert_eq!(faults.len(), 24);
    assert_eq!(threats.len(), 16);
    assert!(
        faults
            .iter()
            .all(|row| row.expected_diagnostic.starts_with("ECV-"))
    );
    let ids: std::collections::BTreeSet<&str> = faults.iter().map(|row| row.fault_id).collect();
    assert_eq!(ids.len(), 24);
}
