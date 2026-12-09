//! P41 genesis identity, replay and conflict (GI-01..GI-16,
//! AF-PHASE-P41-EXECUTION@1 §9). Same request + same material is idempotent;
//! same request + different material conflicts; a partial/legacy store is
//! never reinitialized.

mod p41_common;

use af_audit_runtime::durable::genesis::{
    GenesisFaultPoint, GenesisRequestIdentity, detect_binding_conflict, initialize_store_genesis,
    replay_genesis,
};
use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use p41_common::*;

/// GI-01: the first legal genesis succeeds and binds one identity.
#[test]
fn gi01_first_legal_genesis() {
    let root = admitted_sandbox("gi01");
    let receipt = initialize("gi01", &root);
    assert_eq!(receipt.generation(), 1);
    assert_eq!(receipt.request_identity().len(), 64);
}

/// GI-02/GI-15: the same request and material retried returns the same genesis
/// identity without creating a second generation.
#[test]
fn gi02_15_same_request_same_material_is_idempotent() {
    let root = admitted_sandbox("gi02");
    let first = initialize("gi02", &root);
    let req = request("gi02");
    let replay = replay_genesis(&root, &req).expect("idempotent replay");
    let second = replay.receipt.expect("receipt recovered");
    assert_eq!(replay.verdict, "GENESIS_IDEMPOTENT_REPLAY");
    assert_eq!(second.genesis_identity(), first.genesis_identity());
    assert_eq!(second.request_identity(), first.request_identity());
    assert_eq!(second.generation(), 1, "no new generation is created");
}

/// GI-03/GI-16: the same genesis slot with different material conflicts.
#[test]
fn gi03_16_same_slot_different_material_conflicts() {
    let original = request("gi03");
    let conflicting = request_with_material("gi03", "gi03|different-material");
    let err = detect_binding_conflict(&original, &conflicting)
        .expect_err("same slot, different material rejected");
    assert_eq!(err.code(), GNV::SameGenesisDifferentMaterialConflict.code());
    // And it cannot overwrite the committed genesis.
    let root = admitted_sandbox("gi03b");
    initialize("gi03b", &root);
    let outcome = replay_genesis(&root, &conflicting);
    assert_eq!(
        outcome.unwrap_err().code(),
        GNV::DifferentRequestSameStoreConflict.code()
    );
}

/// GI-04: a different request against an initialized store conflicts.
#[test]
fn gi04_different_request_same_store_conflicts() {
    let root = admitted_sandbox("gi04");
    initialize("gi04", &root);
    let mut other = request("gi04");
    other.test_run_id = "gi04-other-run".to_string();
    let err = replay_genesis(&root, &other).expect_err("foreign request conflicts");
    assert_eq!(err.code(), GNV::DifferentRequestSameStoreConflict.code());
}

/// GI-05: two concurrent initializers cannot both succeed.
#[test]
fn gi05_concurrent_initializers_excluded() {
    let root = admitted_sandbox("gi05");
    let first = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("gi05"),
        writer_record("gi05a"),
    )
    .expect("first initializer admitted");
    let second = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("gi05"),
        writer_record("gi05b"),
    );
    assert!(second.is_err(), "second initializer cannot be admitted");
    first.publish(None).expect("first completes the genesis");
}

/// GI-06: a foreign owner marker rejects the genesis.
#[test]
fn gi06_foreign_owner_marker_rejected() {
    let root = admitted_sandbox("gi06");
    plant_foreign_owner(&root);
    let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("gi06"),
        writer_record("gi06"),
    )
    .expect_err("foreign owner");
    assert_eq!(err.code(), GNV::ForeignOwnerMarkerRejected.code());
}

/// GI-07: the same store identity cannot be bound to a different lock inode;
/// inode drift under a held guard is a lock-domain failure.
#[test]
fn gi07_same_store_different_lock_inode_rejected() {
    let root = admitted_sandbox("gi07");
    let guard = af_audit_runtime::durable::genesis::GenesisLockGuard::establish(
        &root,
        writer_record("gi07"),
    )
    .expect("domain");
    let _ = std::fs::remove_file(root.join(LOCK_NAME));
    std::fs::write(root.join(LOCK_NAME), b"replacement").expect("replace");
    let err = guard.revalidate_identity().expect_err("inode drift");
    assert_eq!(err.code(), GNV::LockInodeMismatch.code());
}

/// GI-08: a genesis whose ACK is lost stays durable and replays identically.
#[test]
fn gi08_ack_lost_does_not_duplicate_genesis() {
    let root = admitted_sandbox("gi08");
    let outcome = initialize_store_genesis(
        &root,
        &request("gi08"),
        writer_record("gi08"),
        Some(GenesisFaultPoint::AfterSyncBeforeGenesisAck),
    );
    // The ACK is refused even though all durable work completed.
    assert_eq!(
        outcome.result.as_ref().unwrap_err().code(),
        GNV::GenesisAckBeforeSyncRejected.code()
    );
    assert!(
        root.join(POINTER).exists(),
        "the publication itself is durable"
    );
    // Replay returns the same genesis instead of creating a second one.
    let replay = replay_genesis(&root, &request("gi08")).expect("replay after ACK loss");
    assert_eq!(replay.verdict, "GENESIS_IDEMPOTENT_REPLAY");
    assert_eq!(replay.receipt.unwrap().generation(), 1);
}

/// GI-09: a normal reopen after a completed genesis recovers the same identity.
#[test]
fn gi09_normal_reopen() {
    let root = admitted_sandbox("gi09");
    let receipt = initialize("gi09", &root);
    let reopened = replay_genesis(&root, &request("gi09")).expect("reopen");
    assert_eq!(
        reopened.receipt.unwrap().genesis_identity(),
        receipt.genesis_identity()
    );
}

/// GI-10: reopening after an interrupted (lock-only) initialization routes to
/// recovery, never to a fresh rebuild.
#[test]
fn gi10_reopen_after_interrupted_init() {
    let root = admitted_sandbox("gi10");
    let guard = af_audit_runtime::durable::genesis::GenesisLockGuard::establish(
        &root,
        writer_record("gi10"),
    )
    .expect("lock established, then process aborts");
    drop(guard);
    let state =
        af_audit_runtime::durable::genesis::classify_genesis_state(&root, OWNER).expect("classify");
    assert!(!state.permits_fresh_genesis());
    let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("gi10"),
        writer_record("gi10b"),
    )
    .expect_err("interrupted init is recovery, not fresh");
    assert_eq!(err.code(), GNV::PartialGenesisNotFresh.code());
}

/// GI-11: a corrupted generation cannot be replayed as a valid genesis.
#[test]
fn gi11_corrupted_generation_fails_closed() {
    let root = admitted_sandbox("gi11");
    initialize("gi11", &root);
    // A frame that passes the V1 magic probe (u32-be length 8 + AFP36LS1) but
    // is truncated, so magic detection succeeds and decode fails closed.
    let mut v1_prefixed = vec![0, 0, 0, 8];
    v1_prefixed.extend_from_slice(b"AFP36LS1");
    v1_prefixed.extend_from_slice(b"truncated-body");
    std::fs::write(root.join(GEN_DIR).join("gen-1.snap"), v1_prefixed).expect("corrupt");
    let err = replay_genesis(&root, &request("gi11")).expect_err("corrupt generation");
    assert_eq!(
        err.code(),
        GNV::GenesisHistoryUnknownRecoveryRequired.code()
    );
}

/// GI-12: a corrupted pointer fails closed.
#[test]
fn gi12_corrupted_pointer_fails_closed() {
    let root = admitted_sandbox("gi12");
    initialize("gi12", &root);
    std::fs::write(root.join(POINTER), b"not-a-valid-pointer").expect("corrupt pointer");
    let err = replay_genesis(&root, &request("gi12")).expect_err("corrupt pointer");
    // The foreign/unparseable pointer never resolves to a valid head.
    assert!(err.code().starts_with("GNV-"));
}

/// GI-13: re-initializing an existing V1 store is refused.
#[test]
fn gi13_existing_v1_store_reinit_refused() {
    let root = admitted_sandbox("gi13");
    initialize("gi13", &root);
    let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("gi13"),
        writer_record("gi13b"),
    )
    .expect_err("existing store cannot be re-genesis'd");
    assert_eq!(err.code(), GNV::DifferentRequestSameStoreConflict.code());
}

/// GI-14: a legacy (non-V1) store cannot be treated as a fresh genesis.
#[test]
fn gi14_legacy_v0_not_misjudged_fresh() {
    let root = admitted_sandbox("gi14");
    // Fabricate a committed V0-shaped head (pointer + non-V1 generation).
    std::fs::write(root.join(POINTER), format!("{STORE}\n1\n")).expect("v0 pointer");
    std::fs::write(
        root.join(GEN_DIR).join("gen-1.snap"),
        b"AFP33LS0-legacy-bytes",
    )
    .expect("v0 gen");
    plant_orphan_lock(&root);
    let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("gi14"),
        writer_record("gi14"),
    )
    .expect_err("legacy store is not fresh");
    assert!(err.code().starts_with("GNV-"));
    // Replay refuses to manufacture a genesis for the V0 head.
    let replay_err =
        replay_genesis(&root, &request("gi14")).expect_err("no v0 genesis fabrication");
    assert_eq!(
        replay_err.code(),
        GNV::LegacyV0GenesisFabricationRejected.code()
    );
}

/// Deterministic identity derivation is stable and collision-free across runs.
#[test]
fn identity_derivation_is_deterministic() {
    let req = request("determinism");
    let a = GenesisRequestIdentity::from_request(&req);
    let b = GenesisRequestIdentity::from_request(&req);
    assert_eq!(a, b);
    let other = request_with_material("determinism", "other-material");
    assert_ne!(a, GenesisRequestIdentity::from_request(&other));
}
