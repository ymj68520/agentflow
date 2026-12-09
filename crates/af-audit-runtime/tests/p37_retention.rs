//! P37 RT-01..RT-08 retention root set and reclamation eligibility
//! (AF-PHASE-P37-EXECUTION@1 §4/§5/§17A).
//!
//! Every assertion is backed by real sandbox files: classifications come from
//! `inspect_inventory`, eligibility from the ten-predicate proof, and plans
//! from the guarded maintenance engine. No file is removed in this file.

#[path = "p37_common/mod.rs"]
mod p37_common;

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    DurableRetentionRootSet, FileReferenceRecord, HistoryRetentionError, MaintenanceOutcome,
    ReaderPins, SandboxFileClass, build_retention_root_set, evaluate_eligibility,
    inspect_inventory,
};
use af_audit_runtime::hrv::HistoryRetentionViolation as HRV;
use p37_common::{
    OWNER, STORE, authority, commit_distinct, empty_state, genesis_store, guard, maintenance,
    pointer_generation, sandbox,
};
use std::collections::BTreeSet;
use std::fs;

fn hrv_code(error: &HistoryRetentionError) -> &str {
    error.code()
}

fn pins(values: &[u64]) -> ReaderPins {
    values.iter().copied().collect()
}

// RT-01: the current authoritative generation is never a reclamation candidate.
#[test]
fn rt01_current_generation_never_reclaimable() {
    let root = sandbox("rt01");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rt01", 3);
    assert_eq!(pointer_generation(&root), Some(head));

    let inventory = inspect_inventory(&root, STORE, OWNER).unwrap();
    let current = inventory
        .records()
        .iter()
        .find(|row| row.file_class() == SandboxFileClass::CurrentGeneration)
        .expect("current generation classified");
    assert_eq!(current.generation(), Some(head));
    assert!(!current.safe_to_reclaim());
    assert!(inventory.reclaimable_records().is_empty());

    let no_pins = BTreeSet::new();
    let root_set: DurableRetentionRootSet = build_retention_root_set(&inventory, &no_pins);
    assert!(root_set.retains("commit.pointer"));
    assert!(root_set.retains(&format!("generations/gen-{head}.snap")));

    let eligibility = evaluate_eligibility(&root, STORE, OWNER, head, &no_pins, &root_set).unwrap();
    assert!(!eligibility.eligible());
    assert_eq!(
        eligibility.blocking_code(),
        Some(HRV::CurrentGenerationReclamationRejected)
    );
}

// RT-02: a previous generation is reclaimable only after the head inheritance
// proof passes; all ten predicates must be observed true.
#[test]
fn rt02_previous_generation_requires_inheritance_proof() {
    let root = sandbox("rt02");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rt02", 3);
    let inventory = inspect_inventory(&root, STORE, OWNER).unwrap();
    let no_pins = BTreeSet::new();
    let root_set = build_retention_root_set(&inventory, &no_pins);

    let eligibility =
        evaluate_eligibility(&root, STORE, OWNER, head - 1, &no_pins, &root_set).unwrap();
    assert!(eligibility.eligible(), "reason: {}", eligibility.reason());
    assert_eq!(eligibility.predicates().len(), 10);
    assert!(eligibility.predicates().iter().all(|(_, ok)| *ok));
    assert_eq!(eligibility.blocking_code(), None);

    let plan = {
        let g = guard(&root, "rt02-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins).unwrap()
    };
    // P43: the engine reclaims business generations 2..head-1; generation 1
    // is the permanent genesis retention root and never appears in a plan.
    assert_eq!(plan.eligible_paths().len(), 2);
    assert!(
        plan.eligible_paths()
            .contains(&"generations/gen-2.snap".to_string())
    );
    assert!(
        plan.eligible_paths()
            .contains(&"generations/gen-3.snap".to_string())
    );
    assert!(
        !plan
            .eligible_paths()
            .contains(&"generations/gen-1.snap".to_string()),
        "genesis retention root must not be reclaimable"
    );
}

// RT-03: a reader-pinned generation is rejected with HRV-012.
#[test]
fn rt03_reader_pinned_generation_rejected() {
    let root = sandbox("rt03");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rt03", 3);
    let inventory = inspect_inventory(&root, STORE, OWNER).unwrap();
    let pinned = pins(&[head - 1]);
    let root_set = build_retention_root_set(&inventory, &pinned);
    assert!(root_set.reader_pinned_generations().contains(&(head - 1)));

    let eligibility =
        evaluate_eligibility(&root, STORE, OWNER, head - 1, &pinned, &root_set).unwrap();
    assert!(!eligibility.eligible());
    assert_eq!(
        eligibility.blocking_code(),
        Some(HRV::ReaderPinnedGenerationReclamationRejected)
    );
}

// RT-04: an unknown owner / unclassified file blocks planning with HRV-001.
#[test]
fn rt04_unknown_file_blocks_reclamation_plan() {
    let root = sandbox("rt04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rt04", 2);
    fs::write(
        root.join("generations").join("mystery.bin"),
        b"unclassified-bytes",
    )
    .unwrap();

    let inventory = inspect_inventory(&root, STORE, OWNER).unwrap();
    assert_eq!(inventory.unknown_records().len(), 1);
    let g = guard(&root, "rt04-plan", 1);
    let mut engine = maintenance(&root);
    let error = engine.plan(&g, &BTreeSet::new()).unwrap_err();
    assert_eq!(
        hrv_code(&error),
        HRV::ReclamationUnknownFileEncountered.code()
    );
}

// RT-05: foreign store identity in the pointer and foreign owner markers fail
// closed before any plan is produced.
#[test]
fn rt05_foreign_store_and_owner_rejected() {
    let root = sandbox("rt05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rt05", 2);

    // Foreign pointer content.
    fs::write(root.join("commit.pointer"), "foreign-store-identity\n2\n").unwrap();
    let error = inspect_inventory(&root, STORE, OWNER).unwrap_err();
    assert_eq!(error, HRV::ReclamationForeignStoreIdentity);
    // Restore the legitimate pointer (two business commits -> head gen 3).
    fs::write(root.join("commit.pointer"), format!("{STORE}\n3\n")).unwrap();

    let foreign = foreign_maintenance(&root);
    assert_eq!(
        foreign.unwrap_err().code(),
        HRV::ReclamationForeignOwnerMarker.code()
    );
}

fn foreign_maintenance(
    root: &std::path::Path,
) -> Result<af_audit_runtime::durable::VerifiedReclamationPlan, HistoryRetentionError> {
    af_audit_runtime::durable::LocalHistoryMaintenance::admit(
        root.to_path_buf(),
        STORE.to_string(),
        "foreign-owner".to_string(),
    )
    .and_then(|engine| engine.attempt_unmaintained_plan())
}

// RT-06: a pending temp candidate means an unknown transaction dependency; no
// generation is eligible while it exists.
#[test]
fn rt06_pending_transaction_dependency_blocks() {
    let root = sandbox("rt06");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rt06", 3);
    fs::write(root.join("tmp").join("gen-9.tmp"), b"pending-candidate").unwrap();

    let inventory = inspect_inventory(&root, STORE, OWNER).unwrap();
    let no_pins = BTreeSet::new();
    let root_set = build_retention_root_set(&inventory, &no_pins);
    assert!(root_set.pending_temp_present());
    let eligibility =
        evaluate_eligibility(&root, STORE, OWNER, head - 1, &no_pins, &root_set).unwrap();
    assert!(!eligibility.eligible());
    assert_eq!(
        eligibility.blocking_code(),
        Some(HRV::PendingTransactionDependencyRejected)
    );
}

// RT-07: maintenance with a guard bound to a foreign store identity is rejected
// by the kernel validation layer (KLV-018), not merely by HRV.
#[test]
fn rt07_lock_identity_invalid_for_maintenance() {
    let root = sandbox("rt07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rt07", 2);

    let record = WriterLockRecord::new(
        "rt07-foreign",
        p37_common::SUPERVISOR,
        "foreign-store",
        OWNER,
        "rt07-foreign-start",
        LocalWriterEpoch::from_u64(1),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap();
    let foreign_guard =
        af_audit_runtime::kernel_writer::LocalKernelWriterGuard::acquire(&root, record).unwrap();
    let mut engine = maintenance(&root);
    let error = engine.plan(&foreign_guard, &BTreeSet::new()).unwrap_err();
    assert_eq!(error.code(), "KLV-018");
}

// RT-08: a plan goes stale when the disk head advances before execution.
#[test]
fn rt08_stale_plan_rejected_on_disk_head_drift() {
    let root = sandbox("rt08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rt08", 2);
    let no_pins = BTreeSet::new();
    let plan = {
        let g = guard(&root, "rt08-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins).unwrap()
    };
    assert_eq!(plan.head_generation(), 3);

    // A second writer advances the authoritative head with a third business
    // commit through the sealed authority entry.
    {
        let g = guard(&root, "rt08-advance", 1);
        let state = empty_state("rt08-new-material");
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &state,
                "tx-rt08-3",
                Some(3),
                1,
            )
            .unwrap();
    }
    let g = guard(&root, "rt08-exec", 1);
    let mut engine = maintenance(&root);
    let error = engine.execute(&g, &plan, &no_pins).unwrap_err();
    assert_eq!(hrv_code(&error), HRV::StaleReclamationPlanRejected.code());
    // The stale execution must not remove anything.
    assert!(p37_common::generation_exists(&root, 1));
    assert!(p37_common::generation_exists(&root, 2));
}

// Inventory coverage: the stable class tokens for pointer/lock/marker/tmp.
#[test]
fn rt_inventory_classifies_metadata_and_temp() {
    let root = sandbox("rt-inv");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rt-inv", 1);
    fs::write(
        root.join("tmp").join("commit.pointer"),
        b"pointer-candidate",
    )
    .unwrap();
    let inventory = inspect_inventory(&root, STORE, OWNER).unwrap();
    let classes: BTreeSet<SandboxFileClass> = inventory
        .records()
        .iter()
        .map(FileReferenceRecord::file_class)
        .collect();
    assert!(classes.contains(&SandboxFileClass::CurrentPointer));
    assert!(classes.contains(&SandboxFileClass::LockObject));
    assert!(classes.contains(&SandboxFileClass::WriterMetadata));
    assert!(classes.contains(&SandboxFileClass::TestOwnerMarker));
    assert!(classes.contains(&SandboxFileClass::PointerCandidate));
    assert!(classes.contains(&SandboxFileClass::CurrentGeneration));

    // Maintenance outcome classification on an untouched plan is NOT_STARTED.
    let no_pins = BTreeSet::new();
    let plan = {
        let g = guard(&root, "rt-inv-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins).unwrap()
    };
    let outcome =
        af_audit_runtime::durable::LocalHistoryMaintenance::classify_outcome(&root, STORE, &plan)
            .unwrap();
    assert_eq!(outcome, MaintenanceOutcome::NotStarted);
}
