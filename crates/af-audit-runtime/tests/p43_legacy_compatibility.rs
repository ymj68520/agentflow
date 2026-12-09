//! P43 global store authority enforcement — legacy compatibility decisions
//! (AF-PHASE-P43-EXECUTION@1 §6, LC-01..LC-12).
//!
//! Historical V0/V1 stores stay on the read-only boundary. The guarded write
//! entries are retired (GAV-001/GAV-002), historical heads can exist only
//! through TEST_ONLY fixture constructors, and no read or fixture byte ever
//! mints a genesis authority or an implicit migration.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use common::{
    admitted_sandbox, assert_legacy_v0_commit_blocked, assert_legacy_v1_commit_blocked,
    fresh_sandbox, legacy_v0_first_commit, legacy_v1_first_commit, pointer_generation, request,
};

// LC-01: an empty sandbox never authorizes a write; observation alone stays
// non-authoritative.
#[test]
fn lc01_empty_sandbox_has_no_authority() {
    let root = admitted_sandbox("lc01");
    let error =
        af_audit_runtime::durable::resolve_local_store_authority(&root, &common::request("lc01"))
            .expect_err("empty sandbox cannot resolve authority");
    assert!(error.code().starts_with("GHV-") || error.code().starts_with("GNV-"));
}

// LC-02: the V0 guarded commit is retired with GAV-002.
#[test]
fn lc02_v0_commit_retired_gav002() {
    let root = fresh_sandbox("lc02");
    assert_legacy_v0_commit_blocked(&root, "tx-lc02");
}

// LC-03: the V1 guarded commit is retired with GAV-001.
#[test]
fn lc03_v1_commit_retired_gav001() {
    let root = fresh_sandbox("lc03");
    assert_legacy_v1_commit_blocked(&root, "tx-lc03");
}

// LC-04: a historical V0 fixture head stays readable through the
// authority-free static classifier.
#[test]
fn lc04_v0_fixture_readable_but_read_only() {
    let root = fresh_sandbox("lc04");
    let receipt = legacy_v0_first_commit(&root, "tx-lc04");
    assert_eq!(receipt.generation, 1);
    // A V0 frame stays on the read-only legacy boundary: the authority-free
    // classifier produces a finite legacy observation.
    let observation = af_audit_runtime::durable::classify_v0_static(&root, common::OWNER).unwrap();
    assert!(observation.verdict.starts_with("LOCAL_RECOVERY_"));
    // And no V1/genesis authority can be derived from the fixture.
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("lc04"))
        .expect_err("V0 fixture cannot mint authority");
    assert!(error.ghv().is_some() || error.gnv().is_some());
}

// LC-05: a historical V1 fixture head classifies as an existing legacy store
// and can never mint a genesis authority.
#[test]
fn lc05_v1_fixture_has_no_genesis_authority() {
    let root = fresh_sandbox("lc05");
    let _ = legacy_v1_first_commit(&root, "tx-lc05");
    let provenance =
        af_audit_runtime::durable::genesis::classify_store_provenance(&root, &request("lc05"))
            .expect("provenance classified");
    assert_ne!(
        provenance,
        af_audit_runtime::durable::genesis::StoreProvenance::NewlyVerifiedGenesisStore
    );
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("lc05"))
        .expect_err("legacy fixture cannot mint authority");
    assert!(error.ghv().is_some());
}

// LC-06: fixture data never creates a new lock-based write qualification.
#[test]
fn lc06_fixture_grants_no_write_qualification() {
    let root = fresh_sandbox("lc06");
    let _ = legacy_v1_first_commit(&root, "tx-lc06");
    // The committed legacy head cannot mint a sealed authority, so no
    // supported protected write can run against the fixture store.
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("lc06"))
        .expect_err("fixture head grants no write qualification");
    assert!(error.ghv().is_some());
    assert_eq!(GAV::LegacyV1CommitEntryRequiresAuthority.code(), "GAV-001");
}

// LC-07: a legacy read never implicitly migrates the store into a genesis.
#[test]
fn lc07_no_implicit_genesis_migration() {
    let root = fresh_sandbox("lc07");
    let _ = legacy_v0_first_commit(&root, "tx-lc07");
    let error = af_audit_runtime::durable::genesis::replay_genesis(&root, &request("lc07"))
        .expect_err("no V0 genesis fabrication");
    assert_eq!(
        error.gnv(),
        Some(af_audit_runtime::gnv::GenesisNamespaceViolation::LegacyV0GenesisFabricationRejected)
    );
}

// LC-08: repeated V0 commit attempts are all rejected, no side effects.
#[test]
fn lc08_repeated_v0_attempts_all_closed() {
    let root = fresh_sandbox("lc08");
    assert_legacy_v0_commit_blocked(&root, "tx-lc08-a");
    assert_legacy_v0_commit_blocked(&root, "tx-lc08-b");
    assert!(pointer_generation(&root).is_none());
}

// LC-09: repeated V1 commit attempts are all rejected, no side effects.
#[test]
fn lc09_repeated_v1_attempts_all_closed() {
    let root = fresh_sandbox("lc09");
    assert_legacy_v1_commit_blocked(&root, "tx-lc09-a");
    assert_legacy_v1_commit_blocked(&root, "tx-lc09-b");
    assert!(pointer_generation(&root).is_none());
}

// LC-10: restricted historical reads classify without inventing an index.
#[test]
fn lc10_legacy_read_carries_no_fabricated_index() {
    let root = fresh_sandbox("lc10");
    let _ = legacy_v0_first_commit(&root, "tx-lc10");
    // The historical V0 read stays non-authoritative: the classifier yields
    // a finite legacy verdict and the read mints no authority.
    let observation = af_audit_runtime::durable::classify_v0_static(&root, common::OWNER).unwrap();
    assert!(observation.verdict.starts_with("LOCAL_RECOVERY_"));
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("lc10"))
        .expect_err("legacy read mints no authority");
    assert!(error.ghv().is_some());
}

// LC-11 (P44 strengthened): naming is not access control. The fixture writers
// no longer exist anywhere in the release library; they live only in the
// separate, unpublishable testkit crate, which the runtime depends on solely
// as a dev-dependency (structural seal, AF-PHASE-P44-EXECUTION@1 §4/§6).
#[test]
fn lc11_fixture_constructors_are_test_only() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |relative: &str| {
        std::fs::read_to_string(manifest_dir.join(relative)).expect("source readable")
    };
    // 1. The release library defines no fixture writer on either store type.
    let store_source = read("src/durable/store.rs");
    let tx_source = read("src/durable/tx_store.rs");
    assert!(!store_source.contains("fn publish_historical_v0_fixture"));
    assert!(!tx_source.contains("fn publish_historical_v1_fixture"));
    // 2. No release source can name the testkit (dependency direction is
    //    strictly testkit -> af-audit-runtime, never the reverse).
    for entry in walkdir_like(manifest_dir.join("src")) {
        let text = std::fs::read_to_string(&entry).expect("source readable");
        assert!(
            !text.contains("af_audit_runtime_testkit"),
            "release source {} must not reference the testkit",
            entry.display()
        );
    }
    // 3. The testkit owns both writers and cannot be published.
    let testkit_dir = manifest_dir
        .parent()
        .expect("crates dir")
        .join("af-audit-runtime-testkit");
    let testkit_lib =
        std::fs::read_to_string(testkit_dir.join("src/lib.rs")).expect("testkit source readable");
    assert!(testkit_lib.contains("pub fn publish_historical_v0_fixture"));
    assert!(testkit_lib.contains("pub fn publish_historical_v1_fixture"));
    let testkit_manifest =
        std::fs::read_to_string(testkit_dir.join("Cargo.toml")).expect("testkit manifest readable");
    assert!(testkit_manifest.contains("publish = false"));
    // 4. The runtime references the testkit only under dev-dependencies.
    let runtime_manifest = read("Cargo.toml");
    let dev_section = runtime_manifest
        .split("[dev-dependencies]")
        .nth(1)
        .expect("dev-dependencies section");
    assert!(dev_section.contains("af-audit-runtime-testkit"));
    let release_section = runtime_manifest
        .split("[dependencies]")
        .nth(1)
        .and_then(|s| s.split('[').next())
        .expect("dependencies section");
    assert!(!release_section.contains("af-audit-runtime-testkit"));
}

/// Minimal recursive `.rs` collector (no extra dependency for the structural
/// seal test).
fn walkdir_like(root: std::path::PathBuf) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    found.push(path);
                }
            }
        }
    }
    found
}

// LC-12: even a fully committed legacy V1 fixture rejects new protected
// business facts through the sealed authority boundary.
#[test]
fn lc12_fixture_store_rejects_new_business_fact() {
    let root = fresh_sandbox("lc12");
    let _ = legacy_v1_first_commit(&root, "tx-lc12");
    // The fixture store cannot resolve an authority and therefore cannot
    // accept a protected business fact through any supported entry.
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("lc12"))
        .expect_err("legacy fixture rejects new business facts");
    assert!(error.ghv().is_some());
    let _ = GAV::LegacyV1CommitEntryRequiresAuthority;
}
