//! P37 maintenance fault injection (20 points) and executable unsafe-GC
//! counterexamples (AF-PHASE-P37-EXECUTION@1 §11/§23).
//!
//! Injected faults never damage the real filesystem: they model stage failures
//! through the engine handle. Natural conditions (unknown file, foreign owner,
//! reader pin, index damage, capacity) are produced with real sandbox state.
//! The unsafe-GC tests prove that naive deletion outside the engine breaks
//! recovery, while the engine itself never removes a protected file.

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
use std::fs;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

fn code(error: &HistoryRetentionError) -> &str {
    error.code()
}

// Stable diagnostic/stage table for all 20 fault points.
#[test]
fn mf_fault_point_table_is_complete_and_stable() {
    assert_eq!(MaintenanceFaultPoint::ALL.len(), 20);
    let expected = [
        "HRV-049", "HRV-049", "HRV-050", "HRV-050", "HRV-050", "HRV-050", "HRV-051", "HRV-051",
        "HRV-051", "HRV-052", "HRV-052", "HRV-052", "HRV-053", "HRV-053", "HRV-051", "HRV-051",
        "HRV-051", "HRV-051", "HRV-051", "HRV-053",
    ];
    for (fault, expected_code) in MaintenanceFaultPoint::ALL.iter().zip(expected) {
        assert_eq!(fault.code(), expected_code);
        assert!(!fault.stage().is_empty());
    }
    // Governance and stage codes stay inside the HRV family.
    assert_eq!(
        HRV::LocalMaintenanceClaimedProductionDurable.code(),
        "HRV-054"
    );
}

// Faults 1-4: planning stage failures leave the disk untouched.
#[test]
fn mf01_to_04_plan_faults_change_nothing() {
    for fault in [
        MaintenanceFaultPoint::BeforeRootEnumeration,
        MaintenanceFaultPoint::AfterRootEnumeration,
        MaintenanceFaultPoint::BeforeReclamationPlan,
        MaintenanceFaultPoint::AfterReclamationPlan,
    ] {
        let root = sandbox(&format!("mf-plan-{fault:?}"));
        let mut store = genesis_store(&root);
        let (head, _) = commit_distinct(&mut store, &root, "mf", 4);
        let g = guard(&root, "mf-plan", 1);
        let mut engine = maintenance(&root).with_fault(fault);
        let error = engine.plan(&g, &no_pins()).unwrap_err();
        assert!(
            code(&error) == "HRV-049" || code(&error) == "HRV-050",
            "{} observed {}",
            fault.stage(),
            code(&error)
        );
        for generation in 1..=head {
            assert!(generation_exists(&root, generation));
        }
        assert_eq!(pointer_generation(&root), Some(head));
    }
}

// Faults 5-9: execution failures before/during removals.
#[test]
fn mf05_to_09_execution_removal_faults() {
    // 5/6 revalidation faults: the "before" fault emits the maintenance-stage
    // code HRV-050, while the modeled revalidation failure emits the real
    // stale-plan semantic code HRV-011.
    let cases = [
        (MaintenanceFaultPoint::BeforePointerRevalidation, "HRV-050"),
        (MaintenanceFaultPoint::PointerRevalidationFailure, "HRV-011"),
    ];
    for (fault, expected) in cases {
        let root = sandbox(&format!("mf-exec-{fault:?}"));
        let mut store = genesis_store(&root);
        commit_distinct(&mut store, &root, "mf", 3);
        let plan = {
            let g = guard(&root, "mf-plan", 1);
            maintenance(&root).plan(&g, &no_pins()).unwrap()
        };
        let g = guard(&root, "mf-exec", 1);
        let mut engine = maintenance(&root).with_fault(fault);
        let error = engine.execute(&g, &plan, &no_pins()).unwrap_err();
        assert_eq!(code(&error), expected);
    }

    // 7: before first removal -> error, zero removals.
    let root = sandbox("mf-before-first");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "mf", 3);
    let plan = {
        let g = guard(&root, "mf-plan", 1);
        maintenance(&root).plan(&g, &no_pins()).unwrap()
    };
    let g = guard(&root, "mf-exec", 1);
    let mut engine = maintenance(&root).with_fault(MaintenanceFaultPoint::BeforeFirstFileRemoval);
    let error = engine.execute(&g, &plan, &no_pins()).unwrap_err();
    assert_eq!(code(&error), "HRV-051");
    assert!(generation_exists(&root, 1));
    assert_eq!(pointer_generation(&root), Some(head));

    // 8: simulated removal failure -> partial report carrying the failure.
    let root = sandbox("mf-removal-fail");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "mf", 3);
    let plan = {
        let g = guard(&root, "mf-plan", 1);
        maintenance(&root).plan(&g, &no_pins()).unwrap()
    };
    let g = guard(&root, "mf-exec", 1);
    let mut engine = maintenance(&root).with_fault(MaintenanceFaultPoint::RemovalFailure);
    let report = engine.execute(&g, &plan, &no_pins()).unwrap();
    assert_eq!(report.outcome(), MaintenanceOutcome::Partial);
    assert!(report.removed().is_empty());
    assert_eq!(report.failed().len(), 1);

    // 9: after partial removal -> one real removal, then PARTIAL.
    let root = sandbox("mf-after-partial");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "mf", 4);
    let plan = {
        let g = guard(&root, "mf-plan", 1);
        maintenance(&root).plan(&g, &no_pins()).unwrap()
    };
    let g = guard(&root, "mf-exec", 1);
    let mut engine = maintenance(&root).with_fault(MaintenanceFaultPoint::AfterPartialRemoval);
    let report = engine.execute(&g, &plan, &no_pins()).unwrap();
    assert_eq!(report.outcome(), MaintenanceOutcome::Partial);
    assert_eq!(report.removed().len(), 1);
    assert!(generation_exists(&root, head));
    let outcome = LocalHistoryMaintenance::classify_outcome(&root, STORE, &plan).unwrap();
    assert_eq!(outcome, MaintenanceOutcome::Partial);
}

// Faults 10-14: sync and ACK stage failures.
#[test]
fn mf10_to_14_sync_and_ack_faults() {
    for fault in [
        MaintenanceFaultPoint::BeforeDirectorySync,
        MaintenanceFaultPoint::DirectorySyncFailure,
        MaintenanceFaultPoint::AfterDirectorySync,
    ] {
        let root = sandbox(&format!("mf-sync-{fault:?}"));
        let mut store = genesis_store(&root);
        let (head, _) = commit_distinct(&mut store, &root, "mf", 3);
        let plan = {
            let g = guard(&root, "mf-plan", 1);
            maintenance(&root).plan(&g, &no_pins()).unwrap()
        };
        let g = guard(&root, "mf-exec", 1);
        let mut engine = maintenance(&root).with_fault(fault);
        let error = engine.execute(&g, &plan, &no_pins()).unwrap_err();
        assert_eq!(code(&error), "HRV-052");
        assert_eq!(pointer_generation(&root), Some(head));
    }
    for fault in [
        MaintenanceFaultPoint::BeforeMaintenanceAck,
        MaintenanceFaultPoint::MaintenanceAckLoss,
    ] {
        let root = sandbox(&format!("mf-ack-{fault:?}"));
        let mut store = genesis_store(&root);
        commit_distinct(&mut store, &root, "mf", 3);
        let plan = {
            let g = guard(&root, "mf-plan", 1);
            maintenance(&root).plan(&g, &no_pins()).unwrap()
        };
        let g = guard(&root, "mf-exec", 1);
        let mut engine = maintenance(&root).with_fault(fault);
        let report = engine.execute(&g, &plan, &no_pins()).unwrap();
        assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
        assert_eq!(report.ack_stage(), "MAINTENANCE_ACK_LOST");
    }
}

// Fault 15: recovery during partial maintenance is classified, not silently
// treated as success (HRV-038 remains the explicit requirement code).
#[test]
fn mf15_recovery_during_partial_maintenance() {
    let root = sandbox("mf15");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "mf15", 4);
    let plan = {
        let g = guard(&root, "mf15-plan", 1);
        maintenance(&root).plan(&g, &no_pins()).unwrap()
    };
    // The exclusive maintenance guard is scoped so it releases before the
    // P40 protected recovery read (a shared bootstrap cannot take the lock
    // while an exclusive writer still holds it).
    {
        let g = guard(&root, "mf15-exec", 1);
        let report = maintenance(&root)
            .with_fault(MaintenanceFaultPoint::AfterPartialRemoval)
            .execute(&g, &plan, &no_pins())
            .unwrap();
        assert_eq!(report.outcome(), MaintenanceOutcome::Partial);
    }
    // The explicit partial-recovery diagnostic exists and stays stable.
    assert_eq!(HRV::MaintenancePartialRecoveryRequired.code(), "HRV-038");
    assert_eq!(
        LocalHistoryMaintenance::classify_outcome(&root, STORE, &plan).unwrap(),
        MaintenanceOutcome::Partial
    );
    assert_eq!(open_v1(&root).verdict, DurableRecoveryVerdict::CommittedV1);
    assert_eq!(pointer_generation(&root), Some(head));
}

// Fault 16: an unknown file encountered naturally blocks the plan.
#[test]
fn mf16_unknown_file_encountered() {
    let root = sandbox("mf16");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "mf16", 2);
    fs::write(root.join("generations").join("stray.log"), b"unknown").unwrap();
    let g = guard(&root, "mf16", 1);
    let error = maintenance(&root).plan(&g, &no_pins()).unwrap_err();
    assert_eq!(code(&error), HRV::ReclamationUnknownFileEncountered.code());
}

// Fault 17: foreign owner encountered at admission.
#[test]
fn mf17_foreign_owner_encountered() {
    let root = sandbox("mf17");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "mf17", 2);
    let error = LocalHistoryMaintenance::admit(
        root.clone(),
        STORE.to_string(),
        "mf17-foreign-owner".to_string(),
    )
    .unwrap_err();
    assert_eq!(code(&error), HRV::ReclamationForeignOwnerMarker.code());
}

// Fault 18: a reader reference keeps the generation out of the plan.
#[test]
fn mf18_reader_reference_present() {
    let root = sandbox("mf18");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "mf18", 3);
    let pins = BTreeSet::from([head - 1]);
    let g = guard(&root, "mf18", 1);
    let plan = maintenance(&root).plan(&g, &pins).unwrap();
    assert!(
        !plan
            .eligible_paths()
            .contains(&format!("generations/gen-{}.snap", head - 1))
    );
    // P43: generation 1 is the permanent genesis retention root and can never
    // appear in a reclamation plan, regardless of the P37 eligibility verdict.
    assert!(
        !plan
            .eligible_paths()
            .contains(&"generations/gen-1.snap".to_string()),
        "genesis retention root must never be reclaimable"
    );
}

// Fault 19: transaction index integrity failure blocks planning.
#[test]
fn mf19_transaction_index_integrity_failure() {
    let root = sandbox("mf19");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "mf19", 3);
    let path = root.join("generations").join(format!("gen-{head}.snap"));
    let mut bytes = fs::read(&path).unwrap();
    let idx = bytes.len() - 30;
    bytes[idx] ^= 0x0F;
    fs::write(&path, bytes).unwrap();
    let g = guard(&root, "mf19", 1);
    let error = maintenance(&root).plan(&g, &no_pins()).unwrap_err();
    assert_eq!(code(&error), HRV::RetentionRootSetIncomplete.code());
}

// Fault 20: capacity exhausted is reported through the capacity family.
#[test]
fn mf20_capacity_exhausted() {
    let counters = af_audit_runtime::durable::CapacityCounters {
        sandbox_bytes: 0,
        file_count: 128,
        transaction_count: 10,
        head_snapshot_bytes: 16,
        reclaimable_bytes: 0,
        reclaimable_files: 0,
    };
    let error =
        af_audit_runtime::durable::evaluate_budget_pressure(counters, 16, true).unwrap_err();
    assert_eq!(error, HRV::NoReclaimableCandidateUnderBudget);
    assert_eq!(MaintenanceFaultPoint::CapacityExhausted.code(), "HRV-053");
}

// UGC-1: naive deletion of the current generation breaks recovery — proof that
// reclamation outside the proven engine is unsafe.
#[test]
fn ugc01_deleting_current_generation_breaks_recovery() {
    let root = sandbox("ugc01");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "ugc01", 3);
    // A hostile/naive actor bypassing the engine removes the head.
    fs::remove_file(root.join("generations").join(format!("gen-{head}.snap"))).unwrap();
    // P40: a missing head is classified through authority-free static analysis.
    let outcome = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(outcome.verdict, "DURABLE_CORRUPTED");
    assert!(outcome.diagnostic.is_some());
}

// UGC-2: the engine never removes an unknown-owner file.
#[test]
fn ugc02_unknown_owner_file_is_preserved() {
    let root = sandbox("ugc02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ugc02", 2);
    let stray = root.join("generations").join("stray.bin");
    fs::write(&stray, b"do-not-touch").unwrap();
    let g = guard(&root, "ugc02", 1);
    assert!(maintenance(&root).plan(&g, &no_pins()).is_err());
    assert!(stray.exists(), "unknown ownership must be preserved");
}

// UGC-3: a reader-pinned generation is never removed even when otherwise
// eligible.
#[test]
fn ugc03_reader_pinned_generation_preserved() {
    let root = sandbox("ugc03");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "ugc03", 3);
    let pins = BTreeSet::from([head - 1]);
    let g = guard(&root, "ugc03", 1);
    let mut engine = maintenance(&root);
    let plan = engine.plan(&g, &pins).unwrap();
    let report = engine.execute(&g, &plan, &pins).unwrap();
    assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
    assert!(generation_exists(&root, head - 1));
}

// UGC-4: maintenance never creates or alters business commit facts.
#[test]
fn ugc04_maintenance_does_not_touch_business_state() {
    let root = sandbox("ugc04");
    let mut store = genesis_store(&root);
    let (head, identities) = commit_distinct(&mut store, &root, "ugc04", 4);
    let before = open_v1(&root);
    let before_count = before.store.unwrap().indexed_transactions();
    // Scope the exclusive guard so it releases before the protected recovery.
    {
        let g = guard(&root, "ugc04", 1);
        let mut engine = maintenance(&root);
        let plan = engine.plan(&g, &no_pins()).unwrap();
        let report = engine.execute(&g, &plan, &no_pins()).unwrap();
        assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
    }
    assert_eq!(pointer_generation(&root), Some(head));
    let after = open_v1(&root);
    let handle = after.store.unwrap();
    assert_eq!(handle.indexed_transactions(), before_count);
    assert_eq!(handle.indexed_transactions(), identities.len());
    assert_eq!(handle.generation(), head);
}
