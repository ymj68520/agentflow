//! P41 stable lock object first-creation contract (LK-01..LK-14,
//! AF-PHASE-P41-EXECUTION@1 §6). The genesis lock merges O_EXCL first
//! creation with a held exclusive flock and inode identity, so one namespace
//! has exactly one stable cooperative lock domain.

mod p41_common;

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::genesis::{GenesisLockEstablishment, GenesisLockGuard};
use af_audit_runtime::durable::{BootstrapLockMode, VerifiedLocalBootstrapSession};
use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use p41_common::*;
use std::fs;

fn reader_record(scope: &str) -> ReaderLockRecord {
    ReaderLockRecord::new(STORE, OWNER, "p41-lock-run", scope, std::process::id())
        .expect("valid reader record")
}

/// LK-01: a single initializer creates one stable lock object.
#[test]
fn lk01_single_initializer_creates_stable_lock() {
    let root = admitted_sandbox("lk01");
    let guard = GenesisLockGuard::establish(&root, writer_record("lk01")).expect("create");
    assert_eq!(guard.establishment(), GenesisLockEstablishment::Created);
    assert!(root.join(LOCK_NAME).exists());
    assert_ne!(guard.identity().inode(), 0);
    assert!(guard.is_held());
}

/// LK-02/LK-14: two simultaneous initializers cannot both create a domain.
#[test]
fn lk02_two_initializers_only_one_creates() {
    let root = admitted_sandbox("lk02");
    let first = GenesisLockGuard::establish(&root, writer_record("lk02a")).expect("first");
    assert_eq!(first.establishment(), GenesisLockEstablishment::Created);
    let second = GenesisLockGuard::establish(&root, writer_record("lk02b"));
    let err = second.expect_err("second initializer excluded while first holds flock");
    assert_eq!(err.code(), GNV::ConcurrentInitializerExcluded.code());
}

/// LK-03/LK-04: after the first holder releases, a same-namespace initializer
/// observes the existing object and reuses it rather than recreating.
#[test]
fn lk03_04_existing_object_is_reused_with_same_identity() {
    let root = admitted_sandbox("lk0304");
    let first_inode = {
        let guard = GenesisLockGuard::establish(&root, writer_record("lk0304a")).expect("first");
        guard.identity().inode()
    };
    // Releasing the guard drops the flock but retains the lock object.
    assert!(root.join(LOCK_NAME).exists());
    let second = GenesisLockGuard::establish(&root, writer_record("lk0304b")).expect("reuse");
    assert_eq!(
        second.establishment(),
        GenesisLockEstablishment::ReusedExisting
    );
    assert_eq!(
        second.identity().inode(),
        first_inode,
        "same object, same inode"
    );
}

/// LK-05: an owner-marker mismatch is refused by the admission gate before a
/// lock domain can be established; the lock primitive itself stays owner-agnostic.
#[test]
fn lk05_owner_marker_mismatch_refused() {
    let root = admitted_sandbox("lk05");
    plant_foreign_owner(&root);
    let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("lk05"),
        writer_record("lk05"),
    )
    .expect_err("admission gate rejects foreign owner before the lock");
    assert_eq!(err.code(), GNV::ForeignOwnerMarkerRejected.code());
    assert!(!root.join(LOCK_NAME).exists(), "no lock domain created");
}

/// LK-06: an existing lock object with an undecodable identity is not adopted.
#[test]
fn lk06_undetermined_store_identity_refused() {
    let root = admitted_sandbox("lk06");
    fs::write(root.join(LOCK_NAME), b"not-a-valid-lock-record").expect("malformed lock");
    let err = GenesisLockGuard::establish(&root, writer_record("lk06"))
        .expect_err("malformed lock identity");
    assert_eq!(err.code(), GNV::LockObjectReuseIdentityMismatch.code());
}

/// LK-07: normal release keeps the stable lock object on disk.
#[test]
fn lk07_normal_exit_retains_lock_object() {
    let root = admitted_sandbox("lk07");
    let guard = GenesisLockGuard::establish(&root, writer_record("lk07")).expect("create");
    guard.release().expect("release flock");
    assert!(
        root.join(LOCK_NAME).exists(),
        "lock object is never unlinked"
    );
}

/// LK-08: an abnormal exit (guard dropped without an explicit release) also
/// leaves the object, and recovery classifies the partial state.
#[test]
fn lk08_abnormal_exit_leaves_recoverable_lock() {
    let root = admitted_sandbox("lk08");
    {
        let _guard = GenesisLockGuard::establish(&root, writer_record("lk08")).expect("create");
        // Drop without release: simulates an aborted initializer.
    }
    assert!(root.join(LOCK_NAME).exists());
    let state =
        af_audit_runtime::durable::genesis::classify_genesis_state(&root, OWNER).expect("classify");
    assert_eq!(state.phase.as_str(), "GENESIS_LOCK_ESTABLISHED");
    assert!(
        !state.permits_fresh_genesis(),
        "partial lock is not a fresh namespace"
    );
}

/// LK-09: deleting the lock and recreating it cannot resurrect authority over
/// other materials; the namespace is no longer genuinely fresh.
#[test]
fn lk09_lock_recreation_does_not_reauthorize_unknown_material() {
    let root = admitted_sandbox("lk09");
    let guard = GenesisLockGuard::establish(&root, writer_record("lk09")).expect("create");
    drop(guard);
    // An interrupted candidate survives the lock recreation.
    plant_prepared_candidate(&root);
    let _ = fs::remove_file(root.join(LOCK_NAME));
    let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("lk09"),
        writer_record("lk09b"),
    )
    .expect_err("candidate material blocks a fresh claim even after lock recreate");
    assert_eq!(err.code(), GNV::PartialGenesisNotFresh.code());
}

/// LK-10: a held guard detects replacement of the path object (inode drift).
#[test]
fn lk10_same_name_different_inode_detected_while_held() {
    let root = admitted_sandbox("lk10");
    let guard = GenesisLockGuard::establish(&root, writer_record("lk10")).expect("create");
    // A same-UID cooperator unlinks and recreates the path while the guard holds
    // the flock on the original (now unlinked) inode.
    let _ = fs::remove_file(root.join(LOCK_NAME));
    fs::write(root.join(LOCK_NAME), b"replacement").expect("replacement object");
    let err = guard
        .revalidate_identity()
        .expect_err("inode drift detected");
    assert_eq!(err.code(), GNV::LockInodeMismatch.code());
}

/// LK-11: a symlink at the lock path cannot escape the sandbox.
#[test]
fn lk11_symlink_escape_rejected() {
    let root = admitted_sandbox("lk11");
    let outside = root.parent().unwrap().join("p41-lk11-outside");
    let _ = fs::remove_file(&outside);
    fs::write(&outside, b"foreign").expect("outside target");
    std::os::unix::fs::symlink(&outside, root.join(LOCK_NAME)).expect("symlink");
    let err = GenesisLockGuard::establish(&root, writer_record("lk11"))
        .expect_err("symlink escape blocked");
    assert_eq!(err.code(), DLV::SandboxSymlinkEscape.code());
    let _ = fs::remove_file(&outside);
}

/// LK-12: an existing committed store missing its lock object is not fresh and
/// the missing lock is reported rather than self-created.
#[test]
fn lk12_committed_store_without_lock_not_fresh() {
    let root = admitted_sandbox("lk12");
    std::fs::write(root.join(POINTER), format!("{STORE}\n1\n")).expect("pointer");
    let observed =
        af_audit_runtime::durable::genesis::inspect_materials(&root, OWNER).expect("inspect");
    assert!(observed.pointer_generation.is_some());
    assert!(!observed.lock_present);
    let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request("lk12"),
        writer_record("lk12"),
    )
    .expect_err("committed head without lock is not re-initializable");
    assert_eq!(err.code(), GNV::DifferentRequestSameStoreConflict.code());
}

/// LK-13: a read-only bootstrap never creates a lock object.
#[test]
fn lk13_readonly_bootstrap_does_not_create_lock() {
    let root = admitted_sandbox("lk13");
    assert!(!root.join(LOCK_NAME).exists());
    let err = VerifiedLocalBootstrapSession::open(
        &root,
        reader_record("lk13-scope"),
        BootstrapLockMode::ReadOnlyExisting,
    )
    .expect_err("missing lock fails closed");
    assert_eq!(err.code(), BOV::BootstrapLockObjectMissing.code());
    assert!(!root.join(LOCK_NAME).exists(), "no lock was self-created");
}

/// LK-14 is covered jointly with LK-02; assert the stable count of domains.
#[test]
fn lk14_one_namespace_one_domain_under_contention() {
    let root = admitted_sandbox("lk14");
    let _first = GenesisLockGuard::establish(&root, writer_record("lk14a")).expect("domain");
    for _ in 0..3 {
        let err = GenesisLockGuard::establish(&root, writer_record("lk14b"))
            .expect_err("every contender is excluded");
        assert_eq!(err.code(), GNV::ConcurrentInitializerExcluded.code());
    }
    // Exactly one lock object exists despite four attempts.
    assert!(root.join(LOCK_NAME).is_file());
}
