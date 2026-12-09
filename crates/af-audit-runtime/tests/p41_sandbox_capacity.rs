//! P41 sandbox containment, foreign-material rejection and capacity closure
//! (AF-PHASE-P41-EXECUTION@1 §13). Unknown material blocks a fresh claim, path
//! and symlink escapes fail closed, and capacity failures never return ACK.

mod p41_common;

use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::genesis::{admit_fresh_genesis, inspect_materials};
use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use p41_common::*;

/// A non-existent root is not an admissible sandbox.
#[test]
fn sc01_missing_root_rejected() {
    let root = std::path::Path::new(BASE).join("sc01-does-not-exist");
    let _ = std::fs::remove_dir_all(&root);
    let err = admit_fresh_genesis(&root, &request("sc01"), writer_record("sc01"))
        .expect_err("missing root fails closed");
    assert_eq!(err.code(), GNV::SandboxAdmissionNotApproved.code());
}

/// An unexplained root-level file blocks the fresh-namespace claim.
#[test]
fn sc02_unknown_file_blocks_fresh_claim() {
    let root = admitted_sandbox("sc02");
    plant_unknown_file(&root, "mystery.dat");
    let observed = inspect_materials(&root, OWNER).expect("inspect");
    assert!(!observed.unknown_entries.is_empty());
    let err = admit_fresh_genesis(&root, &request("sc02"), writer_record("sc02"))
        .expect_err("unknown material is not fresh");
    assert_eq!(err.code(), GNV::UnknownDurableMaterialPresent.code());
}

/// A symlink inside the sandbox is unknown material and cannot authorize init.
#[test]
fn sc03_symlink_entry_is_contained() {
    let root = admitted_sandbox("sc03");
    let outside = root.parent().unwrap().join("sc03-outside");
    std::fs::write(&outside, b"foreign").expect("outside");
    std::os::unix::fs::symlink(&outside, root.join("link-escape")).expect("symlink");
    let err = admit_fresh_genesis(&root, &request("sc03"), writer_record("sc03"))
        .expect_err("symlink material blocks genesis");
    assert_eq!(err.code(), GNV::UnknownDurableMaterialPresent.code());
    let _ = std::fs::remove_file(&outside);
}

/// A symlink placed at the lock path is rejected by containment.
#[test]
fn sc04_lock_symlink_escape_rejected() {
    let root = admitted_sandbox("sc04");
    let outside = root.parent().unwrap().join("sc04-outside-lock");
    std::fs::write(&outside, b"foreign").expect("outside");
    std::os::unix::fs::symlink(&outside, root.join(LOCK_NAME)).expect("lock symlink");
    let err = af_audit_runtime::durable::genesis::GenesisLockGuard::establish(
        &root,
        writer_record("sc04"),
    )
    .expect_err("lock symlink escape blocked");
    assert_eq!(err.code(), DLV::SandboxSymlinkEscape.code());
    let _ = std::fs::remove_file(&outside);
}

/// A malformed identity (path separator) is rejected, not canonicalized away.
#[test]
fn sc05_identity_path_separator_rejected() {
    let root = admitted_sandbox("sc05");
    let mut bad = request("sc05");
    bad.store_identity = "../escape".to_string();
    let err = admit_fresh_genesis(&root, &bad, writer_record("sc05"))
        .expect_err("identity with separator rejected");
    assert_eq!(err.code(), GNV::GenesisRequestIdentityMissing.code());
}

/// A prepared candidate means the namespace is not fresh.
#[test]
fn sc06_prepared_candidate_blocks_initialization() {
    let root = admitted_sandbox("sc06");
    plant_prepared_candidate(&root);
    let err = admit_fresh_genesis(&root, &request("sc06"), writer_record("sc06"))
        .expect_err("prepared candidate is partial, not empty");
    assert_eq!(err.code(), GNV::PartialGenesisNotFresh.code());
}

/// Distinct run identities produce distinct request identities.
#[test]
fn sc07_run_identity_uniqueness() {
    let a =
        af_audit_runtime::durable::genesis::GenesisRequestIdentity::from_request(&request("sc07a"));
    let b =
        af_audit_runtime::durable::genesis::GenesisRequestIdentity::from_request(&request("sc07b"));
    assert_ne!(a, b);
}

/// A foreign-owned sandbox is not cleaned by the ownership-verified cleanup.
#[test]
fn sc08_foreign_owner_resists_cleanup() {
    let root = admitted_sandbox("sc08");
    plant_foreign_owner(&root);
    let result = af_audit_runtime::durable::safe_cleanup(&root, OWNER);
    assert!(result.is_err(), "foreign owner marker blocks cleanup");
}

/// The genesis run writes only inside its own target sandbox root.
#[test]
fn sc09_genesis_stays_inside_sandbox() {
    let root = fresh_sandbox("sc09");
    let receipt = initialize("sc09", &root);
    assert_eq!(receipt.generation(), 1);
    for name in [LOCK_NAME, OWNER_MARKER, POINTER, GEN_DIR, TMP_DIR] {
        assert!(root.join(name).exists(), "expected sandbox entry {name}");
    }
    // No file escapes to the parent.
    let parent = root.parent().unwrap();
    assert!(!parent.join(POINTER).exists());
}
