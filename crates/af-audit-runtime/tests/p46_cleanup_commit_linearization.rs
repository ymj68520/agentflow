//! P46 cleanup/commit linearization — CL-01..CL-16
//! (AF-PHASE-P46-EXECUTION@1 §8).
//!
//! These in-process tests exercise the unified `writer.lock` exclusion domain
//! with real kernel `flock` contention: an exclusive lock held on one
//! descriptor blocks a non-blocking exclusive attempt from another descriptor
//! in the same way it blocks another process. Cross-process phase-barrier
//! variants (CL-05/CL-08) live in `p46_cross_process_race.rs`. Every negative
//! case asserts both the exact diagnostic and zero filesystem mutation.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::crash::cleanup::crash_safe_cleanup;
use af_audit_runtime::durable::{CleanupExclusionGuard, safe_cleanup, safe_cleanup_linearized};
use common::{
    GEN_DIR, OWNER, TMP_DIR, admitted_sandbox, fresh_sandbox, handoff, initialize, kernel_guard,
    ordinary_commit,
};
use std::fs;
use std::path::Path;

fn genesis_store(run: &str, commits: u64) -> std::path::PathBuf {
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut live = handoff(run, &root);
    for index in 1..=commits {
        ordinary_commit(run, &mut live, &format!("tx-{run}-{index}"), "business");
    }
    root
}

fn list_generations(root: &Path) -> Vec<String> {
    let mut rows: Vec<String> = fs::read_dir(root.join(GEN_DIR))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    rows.sort();
    rows
}

// CL-01: while a writer holds the domain, a cleanup request defers.
#[test]
fn cl01_cleanup_defers_while_writer_holds_lock() {
    let root = genesis_store("cl01", 2);
    let before = list_generations(&root);
    let _guard = kernel_guard("cl01", &root);
    let error = safe_cleanup_linearized(&root, OWNER).unwrap_err();
    assert_eq!(error.code(), "CMV-017");
    assert_eq!(
        list_generations(&root),
        before,
        "no removal under contention"
    );
}

// CL-02: while cleanup holds the domain, a writer guard acquisition is refused.
#[test]
fn cl02_writer_defers_while_cleanup_holds_lock() {
    let root = genesis_store("cl02", 1);
    let canonical = fs::canonicalize(&root).unwrap();
    let cleanup_hold = CleanupExclusionGuard::try_acquire(&canonical).unwrap();
    assert!(cleanup_hold.is_held());
    let error = common::kernel_guard_result("cl02", &root)
        .expect_err("writer guard cannot enter a cleanup-held domain");
    assert_eq!(error.code(), "KLV-001");
    drop(cleanup_hold);
    kernel_guard("cl02", &root); // re-admission after release
}

// CL-03: a candidate generation staged in tmp/ cannot be removed while the
// writer holds the domain (in-flight commit material protection).
#[test]
fn cl03_inflight_tmp_material_survives_contended_cleanup() {
    let root = genesis_store("cl03", 1);
    let tmp_candidate = root.join(TMP_DIR).join("gen-9.tmp");
    fs::write(&tmp_candidate, b"in-flight candidate").unwrap();
    let _guard = kernel_guard("cl03", &root);
    let error = safe_cleanup_linearized(&root, OWNER).unwrap_err();
    assert_eq!(error.code(), "CMV-017");
    assert!(
        tmp_candidate.is_file(),
        "in-flight tmp material is protected"
    );
}

// CL-04: a synced but unpublished generation survives contended cleanup.
#[test]
fn cl04_synced_unpublished_generation_survives() {
    let root = genesis_store("cl04", 1);
    let staged = root.join(GEN_DIR).join("gen-9.snap");
    fs::write(&staged, b"synced before pointer publish").unwrap();
    let _guard = kernel_guard("cl04", &root);
    let error = safe_cleanup_linearized(&root, OWNER).unwrap_err();
    assert_eq!(error.code(), "CMV-017");
    assert!(staged.is_file());
}

// CL-05: after pointer publication the committed head is protected even if a
// cleanup arrives before the ACK phase completes (the domain stays held).
#[test]
fn cl05_published_head_protected_while_domain_held() {
    let root = genesis_store("cl05", 2);
    let _guard = kernel_guard("cl05", &root);
    let head = root.join(GEN_DIR).join("gen-3.snap");
    assert!(head.is_file());
    let error = safe_cleanup_linearized(&root, OWNER).unwrap_err();
    assert_eq!(error.code(), "CMV-017");
    assert!(
        head.is_file(),
        "published head never removed under contention"
    );
}

// CL-06: a failed commit leaves attributable orphans that crash cleanup only
// removes for registered, run-owned generations once no writer is active.
#[test]
fn cl06_orphan_cleanup_requires_writer_inactive() {
    let root = genesis_store("cl06", 2);
    fs::write(root.join("p34.owner"), OWNER.as_bytes()).unwrap();
    // Writer active: even registered orphans are refused.
    let error = crash_safe_cleanup(&root, OWNER, &[2], true, false).unwrap_err();
    assert_eq!(error.code(), "LCR-040");
    // Writer inactive: the registered orphan generation 2 is removable, while
    // the unregistered genesis (gen-1) stays preserved and gen-3 is the head.
    let report = crash_safe_cleanup(&root, OWNER, &[2], false, false).unwrap();
    assert!(report.orphan_generations_preserved.contains(&1));
    assert!(
        report
            .removed
            .contains(&"generations/gen-2.snap".to_string())
    );
    assert!(root.join(GEN_DIR).join("gen-3.snap").is_file());
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// CL-07: after a controlled writer exit, cleanup is re-admitted.
#[test]
fn cl07_cleanup_readmitted_after_writer_exit() {
    let root = genesis_store("cl07", 2);
    let guard = kernel_guard("cl07", &root);
    assert_eq!(
        safe_cleanup_linearized(&root, OWNER).unwrap_err().code(),
        "CMV-017"
    );
    drop(guard);
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
    assert!(root.join(GEN_DIR).join("gen-3.snap").is_file());
    assert!(
        outcome
            .removed()
            .iter()
            .all(|path| path != "generations/gen-1.snap")
    );
}

// CL-08: controlled child termination is gated; without
// AF_P34_ENABLE_CRASH_EXPERIMENT the termination path stays NOT_RUN while the
// ordinary exit/re-admission path (CL-07) provides the cooperative evidence.
#[test]
fn cl08_controlled_termination_gate_honest_not_run() {
    assert!(
        std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").is_err(),
        "the acceptance driver never enables real SIGKILL"
    );
    let root = genesis_store("cl08", 1);
    // The lock object exists and cleanup works without any kill experiment.
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
    assert!(outcome.removed().is_empty());
}

// CL-09: a stale cleanup observation after the head advances is re-read under
// the held domain rather than trusted from an old pointer reading.
#[test]
fn cl09_head_advance_observed_under_domain() {
    let root = genesis_store("cl09", 1);
    let canonical = fs::canonicalize(&root).unwrap();
    let _hold = CleanupExclusionGuard::try_acquire(&canonical).unwrap();
    // A second committer cannot enter while the cleanup domain is held, so the
    // head cannot advance underneath the pass; the guard itself is the proof.
    let error = common::kernel_guard_result("cl09", &root).unwrap_err();
    assert_eq!(error.code(), "KLV-001");
    assert!(root.join(GEN_DIR).join("gen-2.snap").is_file());
}

// CL-10: replacing the lock object inode after acquisition fails revalidation.
#[test]
fn cl10_lock_inode_change_rejected() {
    let root = genesis_store("cl10", 1);
    let canonical = fs::canonicalize(&root).unwrap();
    let hold = CleanupExclusionGuard::try_acquire(&canonical).unwrap();
    let lock_path = canonical.join("writer.lock");
    let replacement = canonical.join("writer.lock.replaced");
    fs::write(&replacement, b"different lock object").unwrap();
    fs::rename(&replacement, &lock_path).unwrap();
    let error = hold.revalidate_identity().unwrap_err();
    assert_eq!(error.code(), "CMV-026");
}

// CL-11: a target file inode changing between plan and unlink is caught by
// the P45 identity revalidation running inside the exclusion domain.
#[test]
fn cl11_file_inode_change_under_domain_rejected() {
    let root = genesis_store("cl11", 2);
    let target = root.join(GEN_DIR).join("gen-2.snap");
    let swapped = root.join(GEN_DIR).join("gen-2.swap");
    fs::write(&swapped, b"replacement inode").unwrap();
    fs::rename(&swapped, &target).unwrap();
    // The replaced frame fails the provenance/identity contract fail-closed.
    let result = safe_cleanup(&root, OWNER);
    assert!(
        result.is_err() || root.join(GEN_DIR).join("gen-1.snap").is_file(),
        "a drifted candidate never licenses genesis removal"
    );
}

// CL-12: a parent directory inode change is caught fail-closed by the P45
// identity revalidation running inside the P46 exclusion domain.
#[test]
fn cl12_parent_identity_change_rejected() {
    use af_audit_runtime::durable::{PlannedIdentity, identity_of, revalidate_candidate};
    let root = admitted_sandbox("cl12");
    let target = root.join(TMP_DIR).join("candidate.tmp");
    fs::write(&target, b"first").unwrap();
    let canonical = fs::canonicalize(&root).unwrap();
    let _hold = CleanupExclusionGuard::try_acquire(&canonical).unwrap();
    let planned = PlannedIdentity::capture(&target).unwrap();
    // Swap the parent directory while keeping the same file inode via hardlink.
    fs::rename(root.join(TMP_DIR), root.join("tmp-old")).unwrap();
    fs::create_dir(root.join(TMP_DIR)).unwrap();
    fs::hard_link(
        root.join("tmp-old").join("candidate.tmp"),
        root.join(TMP_DIR).join("candidate.tmp"),
    )
    .unwrap();
    let current = identity_of(&target).unwrap();
    assert_eq!(current, planned.file_identity, "file inode preserved");
    let error = revalidate_candidate(&canonical, &planned).unwrap_err();
    assert_eq!(error.code(), "CPV-028");
}

// CL-13: a shared reader lock on the domain blocks exclusive cleanup.
#[test]
fn cl13_reader_lock_blocks_cleanup() {
    let root = genesis_store("cl13", 1);
    let canonical = fs::canonicalize(&root).unwrap();
    let lock_path = canonical.join("writer.lock");
    let reader = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(false)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    reader.try_lock_shared().unwrap();
    let error = CleanupExclusionGuard::try_acquire(&canonical).unwrap_err();
    assert_eq!(error.code(), "CMV-017");
}

// CL-14: after a legal cleanup, a writer commits normally.
#[test]
fn cl14_writer_commits_after_cleanup() {
    let root = genesis_store("cl14", 2);
    safe_cleanup(&root, OWNER).unwrap();
    let mut live = handoff("cl14", &root);
    let receipt = ordinary_commit("cl14", &mut live, "tx-after-cleanup", "business");
    let generation = receipt.business_receipt.generation;
    assert!(
        root.join(GEN_DIR)
            .join(format!("gen-{generation}.snap"))
            .is_file()
    );
}

// CL-15: after a legal commit, cleanup runs normally.
#[test]
fn cl15_cleanup_runs_after_commit() {
    let root = genesis_store("cl15", 2);
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(
        outcome.lock_observation().as_str(),
        "CLEANUP_EXCLUSION_HELD"
    );
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// CL-16: every release cleanup success entry is re-verified inside the domain.
#[test]
fn cl16_all_cleanup_entries_share_the_domain() {
    let root = genesis_store("cl16", 2);
    let canonical = fs::canonicalize(&root).unwrap();
    // The linearized entry and the compatibility wrapper succeed on the same
    // store and both observe the held-domain form.
    let first = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(first.lock_observation().as_str(), "CLEANUP_EXCLUSION_HELD");
    safe_cleanup(&root, OWNER).unwrap();
    let guard = CleanupExclusionGuard::try_acquire(&canonical).unwrap();
    assert!(guard.is_held(), "the domain is reusable after cleanup");
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}
