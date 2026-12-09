//! P38 maintenance reader-quiescence tests
//! (AF-PHASE-P38-EXECUTION@1 §6.5, cases RQ-01..RQ-12).
//!
//! Quiescence is proven by the kernel lock itself: a protocol-following reader
//! holds a shared `flock` on the same stable lock object maintenance needs
//! exclusively, so an empty declared pin set can never stand in for
//! quiescence. The P37 ten-predicate eligibility and double disk-head
//! confirmation remain in force.

#[path = "p38_common/mod.rs"]
mod common;

use af_audit_runtime::durable::crash::writer::WriterLockRecord;
use af_audit_runtime::durable::{
    DurableRecoveryVerdict, MaintenanceOutcome, assert_same_lock_domain,
    classify_maintenance_access, inspect_inventory,
};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::rrv::ReaderReclamationViolation as RQV;
use common::{
    OWNER, STORE, admit, authority, commit_distinct, empty_state, genesis_store, maintenance,
    open_v1, read_session, reader_guard, run_gc, sandbox, writer_guard,
};
use std::collections::BTreeSet;
use std::fs;

fn try_gc(root: &std::path::Path) -> Result<af_audit_runtime::durable::ReclamationReport, String> {
    let record = WriterLockRecord::new(
        "p38-rq-gc",
        common::SUPERVISOR,
        STORE,
        OWNER,
        "p38-rq-gc-start",
        af_audit_runtime::durable::crash::writer::LocalWriterEpoch::from_u64(1),
        std::process::id(),
        af_audit_runtime::durable::crash::identity::CrashChildRole::Writer.as_str(),
    )
    .unwrap();
    let guard =
        LocalKernelWriterGuard::acquire(root, record).map_err(|klv| klv.code().to_string())?;
    let mut engine = maintenance(root);
    let plan = engine
        .plan(&guard, &BTreeSet::new())
        .map_err(|e| e.code().to_string())?;
    engine
        .execute(&guard, &plan, &BTreeSet::new())
        .map_err(|e| e.code().to_string())
}

// RQ-01: one reader holding the shared lock refuses maintenance.
#[test]
fn rq01_reader_held_gc_refused() {
    let root = sandbox("rq01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq01", 3);
    let _session = read_session("rq01-reader", &root);
    let verdict = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "READER_ACTIVE");
    let error = try_gc(&root).expect_err("gc cannot start");
    assert_eq!(error, "KLV-001");
    // All historical generations remain on disk.
    assert!(common::generation_exists(&root, 1));
}

// RQ-02: two readers holding shared locks refuse maintenance.
#[test]
fn rq02_two_readers_gc_refused() {
    let root = sandbox("rq02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq02", 3);
    let _a = read_session("rq02-a", &root);
    let _b = read_session("rq02-b", &root);
    let verdict = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "READER_ACTIVE");
    assert!(try_gc(&root).is_err());
}

// RQ-03: one reader releases while another remains: maintenance stays refused.
#[test]
fn rq03_partial_release_keeps_remaining_reader_blocking() {
    let root = sandbox("rq03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq03", 3);
    let session_a = read_session("rq03-a", &root);
    let _b = read_session("rq03-b", &root);
    session_a.release().unwrap();
    let verdict = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "READER_ACTIVE");
    assert!(try_gc(&root).is_err());
}

// RQ-04: once every reader releases, maintenance succeeds and records
// quiescence evidence.
#[test]
fn rq04_all_readers_released_gc_succeeds() {
    let root = sandbox("rq04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq04", 3);
    {
        let _a = read_session("rq04-a", &root);
        let _b = read_session("rq04-b", &root);
    }
    let record = WriterLockRecord::new(
        "p38-rq04",
        common::SUPERVISOR,
        STORE,
        OWNER,
        "p38-rq04-start",
        af_audit_runtime::durable::crash::writer::LocalWriterEpoch::from_u64(1),
        std::process::id(),
        af_audit_runtime::durable::crash::identity::CrashChildRole::Writer.as_str(),
    )
    .unwrap();
    let guard = LocalKernelWriterGuard::acquire(&root, record).unwrap();
    let mut engine = maintenance(&root);
    let plan = engine.plan(&guard, &BTreeSet::new()).unwrap();
    let evidence = engine.quiescence_evidence().expect("quiescence captured");
    assert!(evidence.all_passed());
    assert_eq!(evidence.predicates().len(), 6);
    let report = engine.execute(&guard, &plan, &BTreeSet::new()).unwrap();
    assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
}

// RQ-05: guards bound to different lock inodes are not one protection domain.
#[test]
fn rq05_different_lock_inode_refuses_same_domain_claim() {
    let root_a = sandbox("rq05-a");
    let root_b = sandbox("rq05-b");
    // The second sandbox is a fully admitted foreign run with its own marker.
    let _foreign_store = admit(&root_b);
    let mut store = genesis_store(&root_a);
    commit_distinct(&mut store, &root_a, "rq05", 1);
    let reader_a = reader_guard(&root_a, "rq05-reader-a");
    let reader_b = reader_guard(&root_b, "rq05-reader-b");
    assert_ne!(reader_a.identity(), reader_b.identity());
    let error = assert_same_lock_domain(reader_a.identity(), reader_b.identity())
        .expect_err("different inodes refuse same domain");
    assert_eq!(error, RQV::CoordinationLockObjectMismatch);
    // Same-object guards pass.
    let reader_c = reader_guard(&root_a, "rq05-reader-c");
    assert!(assert_same_lock_domain(reader_a.identity(), reader_c.identity()).is_ok());
}

// RQ-06: an empty pin set while a shared lock is held still blocks GC.
#[test]
fn rq06_empty_pin_set_with_held_lock_still_blocks_gc() {
    let root = sandbox("rq06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq06", 3);
    let _session = read_session("rq06-reader", &root);
    let empty_pins: BTreeSet<u64> = BTreeSet::new();
    assert!(empty_pins.is_empty());
    // The kernel lock, not the pin set, drives the refusal.
    let verdict = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.code(), Some(RQV::MaintenanceDeferredReaderActive));
    assert!(try_gc(&root).is_err());
    assert!(common::generation_exists(&root, 2));
}

// RQ-07: after the guard is released the interface cannot claim an active
// protected read.
#[test]
fn rq07_released_guard_cannot_claim_safe_read() {
    let root = sandbox("rq07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq07", 2);
    let mut session = read_session("rq07-reader", &root);
    session.release_guard().unwrap();
    assert!(!session.is_held());
    let error = session.read_current_head().expect_err("no protected read");
    assert_eq!(error.code(), "RQV-005");
    // With the reader gone, maintenance access is quiescent again.
    let verdict = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "MAINTENANCE_ACCESS_QUIESCENT");
}

// RQ-08: a pointer-changing commit cannot enter while a reader is active.
#[test]
fn rq08_pointer_change_blocked_while_reader_held() {
    let root = sandbox("rq08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq08", 2);
    let before = common::pointer_generation(&root);
    let _session = read_session("rq08-reader", &root);
    let record = WriterLockRecord::new(
        "p38-rq08",
        common::SUPERVISOR,
        STORE,
        OWNER,
        "p38-rq08-start",
        af_audit_runtime::durable::crash::writer::LocalWriterEpoch::from_u64(1),
        std::process::id(),
        af_audit_runtime::durable::crash::identity::CrashChildRole::Writer.as_str(),
    )
    .unwrap();
    assert!(LocalKernelWriterGuard::acquire(&root, record).is_err());
    let after = common::pointer_generation(&root);
    assert_eq!(before, after);
}

// RQ-09: a stale plan is still rejected with HRV-011.
#[test]
fn rq09_stale_plan_still_rejected() {
    let root = sandbox("rq09");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq09", 3);
    let guard_one = writer_guard(&root, "rq09-plan", 1);
    let mut engine = maintenance(&root);
    let plan = engine.plan(&guard_one, &BTreeSet::new()).unwrap();
    drop(guard_one);
    // Advance the disk head, invalidating the pinned plan.
    {
        let g = writer_guard(&root, "rq09-advance", 1);
        let state = empty_state("rq09-new-material");
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-rq09-4", None, 1)
            .unwrap();
    }
    let guard_two = writer_guard(&root, "rq09-execute", 1);
    let error = engine
        .execute(&guard_two, &plan, &BTreeSet::new())
        .expect_err("stale plan refused");
    assert_eq!(error.code(), "HRV-011");
}

// RQ-10: unknown files and foreign owners continue to fail closed.
#[test]
fn rq10_unknown_and_foreign_fail_closed() {
    let root = sandbox("rq10");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq10", 2);
    fs::write(root.join("generations").join("stray.bin"), b"x").unwrap();
    let guard = writer_guard(&root, "rq10-gc", 1);
    let mut engine = maintenance(&root);
    let error = engine
        .plan(&guard, &BTreeSet::new())
        .expect_err("unknown blocks");
    assert_eq!(error.code(), "HRV-001");
    // A foreign-store inventory is rejected through the pointer identity check.
    let foreign = inspect_inventory(&root, "foreign-store", OWNER);
    assert_eq!(
        foreign.expect_err("foreign store rejected").code(),
        "HRV-002"
    );
}

// RQ-11: replay after successful maintenance stays idempotent.
#[test]
fn rq11_replay_after_gc_stays_idempotent() {
    let root = sandbox("rq11");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rq11", 3);
    run_gc(&root);
    let g = writer_guard(&root, "rq11-replay", 1);
    let state = empty_state("rq11-material-1");
    let receipt = store
        .commit_with_local_store_authority(&authority(&root), &g, &state, &identities[0], None, 1)
        .unwrap();
    assert_eq!(
        receipt.outcome.as_str(),
        "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
    );
    // The first business fact was published at generation 2; generation 1
    // is the permanent genesis root.
    assert_eq!(receipt.generation, 2);
}

// RQ-12: a failed maintenance attempt changes no business commit state.
#[test]
fn rq12_failed_maintenance_changes_no_business_state() {
    let root = sandbox("rq12");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rq12", 3);
    let before = open_v1(&root);
    let before_generation = before.generation;
    let before_txs = before.store.as_ref().unwrap().indexed_transactions();
    let _session = read_session("rq12-reader", &root);
    assert!(try_gc(&root).is_err());
    let after = open_v1(&root);
    assert_eq!(after.verdict, DurableRecoveryVerdict::CommittedV1);
    assert_eq!(after.generation, before_generation);
    assert_eq!(after.store.unwrap().indexed_transactions(), before_txs);
    // Every generation file remains in place.
    assert!(common::generation_exists(&root, before_generation.unwrap()));
}
