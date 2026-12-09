//! P44 store provenance classification — PV-01..PV-16
//! (AF-PHASE-P44-EXECUTION@1 §8).
//!
//! Valid snapshot bytes are not authority (INV-P44-04). Historical V0/V1
//! fixtures stay decodable for read/recovery tests but can never be promoted
//! into a verified genesis, a sealed store authority or a protected write
//! entry. A legitimate genesis store rejects foreign fixture material, and a
//! digest-correct frame without genesis continuity stays a legacy observation.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::genesis::{
    GenesisRequest, StoreProvenance, classify_store_provenance,
};
use af_audit_runtime::durable::{
    classify_v0_static, classify_v1_static, resolve_local_store_authority,
};
use common::{
    GEN_DIR, OWNER, POINTER, STORE, fresh_sandbox, handoff, initialize, legacy_v0_first_commit,
    legacy_v1_first_commit, ordinary_commit, request,
};
use std::fs;
use std::path::Path;

// PV-01: a V0 fixture supports read-only recovery classification.
#[test]
fn pv01_v0_fixture_read_only_recovery() {
    let root = fresh_sandbox("pv01");
    let _ = legacy_v0_first_commit(&root, "tx-pv01");
    let observation = classify_v0_static(&root, STORE).expect("V0 static read");
    assert!(observation.verdict.starts_with("LOCAL_RECOVERY_"));
    assert_eq!(observation.generation, Some(1));
}

// PV-02: a V1 fixture supports read-only recovery classification.
#[test]
fn pv02_v1_fixture_read_only_recovery() {
    let root = fresh_sandbox("pv02");
    let _ = legacy_v1_first_commit(&root, "tx-pv02");
    let observation = classify_v1_static(&root, STORE).expect("V1 static read");
    assert_eq!(observation.verdict, "DURABLE_COMMITTED_V1");
    assert_eq!(observation.generation, Some(1));
}

// PV-03: a V0 fixture produces no genesis authority.
#[test]
fn pv03_v0_fixture_no_genesis_authority() {
    let root = fresh_sandbox("pv03");
    let _ = legacy_v0_first_commit(&root, "tx-pv03");
    let error = resolve_local_store_authority(&root, &request("pv03"))
        .expect_err("V0 fixture cannot resolve authority");
    assert!(error.ghv().is_some() || error.gnv().is_some());
}

// PV-04: a V1 fixture produces no genesis authority.
#[test]
fn pv04_v1_fixture_no_genesis_authority() {
    let root = fresh_sandbox("pv04");
    let _ = legacy_v1_first_commit(&root, "tx-pv04");
    let error = resolve_local_store_authority(&root, &request("pv04"))
        .expect_err("V1 fixture cannot resolve authority");
    assert!(error.ghv().is_some());
}

// PV-05: a V0 fixture store cannot accept a new protected fact. The retired
// guard entry is reachable by name (source compatibility) but returns GAV-002
// and the existing fixture pointer never advances.
#[test]
fn pv05_v0_fixture_rejects_protected_commit() {
    use af_audit_runtime::durable::LocalFileTransactionStorePrototype;
    let root = fresh_sandbox("pv05");
    let _ = legacy_v0_first_commit(&root, "tx-pv05");
    let before = common::pointer_generation(&root);
    let mut store = LocalFileTransactionStorePrototype::admit(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .expect("legacy V0 handle still admits");
    let guard = common::kernel_guard("pv05", &root);
    let error = store
        .commit_with_kernel_guard(&guard, &common::business_state("pv05"), "tx-pv05-new")
        .expect_err("retired V0 entry fails closed on fixture stores");
    assert_eq!(
        error.code(),
        af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV0CommitEntryRequiresAuthority
            .code()
    );
    assert_eq!(
        common::pointer_generation(&root),
        before,
        "pointer never advances"
    );
}

// PV-06: a V1 fixture store cannot accept a new protected fact. Its frame has
// no transaction index, so opening a write handle already fails closed; even
// if a handle existed, the retired guard entry returns GAV-001.
#[test]
fn pv06_v1_fixture_rejects_protected_commit() {
    use af_audit_runtime::durable::LocalDurableTransactionStore;
    let root = fresh_sandbox("pv06");
    let _ = legacy_v1_first_commit(&root, "tx-pv06");
    let before = common::pointer_generation(&root);
    let admit =
        LocalDurableTransactionStore::admit(root.clone(), STORE.to_string(), OWNER.to_string(), 1);
    // The fixture frame is not a valid protected write starting point: the
    // admit either fails integrity or, if it succeeds, the commit entry is
    // retired; in no case may the pointer advance.
    if let Ok(mut store) = admit {
        let guard = common::kernel_guard("pv06", &root);
        let error = store
            .commit_idempotent_with_kernel_guard(
                &guard,
                &common::business_state("pv06"),
                "tx-pv06-new",
                None,
                1,
            )
            .expect_err("retired V1 entry fails closed");
        assert_eq!(
            error.code(),
            af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV1CommitEntryRequiresAuthority
                .code()
        );
    }
    assert_eq!(common::pointer_generation(&root), before);
}

// PV-07: a forged genesis request identity never matches the fixture frame.
#[test]
fn pv07_forged_request_identity_rejected() {
    let root = fresh_sandbox("pv07");
    let _ = legacy_v1_first_commit(&root, "tx-pv07");
    let mut forged = request("pv07");
    forged.store_identity = "forged-pv07-store".to_string();
    let provenance =
        classify_store_provenance(&root, &forged).expect("provenance still classifies");
    assert_ne!(provenance, StoreProvenance::NewlyVerifiedGenesisStore);
    assert!(resolve_local_store_authority(&root, &forged).is_err());
}

// PV-08: a forged store identity in the request cannot bind the fixture.
#[test]
fn pv08_forged_store_identity_rejected() {
    let root = fresh_sandbox("pv08");
    let _ = legacy_v0_first_commit(&root, "tx-pv08");
    let mut forged = request("pv08");
    forged.owner_identity = "forged-pv08-owner".to_string();
    let provenance = classify_store_provenance(&root, &forged).unwrap();
    assert_ne!(provenance, StoreProvenance::NewlyVerifiedGenesisStore);
}

// PV-09: a pointer inconsistent with the generation set fails closed.
#[test]
fn pv09_pointer_generation_inconsistency_fails_closed() {
    let root = fresh_sandbox("pv09");
    let _ = legacy_v1_first_commit(&root, "tx-pv09");
    // Point at a generation that does not exist on disk.
    fs::write(root.join(POINTER), format!("{STORE}\n99\n")).unwrap();
    let result = classify_v1_static(&root, STORE);
    assert!(result.is_err() || result.unwrap().diagnostic.is_some());
    assert!(resolve_local_store_authority(&root, &request("pv09")).is_err());
}

// PV-10: fixture bytes copied into another approved namespace gain no
// authority there.
#[test]
fn pv10_fixture_copied_to_foreign_namespace_has_no_authority() {
    let source = fresh_sandbox("pv10-src");
    let _ = legacy_v1_first_commit(&source, "tx-pv10");
    let target = fresh_sandbox("pv10-dst");
    copy_dir(&source, &target);
    let foreign_request = GenesisRequest {
        store_namespace: "p42-namespace-pv10-dst".to_string(),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: "pv10-dst".to_string(),
        initial_epoch: 1,
        canonical_material: "pv10-dst|empty-genesis-state".to_string(),
    };
    assert_ne!(
        classify_store_provenance(&target, &foreign_request).unwrap(),
        StoreProvenance::NewlyVerifiedGenesisStore
    );
    assert!(resolve_local_store_authority(&target, &foreign_request).is_err());
}

// PV-11: foreign fixture material dropped into a genuine genesis store is not
// promoted; the verified generation-1 lineage is unaffected.
#[test]
fn pv11_foreign_fixture_in_genesis_store_not_promoted() {
    let root = fresh_sandbox("pv11");
    initialize("pv11", &root);
    // Unknown temp material sits alongside the protected lineage; tmp/ is
    // never part of genesis classification, so the foreign fixture cannot be
    // promoted by placement alone.
    fs::write(
        root.join("tmp").join("foreign-fixture.snap"),
        b"foreign-fixture-bytes",
    )
    .unwrap();
    let provenance = classify_store_provenance(&root, &request("pv11"))
        .expect("genesis provenance still classifies");
    assert_eq!(provenance, StoreProvenance::NewlyVerifiedGenesisStore);
    assert!(
        resolve_local_store_authority(&root, &request("pv11")).is_ok(),
        "real lineage stays authoritative despite the foreign file"
    );
    // The foreign material is tmp-classified, never a generation entry.
    assert!(!root.join(GEN_DIR).join("foreign-fixture.snap").exists());
}

// PV-12: a foreign fixture conflicting with the current head breaks lineage
// verification rather than being accepted.
#[test]
fn pv12_foreign_head_conflict_fails_closed() {
    let root = fresh_sandbox("pv12");
    initialize("pv12", &root);
    let mut live = handoff("pv12", &root);
    ordinary_commit("pv12", &mut live, "tx-pv12", "business");
    // Overwrite the current head frame with undecodable foreign bytes.
    let head = root.join(GEN_DIR).join("gen-2.snap");
    fs::write(&head, b"not-a-real-frame").unwrap();
    assert!(resolve_local_store_authority(&root, &request("pv12")).is_err());
}

// PV-13: complete, digest-correct fixture bytes without genesis continuity
// classify as an existing legacy V1 store, never a genesis.
#[test]
fn pv13_valid_bytes_without_lineage_stay_legacy() {
    let root = fresh_sandbox("pv13");
    let receipt = legacy_v1_first_commit(&root, "tx-pv13");
    assert!(!receipt.material_digest_hex.is_empty());
    let provenance = classify_store_provenance(&root, &request("pv13")).unwrap();
    assert_eq!(provenance, StoreProvenance::ExistingValidLegacyV1Store);
}

// PV-14: no fixture shape can construct a sealed store authority.
#[test]
fn pv14_fixture_cannot_construct_store_authority() {
    let v0 = fresh_sandbox("pv14-v0");
    let _ = legacy_v0_first_commit(&v0, "tx-pv14-v0");
    let v1 = fresh_sandbox("pv14-v1");
    let _ = legacy_v1_first_commit(&v1, "tx-pv14-v1");
    assert!(resolve_local_store_authority(&v0, &request("pv14-v0")).is_err());
    assert!(resolve_local_store_authority(&v1, &request("pv14-v1")).is_err());
}

// PV-15: a legacy read-only classification carries no writer capability.
#[test]
fn pv15_legacy_classification_grants_no_writer_capability() {
    use af_audit_runtime::durable::LocalDurableTransactionStore;
    let root = fresh_sandbox("pv15");
    let _ = legacy_v1_first_commit(&root, "tx-pv15");
    let observation = classify_v1_static(&root, STORE).unwrap();
    assert!(observation.diagnostic.is_none());
    // A purely factual observation opens no write qualification: the fixture
    // store cannot mint an authority or start a protected write handle.
    assert!(resolve_local_store_authority(&root, &request("pv15")).is_err());
    assert!(
        LocalDurableTransactionStore::admit(root.clone(), STORE.to_string(), OWNER.to_string(), 1)
            .is_err()
    );
}

// PV-16: historical formats stay readable while gaining no new write grant.
#[test]
fn pv16_historical_readability_without_write_authorization() {
    use af_audit_runtime::durable::LocalFileTransactionStorePrototype;
    let root = fresh_sandbox("pv16");
    let _ = legacy_v0_first_commit(&root, "tx-pv16");
    assert!(classify_v0_static(&root, STORE).is_ok());
    // The V1 classifier must never report a clean committed V1 for a V0 frame.
    if let Ok(observation) = classify_v1_static(&root, STORE) {
        assert!(observation.diagnostic.is_some() || observation.verdict != "DURABLE_COMMITTED_V1");
    }
    let before = common::pointer_generation(&root);
    let mut store = LocalFileTransactionStorePrototype::admit(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .unwrap();
    let guard = common::kernel_guard("pv16", &root);
    let error = store
        .commit_with_kernel_guard(&guard, &common::business_state("pv16"), "tx-pv16-write")
        .expect_err("no new write authorization on legacy data");
    assert_eq!(
        error.code(),
        af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV0CommitEntryRequiresAuthority
            .code()
    );
    assert_eq!(common::pointer_generation(&root), before);
}

fn copy_dir(source: &Path, target: &Path) {
    fs::create_dir_all(target).unwrap();
    for entry in fs::read_dir(source).unwrap().flatten() {
        let path = entry.path();
        let destination = target.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &destination);
        } else {
            fs::copy(&path, &destination).unwrap();
        }
    }
}
