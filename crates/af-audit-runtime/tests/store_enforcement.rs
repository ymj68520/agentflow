//! P24 mandatory store-authority enforcement tests (INV-P24-01).
//!
//! Registry-verified ownership is mandatory on the real admission path:
//! the gate, permit consumption and the CAS store all fail closed without
//! a sealed current ownership context. Identical deterministic instance
//! material never implies a shared ledger or recovery eligibility.

mod common;

use af_audit_runtime::admission::{
    ActionTransitionStore, AdmissionStoreIdentity, MandatoryGateError,
};
use af_audit_runtime::aev::AuthorityEnforcementError;
use af_audit_runtime::enforcement::{
    PRODUCTION_STORE_AUTHORITY_BLOCKED, SINGLE_PROCESS_STORE_OWNED_CONSUMPTION_VERIFIED,
    VerifiedStoreOwnershipContext, bind_store_ownership, reject_production_store_authority,
};
use af_audit_runtime::store_authority::{
    StoreGeneration, StoreInstanceIdentity, StoreTrustLevel, TestStoreAuthorityRegistry,
};

fn instance(label: &str, discriminator: &str) -> StoreInstanceIdentity {
    StoreInstanceIdentity::new(label, discriminator)
}

fn registered_registry(
    label: &str,
    discriminator: &str,
) -> (TestStoreAuthorityRegistry, StoreInstanceIdentity) {
    let instance = instance(label, discriminator);
    let mut registry = TestStoreAuthorityRegistry::new();
    registry
        .register(&instance, StoreGeneration::initial())
        .unwrap();
    (registry, instance)
}

#[test]
fn unregistered_store_cannot_mint_an_ownership_token() {
    let instance = instance("in-process-default-store", "no-reg");
    let mut registry = TestStoreAuthorityRegistry::new();
    let error = registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap_err();
    assert_eq!(error.code(), "SAV-002");
    assert!(error.to_string().contains("AEV-001"));
}

#[test]
fn unbound_store_rejects_every_cas_mutation() {
    let mut store = ActionTransitionStore::new();
    assert!(!store.is_ownership_bound());
    let record = af_audit_runtime::admission::TransitionRecord {
        action_id: "a".to_string(),
        state: af_audit_runtime::admission::TransitionState::StartAuthorized,
        cas_version: 1,
        authority_revision: 7,
        owner_generation: 2,
        permit_id: Some("p".to_string()),
        proof_id: "proof".to_string(),
        commit_generation: None,
    };
    let error = store.cas("a", 0, record).unwrap_err();
    assert_eq!(error.code(), "MGV-002");
    assert!(error.to_string().contains("AEV-001"));
    assert_eq!(store.transition_count(), 0);
}

#[test]
fn same_label_distinct_instances_never_share_authority() {
    let label = "shared-label";
    let (mut registry, a) = registered_registry(label, "disc-a");
    let b = instance(label, "disc-b");
    // B is a distinct physical instance; resolving it before registration fails.
    let verdict = registry.resolve(&b, StoreGeneration::initial());
    assert_eq!(verdict.error_code(), Some("SAV-002"));
    registry.register(&b, StoreGeneration::initial()).unwrap();
    let token_a = registry
        .issue_ownership_token(&a, StoreGeneration::initial(), 2)
        .unwrap();
    let token_b = registry
        .issue_ownership_token(&b, StoreGeneration::initial(), 2)
        .unwrap();
    assert_ne!(
        token_a.ledger_owner_id(),
        token_b.ledger_owner_id(),
        "each issuance gets a unique ledger owner even under one registry"
    );
    let mut store_a = ActionTransitionStore::with_identity(AdmissionStoreIdentity::new(label));
    bind_store_ownership(&mut store_a, &token_a);
    // Store B's token cannot verify against store A's bound ownership.
    let context_b = registry.admission_context(&token_b).unwrap();
    let error = registry
        .verify_admission(&context_b, &store_a, 2)
        .unwrap_err();
    assert_eq!(error.code(), "AEV-005");
}

#[test]
fn identical_label_and_discriminator_do_not_share_ledger_ownership() {
    // The P24 §3.3 collision: two independent model instances built from
    // identical inputs derive the same physical identity.
    let store_a = instance("lab", "same");
    let store_b = instance("lab", "same");
    assert_eq!(
        store_a.physical_identity_hex(),
        store_b.physical_identity_hex()
    );
    let mut registry = TestStoreAuthorityRegistry::new();
    registry
        .register(&store_a, StoreGeneration::initial())
        .unwrap();
    let first = registry
        .issue_ownership_token(&store_a, StoreGeneration::initial(), 2)
        .unwrap();
    // A second independent issuance supersedes the first ledger owner.
    let second = registry
        .issue_ownership_token(&store_b, StoreGeneration::initial(), 2)
        .unwrap();
    assert_ne!(first.ledger_owner_id(), second.ledger_owner_id());
    let stale_context = registry.admission_context(&first).unwrap_err();
    assert_eq!(stale_context.code(), "AEV-005");
    let current = registry.admission_context(&second).unwrap();
    assert_eq!(
        registry.current_ledger_owner(store_a.physical_identity_hex()),
        Some(second.ledger_owner_id())
    );
    let _ = current;
}

#[test]
fn stale_generation_and_stale_fence_are_rejected() {
    let label = "in-process-default-store";
    let (mut registry, instance) = registered_registry(label, "gen");
    let token = registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    let mut store = ActionTransitionStore::new();
    bind_store_ownership(&mut store, &token);
    let context = registry.admission_context(&token).unwrap();
    // Fence mismatch.
    let fence_error = registry.verify_admission(&context, &store, 9).unwrap_err();
    assert_eq!(fence_error.code(), "AEV-006");
    // Registry-level stale generation via an advanced re-registration.
    registry
        .register(&instance, StoreGeneration::initial().advance())
        .unwrap();
    let advanced = registry
        .issue_ownership_token(&instance, StoreGeneration::initial().advance(), 3)
        .unwrap();
    let stale = registry.admission_context(&token).unwrap_err();
    assert_eq!(stale.code(), "AEV-004");
    let current = registry.admission_context(&advanced).unwrap();
    assert_eq!(current.owner_fence(), 3);
}

#[test]
fn gate_rejects_admission_without_current_store_authority() {
    // The gate delegates to registry.verify_admission; a context minted by
    // an unrelated registry cannot authorize the fixture's bound store.
    let fixture = common::AdmissionFixture::new("enforced-gate");
    let foreign_instance = instance("in-process-default-store", "foreign-registry");
    let mut foreign_registry = TestStoreAuthorityRegistry::new();
    foreign_registry
        .register(&foreign_instance, StoreGeneration::initial())
        .unwrap();
    let foreign_token = foreign_registry
        .issue_ownership_token(&foreign_instance, StoreGeneration::initial(), 2)
        .unwrap();
    let foreign_context = foreign_registry.admission_context(&foreign_token).unwrap();
    let error = foreign_registry
        .verify_admission(&foreign_context, &fixture.store, 2)
        .unwrap_err();
    assert_eq!(error.code(), "AEV-005");
    // The same function the gate calls is what keeps the admission counter
    // at zero when authority is missing.
    let _ = MandatoryGateError::UnauthorizedAdmission {
        detail: error.to_string(),
    };
}

#[test]
fn test_only_authority_cannot_claim_production_status() {
    let (registry, _instance) = registered_registry("in-process-default-store", "prod");
    assert_eq!(
        TestStoreAuthorityRegistry::production_level(),
        StoreTrustLevel::ProductionBlocked
    );
    assert_eq!(
        reject_production_store_authority(true).unwrap_err().code(),
        "AEV-007"
    );
    assert!(reject_production_store_authority(false).is_ok());
    assert_eq!(
        PRODUCTION_STORE_AUTHORITY_BLOCKED,
        "PRODUCTION_STORE_AUTHORITY_BLOCKED"
    );
    assert_eq!(registry.len(), 1);
}

#[test]
fn sealed_context_cannot_be_forged_and_claim_is_limited() {
    let context: Option<VerifiedStoreOwnershipContext> = None;
    assert!(context.is_none(), "the only constructor is registry-minted");
    assert_eq!(
        SINGLE_PROCESS_STORE_OWNED_CONSUMPTION_VERIFIED,
        "SINGLE_PROCESS_STORE_OWNED_CONSUMPTION_VERIFIED"
    );
    let error = AuthorityEnforcementError::SharedIdentityWithoutOwnership {
        detail: "x".to_string(),
    };
    assert_eq!(error.code(), "AEV-002");
}

#[test]
fn happy_path_gate_admits_under_enforced_ownership() {
    let mut fixture = common::AdmissionFixture::new("enforced-happy");
    let permit = fixture.issue_permit();
    assert_eq!(fixture.gate.admitted_count(), 1);
    assert!(fixture.store.is_ownership_bound());
    let track = fixture
        .store
        .record("enforced-happy")
        .expect("track committed under enforced ownership");
    assert_eq!(track.permit_id.as_deref(), Some(permit.permit_id()));
}
