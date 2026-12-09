//! P41 genesis entry audit and the eight GAP-P41 executable counterexamples
//! (AF-PHASE-P41-EXECUTION@1 §4.4). Each gap starts SUSPECTED and is resolved
//! here by source structure plus a runtime assertion; none is assumed closed.

mod p41_common;

use af_audit_runtime::durable::genesis::{
    GenesisConflictVerdict, GenesisLockGuard, ObservedStoreHint, admit_fresh_genesis,
    classify_conflict, inspect_materials,
};
use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use p41_common::*;

/// GAP-P41-01: an empty observational hint must never grant genesis authority.
#[test]
fn gap01_empty_observation_is_not_genesis_authority() {
    let root = fresh_sandbox("gap01");
    let observed = inspect_materials(&root, OWNER).expect("inspect");
    let hint = observed.hint();
    assert_eq!(hint, ObservedStoreHint::EmptyNoPointer);
    // Structural: the hint type has no constructor that mints an admission.
    assert!(!hint.grants_genesis_authority());
    for variant in [
        ObservedStoreHint::EmptyNoPointer,
        ObservedStoreHint::PreparedOnly,
        ObservedStoreHint::LockObjectOnly,
        ObservedStoreHint::ReadyForProtectedBootstrap,
        ObservedStoreHint::LockObjectMissing,
        ObservedStoreHint::SnapshotCorrupted,
        ObservedStoreHint::UnknownMaterial,
    ] {
        assert!(!variant.grants_genesis_authority());
    }
    // Runtime: a fresh namespace still requires an explicit provenance request
    // through the gate; the observation alone returns no admission.
    let conflict = classify_conflict(&observed, &request("gap01")).expect("conflict");
    assert_eq!(conflict, GenesisConflictVerdict::NoConflictFresh);
}

/// GAP-P41-02: two initializers cannot establish two distinct lock domains for
/// one namespace; O_EXCL plus the held exclusive flock exclude the loser.
#[test]
fn gap02_concurrent_initializers_cannot_split_lock_domain() {
    let root = admitted_sandbox("gap02");
    let first = GenesisLockGuard::establish(&root, writer_record("gap02-a"))
        .expect("first initializer establishes the domain");
    assert_eq!(first.establishment().as_str(), "GENESIS_LOCK_CREATED");
    // A second initializer on the same namespace cannot create a second object
    // and cannot take the held flock.
    let err = GenesisLockGuard::establish(&root, writer_record("gap02-b"))
        .expect_err("second initializer is excluded");
    assert_eq!(err.code(), GNV::ConcurrentInitializerExcluded.code());
    // The single stable object is retained, not unlinked.
    assert!(root.join(LOCK_NAME).exists());
}

/// GAP-P41-03: an interrupted initialization (orphan lock) is not a fresh store.
#[test]
fn gap03_partial_store_is_not_rebuilt_as_fresh() {
    let root = admitted_sandbox("gap03");
    plant_orphan_lock(&root);
    let err = admit_fresh_genesis(&root, &request("gap03"), writer_record("gap03"))
        .expect_err("orphan lock blocks a fresh claim");
    assert_eq!(err.code(), GNV::PartialGenesisNotFresh.code());
}

/// GAP-P41-04: an owner marker alone is not authority; identity binding happens
/// inside the locked publication, not from a pre-existing marker.
#[test]
fn gap04_owner_marker_is_not_initialization_authority() {
    let root = fresh_sandbox("gap04");
    plant_foreign_owner(&root);
    let err = admit_fresh_genesis(&root, &request("gap04"), writer_record("gap04"))
        .expect_err("foreign owner marker rejected");
    assert_eq!(err.code(), GNV::ForeignOwnerMarkerRejected.code());
    // The standalone inference guard pins the owner-marker non-authority.
    assert_eq!(
        af_audit_runtime::durable::genesis::recovery::reject_owner_marker_as_authority().code(),
        GNV::OwnerMarkerNotAuthority.code()
    );
}

/// GAP-P41-05: protected initial state cannot be obtained without a complete
/// genesis; an injected fault leaves no receipt and no committed pointer.
#[test]
fn gap05_no_protected_state_without_completed_genesis() {
    let root = admitted_sandbox("gap05");
    let outcome = af_audit_runtime::durable::genesis::initialize_store_genesis(
        &root,
        &request("gap05"),
        writer_record("gap05"),
        Some(af_audit_runtime::durable::genesis::GenesisFaultPoint::BeforePointerPublication),
    );
    assert!(outcome.result.is_err(), "fault fails closed");
    assert!(!root.join(POINTER).exists(), "no pointer is published");
    assert_eq!(
        outcome.result.unwrap_err().code(),
        GNV::PointerPublicationFailed.code()
    );
}

/// GAP-P41-06: after a completed genesis, a second genesis request cannot
/// create a second logical store in the same namespace.
#[test]
fn gap06_ack_or_retry_cannot_create_duplicate_genesis() {
    let root = admitted_sandbox("gap06");
    let receipt = initialize("gap06", &root);
    assert_eq!(receipt.generation(), 1);
    // A different request targeting the same committed store is rejected.
    let mut second = request("gap06");
    second.test_run_id = "gap06-retry".to_string();
    let err = admit_fresh_genesis(&root, &second, writer_record("gap06-retry"))
        .expect_err("committed store refuses re-initialization");
    assert_eq!(err.code(), GNV::DifferentRequestSameStoreConflict.code());
}

/// GAP-P41-07: replacing the lock object is detected; the system never silently
/// recreates another authority domain over a changed inode.
#[test]
fn gap07_lock_replacement_is_detected_not_recreated() {
    let root = admitted_sandbox("gap07");
    let guard =
        GenesisLockGuard::establish(&root, writer_record("gap07")).expect("domain established");
    let original_inode = guard.identity().inode();
    // Simulate a same-UID cooperator unlinking and recreating the lock path
    // with malformed ownership content. ext4 may reuse a freshly freed inode,
    // so across a dropped guard the durable check is ownership-record
    // validation, not inode novelty; inode drift under a *held* guard is
    // caught separately by revalidate_identity (LK-10).
    drop(guard);
    let _ = std::fs::remove_file(root.join(LOCK_NAME));
    std::fs::write(root.join(LOCK_NAME), b"replaced").expect("recreate lock");
    // A new guard validates the reused object's ownership record and fails on
    // the malformed replacement rather than adopting or overwriting it.
    let err = GenesisLockGuard::establish(&root, writer_record("gap07b"))
        .expect_err("malformed replacement is not adopted");
    assert_eq!(err.code(), GNV::LockObjectReuseIdentityMismatch.code());
    assert_ne!(original_inode, 0);
}

/// GAP-P41-08: historical V0/V1 recovery cannot be promoted into genesis
/// authority; an existing committed head is refused by the fresh gate.
#[test]
fn gap08_legacy_recovery_cannot_authorize_genesis() {
    let root = admitted_sandbox("gap08");
    // A committed pointer means an existing store, never a fresh namespace.
    std::fs::write(root.join(POINTER), format!("{STORE}\n1\n")).expect("pointer");
    plant_orphan_lock(&root);
    let err = admit_fresh_genesis(&root, &request("gap08"), writer_record("gap08"))
        .expect_err("legacy committed store cannot be re-genesis'd");
    assert_eq!(err.code(), GNV::DifferentRequestSameStoreConflict.code());
}

/// The happy path proves one coherent publication: marker, lock, generation-1
/// and pointer all land under one genesis receipt.
#[test]
fn happy_path_publishes_one_coherent_genesis() {
    let root = fresh_sandbox("happy");
    let admission = admit("happy", &root);
    assert_eq!(
        admission.lock_establishment().as_str(),
        "GENESIS_LOCK_CREATED"
    );
    let receipt = admission.publish(None).expect("genesis published");
    assert_eq!(receipt.generation(), 1);
    assert_eq!(receipt.state_revision(), 1);
    assert_eq!(receipt.ack_stage(), "GENESIS_ACK_RETURNED");
    assert!(root.join(POINTER).exists());
    assert!(root.join(GEN_DIR).join("gen-1.snap").exists());
    assert!(root.join(LOCK_NAME).exists(), "lock object retained");
    assert_eq!(
        std::fs::read_to_string(root.join(OWNER_MARKER)).expect("marker"),
        OWNER
    );
    // The published generation-1 binds the genesis request identity.
    assert_eq!(receipt.request_identity().len(), 64);
    assert_eq!(receipt.genesis_identity().len(), 64);
}
