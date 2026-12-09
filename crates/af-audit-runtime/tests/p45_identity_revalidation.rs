//! P45 unlink-time identity revalidation — UB-01..UB-12
//! (AF-PHASE-P45-EXECUTION@1 §7/§8).
//!
//! Path strings, opened file objects and parent directories carry distinct
//! identities. These tests prove the cooperative-process boundary: every
//! protected unlink re-checks current `(device, inode)` evidence immediately
//! before removal, and replaced files, moved parents, symlink swaps, hardlink
//! aliases, stale plans and reader pins all fail closed. They do not claim
//! hostile same-UID race protection (CPV-054), which needs OS MAC.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::{
    LocalHistoryMaintenance, PlannedIdentity, classify_store_provenance, identity_of,
    parent_identity_of, revalidate_candidate, safe_cleanup,
};
use common::{
    GEN_DIR, OWNER, POINTER, STORE, TMP_DIR, admitted_sandbox, fresh_sandbox, handoff, initialize,
    kernel_guard, ordinary_commit, pointer_generation,
};
use std::collections::BTreeSet;
use std::fs;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

fn genesis_store(run: &str, commits: u64) -> std::path::PathBuf {
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut live = handoff(run, &root);
    for index in 1..=commits {
        ordinary_commit(run, &mut live, &format!("tx-{run}-{index}"), "business");
    }
    root
}

// UB-01: target inode changes between planning and unlink.
#[test]
fn ub01_target_inode_change_rejected() {
    let root = admitted_sandbox("ub01");
    let target = root.join(TMP_DIR).join("gen-2.tmp");
    fs::write(&target, b"first").unwrap();
    let planned = PlannedIdentity::capture(&target).unwrap();
    // Rename a distinct inode over the name (the old inode stays alive until
    // the rename, so the replacement inode is provably different).
    let replacement = root.join(TMP_DIR).join("gen-2.replacement.tmp");
    fs::write(&replacement, b"replacement").unwrap();
    fs::rename(&replacement, &target).unwrap();
    let error = revalidate_candidate(&root, &planned).unwrap_err();
    assert_eq!(error.code(), "CPV-027");
}

// UB-02: parent directory inode changes between planning and unlink while the
// file inode stays identical (hardlink), isolating the parent identity check.
#[test]
fn ub02_parent_directory_inode_change_rejected() {
    let root = admitted_sandbox("ub02");
    let target = root.join(TMP_DIR).join("candidate.tmp");
    fs::write(&target, b"first").unwrap();
    let planned = PlannedIdentity::capture(&target).unwrap();
    // Move the whole parent away, install a new parent, and relink the same
    // file inode at the original relative path via a hardlink.
    fs::rename(root.join(TMP_DIR), root.join("tmp-old")).unwrap();
    fs::create_dir(root.join(TMP_DIR)).unwrap();
    fs::hard_link(
        root.join("tmp-old").join("candidate.tmp"),
        root.join(TMP_DIR).join("candidate.tmp"),
    )
    .unwrap();
    let current = identity_of(&target).unwrap();
    assert_eq!(current, planned.file_identity, "file inode preserved");
    let error = revalidate_candidate(&root, &planned).unwrap_err();
    assert_eq!(error.code(), "CPV-028");
}

// UB-03: the target becomes a symlink.
#[test]
fn ub03_target_becomes_symlink_rejected() {
    let root = admitted_sandbox("ub03");
    let target = root.join(TMP_DIR).join("candidate.tmp");
    fs::write(&target, b"frame").unwrap();
    let planned = PlannedIdentity::capture(&target).unwrap();
    fs::remove_file(&target).unwrap();
    std::os::unix::fs::symlink(root.join("outside"), &target).unwrap();
    let error = revalidate_candidate(&root, &planned).unwrap_err();
    assert_eq!(error.code(), "CPV-029");
}

// UB-04: the parent directory becomes a symlink.
#[test]
fn ub04_parent_becomes_symlink_rejected() {
    let root = admitted_sandbox("ub04");
    let target = root.join(TMP_DIR).join("candidate.tmp");
    fs::write(&target, b"frame").unwrap();
    let planned = PlannedIdentity::capture(&target).unwrap();
    let real_dir = root.join("real-tmp");
    fs::rename(root.join(TMP_DIR), &real_dir).unwrap();
    std::os::unix::fs::symlink(&real_dir, root.join(TMP_DIR)).unwrap();
    let error = revalidate_candidate(&root, &planned).unwrap_err();
    assert!(matches!(error.code(), "CPV-028" | "CPV-030"));
}

// UB-05: path aliases resolve to one object identity; cleanup scope is stable.
#[test]
fn ub05_root_alias_identity_stable() {
    let root = genesis_store("ub05", 1);
    let alias = root.join(".").join(GEN_DIR).join("gen-1.snap");
    let direct = root.join(GEN_DIR).join("gen-1.snap");
    assert_eq!(identity_of(&alias).unwrap(), identity_of(&direct).unwrap());
    safe_cleanup(&root, OWNER).unwrap();
    assert!(
        direct.is_file(),
        "alias resolution cannot widen cleanup scope"
    );
}

// UB-06: same generation name carrying a different store identity fails closed.
#[test]
fn ub06_same_name_different_store_identity_rejected() {
    let root = genesis_store("ub06", 0);
    fs::write(root.join(POINTER), b"foreign-store\n1\n").unwrap();
    let report = classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(report.diagnostic().code(), "CPV-016");
    safe_cleanup(&root, OWNER).expect_err("identity conflict blocks cleanup");
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// UB-07: a lock object sharing the name but not the inode fails guard revalidation.
#[test]
fn ub07_lock_same_name_different_inode_rejected() {
    let root = genesis_store("ub07", 0);
    let guard = kernel_guard("ub07", &root);
    let lock_path = root.join("writer.lock");
    let original = identity_of(&lock_path).unwrap();
    let replacement = root.join("lock-replacement.tmp");
    fs::write(&replacement, b"different-lock-record").unwrap();
    fs::rename(&replacement, &lock_path).unwrap();
    assert_ne!(identity_of(&lock_path).unwrap(), original);
    let error = guard
        .revalidate_identity()
        .expect_err("lock drift detected");
    assert!(
        error.code().starts_with("KLV-"),
        "kernel lock violation emitted, got {}",
        error.code()
    );
}

// UB-08: a hardlink alias to the protected genesis inode cannot be unlinked
// through a removable-looking generation name.
#[test]
fn ub08_hardlink_alias_to_genesis_rejected() {
    let root = genesis_store("ub08", 1);
    let proof = root.join(GEN_DIR).join("gen-1.snap");
    let alias = root.join(GEN_DIR).join("gen-7.snap");
    fs::hard_link(&proof, &alias).unwrap();
    assert_eq!(identity_of(&proof).unwrap(), identity_of(&alias).unwrap());
    let error = safe_cleanup(&root, OWNER).expect_err("hardlink alias fail-closed");
    assert_eq!(error.code(), "CPV-032");
    assert!(
        proof.is_file(),
        "the genesis inode survives via its protected name"
    );
}

// UB-09: a reader-pinned generation is not reclaimed by maintenance.
#[test]
fn ub09_reader_pinned_generation_preserved() {
    let root = genesis_store("ub09", 4);
    let guard = kernel_guard("ub09", &root);
    let mut engine =
        LocalHistoryMaintenance::admit(root.clone(), STORE.to_string(), OWNER.to_string()).unwrap();
    let mut pins = BTreeSet::new();
    pins.insert(2);
    let plan = engine.plan(&guard, &pins).unwrap();
    engine.execute(&guard, &plan, &pins).unwrap();
    assert!(root.join(GEN_DIR).join("gen-2.snap").is_file());
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// UB-10: a disk-head move after planning rejects execution.
#[test]
fn ub10_stale_disk_head_rejected() {
    let root = genesis_store("ub10", 3);
    let guard = kernel_guard("ub10", &root);
    let mut engine =
        LocalHistoryMaintenance::admit(root.clone(), STORE.to_string(), OWNER.to_string()).unwrap();
    let plan = engine.plan(&guard, &no_pins()).unwrap();
    // Move the pointer head without a protected commit: the stored plan head
    // no longer matches the live disk head.
    let current = pointer_generation(&root).unwrap();
    fs::write(root.join(POINTER), format!("{STORE}\n{}\n", current + 1)).unwrap();
    let error = engine
        .execute(&guard, &plan, &no_pins())
        .expect_err("stale head rejected");
    assert_eq!(error.code(), "HRV-011");
}

// UB-11: a planned file whose inode changes before the unlink invalidates the
// plan through the P45 identity hook.
#[test]
fn ub11_stale_plan_after_inode_swap_rejected() {
    let root = genesis_store("ub11", 4);
    let guard = kernel_guard("ub11", &root);
    let mut engine =
        LocalHistoryMaintenance::admit(root.clone(), STORE.to_string(), OWNER.to_string()).unwrap();
    let plan = engine.plan(&guard, &no_pins()).unwrap();
    // Swap an eligible generation's inode behind the plan's back, keeping
    // the frame bytes valid so inventory classification still succeeds and
    // the failure is purely the P45 identity revalidation.
    let target = root.join(GEN_DIR).join("gen-2.snap");
    let original_bytes = fs::read(&target).unwrap();
    let replacement = root.join(TMP_DIR).join("gen-2-replacement.tmp");
    fs::write(&replacement, original_bytes).unwrap();
    let original = identity_of(&target).unwrap();
    fs::rename(&replacement, &target).unwrap();
    assert_ne!(identity_of(&target).unwrap(), original);
    let error = engine
        .execute(&guard, &plan, &no_pins())
        .expect_err("identity drift invalidates the plan");
    assert_eq!(error.code(), "HRV-011");
    assert!(target.is_file(), "the swapped object is never unlinked");
}

// UB-12: when every identity stays stable, legitimate maintenance completes.
#[test]
fn ub12_stable_identity_allows_maintenance() {
    let root = genesis_store("ub12", 4);
    let guard = kernel_guard("ub12", &root);
    let mut engine =
        LocalHistoryMaintenance::admit(root.clone(), STORE.to_string(), OWNER.to_string()).unwrap();
    let plan = engine.plan(&guard, &no_pins()).unwrap();
    let report = engine.execute(&guard, &plan, &no_pins()).unwrap();
    assert!(report.failed().is_empty());
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
    assert!(root.join(GEN_DIR).join("gen-5.snap").is_file());
    assert!(!root.join(GEN_DIR).join("gen-2.snap").exists());
    // The parent directory identity remains observable and stable afterward.
    assert!(parent_identity_of(&root.join(GEN_DIR).join("gen-5.snap")).is_ok());
}
