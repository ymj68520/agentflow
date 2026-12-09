//! P41 legacy V0/V1 compatibility and the seven forbidden inferences
//! (AF-PHASE-P41-EXECUTION@1 §8.3, §12). Legacy stores stay on the read-only
//! boundary: no genesis history is fabricated and no empty index is invented.

mod p41_common;

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::MAX_SANDBOX_BYTES;
use af_audit_runtime::durable::genesis::{
    StoreProvenance, classify_store_provenance, forbidden_inference_codes, replay_genesis,
};
use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use p41_common::*;

fn empty_state(label: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p41-legacy", label, "retain-standard")
        .expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// Builds a normal V1 store through the P43 TEST_ONLY historical fixture
/// constructor: an existing valid legacy V1 head without genesis evidence,
/// produced by direct byte construction rather than a protected commit.
fn build_legacy_v1(root: &std::path::Path, run: &str) {
    af_audit_runtime_testkit::publish_historical_v1_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER,
        &empty_state(&format!("{run}-legacy")),
        "tx-legacy-1",
    )
    .expect("legacy v1 fixture planted");
}

/// All seven forbidden inferences resolve to concrete GNV rejections.
#[test]
fn forbidden_inferences_are_all_rejected() {
    let pairs = forbidden_inference_codes();
    assert_eq!(pairs.len(), 7);
    for (inference, gnv) in pairs {
        assert!(
            gnv.code().starts_with("GNV-"),
            "{inference} must map to a GNV code"
        );
    }
    // The dedicated guard constructors pin the stable codes.
    assert_eq!(
        af_audit_runtime::durable::genesis::recovery::reject_no_pointer_never_initialized().code(),
        "GNV-026"
    );
    assert_eq!(
        af_audit_runtime::durable::genesis::recovery::reject_lock_file_as_committed().code(),
        "GNV-027"
    );
    assert_eq!(
        af_audit_runtime::durable::genesis::recovery::reject_prepared_as_empty_store().code(),
        "GNV-031"
    );
    assert_eq!(
        af_audit_runtime::durable::genesis::recovery::reject_legacy_v0_reinit().code(),
        "GNV-043"
    );
}

/// A runtime missing-pointer state is never read as "never initialized".
#[test]
fn no_pointer_does_not_prove_never_initialized() {
    let root = admitted_sandbox("lc-nopointer");
    // An orphan lock proves some initialization action happened.
    plant_orphan_lock(&root);
    let state =
        af_audit_runtime::durable::genesis::classify_genesis_state(&root, OWNER).expect("classify");
    assert!(!state.permits_fresh_genesis());
    let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("lc-nopointer"),
        writer_record("lc-nopointer"),
    )
    .expect_err("partial store is not fresh");
    assert_eq!(err.code(), GNV::PartialGenesisNotFresh.code());
}

/// A verified genesis store is distinguished from an existing legacy V1 store.
#[test]
fn provenance_distinguishes_genesis_from_legacy_v1() {
    let genesis_root = admitted_sandbox("lc-genesis");
    initialize("lc-genesis", &genesis_root);
    let provenance =
        classify_store_provenance(&genesis_root, &request("lc-genesis")).expect("provenance");
    assert_eq!(
        provenance,
        StoreProvenance::NewlyVerifiedGenesisStore,
        "{}",
        provenance.as_str()
    );

    let legacy_root = admitted_sandbox("lc-legacy");
    build_legacy_v1(&legacy_root, "lc-legacy-commit");
    let legacy =
        classify_store_provenance(&legacy_root, &request("lc-legacy")).expect("legacy provenance");
    assert_eq!(legacy, StoreProvenance::ExistingValidLegacyV1Store);
    // The legacy store is never auto-migrated into a verified genesis.
    assert_ne!(legacy, StoreProvenance::NewlyVerifiedGenesisStore);
}

/// Replaying a genesis request against a legacy V1 store conflicts rather than
/// fabricating matching genesis history.
#[test]
fn legacy_v1_replay_does_not_fabricate_genesis() {
    let root = admitted_sandbox("lc-replay");
    build_legacy_v1(&root, "lc-replay-commit");
    let err = replay_genesis(&root, &request("lc-replay"))
        .expect_err("legacy store cannot satisfy a genesis replay");
    assert_eq!(err.code(), GNV::DifferentRequestSameStoreConflict.code());
}

/// A V0-shaped head stays read-only and cannot be reinitialized or upgraded.
#[test]
fn legacy_v0_is_read_only_and_not_reinitialized() {
    let root = admitted_sandbox("lc-v0");
    std::fs::write(root.join(POINTER), format!("{STORE}\n1\n")).expect("v0 pointer");
    std::fs::write(root.join(GEN_DIR).join("gen-1.snap"), b"AFP33LS0-legacy").expect("v0 gen");
    plant_orphan_lock(&root);
    let provenance = classify_store_provenance(&root, &request("lc-v0")).expect("v0 provenance");
    assert_eq!(provenance, StoreProvenance::LegacyV0ReadOnly);
    let replay_err =
        replay_genesis(&root, &request("lc-v0")).expect_err("no V0 genesis fabrication");
    assert_eq!(
        replay_err.code(),
        GNV::LegacyV0GenesisFabricationRejected.code()
    );
}

/// The sandbox byte budget matches the §13 contract and is enforced in code.
#[test]
fn sandbox_budget_contract_is_pinned() {
    assert_eq!(MAX_SANDBOX_BYTES, 64 * 1024 * 1024);
    // A capacity failure must never return a success ACK.
    assert_eq!(GNV::CapacityFailureNoSuccessAck.code(), "GNV-053");
}
