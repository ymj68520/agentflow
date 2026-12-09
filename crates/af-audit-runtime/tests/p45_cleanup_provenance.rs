//! P45 store provenance cleanup classification — PC-01..PC-20
//! (AF-PHASE-P45-EXECUTION@1 §6).
//!
//! Every unknown, partial, corrupted or conflicting store must fail closed:
//! safe_cleanup performs zero removals and returns the CPV diagnostic carried
//! by the DLV error. Format-recognition failure is never silently treated as
//! the broad legacy V0 cleanup branch. Verified V1 genesis and verified legacy
//! V0 stores keep their approved, distinct cleanup contracts.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::{StoreProvenance, classify_store_provenance, safe_cleanup};
use common::{
    GEN_DIR, OWNER, POINTER, TMP_DIR, fresh_sandbox, handoff, initialize, legacy_v0_first_commit,
    ordinary_commit, plant_prepared_candidate,
};
use std::fs;
use std::path::Path;

const MAGIC_LEN: usize = 12;

fn genesis_store(run: &str, commits: u64) -> std::path::PathBuf {
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut live = handoff(run, &root);
    for index in 1..=commits {
        ordinary_commit(run, &mut live, &format!("tx-{run}-{index}"), "business");
    }
    root
}

fn gen1(root: &Path) -> std::path::PathBuf {
    root.join(GEN_DIR).join("gen-1.snap")
}

fn assert_fail_closed(root: &Path, expected_cpv: &str) {
    let report = classify_store_provenance(root, OWNER).expect("classification runs");
    assert!(
        !report.cleanup_authorized(),
        "{} must not authorize cleanup",
        report.classification().as_str()
    );
    assert_eq!(report.diagnostic().code(), expected_cpv);
    let before: Vec<String> = fs::read_dir(root.join(GEN_DIR))
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let error = safe_cleanup(root, OWNER).expect_err("cleanup must fail closed");
    assert_eq!(error.code(), expected_cpv, "cleanup carries the CPV code");
    let after: Vec<String> = fs::read_dir(root.join(GEN_DIR))
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(before, after, "fail-closed cleanup removes nothing");
}

// PC-01: a legal V1 genesis store verifies and keeps the genesis/head contract.
#[test]
fn pc01_verified_genesis_v1_store() {
    let run = "pc01";
    let root = genesis_store(run, 2);
    let report = classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(
        report.classification(),
        StoreProvenance::VerifiedGenesisV1Store
    );
    assert!(report.identity_verified() && report.integrity_verified());
    assert_eq!(report.diagnostic().code(), "CPV-022");
    safe_cleanup(&root, OWNER).unwrap();
    assert!(gen1(&root).is_file(), "genesis proof retained");
    assert!(
        root.join(GEN_DIR).join("gen-3.snap").is_file(),
        "current head retained"
    );
}

// PC-02: a legal legacy V0 store verifies under the P33 contract.
#[test]
fn pc02_verified_legacy_v0_store() {
    let run = "pc02";
    let root = fresh_sandbox(run);
    legacy_v0_first_commit(&root, "tx-pc02");
    let report = classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(
        report.classification(),
        StoreProvenance::VerifiedLegacyV0Store
    );
    assert_eq!(report.diagnostic().code(), "CPV-023");
    safe_cleanup(&root, OWNER).unwrap();
    assert!(
        !gen1(&root).exists(),
        "P33 legacy V0 cleanup still owns generation 1"
    );
}

// PC-03: generation 1 missing while a verifiable pointer head exists is the
// legacy-V1-without-genesis class; cleanup still fails closed.
#[test]
fn pc03_missing_gen1_with_pointer_is_not_cleanable() {
    let run = "pc03";
    let root = genesis_store(run, 1);
    fs::remove_file(gen1(&root)).unwrap();
    let report = classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(
        report.classification(),
        StoreProvenance::VerifiedLegacyV1WithoutGenesis
    );
    assert_eq!(report.diagnostic().code(), "CPV-024");
    assert_fail_closed(&root, "CPV-024");
}

// PC-04: a truncated generation-1 frame is corrupted, never legacy.
#[test]
fn pc04_truncated_gen1_is_corrupted() {
    let run = "pc04";
    let root = genesis_store(run, 0);
    let path = gen1(&root);
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..30.min(bytes.len())]).unwrap();
    assert_fail_closed(&root, "CPV-018");
}

// PC-05: a frame holding only a valid magic header is not a verified frame.
#[test]
fn pc05_magic_only_frame_rejected() {
    let run = "pc05";
    let root = genesis_store(run, 0);
    let path = gen1(&root);
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..MAGIC_LEN]).unwrap();
    assert_fail_closed(&root, "CPV-019");
}

// PC-06: an altered magic means corruption, not a legacy classification.
#[test]
fn pc06_altered_magic_rejected() {
    let run = "pc06";
    let root = genesis_store(run, 0);
    let path = gen1(&root);
    let mut bytes = fs::read(&path).unwrap();
    bytes[4] ^= 0xFF;
    fs::write(&path, bytes).unwrap();
    assert_fail_closed(&root, "CPV-020");
}

// PC-07: a payload digest mismatch is corrupted material.
#[test]
fn pc07_digest_corruption_rejected() {
    let run = "pc07";
    let root = genesis_store(run, 0);
    let path = gen1(&root);
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&path, bytes).unwrap();
    assert_fail_closed(&root, "CPV-018");
}

// PC-08: frame identity conflicting with the pointer identity is detected.
#[test]
fn pc08_store_identity_conflict() {
    let run = "pc08";
    let root = genesis_store(run, 0);
    fs::write(root.join(POINTER), b"foreign-store\n1\n").unwrap();
    assert_fail_closed(&root, "CPV-016");
}

// PC-09: a pointer referencing a missing current generation is partial.
#[test]
fn pc09_dangling_pointer_head_is_partial() {
    let run = "pc09";
    let root = genesis_store(run, 1);
    fs::write(root.join(POINTER), format!("{}\n9\n", common::STORE)).unwrap();
    assert!(!root.join(GEN_DIR).join("gen-9.snap").exists());
    assert_fail_closed(&root, "CPV-017");
}

// PC-10: a pointer naming another store's identity cannot drive cleanup.
#[test]
fn pc10_pointer_foreign_identity_conflict() {
    let run = "pc10";
    let root = genesis_store(run, 0);
    fs::write(root.join(POINTER), b"another-store-identity\n1\n").unwrap();
    assert_fail_closed(&root, "CPV-016");
}

// PC-11: a partial genesis candidate blocks cleanup.
#[test]
fn pc11_partial_genesis_candidate_blocks() {
    let run = "pc11";
    let root = common::admitted_sandbox(run);
    plant_prepared_candidate(&root);
    assert_fail_closed(&root, "CPV-021");
}

// PC-12: genesis material without its pointer (ACK UNKNOWN) is partial.
#[test]
fn pc12_genesis_without_pointer_is_partial() {
    let run = "pc12";
    let root = genesis_store(run, 0);
    fs::remove_file(root.join(POINTER)).unwrap();
    assert_fail_closed(&root, "CPV-021");
}

// PC-13: a missing owner marker on a populated store rejects entry.
#[test]
fn pc13_missing_owner_marker_rejected() {
    let run = "pc13";
    let root = genesis_store(run, 0);
    fs::remove_file(root.join("p33.owner")).unwrap();
    let report = classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(report.classification(), StoreProvenance::ForeignStore);
    let error = safe_cleanup(&root, OWNER).unwrap_err();
    assert_eq!(error.code(), "DLV-004");
    assert!(gen1(&root).is_file());
}

// PC-14: a conflicting owner marker rejects the entry.
#[test]
fn pc14_conflicting_owner_marker_rejected() {
    let run = "pc14";
    let root = genesis_store(run, 0);
    fs::write(root.join("p33.owner"), b"someone-else").unwrap();
    let report = classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(report.classification(), StoreProvenance::ForeignStore);
    let error = safe_cleanup(&root, OWNER).unwrap_err();
    assert_eq!(error.code(), "DLV-004");
}

// PC-15: a replaced lock object (same name, new inode) never widens cleanup.
// The lock lives outside the cleaned directories; cleanup must leave it alone.
#[test]
fn pc15_replaced_lock_object_untouched_by_cleanup() {
    let run = "pc15";
    let root = genesis_store(run, 1);
    let lock = root.join("writer.lock");
    fs::write(&lock, b"original-lock-record").unwrap();
    // Replace via rename of a distinct inode (avoids relying on immediate
    // unlink/create inode recycling in the same directory).
    let replacement = root.join("lock-replacement.tmp");
    fs::write(&replacement, b"replaced-lock-record").unwrap();
    let original = af_audit_runtime::durable::identity_of(&lock).unwrap();
    fs::rename(&replacement, &lock).unwrap();
    let replaced = af_audit_runtime::durable::identity_of(&lock).unwrap();
    assert_ne!(original, replaced);
    safe_cleanup(&root, OWNER).unwrap();
    assert!(lock.is_file(), "lock object is outside cleanup scope");
    assert_eq!(fs::read_to_string(&lock).unwrap(), "replaced-lock-record");
    assert!(gen1(&root).is_file());
}

// PC-16: an unknown snapshot file forces unknown provenance and preservation.
#[test]
fn pc16_unknown_snapshot_file_fail_closed() {
    let run = "pc16";
    let root = genesis_store(run, 0);
    fs::write(root.join(GEN_DIR).join("mystery.snap"), b"unknown").unwrap();
    assert_fail_closed(&root, "CPV-040");
}

// PC-17: foreign material inside the generations directory cannot be cleaned.
#[test]
fn pc17_foreign_store_material_preserved() {
    let run = "pc17";
    let root = genesis_store(run, 0);
    fs::write(root.join(GEN_DIR).join("foreign-gen-9.snap"), b"foreign").unwrap();
    assert_fail_closed(&root, "CPV-040");
}

// PC-18: a verified V1 store carrying old business generations cleans only
// owned orphan material and retains gen-1 plus the current head.
#[test]
fn pc18_v1_store_with_business_generations_boundary() {
    let run = "pc18";
    let root = genesis_store(run, 3);
    safe_cleanup(&root, OWNER).unwrap();
    assert!(gen1(&root).is_file());
    assert!(root.join(GEN_DIR).join("gen-4.snap").is_file());
    assert!(!root.join(GEN_DIR).join("gen-2.snap").exists());
    let report = classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(
        report.classification(),
        StoreProvenance::VerifiedGenesisV1Store
    );
}

// PC-19: an explicitly owned V0 test sandbox teardown stays authorized.
#[test]
fn pc19_owned_v0_sandbox_teardown_authorized() {
    let run = "pc19";
    let root = fresh_sandbox(run);
    let receipt = legacy_v0_first_commit(&root, "tx-pc19");
    assert_eq!(receipt.generation, 1);
    safe_cleanup(&root, OWNER).expect("owned V0 teardown is the approved P33 path");
    assert!(!root.join(GEN_DIR).join("gen-1.snap").exists());
}

// PC-20: every non-verifiable state stays out of the broad legacy branch and
// no generation file is removed across the whole fail-closed family.
#[test]
fn pc20_unknown_provenance_never_enters_legacy_branch() {
    for run in ["pc20a", "pc20b", "pc20c"] {
        let root = common::admitted_sandbox(run);
        // Garbage generation-1 plus a pointer would previously default to the
        // V0 broad-cleanup path; it must now fail closed.
        fs::write(gen1(&root), b"garbage-bytes").unwrap();
        fs::write(root.join(POINTER), format!("{}\n1\n", common::STORE)).unwrap();
        assert_fail_closed(&root, "CPV-020");
        assert!(
            gen1(&root).is_file(),
            "garbage frame preserved for recovery"
        );
    }
    // The tmp directory on an unprovisioned sandbox is still owned material.
    let run = "pc20d";
    let root = common::admitted_sandbox(run);
    fs::write(root.join(TMP_DIR).join("scratch.tmp"), b"temp").unwrap();
    let report = classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(
        report.classification(),
        StoreProvenance::UnprovisionedOwnedSandbox
    );
    safe_cleanup(&root, OWNER).unwrap();
    assert!(!root.join(TMP_DIR).join("scratch.tmp").exists());
}
