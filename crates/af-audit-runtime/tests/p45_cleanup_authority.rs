//! P45 cleanup authority vs store authority — CA-01..CA-08
//! (AF-PHASE-P45-EXECUTION@1 §9).
//!
//! Cleanup authority, store write authority, the kernel writer guard,
//! reclamation plans, recovery cleanup and the testkit builder are distinct
//! capabilities. Holding one never authorizes mutation outside its contract:
//! guards cannot delete heads, cleanup owners cannot move pointers, foreign
//! plans are rejected, recovery cannot remove published generations and the
//! fixture builder can never overwrite a protected store.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::crash::cleanup::crash_safe_cleanup;
use af_audit_runtime::durable::{LocalHistoryMaintenance, safe_cleanup};
use common::{
    GEN_DIR, OWNER, POINTER, STORE, TMP_DIR, fresh_sandbox, handoff, initialize, kernel_guard,
    legacy_v0_first_commit, ordinary_commit,
};
use std::collections::BTreeSet;
use std::fs;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

fn genesis_store(run: &str, commits: u64) -> std::path::PathBuf {
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut live = handoff(run, &root);
    for index in 1..=commits {
        ordinary_commit(run, &mut live, &format!("tx-{run}-{index}"), "business");
    }
    root
}

// CA-01: a writer guard alone is not authority to delete the current head.
//
// P46 contract tightening (AF-PHASE-P46-EXECUTION@1 §7.4 before/after
// contract): the P45 version called `safe_cleanup` while holding the writer
// guard and succeeded because cleanup entered no lock domain. P46 unifies
// cleanup with the shared `writer.lock` exclusion domain, so cleanup now
// defers with CMV-017 while the guard is held and is re-admitted only after
// it drops. The live head survives both attempts.
#[test]
fn ca01_writer_guard_cannot_delete_current_head() {
    let run = "ca01";
    let root = genesis_store(run, 2);
    let guard = kernel_guard(run, &root);
    let error = safe_cleanup(&root, OWNER)
        .expect_err("cleanup defers while the writer exclusion domain is held");
    assert_eq!(error.code(), "CMV-017");
    assert!(
        root.join(GEN_DIR).join("gen-3.snap").is_file(),
        "holding the writer guard never widens cleanup to the live head"
    );
    drop(guard);
    safe_cleanup(&root, OWNER).expect("cleanup is re-admitted after the guard releases");
    assert!(
        root.join(GEN_DIR).join("gen-3.snap").is_file(),
        "the P45 provenance rules still protect the live head after re-admission"
    );
}

// CA-02: a store-authority handle cannot remove the genesis proof via cleanup.
#[test]
fn ca02_store_authority_cannot_delete_genesis_proof() {
    let run = "ca02";
    let root = genesis_store(run, 1);
    let _handoff = handoff(run, &root); // store authority is live in this process
    safe_cleanup(&root, OWNER).unwrap();
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// CA-03: the cleanup owner can never rewrite the commit pointer.
#[test]
fn ca03_cleanup_owner_cannot_move_pointer() {
    let run = "ca03";
    let root = genesis_store(run, 2);
    let before = fs::read(root.join(POINTER)).unwrap();
    safe_cleanup(&root, OWNER).unwrap();
    let after = fs::read(root.join(POINTER)).unwrap();
    assert_eq!(before, after, "cleanup never touches the commit pointer");
}

// CA-04: a reclamation plan produced against another store cannot execute here.
#[test]
fn ca04_foreign_reclamation_plan_rejected() {
    let run_a = "ca04a";
    let run_b = "ca04b";
    let store_a = genesis_store(run_a, 2);
    let store_b = genesis_store(run_b, 4);
    let guard_b = kernel_guard(run_b, &store_b);
    let mut engine_b =
        LocalHistoryMaintenance::admit(store_b.clone(), STORE.to_string(), OWNER.to_string())
            .unwrap();
    let foreign_plan = engine_b.plan(&guard_b, &no_pins()).unwrap();

    let guard_a = kernel_guard(run_a, &store_a);
    let mut engine_a =
        LocalHistoryMaintenance::admit(store_a.clone(), STORE.to_string(), OWNER.to_string())
            .unwrap();
    let error = engine_a
        .execute(&guard_a, &foreign_plan, &no_pins())
        .expect_err("foreign store plan rejected");
    assert_eq!(error.code(), "HRV-011");
    assert!(store_a.join(GEN_DIR).join("gen-1.snap").is_file());
}

// CA-05: recovery cleanup cannot delete a published, pointer-referenced
// generation; only registered run-owned orphans are removable.
#[test]
fn ca05_recovery_cleanup_preserves_published_generation() {
    let run = "ca05";
    let root = genesis_store(run, 1);
    // Crash cleanup reads the P34 owner marker.
    fs::write(root.join("p34.owner"), OWNER.as_bytes()).unwrap();
    // Register no generations: the published head must survive regardless.
    let report = crash_safe_cleanup(&root, OWNER, &[], false, false).unwrap();
    assert!(report.removed.is_empty());
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
    assert!(root.join(GEN_DIR).join("gen-2.snap").is_file());
}

// CA-06: the testkit fixture builder refuses to overwrite a protected store.
#[test]
fn ca06_testkit_cannot_overwrite_genesis_store() {
    let run = "ca06";
    let root = genesis_store(run, 0);
    let state = common::business_state("ca06");
    let error = af_audit_runtime_testkit::publish_historical_v1_fixture(
        root.clone(),
        STORE.to_string(),
        OWNER,
        &state,
        "tx-ca06",
    )
    .expect_err("protected layout overwrite refused");
    assert_eq!(error.code(), "DLV-036");
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// CA-07: the authorized maintenance engine still reclaims eligible old
// business generations (the positive side of the separation).
#[test]
fn ca07_legal_maintenance_reclaims_old_business_generations() {
    let run = "ca07";
    let root = genesis_store(run, 4);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(root.clone(), STORE.to_string(), OWNER.to_string()).unwrap();
    let plan = engine.plan(&guard, &no_pins()).unwrap();
    let report = engine.execute(&guard, &plan, &no_pins()).unwrap();
    assert!(report.failed().is_empty());
    assert!(!root.join(GEN_DIR).join("gen-2.snap").exists());
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
    assert!(root.join(GEN_DIR).join("gen-5.snap").is_file());
}

// CA-08: an owned teardown acts only on the authorized experiment root.
#[test]
fn ca08_owned_teardown_scoped_to_its_root() {
    let run_a = "ca08a";
    let run_b = "ca08b";
    let root_a = fresh_sandbox(run_a);
    let root_b = fresh_sandbox(run_b);
    legacy_v0_first_commit(&root_a, "tx-a");
    legacy_v0_first_commit(&root_b, "tx-b");
    safe_cleanup(&root_a, OWNER).unwrap();
    assert!(!root_a.join(GEN_DIR).join("gen-1.snap").exists());
    assert!(
        root_b.join(GEN_DIR).join("gen-1.snap").is_file(),
        "the sibling experiment root is untouched"
    );
    // The tmp directory is per-root and never crosses namespaces.
    assert!(root_b.join(TMP_DIR).is_dir());
}
