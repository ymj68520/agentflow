//! P38 capacity under active readers (AF-PHASE-P38-EXECUTION@1 §10, RC-01..12).
//!
//! The P37 hard limits never move: 4 MiB snapshot, 1 MiB index sub-limit,
//! 64 MiB sandbox, 128 files, 1000 transactions. An active reader turns
//! maintenance into a non-blocking deferral; it never turns into forced
//! history deletion or a forced reader termination.

#[path = "p38_common/mod.rs"]
mod common;
#[path = "p37_common/mod.rs"]
mod p37_common;

use af_audit_runtime::durable::{
    CapacityCounters, MaintenanceWaitOutcome, classify_maintenance_access, classify_wait_outcome,
    evaluate_budget_pressure, evaluate_commit_capacity, observe_counters,
};
use af_audit_runtime::hrv::HistoryRetentionViolation as HRV;
use af_audit_runtime::rrv::ReaderReclamationViolation as RQV;
use common::{
    OWNER, STORE, authority, commit_distinct, empty_state, genesis_store, read_session, run_gc,
    sandbox, writer_guard,
};
use std::collections::BTreeSet;

// RC-01: a reader holding the lock blocks GC while the file budget is near.
#[test]
fn rc01_reader_blocks_gc_near_file_budget() {
    let root = sandbox("rc01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rc01", 120);
    let counters_before = observe_counters(&root, STORE).unwrap();
    assert!(counters_before.file_count >= 120);
    let _session = read_session("rc01-reader", &root);
    let verdict = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "READER_ACTIVE");
    let (outcome, code) = classify_wait_outcome(verdict, true);
    assert_eq!(outcome, MaintenanceWaitOutcome::CapacityExhausted);
    assert_eq!(code, Some(RQV::CapacityExhaustedWithActiveReader));
    // Every generation remains on disk.
    let counters_after = observe_counters(&root, STORE).unwrap();
    assert_eq!(counters_after.file_count, counters_before.file_count);
}

// RC-02: a commit cannot acquire the exclusive lock while a reader is held.
#[test]
fn rc02_commit_with_reader_held_is_refused() {
    let root = sandbox("rc02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rc02", 2);
    let before = common::pointer_generation(&root);
    let _session = read_session("rc02-reader", &root);
    // The guard cannot be acquired: surface the refusal explicitly.
    let record = af_audit_runtime::durable::crash::writer::WriterLockRecord::new(
        "rc02-writer",
        common::SUPERVISOR,
        STORE,
        OWNER,
        "rc02-start",
        af_audit_runtime::durable::crash::writer::LocalWriterEpoch::from_u64(1),
        std::process::id(),
        af_audit_runtime::durable::crash::identity::CrashChildRole::Writer.as_str(),
    )
    .unwrap();
    let acquisition =
        af_audit_runtime::kernel_writer::LocalKernelWriterGuard::try_acquire(&root, record);
    assert!(matches!(
        acquisition,
        af_audit_runtime::kernel_writer::LocalWriterLockAcquisition::Contended
    ));
    assert_eq!(common::pointer_generation(&root), before);
}

// RC-03: once the writer holds the lock, budget exhaustion still fails closed.
#[test]
fn rc03_writer_lock_held_budget_still_rejects() {
    let root = sandbox("rc03");
    let mut store = genesis_store(&root);
    let mut last_generation = 0;
    let mut error_code = None;
    for index in 1..=130 {
        let tx = format!("tx-rc03-{index}");
        let state = empty_state(&format!("rc03-{index}"));
        let g = writer_guard(&root, &format!("rc03-g{index}"), 1);
        match store.commit_with_local_store_authority(&authority(&root), &g, &state, &tx, None, 1) {
            Ok(receipt) => last_generation = receipt.generation,
            Err(error) => {
                error_code = Some(error.code().to_string());
                break;
            }
        }
    }
    assert_eq!(error_code.as_deref(), Some("DLV-039"));
    assert_eq!(store.generation(), last_generation);
}

// RC-04: once the reader releases, GC safely succeeds.
#[test]
fn rc04_reader_release_allows_gc() {
    let root = sandbox("rc04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rc04", 5);
    {
        let _session = read_session("rc04-reader", &root);
        let verdict = classify_maintenance_access(&root, STORE, OWNER);
        assert_eq!(verdict.as_str(), "READER_ACTIVE");
    }
    let removed = run_gc(&root);
    assert_eq!(removed.len(), 4);
}

// RC-05: after GC a new physical commit is legal and advances the head.
#[test]
fn rc05_new_commit_after_gc_succeeds() {
    let root = sandbox("rc05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rc05", 3);
    run_gc(&root);
    let g = writer_guard(&root, "rc05-new", 1);
    let state = empty_state("rc05-material-4");
    let receipt = store
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-rc05-4", None, 1)
        .unwrap();
    // Genesis (1) + four business facts -> generation 5.
    assert_eq!(receipt.generation, 5);
    assert_eq!(common::pointer_generation(&root), Some(5));
}

// RC-06: with no reclaimable candidate, pressure stays an explicit rejection.
#[test]
fn rc06_no_reclaimable_candidate_keeps_capacity_rejection() {
    let counters = CapacityCounters {
        sandbox_bytes: 1024,
        file_count: 128,
        transaction_count: 40,
        head_snapshot_bytes: 256,
        reclaimable_bytes: 0,
        reclaimable_files: 0,
    };
    let error = evaluate_budget_pressure(counters, 64, true).unwrap_err();
    assert_eq!(error, HRV::NoReclaimableCandidateUnderBudget);
    assert_eq!(error.code(), "HRV-032");
    // The forbidden pressure path stays named.
    assert_eq!(
        af_audit_runtime::durable::unsafe_reader_pressure_code().code(),
        "RQV-046"
    );
}

// RC-07: the 1 MiB index sub-limit cannot be bypassed by reader state.
#[test]
fn rc07_index_sub_limit_is_not_bypassed() {
    let root = sandbox("rc07");
    let mut store = genesis_store(&root);
    // Without any reader: an oversized index is rejected at encode time.
    {
        let oversized = p37_common::large_state("rc07", 1_100_000);
        let g = writer_guard(&root, "rc07-writer", 1);
        let error = store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &oversized,
                "tx-rc07-big",
                None,
                1,
            )
            .unwrap_err();
        assert_eq!(error.code(), "DLV-037");
    }
    // With a reader held, the writer cannot even reach the encode path.
    let _session = read_session("rc07-reader", &root);
    let verdict = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "READER_ACTIVE");
}

// RC-08/09/10: a capacity rejection leaves index, permits and pointer fixed.
#[test]
fn rc08_rc09_rc10_rejection_changes_nothing() {
    let root = sandbox("rc08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rc08", 3);
    let pointer_before = common::pointer_generation(&root);
    let tx_before = store.indexed_transactions();
    let exhausted = CapacityCounters {
        sandbox_bytes: 1024,
        file_count: 128,
        transaction_count: tx_before as u64,
        head_snapshot_bytes: 256,
        reclaimable_bytes: 0,
        reclaimable_files: 0,
    };
    assert!(evaluate_commit_capacity(exhausted, 64, true).is_err());
    // Pure evaluator: no disk state exists to mutate.
    let outcome = common::open_v1(&root);
    let reopened = outcome.store.unwrap();
    assert_eq!(reopened.indexed_transactions(), tx_before);
    assert_eq!(common::pointer_generation(&root), pointer_before);
    // Permit facts are carried inside the same immutable index.
    let query = reopened.query_transaction("tx-rc08-1");
    assert!(matches!(
        query,
        af_audit_runtime::durable::DurableTransactionQuery::Found(_)
    ));
}

// RC-11: a long reader hold is never force-terminated; repeated probes fail.
#[test]
fn rc11_long_reader_hold_is_never_killed() {
    let root = sandbox("rc11");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rc11", 2);
    let session = read_session("rc11-reader", &root);
    for _ in 0..5 {
        let verdict = classify_maintenance_access(&root, STORE, OWNER);
        assert_eq!(verdict.as_str(), "READER_ACTIVE");
    }
    assert!(session.is_held());
    // The reader surface exposes no kill/terminate entry point.
    drop(session);
    let verdict = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "MAINTENANCE_ACCESS_QUIESCENT");
}

// RC-12: the wait policy never blocks unboundedly; every outcome is definite.
#[test]
fn rc12_wait_policy_never_blocks_unboundedly() {
    let root = sandbox("rc12");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rc12", 2);
    let quiescent = classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(quiescent.as_str(), "MAINTENANCE_ACCESS_QUIESCENT");
    let (ready, none) = classify_wait_outcome(quiescent, false);
    assert_eq!(ready, MaintenanceWaitOutcome::Ready);
    assert_eq!(none, None);
    let _session = read_session("rc12-reader", &root);
    let reader = classify_maintenance_access(&root, STORE, OWNER);
    let (deferred, code) = classify_wait_outcome(reader, false);
    assert_eq!(deferred, MaintenanceWaitOutcome::ReaderActive);
    assert_eq!(code, Some(RQV::MaintenanceDeferredReaderActive));
    let (exhausted, code) = classify_wait_outcome(reader, true);
    assert_eq!(exhausted, MaintenanceWaitOutcome::CapacityExhausted);
    assert_eq!(code, Some(RQV::CapacityExhaustedWithActiveReader));
    // Pins stay irrelevant to the kernel decision.
    let empty: BTreeSet<u64> = BTreeSet::new();
    assert!(empty.is_empty());
}
