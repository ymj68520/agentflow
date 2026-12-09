//! P35 P0-3 commit-time writer linearization: CL-01..CL-08 and KL-11..KL-13
//! (AF-PHASE-P35-CONTINUATION@1 §2.7).
//!
//! These prove every protected file commit success now requires a held kernel
//! guard (`LocalKernelWriterGuard`), lock identity is validated at entry and
//! before pointer publish, and any failed validation leaves no generation,
//! pointer, record or receipt. Advisory scope only.

#[path = "p34_common/mod.rs"]
mod p34_common;

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    LocalFileTransactionStorePrototype, LocalRecoveryVerdict, classify_v0_static,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::klv::KernelLocalWriterViolation as KLV;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use p34_common::{OWNER, STORE, sandbox_root};
use std::fs;
use std::path::Path;

fn record(run: &str) -> WriterLockRecord {
    let start = format!("{run}-writer-start");
    WriterLockRecord::new(
        run,
        "p35-cl-supervisor",
        STORE,
        OWNER,
        &start,
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}

fn guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, record(run)).unwrap()
}

fn admit_store(root: &Path) -> LocalFileTransactionStorePrototype {
    LocalFileTransactionStorePrototype::admit(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .unwrap()
}

fn empty_state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p35", run, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn pointer_exists(root: &Path) -> bool {
    root.join("commit.pointer").is_file()
}

// CL-01: a guardless protected commit is refused with DLV-006 and creates nothing.
#[test]
fn cl01_guardless_commit_fails_closed_without_side_effects() {
    let root = sandbox_root("p35-cl01");
    let state = empty_state("p35-cl01");
    let mut store = admit_store(&root);

    let error = store.commit(&state, "tx-cl01").unwrap_err();
    assert_eq!(error, DLV::SandboxSingleWriterViolation);
    assert!(
        !pointer_exists(&root),
        "no pointer may be published without a guard"
    );
    assert!(!root.join("generations/gen-1.snap").is_file());
    let outcome = LocalFileTransactionStorePrototype::open(root.clone(), STORE).unwrap();
    assert_ne!(outcome.verdict, LocalRecoveryVerdict::Committed);
}

// CL-02 (P43): a replaced lock is detected by the guard's own revalidation;
// independently, the retired V0 commit entry always fails closed with GAV-002.
#[test]
fn cl02_lock_identity_drift_blocks_commit() {
    let root = sandbox_root("p35-cl02");
    let state = empty_state("p35-cl02");
    let mut store = admit_store(&root);
    let kernel_guard = guard(&root, "p35-cl02");

    // A same-UID cooperator replaces the lock path underneath the held guard.
    fs::remove_file(root.join("writer.lock")).unwrap();
    let _other = guard(&root, "p35-cl02-cooperator");

    // The original guard's open-object identity no longer matches the path.
    assert!(kernel_guard.revalidate_identity().is_err());
    // The retired V0 entry cannot publish regardless of lock state.
    let error = store
        .commit_with_kernel_guard(&kernel_guard, &state, "tx-cl02")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
}

// CL-03: a revision mismatch is rejected; exclusive locking prevents live drift.
#[test]
fn cl03_pointer_revision_mismatch_rejected() {
    let root = sandbox_root("p35-cl03");
    let kernel_guard = guard(&root, "p35-cl03");
    let error = kernel_guard
        .validate_commit(STORE, 0, Some(3), Some(4))
        .unwrap_err();
    assert!(matches!(
        error,
        KLV::KernelPointerRevisionMismatch | KLV::KernelExpectedRevisionMismatch
    ));
}

// CL-04: a stale fence with an old writer epoch is rejected.
#[test]
fn cl04_stale_fence_rejects_historical_writer() {
    let root = sandbox_root("p35-cl04");
    let kernel_guard = guard(&root, "p35-cl04");
    // The persisted fence (9) is ahead of this guard's initial epoch (1).
    let error = kernel_guard
        .validate_commit(STORE, 9, None, None)
        .unwrap_err();
    assert_eq!(error, KLV::KernelStaleWriterEpoch);
}

// CL-05/CL-06 (P43): the retired V0 entry returns GAV-002 before any modeled
// I/O can fire; no pointer is published and the in-memory generation stays 0.
#[test]
fn cl05_cl06_failed_commit_publishes_no_pointer_and_stays_consistent() {
    let root = sandbox_root("p35-cl05");
    let state = empty_state("p35-cl05");
    let mut store = admit_store(&root)
        .with_fault(af_audit_runtime::durable::LocalDurableFaultPoint::DuringTempWrite);
    let kernel_guard = guard(&root, "p35-cl05");

    let error = store
        .commit_with_kernel_guard(&kernel_guard, &state, "tx-cl05")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root), "the retired entry never publishes");
    assert_eq!(store.generation(), 0);

    // A second attempt in a fresh guard fails the same way (no poisoned state
    // and no V0 success path; V1 authority commits are covered by p36/p43).
    drop(kernel_guard);
    let state2 = empty_state("p35-cl05b");
    let mut clean = admit_store(&root);
    let guard2 = guard(&root, "p35-cl05-clean");
    let again = clean
        .commit_with_kernel_guard(&guard2, &state2, "tx-clean")
        .unwrap_err();
    assert_eq!(
        again.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
}

// CL-07 (P43): the lock still releases and reacquires across writers; the V0
// commit attempt itself stays fail-closed.
#[test]
fn cl07_lock_releases_after_successful_commit() {
    let root = sandbox_root("p35-cl07");
    let state = empty_state("p35-cl07");
    let mut store = admit_store(&root);
    {
        let kernel_guard = guard(&root, "p35-cl07");
        let error = store
            .commit_with_kernel_guard(&kernel_guard, &state, "tx-cl07")
            .unwrap_err();
        assert_eq!(
            error.code(),
            GAV::LegacyV0CommitEntryRequiresAuthority.code()
        );
    } // guard drops here, releasing the flock.
    // A second writer acquires the same lock object without contention.
    let _second = guard(&root, "p35-cl07-writer-b");
    assert!(!pointer_exists(&root));
}

// CL-08 (P43): both V0 commit symbols stay reachable but never produce a fact:
// the guardless one keeps DLV-006 and the guarded one fails closed with GAV-002.
#[test]
fn cl08_release_write_surface_inventory() {
    let root = sandbox_root("p35-cl08");
    let state = empty_state("p35-cl08");
    let mut store = admit_store(&root);

    // Legacy guardless symbol compiles but always fails closed.
    assert_eq!(
        store.commit(&state, "tx-old").unwrap_err(),
        DLV::SandboxSingleWriterViolation
    );
    // The guarded V0 entry is retired behind the global authority contract.
    let kernel_guard = guard(&root, "p35-cl08");
    let error = store
        .commit_with_kernel_guard(&kernel_guard, &state, "tx-locked")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
}

// KL-11: an old-epoch writer cannot resubmit after the fence advanced.
#[test]
fn kl11_stale_epoch_resubmit_rejected() {
    let root = sandbox_root("p35-kl11");
    let kernel_guard = guard(&root, "p35-kl11");
    // Fence advanced to epoch 5; this guard still holds epoch 1.
    assert_eq!(
        kernel_guard
            .validate_commit(STORE, 5, None, None)
            .unwrap_err(),
        KLV::KernelStaleWriterEpoch
    );
}

// KL-12 (P43): V0 resubmission is categorically rejected; the sandbox never
// reaches a committed state through the retired entry. Monotonic same-material
// resubmission on genesis-verified V1 stores is covered by p36/p43 suites.
#[test]
fn kl12_same_material_resubmit_is_monotonic() {
    let root = sandbox_root("p35-kl12");
    let state = empty_state("p35-kl12");
    let mut store = admit_store(&root);
    for run in ["p35-kl12-a", "p35-kl12-b"] {
        let g = guard(&root, run);
        let error = store
            .commit_with_kernel_guard(&g, &state, "tx-same")
            .unwrap_err();
        assert_eq!(
            error.code(),
            GAV::LegacyV0CommitEntryRequiresAuthority.code()
        );
    }
    let outcome = classify_v0_static(root.clone(), STORE).unwrap();
    assert_ne!(outcome.verdict, LocalRecoveryVerdict::Committed.as_str());
    assert_eq!(outcome.generation, None);
}

// KL-13: a resubmit carrying a stale pointer revision is rejected at the fence.
#[test]
fn kl13_stale_revision_resubmit_rejected() {
    let root = sandbox_root("p35-kl13");
    let kernel_guard = guard(&root, "p35-kl13");
    // Writer believes revision 2 but the store moved to 3.
    let error = kernel_guard
        .validate_commit(STORE, 0, Some(2), Some(3))
        .unwrap_err();
    assert!(matches!(
        error,
        KLV::KernelPointerRevisionMismatch | KLV::KernelExpectedRevisionMismatch
    ));
}
