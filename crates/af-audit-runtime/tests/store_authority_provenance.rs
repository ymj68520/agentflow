//! P23 store authority provenance tests (INV-P23-01/02).
//!
//! Verifies that identical labels never imply shared authority, store
//! generations fence stale permits, and the test registry cannot issue
//! production trust.

use af_audit_runtime::sav::StoreAuthorityError;
use af_audit_runtime::store_authority::{
    RecoveryEvidenceLevel, StoreGeneration, StoreInstanceIdentity, StoreLifecycleState,
    StoreTrustLevel, TestStoreAuthorityRegistry,
};

#[test]
fn same_label_distinct_instances_are_not_same_authority() {
    // SI-01/SI-03: two stores with the same logical label get distinct
    // physical identities when their discriminators differ.
    let a = StoreInstanceIdentity::new("shared-label", "instance-a");
    let b = StoreInstanceIdentity::new("shared-label", "instance-b");
    assert_ne!(a.physical_identity_hex(), b.physical_identity_hex());
    assert_eq!(a.logical_label(), b.logical_label());
    // Identity is deterministic and full-width.
    assert_eq!(a.physical_identity_hex().len(), 64);
    let a_again = StoreInstanceIdentity::new("shared-label", "instance-a");
    assert_eq!(a, a_again, "same inputs are deterministic");
}

#[test]
fn registry_resolves_only_registered_instances() {
    let mut registry = TestStoreAuthorityRegistry::new();
    let instance = StoreInstanceIdentity::new("label", "inst-1");
    // SI-07: an unregistered instance only reaches instance-identified.
    let unresolved = registry.resolve(&instance, StoreGeneration::initial());
    assert_eq!(unresolved.level(), StoreTrustLevel::InstanceIdentified);
    assert_eq!(unresolved.error_code(), Some("SAV-002"));

    registry
        .register(&instance, StoreGeneration::initial())
        .unwrap();
    let resolved = registry.resolve(&instance, StoreGeneration::initial());
    assert_eq!(
        resolved.level(),
        StoreTrustLevel::AuthorityAndGenerationVerified
    );
    assert!(resolved.error_code().is_none());
    assert!(resolved.level().is_ownership_verified());
}

#[test]
fn stale_generation_is_rejected_sav_004() {
    // SI-09: a generation mismatch fences the permit context.
    let mut registry = TestStoreAuthorityRegistry::new();
    let instance = StoreInstanceIdentity::new("label", "inst-g");
    registry
        .register(&instance, StoreGeneration::initial())
        .unwrap();
    let next = StoreGeneration::initial().advance();
    let stale = registry.resolve(&instance, next);
    assert_eq!(stale.error_code(), Some("SAV-004"));
    assert!(!stale.level().is_ownership_verified());
}

#[test]
fn generation_advance_is_monotonic_and_regression_fails() {
    let mut registry = TestStoreAuthorityRegistry::new();
    let instance = StoreInstanceIdentity::new("label", "inst-m");
    registry
        .register(&instance, StoreGeneration::from_raw(3))
        .unwrap();
    // A regressing generation is rejected.
    let error = registry
        .register(&instance, StoreGeneration::from_raw(2))
        .unwrap_err();
    assert_eq!(error.code(), "SAV-004");
    // Advancing succeeds (handoff).
    registry
        .register(&instance, StoreGeneration::from_raw(4))
        .unwrap();
    assert_eq!(registry.len(), 1, "same instance stays one binding");
}

#[test]
fn label_only_never_reaches_ownership_verified() {
    // SI-01: constructing a label is not authority.
    let instance = StoreInstanceIdentity::new("any-label", "any-disc");
    let registry = TestStoreAuthorityRegistry::new();
    let verdict = registry.resolve(&instance, StoreGeneration::initial());
    assert!(!verdict.level().is_ownership_verified());
    // Production level is structurally unreachable.
    assert_eq!(
        TestStoreAuthorityRegistry::production_level(),
        StoreTrustLevel::ProductionBlocked
    );
}

#[test]
fn two_instances_same_label_register_independently() {
    // SI-06: identical action/label context does not unify ownership.
    let mut registry = TestStoreAuthorityRegistry::new();
    let a = StoreInstanceIdentity::new("label", "inst-a");
    let b = StoreInstanceIdentity::new("label", "inst-b");
    registry.register(&a, StoreGeneration::initial()).unwrap();
    registry.register(&b, StoreGeneration::initial()).unwrap();
    assert_eq!(registry.len(), 2);
    // B's registration does not authorize A at a new generation.
    let verdict = registry.resolve(&a, StoreGeneration::from_raw(2));
    assert_eq!(verdict.error_code(), Some("SAV-004"));
}

#[test]
fn lifecycle_and_recovery_levels_are_distinct_tokens() {
    let lifecycle: Vec<&str> = [
        StoreLifecycleState::Created,
        StoreLifecycleState::AuthorityBound,
        StoreLifecycleState::Active,
        StoreLifecycleState::HandoffPrepared,
        StoreLifecycleState::OwnerChanged,
        StoreLifecycleState::Recovering,
        StoreLifecycleState::Recovered,
        StoreLifecycleState::Retired,
    ]
    .iter()
    .map(|state| state.as_str())
    .collect();
    assert_eq!(lifecycle.len(), 8);
    let unique: std::collections::BTreeSet<&str> = lifecycle.iter().copied().collect();
    assert_eq!(unique.len(), 8);
    // Durable recovery remains blocked.
    assert_eq!(
        RecoveryEvidenceLevel::DurableRecoveryBlocked.as_str(),
        "DURABLE_RECOVERY_STATE_VERIFIED_BLOCKED"
    );
}

#[test]
fn store_generation_is_a_distinct_monotonic_type() {
    // StoreGeneration is its own newtype; it can never be confused with
    // execution epoch or run owner generation at the type level.
    let generation = StoreGeneration::from_raw(2);
    assert_eq!(generation.raw(), 2);
    assert_eq!(StoreGeneration::initial().raw(), 1);
    assert_eq!(generation.advance().raw(), 3);
}

#[test]
fn error_vocabulary_is_stable_sav() {
    let errors = [
        StoreAuthorityError::LabelImpersonatesAuthority {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    assert_eq!(errors[0], "SAV-001");
    assert_eq!(errors[1], "SAV-024");
}
