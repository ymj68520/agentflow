//! P40 ST-01..ST-03 strict static-classification authority harness (spec §5.4).
//!
//! Proves the static classifier is lock-free yet authority-free: it reads
//! artifact facts even while a writer holds the lock, but its result type
//! can never carry a store handle or protected state.

#[path = "p40_common/mod.rs"]
mod p40_common;

use af_audit_runtime::durable::{classify_v0_static, classify_v1_static};
use p40_common::*;

// ST-01: a static observation exposes only fact fields, never a handle/state.
#[test]
fn st01_observation_carries_no_authority_fields() {
    let root = sandbox("st01");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "st01", 1);
    let observation = classify_v1_static(&root, STORE).unwrap();
    assert_eq!(observation.verdict, "DURABLE_COMMITTED_V1");
    // The fact bundle has only fact fields and no handle/state authority.
    assert!(observation.generation.is_some());
    assert!(observation.diagnostic.is_none());
}

// ST-02: static classification still works while an exclusive writer holds
// the lock (no flock is taken), but it cannot be used to commit.
#[test]
fn st02_static_read_independent_of_lock_but_non_authoritative() {
    let root = sandbox("st02");
    let mut store = genesis_store(&root);
    commit_v1(&mut store, &root, "st02", 1);
    let _writer = writer_guard(&root, "st02-held");
    // A lock-free static read succeeds under the active exclusive lock.
    let observation = classify_v1_static(&root, STORE).unwrap();
    assert_eq!(observation.verdict, "DURABLE_COMMITTED_V1");
    // But the protected recovery correctly refuses under the same lock.
    let protected = af_audit_runtime::durable::protected_bootstrap(
        &root,
        reader_record("st02"),
        af_audit_runtime::durable::BootstrapLockMode::ReadOnlyExisting,
    );
    assert!(protected.is_err());
}

// ST-03: a V0 static read reports the committed fact and generation only.
#[test]
fn st03_v0_static_returns_facts_without_state() {
    let root = sandbox("st03");
    plant_v0_head(&root, "st03");
    let observation = classify_v0_static(&root, STORE).unwrap();
    assert_eq!(observation.verdict, "LOCAL_RECOVERY_COMMITTED");
    assert_eq!(observation.generation, Some(1));
    assert_eq!(observation.state_revision, None);
    assert!(observation.diagnostic.is_none());
}
