//! P42 genesis lineage retention and GC-safe replay tests
//! (AF-PHASE-P42-EXECUTION@1 §8, GL-01..GL-16).
//!
//! The reused P37 maintenance engine would treat the generation-1 genesis proof
//! as an ordinary reclaimable historical generation (its empty index is
//! trivially inherited). These tests prove the P42 retention guard strips that
//! path from every plan and from the unlink double check, while genuinely
//! superseded business generations remain reclaimable and the genesis stays
//! replayable afterward.

mod p42_common;

use af_audit_runtime::durable::genesis::{
    assert_genesis_unlink_safe, guard_plan_for_genesis, is_genesis_proof_path,
    replay_genesis_lineage, verify_genesis_handoff, verify_genesis_lineage,
};
use af_audit_runtime::durable::{
    DurableTransactionQuery, LocalHistoryMaintenance, MaintenanceFaultPoint,
};
use af_audit_runtime::ghv::GenesisHandoffViolation as GHV;
use p42_common::*;
use std::collections::BTreeSet;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

/// Builds a genesis store with `commits` ordinary business transactions.
fn store_with_commits(run: &str, commits: u64) -> std::path::PathBuf {
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut handoff = handoff(run, &root);
    for index in 1..=commits {
        ordinary_commit(
            run,
            &mut handoff,
            &format!("tx-{run}-{index}"),
            &format!("business-{index}"),
        );
    }
    root
}

#[test]
fn gl01_genesis_then_generation_two_both_present() {
    let run = "gl01";
    let root = store_with_commits(run, 1);
    assert!(generation_exists(&root, 1));
    assert!(generation_exists(&root, 2));
    assert_eq!(pointer_generation(&root), Some(2));
}

#[test]
fn gl02_multiple_ordinary_commits_keep_one_genesis() {
    let run = "gl02";
    let root = store_with_commits(run, 4);
    assert_eq!(pointer_generation(&root), Some(5));
    let lineage = verify_genesis_lineage(&root, &request(run)).unwrap();
    assert_eq!(lineage.head_generation(), 5);
    assert_eq!(lineage.proof_generation(), 1);
}

#[test]
fn gl03_gc_recognizes_the_genesis_evidence_root() {
    let run = "gl03";
    let root = store_with_commits(run, 2);
    let lineage = verify_genesis_lineage(&root, &request(run)).unwrap();
    let roots = lineage.retention_roots();
    assert!(roots.contains("generations/gen-1.snap"));
    assert!(is_genesis_proof_path("generations/gen-1.snap"));
    assert!(!is_genesis_proof_path("generations/gen-2.snap"));
}

#[test]
fn gl04_generation_one_refused_while_it_is_the_unique_proof() {
    let run = "gl04";
    let root = store_with_commits(run, 4);
    let guard = kernel_guard(run, &root);
    let mut engine = LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string())
        .expect("maintenance admitted");
    let raw_plan = engine.plan(&guard, &no_pins()).expect("raw plan");

    // P43 closes GAP-P42-06 inside the engine: even the raw plan excludes
    // the genesis proof without any caller-side wrapper.
    assert!(
        !raw_plan
            .eligible_paths()
            .iter()
            .any(|path| is_genesis_proof_path(path)),
        "engine must protect the genesis root without a caller wrapper"
    );
    // The P42 wrapper helpers remain valid defense-in-depth on an
    // already-safe plan and on the unlink-time path check.
    let safe_plan = guard_plan_for_genesis(&raw_plan);
    assert!(
        !safe_plan
            .eligible_paths()
            .iter()
            .any(|path| is_genesis_proof_path(path))
    );
    let unlink_blocked = assert_genesis_unlink_safe("generations/gen-1.snap").unwrap_err();
    assert_eq!(
        unlink_blocked.ghv(),
        Some(GHV::GenesisUnlinkDoubleCheckFailed)
    );
    assert!(assert_genesis_unlink_safe("generations/gen-2.snap").is_ok());
}

#[test]
fn gl05_superseded_business_generations_still_reclaimable() {
    let run = "gl05";
    let root = store_with_commits(run, 4);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    assert!(
        !safe_plan.eligible_paths().is_empty(),
        "business history still reclaimed"
    );
    let report = engine.execute(&guard, &safe_plan, &no_pins()).unwrap();
    assert!(report.failed().is_empty());
    // The genesis proof survives; business generations were removed.
    assert!(generation_exists(&root, 1));
    assert!(generation_exists(&root, 5));
    assert!(!generation_exists(&root, 2));
}

#[test]
fn gl06_reopen_after_reclamation() {
    let run = "gl06";
    let root = store_with_commits(run, 4);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    engine.execute(&guard, &safe_plan, &no_pins()).unwrap();
    drop(guard);

    let reopened = verify_genesis_handoff(&root, &request(run)).expect("reopen after GC");
    assert_eq!(reopened.head_generation(), 5);
    assert_eq!(
        reopened.genesis_identity(),
        handoff(run, &root).genesis_identity()
    );
}

#[test]
fn gl07_genesis_replay_works_after_gc() {
    let run = "gl07";
    let root = store_with_commits(run, 4);
    let genesis_identity = verify_genesis_lineage(&root, &request(run))
        .unwrap()
        .genesis_identity()
        .to_string();
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    engine.execute(&guard, &safe_plan, &no_pins()).unwrap();

    let query = replay_genesis_lineage(&root, &request(run)).expect("genesis replay after GC");
    assert_eq!(query.verdict, "GENESIS_REPLAY_CONFIRMED");
    assert_eq!(query.receipt.genesis_identity(), genesis_identity);
    assert_eq!(query.receipt.generation(), 1);
}

#[test]
fn gl08_original_genesis_receipt_still_queryable_after_gc() {
    let run = "gl08";
    let root = store_with_commits(run, 3);
    let request_identity = verify_genesis_lineage(&root, &request(run))
        .unwrap()
        .request_identity()
        .to_string();
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    engine.execute(&guard, &safe_plan, &no_pins()).unwrap();

    let query = replay_genesis_lineage(&root, &request(run)).unwrap();
    // The genesis receipt domain is generation 1, never the business head.
    assert_eq!(query.receipt.request_identity(), request_identity);
    assert_eq!(query.receipt.generation(), 1);
    assert!(query.receipt.ack_stage().contains("SYNC"));
}

#[test]
fn gl09_business_transaction_replay_after_gc_appends_no_fact() {
    let run = "gl09";
    let root = store_with_commits(run, 4);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    engine.execute(&guard, &safe_plan, &no_pins()).unwrap();
    drop(guard);

    // The head snapshot is self-contained: its cumulative index still proves
    // every business transaction even though intermediate files are gone.
    let reopened = handoff(run, &root);
    let store = reopened.live_store();
    let query = store.query_transaction(&format!("tx-{run}-1"));
    assert!(matches!(query, DurableTransactionQuery::Found(_)));
    assert_eq!(store.indexed_transactions(), 4);
}

#[test]
fn gl10_different_material_conflict_after_gc() {
    let run = "gl10";
    let root = store_with_commits(run, 3);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    engine.execute(&guard, &safe_plan, &no_pins()).unwrap();

    let wrong = request_with_material(run, "tampered-material");
    let error = verify_genesis_lineage(&root, &wrong).expect_err("conflict after GC");
    assert_eq!(error.ghv(), Some(GHV::HandoffRequestIdentityMismatch));
}

#[test]
fn gl11_permit_single_use_holds_after_gc() {
    let run = "gl11";
    let root = store_with_commits(run, 3);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    engine.execute(&guard, &safe_plan, &no_pins()).unwrap();
    drop(guard);

    let mut handoff = handoff(run, &root);
    let head_before = handoff.head_generation();
    // Re-presenting an already-committed business transaction is an idempotent
    // replay: no generation advance and no duplicate protected fact.
    let receipt = ordinary_commit(run, &mut handoff, &format!("tx-{run}-1"), "business-1");
    assert_eq!(
        receipt.business_receipt.outcome.as_str(),
        "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
    );
    assert_eq!(receipt.head_after, head_before);
}

#[test]
fn gl12_store_identity_unchanged_across_gc() {
    let run = "gl12";
    let root = store_with_commits(run, 3);
    let before = verify_genesis_lineage(&root, &request(run)).unwrap();
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    engine.execute(&guard, &safe_plan, &no_pins()).unwrap();
    let after = verify_genesis_lineage(&root, &request(run)).unwrap();
    assert_eq!(before.store_identity(), after.store_identity());
    assert_eq!(before.genesis_identity(), after.genesis_identity());
    assert_eq!(before.lock_inode(), after.lock_inode());
}

#[test]
fn gl13_capacity_pressure_never_removes_the_genesis_proof() {
    let run = "gl13";
    let root = store_with_commits(run, 6);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let raw = engine.plan(&guard, &no_pins()).unwrap();
    // P43: the engine itself retains generation 1; the P42 wrapper is a
    // no-op on an already-safe plan and the proof survives every cycle.
    let safe = guard_plan_for_genesis(&raw);
    assert_eq!(safe.eligible_paths().len(), raw.eligible_paths().len());
    assert!(
        safe.eligible_paths()
            .iter()
            .all(|path| !is_genesis_proof_path(path))
    );
    assert!(generation_exists(&root, 1));
}

#[test]
fn gl14_maintenance_ack_loss_leaves_genesis_intact() {
    let run = "gl14";
    let root = store_with_commits(run, 3);
    let guard = kernel_guard(run, &root);
    let mut engine = LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string())
        .unwrap()
        .with_fault(MaintenanceFaultPoint::MaintenanceAckLoss);
    let safe_plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    let report = engine.execute(&guard, &safe_plan, &no_pins()).unwrap();
    assert_eq!(report.ack_stage(), "MAINTENANCE_ACK_LOST");
    assert!(generation_exists(&root, 1));
    assert!(replay_genesis_lineage(&root, &request(run)).is_ok());
}

#[test]
fn gl15_stale_reclamation_plan_is_rejected() {
    let run = "gl15";
    let root = store_with_commits(run, 3);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    drop(guard);

    // Advance the head after the plan was formed.
    let mut handoff = handoff(run, &root);
    ordinary_commit(run, &mut handoff, "tx-gl15-late", "late");
    let guard2 = kernel_guard(run, &root);
    let error = engine
        .execute(&guard2, &plan, &no_pins())
        .expect_err("stale plan rejected");
    assert_eq!(error.code(), "HRV-011");
    assert!(generation_exists(&root, 1));
}

#[test]
fn gl16_corrupted_genesis_history_fails_closed() {
    let run = "gl16";
    let root = store_with_commits(run, 3);
    // Damage the unique genesis proof.
    std::fs::write(
        root.join(GEN_DIR).join("gen-1.snap"),
        b"corrupted-genesis-frame",
    )
    .unwrap();
    let error = verify_genesis_lineage(&root, &request(run)).expect_err("corruption detected");
    assert!(matches!(
        error.ghv(),
        Some(GHV::HandoffGenesisProofNotV1 | GHV::GenesisProofLocationUnverifiable)
    ));
    // Maintenance cannot paper over the damage by reclaiming the proof: the
    // corrupted generation is ineligible, so no plan names it for removal and
    // the file stays on disk after execution.
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let plan = engine.plan(&guard, &no_pins()).expect("plan still forms");
    assert!(
        plan.eligible_paths()
            .iter()
            .all(|path| !is_genesis_proof_path(path)),
        "a corrupted genesis proof must never become reclaimable"
    );
    engine.execute(&guard, &plan, &no_pins()).unwrap();
    assert!(generation_exists(&root, 1));
}
