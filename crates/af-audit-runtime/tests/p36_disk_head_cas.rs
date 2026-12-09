//! P36 DH-01..DH-16 authoritative disk-head CAS and stale-handle rejection
//! (AF-PHASE-P36-EXECUTION@1 §5), migrated to the P43 authority plane.
//!
//! Two independent store handles are opened against one genesis-verified
//! sandbox. After handle A advances the authoritative pointer, handle B still
//! remembers the old generation: the sealed authority revalidation plus the
//! disk-head CAS under the kernel lock fail closed without moving the pointer.
//! A refreshed handle can then start a legal new transaction. Cross-process
//! DH-12/DH-13 live in `p36_process_stale_state.rs`.

#[path = "p36_common/mod.rs"]
mod p36_common;

use af_audit_runtime::dti::DurableTransactionIntegrityViolation as DTI;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    DurableCommitOutcome, DurableRecoveryVerdict, DurableTransactionError,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use p36_common::{
    OWNER, STORE, SUPERVISOR, admit, authority, empty_state, genesis_store, guard, open_v1,
    pointer_generation, sandbox,
};
use std::fs;

fn assert_code(error: &DurableTransactionError, code: &str) {
    assert_eq!(error.code(), code, "observed {}", error.code());
}

fn foreign_guard(
    root: &std::path::Path,
    run: &str,
    store: &str,
    fence: u64,
) -> LocalKernelWriterGuard {
    let record = WriterLockRecord::new(
        run,
        SUPERVISOR,
        store,
        OWNER,
        &format!("{run}-start"),
        LocalWriterEpoch::from_u64(fence),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap();
    LocalKernelWriterGuard::acquire(root, record).unwrap()
}

// DH-01: a reopened handle observes the committed generation after one
// authorized business commit (genesis occupies generation 1).
#[test]
fn dh01_two_handles_share_old_generation() {
    let root = sandbox("dh01");
    let mut a = genesis_store(&root);
    {
        let g = guard(&root, "dh01-a", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh01-s1"),
            "tx-1",
            None,
            1,
        )
        .unwrap();
    }
    let b = open_v1(&root);
    assert_eq!(b.verdict, DurableRecoveryVerdict::CommittedV1);
    assert_eq!(b.generation, Some(2));
    let handle_b = b.store.unwrap();
    assert_eq!(handle_b.generation(), 2);
    assert_eq!(handle_b.revision(), 2);
}

// DH-02/DH-03/DH-14: A advances to generation 3; B's stale handle is rejected
// at the authority head revalidation and the pointer stays at generation 3.
#[test]
fn dh02_03_14_stale_handle_rejected_without_pointer_change() {
    let root = sandbox("dh02");
    let mut a = genesis_store(&root);
    {
        let g = guard(&root, "dh02-a1", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh02-s1"),
            "tx-1",
            None,
            1,
        )
        .unwrap();
    }
    let mut b = open_v1(&root).store.unwrap();
    {
        let g = guard(&root, "dh02-a2", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh02-s2"),
            "tx-2",
            Some(2),
            1,
        )
        .unwrap();
    }
    assert_eq!(pointer_generation(&root), Some(3));
    let g = guard(&root, "dh02-b", 1);
    let error = b
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh02-s3"),
            "tx-3",
            Some(2),
            1,
        )
        .unwrap_err();
    // P43: the sealed authority detects the moved head before the P36 CAS.
    assert_code(&error, GAV::StaleDiskHeadAtAuthorizedCommit.code());
    // DH-14: rejected CAS publishes nothing.
    assert_eq!(pointer_generation(&root), Some(3));
    assert_eq!(
        b.generation(),
        2,
        "stale handle memory must not silently advance"
    );
}

// DH-04: after refresh, an explicitly stale expected revision is still rejected
// by the reused P36 CAS layer.
#[test]
fn dh04_refreshed_handle_rejects_old_expected_revision() {
    let root = sandbox("dh04");
    let mut a = genesis_store(&root);
    {
        let g = guard(&root, "dh04-a1", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh04-s1"),
            "tx-1",
            None,
            1,
        )
        .unwrap();
    }
    let mut b = open_v1(&root).store.unwrap();
    {
        let g = guard(&root, "dh04-a2", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh04-s2"),
            "tx-2",
            Some(2),
            1,
        )
        .unwrap();
    }
    assert_eq!(b.refresh_disk_head().unwrap(), 3);
    let g = guard(&root, "dh04-b", 1);
    let error = b
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh04-s3"),
            "tx-3",
            Some(1),
            1,
        )
        .unwrap_err();
    assert_code(&error, DTI::StaleMemoryRevision.code());
    assert_eq!(pointer_generation(&root), Some(3));
}

// DH-05: a refreshed handle starts a legal new transaction at generation 4.
#[test]
fn dh05_refresh_then_legal_new_transaction_succeeds() {
    let root = sandbox("dh05");
    let mut a = genesis_store(&root);
    {
        let g = guard(&root, "dh05-a1", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh05-s1"),
            "tx-1",
            None,
            1,
        )
        .unwrap();
    }
    let mut b = open_v1(&root).store.unwrap();
    {
        let g = guard(&root, "dh05-a2", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh05-s2"),
            "tx-2",
            Some(2),
            1,
        )
        .unwrap();
    }
    b.refresh_disk_head().unwrap();
    let g = guard(&root, "dh05-b", 1);
    let receipt = b
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh05-s3"),
            "tx-3",
            Some(3),
            1,
        )
        .unwrap();
    assert_eq!(receipt.outcome, DurableCommitOutcome::Original);
    assert_eq!(receipt.generation, 4);
    assert_eq!(pointer_generation(&root), Some(4));
}

// DH-06: the pointer is replaced on disk while the handle memory is unchanged.
#[test]
fn dh06_pointer_advanced_under_handle_is_detected() {
    let root = sandbox("dh06");
    let mut a = genesis_store(&root);
    {
        let g = guard(&root, "dh06-a1", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh06-s1"),
            "tx-1",
            None,
            1,
        )
        .unwrap();
    }
    // B opens while the disk head is generation 2 and never refreshes.
    let mut b = open_v1(&root).store.unwrap();
    assert_eq!(b.generation(), 2);
    {
        let g = guard(&root, "dh06-a2", 1);
        a.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh06-s2"),
            "tx-2",
            Some(2),
            1,
        )
        .unwrap();
    }
    let g = guard(&root, "dh06-b", 1);
    let error = b
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("dh06-s3"),
            "tx-3",
            Some(2),
            1,
        )
        .unwrap_err();
    assert_code(&error, GAV::StaleDiskHeadAtAuthorizedCommit.code());
    assert_eq!(
        b.generation(),
        2,
        "the rejected handle keeps its stale memory"
    );
}

// DH-07: a pointer naming a head generation whose snapshot is missing. The
// generation-1 genesis proof stays intact; the reused CAS layer reports the
// missing business head with its historical DTI code.
#[test]
fn dh07_pointer_to_missing_snapshot_fails_closed() {
    let root = sandbox("dh07");
    let mut store = genesis_store(&root);
    {
        let g = guard(&root, "dh07-a", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("dh07-s1"),
                "tx-1",
                None,
                1,
            )
            .unwrap();
    }
    // Resolve authority before damaging the head; the proof itself stays intact.
    let auth = authority(&root);
    // The pointer now names generation 2; remove that head snapshot.
    fs::remove_file(root.join("generations/gen-2.snap")).unwrap();
    let g = guard(&root, "dh07-b", 1);
    let error = store
        .commit_with_local_store_authority(&auth, &g, &empty_state("dh07-s2"), "tx-2", Some(2), 1)
        .unwrap_err();
    assert_code(&error, DTI::DiskPointerSnapshotMissing.code());
}

// DH-08: the disk pointer names a corrupted business head snapshot.
#[test]
fn dh08_corrupted_head_snapshot_is_corruption_verdict() {
    let root = sandbox("dh08");
    let mut store = genesis_store(&root);
    {
        let g = guard(&root, "dh08-a", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("dh08-s1"),
                "tx-1",
                None,
                1,
            )
            .unwrap();
    }
    let snap = root.join("generations/gen-2.snap");
    let mut bytes = fs::read(&snap).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();
    // P40: corrupted-head classification is authority-free static analysis.
    let outcome = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(outcome.verdict, "DURABLE_CORRUPTED");
    assert!(outcome.diagnostic.is_some());
}

// DH-09 (P43): a legacy admitted store without genesis cannot use the retired
// guard-only commit entry at all; it fails closed with GAV-001, zero I/O.
#[test]
fn dh09_legacy_entry_fails_closed_without_authority() {
    let root = sandbox("dh09");
    let mut store = admit(&root);
    let g = guard(&root, "dh09", 1);
    let error = store
        .commit_idempotent_with_kernel_guard(&g, &empty_state("dh09-s1"), "tx-1", None, 1)
        .unwrap_err();
    assert_code(&error, GAV::LegacyV1CommitEntryRequiresAuthority.code());
    assert_eq!(pointer_generation(&root), None);
}

// DH-10: a valid lock bound to a different store identity cannot authorize
// this store's commit even with a sealed authority (GAV-017 boundary).
#[test]
fn dh10_foreign_store_guard_rejected() {
    let root = sandbox("dh10");
    let mut store = genesis_store(&root);
    // Authority is valid for the real store; the foreign guard must fail the
    // in-boundary lock continuity check rather than authority resolution.
    let auth = authority(&root);
    let g = foreign_guard(&root, "dh10", "p36-foreign-store", 1);
    let error = store
        .commit_with_local_store_authority(&auth, &g, &empty_state("dh10-s1"), "tx-1", None, 1)
        .unwrap_err();
    assert_code(&error, GAV::StoreIdentityConflictAtCommit.code());
}

// DH-11: when the transaction already exists, the disk head read returns the
// original logical result instead of publishing another generation.
#[test]
fn dh11_existing_transaction_returns_original_logical_result() {
    let root = sandbox("dh11");
    let mut a = genesis_store(&root);
    let state = empty_state("dh11-s1");
    let first = {
        let g = guard(&root, "dh11-a", 1);
        a.commit_with_local_store_authority(&authority(&root), &g, &state, "tx-shared", None, 1)
            .unwrap()
    };
    let mut b = open_v1(&root).store.unwrap();
    let g = guard(&root, "dh11-b", 1);
    let again = b
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-shared", Some(2), 1)
        .unwrap();
    assert_eq!(again.outcome, DurableCommitOutcome::ReplayedExisting);
    assert_eq!(again.receipt_identity, first.receipt_identity);
    assert_eq!(pointer_generation(&root), Some(2));
}

// DH-15: a conflicting commit leaves the index and the protected fact set
// unchanged.
#[test]
fn dh15_failed_commit_consumes_no_facts() {
    let root = sandbox("dh15");
    let mut store = genesis_store(&root);
    {
        let g = guard(&root, "dh15-a", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("dh15-s1"),
                "tx-1",
                None,
                1,
            )
            .unwrap();
    }
    let g = guard(&root, "dh15-b", 1);
    let error = store.commit_with_local_store_authority(
        &authority(&root),
        &g,
        &empty_state("dh15-different-material"),
        "tx-1",
        Some(2),
        1,
    );
    assert!(error.is_err());
    assert_eq!(store.indexed_transactions(), 1);
    assert_eq!(pointer_generation(&root), Some(2));
}

// DH-16: recovery after a writer handover never rolls the generation back.
#[test]
fn dh16_reopened_generation_is_monotonic_after_handover() {
    let root = sandbox("dh16");
    p36_common::initialize_genesis(&root);
    for tx in ["tx-1", "tx-2", "tx-3"] {
        let mut store = open_v1(&root)
            .store
            .expect("genesis store reopens through the protected bootstrap");
        let g = guard(&root, &format!("dh16-{tx}"), 1);
        let expected = (store.revision() > 0).then_some(store.revision());
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state(&format!("dh16-{tx}")),
                tx,
                expected,
                1,
            )
            .unwrap();
    }
    let final_outcome = open_v1(&root);
    assert_eq!(final_outcome.generation, Some(4));
    assert_eq!(final_outcome.store.unwrap().indexed_transactions(), 3);
}
