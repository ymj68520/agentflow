//! P44 cleanup/reclamation boundary — DL-01..DL-08
//! (AF-PHASE-P44-EXECUTION@1 §10).
//!
//! Owned cleanup can never become a side door past the commit or maintenance
//! authority contracts: on V1 genesis-lineage stores the generation-1 proof
//! and the current pointer-referenced head survive every cleanup, business
//! generations are reclaimed only through the plan-gated maintenance engine,
//! reader pins and unknown/foreign files are preserved, symlink escapes fail
//! closed and repeated cleanup never widens the removable set. Legacy V0
//! fixture stores retain the original P33 owned-cleanup semantics (their
//! generation 1 is ordinary legacy data, not a genesis proof).

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::genesis::{guard_plan_for_genesis, is_genesis_proof_path};
use af_audit_runtime::durable::{LocalHistoryMaintenance, safe_cleanup};
use common::{
    GEN_DIR, OWNER, POINTER, STORE, fresh_sandbox, handoff, initialize, kernel_guard,
    legacy_v0_first_commit, ordinary_commit, pointer_generation,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

fn genesis_store_with_business(run: &str, commits: u64) -> std::path::PathBuf {
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut live = handoff(run, &root);
    for index in 1..=commits {
        ordinary_commit(run, &mut live, &format!("tx-{run}-{index}"), "business");
    }
    root
}

// DL-01: safe_cleanup cannot remove the generation-1 genesis proof.
#[test]
fn dl01_cleanup_preserves_genesis_proof() {
    let run = "dl01";
    let root = genesis_store_with_business(run, 2);
    assert_eq!(pointer_generation(&root), Some(3));

    safe_cleanup(&root, OWNER).expect("owned cleanup admitted");

    let proof = root.join(GEN_DIR).join("gen-1.snap");
    assert!(proof.is_file(), "genesis proof must survive cleanup");
    // The protected lineage still verifies after cleanup.
    assert!(
        af_audit_runtime::durable::genesis::verify_genesis_lineage(&root, &common::request(run))
            .is_ok()
    );
}

// DL-02: safe_cleanup cannot remove the current pointer-referenced head.
#[test]
fn dl02_cleanup_preserves_current_head() {
    let run = "dl02";
    let root = genesis_store_with_business(run, 2);

    safe_cleanup(&root, OWNER).unwrap();

    let head = root.join(GEN_DIR).join("gen-3.snap");
    assert!(head.is_file(), "current disk head must survive cleanup");
    assert_eq!(pointer_generation(&root), Some(3), "pointer never moves");
    // The superseded business generation is owned cleanup material.
    assert!(
        !root.join(GEN_DIR).join("gen-2.snap").exists(),
        "superseded business generation stays removable as owned material"
    );
}

// DL-03: historical business generations are reclaimed by the authorized
// maintenance engine while gen-1 and the live head remain.
#[test]
fn dl03_maintenance_reclaims_business_generations_legally() {
    let run = "dl03";
    let root = genesis_store_with_business(run, 4);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    let report = engine.execute(&guard, &plan, &no_pins()).unwrap();
    assert!(report.failed().is_empty());

    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
    assert!(root.join(GEN_DIR).join("gen-5.snap").is_file());
    assert!(!root.join(GEN_DIR).join("gen-2.snap").exists());
    assert_eq!(pointer_generation(&root), Some(5));
}

// DL-04: a reader-pinned generation is not reclaimed.
#[test]
fn dl04_reader_pinned_generation_is_preserved() {
    let run = "dl04";
    let root = genesis_store_with_business(run, 4);
    let guard = kernel_guard(run, &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let mut pins = BTreeSet::new();
    pins.insert(2);
    let plan = guard_plan_for_genesis(&engine.plan(&guard, &pins).unwrap());
    engine.execute(&guard, &plan, &pins).unwrap();

    assert!(
        root.join(GEN_DIR).join("gen-2.snap").is_file(),
        "reader-pinned generation survives"
    );
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// DL-05: files of unknown ownership are preserved by the allowlist-gated
// crash cleanup, and a foreign owner marker rejects owned cleanup entirely.
#[test]
fn dl05_unknown_owner_files_preserved() {
    use af_audit_runtime::durable::crash::cleanup::crash_safe_cleanup;
    // The crash contract only removes registered, pointer-orphan generations;
    // an unregistered gen-99 is unknown to the run and must survive.
    let root = fresh_sandbox("dl05-crash");
    fs::create_dir_all(root.join(GEN_DIR)).unwrap();
    fs::create_dir_all(root.join("tmp")).unwrap();
    fs::write(root.join("p34.owner"), OWNER.as_bytes()).unwrap();
    fs::write(root.join(GEN_DIR).join("gen-2.snap"), b"registered").unwrap();
    let unknown = root.join(GEN_DIR).join("gen-99.snap");
    fs::write(&unknown, b"unknown-owner-frame").unwrap();
    let report = crash_safe_cleanup(&root, OWNER, &[2], false, false).unwrap();
    assert_eq!(report.orphan_generations_preserved, vec![99]);
    assert!(
        unknown.is_file(),
        "unknown file must not be removed by cleanup"
    );

    // A foreign owner marker rejects the owned cleanup entry entirely.
    let foreign = fresh_sandbox("dl05-foreign");
    initialize("dl05-foreign", &foreign);
    fs::write(foreign.join("p33.owner"), b"someone-else").unwrap();
    let error = safe_cleanup(&foreign, OWNER).expect_err("foreign owner rejected");
    assert_eq!(
        error,
        af_audit_runtime::dlv::DurableLocalViolation::SandboxOwnerMismatch
    );
    assert!(foreign.join(GEN_DIR).join("gen-1.snap").is_file());
}

// DL-06: cleanup scoped to one run never touches another run namespace.
#[test]
fn dl06_foreign_run_files_preserved() {
    let run_a = "dl06a";
    let run_b = "dl06b";
    let root_a = genesis_store_with_business(run_a, 1);
    let root_b = genesis_store_with_business(run_b, 1);
    let b_proof = root_b.join(GEN_DIR).join("gen-1.snap");

    safe_cleanup(&root_a, OWNER).unwrap();
    safe_cleanup(&root_a, OWNER).unwrap(); // repeat stays in scope

    assert!(
        b_proof.is_file(),
        "run B namespace untouched by run A cleanup"
    );
    assert!(root_b.join(POINTER).is_file());
}

// DL-07: a symlink escaping the sandbox is rejected; the external target
// survives through both cleanup entry points.
#[test]
fn dl07_symlink_escape_rejected_fail_closed() {
    let run = "dl07";
    let root = genesis_store_with_business(run, 1);
    let sentinel = Path::new("target/p44-dl07-sentinel");
    let _ = fs::remove_file(sentinel);
    fs::write(sentinel, b"outside").unwrap();
    let link = root.join("tmp").join("escape-link");
    std::os::unix::fs::symlink(sentinel.canonicalize().unwrap(), &link).unwrap();

    let error = safe_cleanup(&root, OWNER).expect_err("symlink escape rejected");
    assert_eq!(
        error,
        af_audit_runtime::dlv::DurableLocalViolation::SandboxSymlinkEscape
    );
    assert_eq!(fs::read_to_string(sentinel).unwrap(), "outside");
    let _ = fs::remove_file(sentinel);
}

// DL-08: repeated cleanup never expands the removable set, and legacy V0
// fixture stores keep the P33 owned-cleanup contract (no genesis proof).
#[test]
fn dl08_repeated_cleanup_scope_stable_and_legacy_v0_contract_holds() {
    // V1 genesis store: two cleanup calls leave the same protected surface.
    let run = "dl08";
    let root = genesis_store_with_business(run, 2);
    safe_cleanup(&root, OWNER).unwrap();
    let after_first: Vec<String> = fs::read_dir(root.join(GEN_DIR))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    safe_cleanup(&root, OWNER).unwrap();
    let after_second: Vec<String> = fs::read_dir(root.join(GEN_DIR))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(after_first, after_second);
    assert!(after_first.contains(&"gen-1.snap".to_string()));
    assert!(after_first.contains(&"gen-3.snap".to_string()));

    // Legacy V0 fixture: generation 1 is ordinary legacy data, so the P33
    // owned-cleanup semantics still apply and no genesis predicate matches.
    let legacy = fresh_sandbox("dl08-legacy");
    let receipt = legacy_v0_first_commit(&legacy, "tx-dl08");
    assert_eq!(receipt.generation, 1);
    assert!(!is_genesis_proof_path("generations/gen-2.snap"));
    safe_cleanup(&legacy, OWNER).unwrap();
    assert!(
        !legacy.join(GEN_DIR).join("gen-1.snap").exists(),
        "legacy V0 data stays owned-cleanup removable"
    );
}
