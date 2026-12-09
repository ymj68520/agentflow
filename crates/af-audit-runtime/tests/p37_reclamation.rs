//! P37 GC-01..GC-08 safe generation reclamation with real file removal
//! (AF-PHASE-P37-EXECUTION@1 §6/§9/§17B), migrated to the P43 authority plane.
//!
//! Each test performs genuine `unlink` operations inside its sandbox and then
//! reopens the store to prove the head remains recoverable. Genesis occupies
//! generation 1 and is a permanent retention root: reclamation can only remove
//! the historical business generations 2..head-1.

#[path = "p37_common/mod.rs"]
mod p37_common;

use af_audit_runtime::durable::{
    DurableRecoveryVerdict, HistoryRetentionError, LocalHistoryMaintenance, MaintenanceFaultPoint,
    MaintenanceOutcome,
};
use af_audit_runtime::hrv::HistoryRetentionViolation as HRV;
use p37_common::{
    STORE, commit_distinct, generation_exists, genesis_store, guard, maintenance, open_v1,
    pointer_generation, sandbox,
};
use std::collections::BTreeSet;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

fn assert_hrv(error: &HistoryRetentionError, expected: HRV) {
    assert_eq!(error.code(), expected.code(), "observed {}", error.code());
}

// GC-01: proven historical business generations are physically removed while
// the genesis proof and the head stay untouched.
#[test]
fn gc01_legal_historical_generation_reclaimed() {
    let root = sandbox("gc01");
    let mut store = genesis_store(&root);
    let (head, identities) = commit_distinct(&mut store, &root, "gc01", 3);
    assert_eq!(head, 4);
    assert!(generation_exists(&root, 1));

    let report = {
        let g = guard(&root, "gc01-maint", 1);
        let mut engine = maintenance(&root);
        let plan = engine.plan(&g, &no_pins()).unwrap();
        engine.execute(&g, &plan, &no_pins()).unwrap()
    };
    assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
    assert_eq!(report.removed().len(), 2);
    assert!(report.failed().is_empty());
    // Genesis root retained; business history reclaimed; head retained.
    assert!(generation_exists(&root, 1));
    assert!(!generation_exists(&root, 2));
    assert!(!generation_exists(&root, 3));
    assert!(generation_exists(&root, head));
    assert_eq!(pointer_generation(&root), Some(head));

    let recovered = open_v1(&root);
    assert_eq!(recovered.verdict, DurableRecoveryVerdict::CommittedV1);
    let recovered_store = recovered.store.expect("v1 handle recovered");
    assert_eq!(recovered_store.generation(), head);
    for identity in &identities {
        assert!(matches!(
            recovered_store.query_transaction(identity),
            af_audit_runtime::durable::DurableTransactionQuery::Found(_)
        ));
    }
}

// GC-02: multi-generation reclamation converges in one guarded execution.
#[test]
fn gc02_multiple_generations_reclaimed_together() {
    let root = sandbox("gc02");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "gc02", 5);
    assert_eq!(head, 6);
    let report = {
        let g = guard(&root, "gc02-maint", 1);
        let mut engine = maintenance(&root);
        let plan = engine.plan(&g, &no_pins()).unwrap();
        // Eligible business history: generations 2..5 (gen 1 is the root).
        assert_eq!(plan.eligible_paths().len(), 4);
        engine.execute(&g, &plan, &no_pins()).unwrap()
    };
    assert_eq!(report.removed().len(), 4);
    for generation in 2..head {
        assert!(!generation_exists(&root, generation));
    }
    assert!(generation_exists(&root, 1), "genesis root retained");
    assert!(generation_exists(&root, head));
}

// GC-03: a partial removal leaves the store coherent and the remaining
// candidate is reported rather than silently dropped.
#[test]
fn gc03_partial_removal_is_classified_and_recoverable() {
    let root = sandbox("gc03");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "gc03", 4);
    assert_eq!(head, 5);
    let plan = {
        let g = guard(&root, "gc03-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    let report = {
        let g = guard(&root, "gc03-partial", 1);
        let mut engine = maintenance(&root).with_fault(MaintenanceFaultPoint::AfterPartialRemoval);
        engine.execute(&g, &plan, &no_pins()).unwrap()
    };
    assert_eq!(report.outcome(), MaintenanceOutcome::Partial);
    assert_eq!(report.removed().len(), 1);
    assert_eq!(pointer_generation(&root), Some(head));

    let outcome = LocalHistoryMaintenance::classify_outcome(&root, STORE, &plan).unwrap();
    assert_eq!(outcome, MaintenanceOutcome::Partial);
    assert_eq!(open_v1(&root).verdict, DurableRecoveryVerdict::CommittedV1);
}

// GC-04: repeated maintenance is idempotent; a second run removes only what
// remains and a fresh plan then contains no business candidate.
#[test]
fn gc04_repeated_maintenance_is_idempotent() {
    let root = sandbox("gc04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gc04", 4);

    let first_plan = {
        let g = guard(&root, "gc04-a", 1);
        let mut engine = maintenance(&root);
        let plan = engine.plan(&g, &no_pins()).unwrap();
        let report = engine.execute(&g, &plan, &no_pins()).unwrap();
        assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
        plan
    };
    let rerun = {
        let g = guard(&root, "gc04-b", 1);
        let mut engine = maintenance(&root);
        engine.execute(&g, &first_plan, &no_pins()).unwrap()
    };
    assert!(rerun.removed().is_empty());
    assert!(rerun.failed().is_empty());
    assert_eq!(rerun.outcome(), MaintenanceOutcome::Completed);

    let g = guard(&root, "gc04-c", 1);
    let mut engine = maintenance(&root);
    let fresh = engine.plan(&g, &no_pins()).unwrap();
    assert!(fresh.eligible_paths().is_empty());
}

// GC-05: a directory-sync fault leaves the removals intact and fails closed.
#[test]
fn gc05_directory_sync_failure_fails_closed() {
    let root = sandbox("gc05");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "gc05", 3);
    let plan = {
        let g = guard(&root, "gc05-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    {
        let g = guard(&root, "gc05-sync", 1);
        let mut engine = maintenance(&root).with_fault(MaintenanceFaultPoint::DirectorySyncFailure);
        let error = engine.execute(&g, &plan, &no_pins()).unwrap_err();
        assert_hrv(&error, HRV::MaintenanceFaultDuringDirectorySync);
    }
    assert!(generation_exists(&root, head));
    assert_eq!(pointer_generation(&root), Some(head));
    assert_eq!(open_v1(&root).verdict, DurableRecoveryVerdict::CommittedV1);
}

// GC-06: maintenance ACK loss still reports a completed, idempotent state.
#[test]
fn gc06_maintenance_ack_loss_keeps_completed_state() {
    let root = sandbox("gc06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gc06", 3);
    let plan = {
        let g = guard(&root, "gc06-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    let g = guard(&root, "gc06-ack", 1);
    let mut engine = maintenance(&root).with_fault(MaintenanceFaultPoint::MaintenanceAckLoss);
    let report = engine.execute(&g, &plan, &no_pins()).unwrap();
    assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
    assert_eq!(report.ack_stage(), "MAINTENANCE_ACK_LOST");
    assert!(!report.removed().is_empty());
}

// GC-07: after a partial run, a restarted engine converges to COMPLETED while
// the genesis root stays on disk.
#[test]
fn gc07_takeover_after_partial_maintenance_converges() {
    let root = sandbox("gc07");
    let mut store = genesis_store(&root);
    let (head, identities) = commit_distinct(&mut store, &root, "gc07", 4);
    assert_eq!(head, 5);
    let plan = {
        let g = guard(&root, "gc07-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    {
        let g = guard(&root, "gc07-killed", 1);
        let mut engine = maintenance(&root).with_fault(MaintenanceFaultPoint::AfterPartialRemoval);
        let report = engine.execute(&g, &plan, &no_pins()).unwrap();
        assert_eq!(report.outcome(), MaintenanceOutcome::Partial);
    }
    {
        let g = guard(&root, "gc07-takeover", 1);
        let mut engine = maintenance(&root);
        let fresh = engine.plan(&g, &no_pins()).unwrap();
        let report = engine.execute(&g, &fresh, &no_pins()).unwrap();
        assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
        for generation in 2..head {
            assert!(!generation_exists(&root, generation));
        }
        assert!(generation_exists(&root, 1), "genesis root retained");
    }
    let recovered = open_v1(&root);
    assert_eq!(recovered.verdict, DurableRecoveryVerdict::CommittedV1);
    let handle = recovered.store.unwrap();
    for identity in &identities {
        assert!(matches!(
            handle.query_transaction(identity),
            af_audit_runtime::durable::DurableTransactionQuery::Found(_)
        ));
    }
}

// GC-08: reopen after full reclamation preserves revision, generation and the
// complete transaction index.
#[test]
fn gc08_reopen_after_reclamation_preserves_history() {
    let root = sandbox("gc08");
    let mut store = genesis_store(&root);
    let (head, identities) = commit_distinct(&mut store, &root, "gc08", 4);
    {
        let g = guard(&root, "gc08-maint", 1);
        let mut engine = maintenance(&root);
        let plan = engine.plan(&g, &no_pins()).unwrap();
        engine.execute(&g, &plan, &no_pins()).unwrap();
    }
    let recovered = open_v1(&root);
    let handle = recovered.store.unwrap();
    assert_eq!(handle.generation(), head);
    assert_eq!(handle.revision(), head);
    assert_eq!(handle.indexed_transactions(), identities.len());
    assert_eq!(pointer_generation(&root), Some(head));
}

// Guardless maintenance has no mutating entry point.
#[test]
fn gc_unmaintained_plan_always_rejected() {
    let root = sandbox("gc-unguarded");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "gc-unguarded", 2);
    let engine = maintenance(&root);
    let error = engine.attempt_unmaintained_plan().unwrap_err();
    assert_hrv(&error, HRV::ReclamationWithoutKernelGuardRejected);
    // Genesis and every business generation remain untouched.
    for generation in 1..=3 {
        assert!(generation_exists(&root, generation));
    }
}
