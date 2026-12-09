//! P22 store-scoped permit consumption tests (INV-P22-02).
//!
//! Verifies that permits are bound to their issuing state owner,
//! foreign stores reject them, and double consumption is impossible.

mod common;

use af_audit_runtime::admission::{
    ActionTransitionStore, AdmissionStoreIdentity, consume_permit_for_start,
};
use af_audit_runtime::closure::ConsumptionLedger;
use af_audit_runtime::enforcement::bind_store_ownership;
use af_audit_runtime::store_authority::{
    StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
};

#[test]
fn foreign_store_rejects_permit_from_another_owner() {
    let mut fixture_a = common::AdmissionFixture::new("action-foreign");
    let permit = fixture_a.issue_permit();
    let context = common::proof_context("action-foreign");
    let identity = af_audit_runtime::action::ProtectedActionIdentity::new("action-foreign", "d1");

    // An independent store with a different identity must reject the permit.
    // It is a *bound* store under its own registry ownership, so the rejection
    // is the P22 label/owner mismatch (CPC-006), not the P24 unbound guard.
    let mut foreign_store =
        ActionTransitionStore::with_identity(AdmissionStoreIdentity::new("foreign-store-b"));
    let foreign_instance = StoreInstanceIdentity::new("foreign-store-b", "foreign-disc");
    let mut foreign_registry = TestStoreAuthorityRegistry::new();
    foreign_registry
        .register(&foreign_instance, StoreGeneration::initial())
        .unwrap();
    let foreign_token = foreign_registry
        .issue_ownership_token(&foreign_instance, StoreGeneration::initial(), 2)
        .unwrap();
    bind_store_ownership(&mut foreign_store, &foreign_token);
    let error =
        consume_permit_for_start(&permit, &identity, &context, &mut foreign_store).unwrap_err();
    assert_eq!(error.code(), "MGV-002");
    // The detail carries the CPC-006 foreign-store marker.
    assert!(error.to_string().contains("CPC-006"));
}

#[test]
fn same_action_id_in_two_named_stores_keeps_independent_tracks() {
    let store_a = ActionTransitionStore::with_identity(AdmissionStoreIdentity::new("store-a"));
    let store_b = ActionTransitionStore::with_identity(AdmissionStoreIdentity::new("store-b"));
    assert_ne!(store_a.identity(), store_b.identity());
    // Independent stores start empty regardless of action id naming.
    assert!(store_a.is_empty());
    assert!(store_b.is_empty());
    // A permit's store identity is observable and distinguishes owners.
    let mut fixture = common::AdmissionFixture::new("action-shared");
    let permit = fixture.issue_permit();
    assert_eq!(
        permit.store_identity(),
        fixture.store.identity(),
        "permit binds to its issuing store owner"
    );
}

#[test]
fn consumption_ledger_rejects_foreign_store_and_double_use() {
    let mut ledger = ConsumptionLedger::new();
    // Foreign store presentation.
    let foreign = ledger.consume("store-b", "permit-1", "store-a");
    assert_eq!(foreign.unwrap_err().code(), "CPC-006");
    // Correct store consumes once.
    ledger.consume("store-a", "permit-1", "store-a").unwrap();
    assert!(ledger.is_consumed("permit-1"));
    // A second consumer (even the same store) is rejected.
    let double = ledger.consume("store-a", "permit-1", "store-a");
    assert_eq!(double.unwrap_err().code(), "CPC-007");
}

#[test]
fn two_consumers_competing_for_one_permit_have_single_winner() {
    let mut fixture = common::AdmissionFixture::new("action-compete");
    let (permit, context) = fixture.permit_and_context();
    let identity = af_audit_runtime::action::ProtectedActionIdentity::new("action-compete", "d1");

    // First consume succeeds and advances the CAS version.
    let state = consume_permit_for_start(&permit, &identity, &context, &mut fixture.store).unwrap();
    assert_eq!(
        state,
        af_audit_runtime::admission::TransitionState::InvocationStarted
    );
    // Second consume of the same permit is rejected (MGV-005).
    let error =
        consume_permit_for_start(&permit, &identity, &context, &mut fixture.store).unwrap_err();
    assert_eq!(error.code(), "MGV-005");
}

#[test]
fn permit_context_modification_is_rejected() {
    let mut fixture = common::AdmissionFixture::new("action-ctx");
    let permit = fixture.issue_permit();
    let identity = af_audit_runtime::action::ProtectedActionIdentity::new("action-ctx", "d1");
    let mut altered = common::proof_context("action-ctx");
    altered.run_id = "run-other".to_string();
    let error =
        consume_permit_for_start(&permit, &identity, &altered, &mut fixture.store).unwrap_err();
    assert_eq!(error.code(), "MGV-004");
}

#[test]
fn stale_cas_version_is_rejected_on_the_store() {
    use af_audit_runtime::admission::{TransitionRecord, TransitionState};
    let (_, _, mut store) = common::owned_store("stale-cas");
    let record = |version: u64| TransitionRecord {
        action_id: "a".to_string(),
        state: TransitionState::AdmissionGranted,
        cas_version: version,
        authority_revision: 7,
        owner_generation: 2,
        permit_id: Some("p".to_string()),
        proof_id: "proof".to_string(),
        commit_generation: Some(1),
    };
    store.cas("a", 0, record(1)).unwrap();
    // A stale expected version loses the compare.
    let error = store.cas("a", 0, record(1)).unwrap_err();
    assert_eq!(error.code(), "MGV-009");
    // The correct successor version succeeds.
    store.cas("a", 1, record(2)).unwrap();
    assert_eq!(store.record("a").unwrap().cas_version, 2);
    assert_eq!(store.conflict_count(), 1);
}

#[test]
fn store_identity_is_deterministic_not_random() {
    let first = AdmissionStoreIdentity::new("stable-label");
    let second = AdmissionStoreIdentity::new("stable-label");
    assert_eq!(first, second);
    assert_eq!(first.to_string(), "stable-label");
    let different = AdmissionStoreIdentity::new("other-label");
    assert_ne!(first, different);
}
