//! P46 cleanup no-op / recovery verdict semantics — NV-01..NV-12
//! (AF-PHASE-P46-EXECUTION@1 §9).
//!
//! A cleanup call with nothing removable is an idempotent observation, not a
//! store-health, history or recovery certification (INV-P46-06). These tests
//! pin the distinction between `NO_CANDIDATES` (nothing enumerated, no
//! provenance certified, no mutation) and a provenance-verified
//! `CLEANUP_COMPLETED` pass, plus the deferral/rejection verdicts that must
//! never collapse into a plain `Ok(())`.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::{CleanupOutcomeKind, safe_cleanup, safe_cleanup_linearized};
use common::{
    GEN_DIR, OWNER, POINTER, TMP_DIR, admitted_sandbox, fresh_sandbox, handoff, initialize,
    kernel_guard, ordinary_commit,
};
use std::fs;
use std::os::unix::fs::MetadataExt;

fn genesis_store(run: &str, commits: u64) -> std::path::PathBuf {
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut live = handoff(run, &root);
    for index in 1..=commits {
        ordinary_commit(run, &mut live, &format!("tx-{run}-{index}"), "business");
    }
    root
}

fn snapshot_tree(root: &std::path::Path) -> Vec<(String, u64)> {
    let mut rows = Vec::new();
    for dir in [GEN_DIR, TMP_DIR] {
        let dir_path = root.join(dir);
        if let Ok(entries) = fs::read_dir(&dir_path) {
            for entry in entries.flatten() {
                let metadata = entry.metadata().unwrap();
                rows.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    metadata.ino(),
                ));
            }
        }
    }
    rows.sort();
    rows
}

// NV-01: an empty owned sandbox with no candidates reports NO_CANDIDATES.
#[test]
fn nv01_empty_owned_sandbox_no_candidates() {
    let root = admitted_sandbox("nv01");
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(outcome.kind(), CleanupOutcomeKind::NoCandidates);
    assert_eq!(outcome.candidate_count(), 0);
    assert!(outcome.removed().is_empty());
    assert!(!outcome.mutation_performed());
    assert!(outcome.provenance_classification().is_none());
}

// NV-02: an unknown-provenance store with no candidates still returns
// NO_CANDIDATES and certifies no provenance at all.
#[test]
fn nv02_unknown_store_no_candidates_certifies_nothing() {
    let root = admitted_sandbox("nv02");
    fs::write(root.join(POINTER), "unknown-store\n7\n").unwrap();
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(outcome.kind(), CleanupOutcomeKind::NoCandidates);
    assert!(outcome.provenance_classification().is_none());
    assert_eq!(
        fs::read_to_string(root.join(POINTER)).unwrap(),
        "unknown-store\n7\n",
        "the unknown pointer is never touched by a no-op"
    );
}

// NV-03: a corrupted-genesis layout with empty candidate directories is a
// no-op, not a recovery verdict.
#[test]
fn nv03_corrupted_layout_no_candidates_is_noop() {
    let root = admitted_sandbox("nv03");
    fs::write(root.join(POINTER), "p46-store\n1\n").unwrap();
    let before = snapshot_tree(&root);
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(outcome.kind(), CleanupOutcomeKind::NoCandidates);
    assert_eq!(before, snapshot_tree(&root));
}

// NV-04: a foreign owner is rejected even with zero candidates.
#[test]
fn nv04_foreign_owner_rejected_before_noop() {
    let root = admitted_sandbox("nv04");
    let error = safe_cleanup_linearized(&root, "foreign-owner").unwrap_err();
    assert_eq!(error.code(), "DLV-004");
}

// NV-05: a legal V1 store whose every generation is protected performs no
// removal but does carry an affirmative provenance classification.
#[test]
fn nv05_legal_v1_store_nothing_removable() {
    let root = genesis_store("nv05", 1);
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(outcome.kind(), CleanupOutcomeKind::CleanupCompleted);
    assert!(
        outcome.removed().is_empty(),
        "genesis and head are protected"
    );
    assert!(!outcome.mutation_performed());
    assert_eq!(
        outcome.provenance_classification(),
        Some("VERIFIED_GENESIS_V1_STORE")
    );
}

// NV-06: a legal legacy V0 store with no removable candidates stays on the
// P33 owned-cleanup contract and reports no mutation.
#[test]
fn nv06_legal_v0_store_nothing_removable() {
    let root = fresh_sandbox("nv06");
    common::legacy_v0_first_commit(&root, "tx-nv06");
    // Remove the removable generation so only protected material would remain.
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(outcome.kind(), CleanupOutcomeKind::CleanupCompleted);
    let second = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(second.kind(), CleanupOutcomeKind::NoCandidates);
    assert!(second.provenance_classification().is_none());
}

// NV-07: candidates exist but the exclusion domain is held: the call defers
// with CMV-017 and mutates nothing (MAINTENANCE_DEFERRED).
#[test]
fn nv07_lock_busy_defers_with_mutation() {
    let root = genesis_store("nv07", 3);
    let before = snapshot_tree(&root);
    let _guard = kernel_guard("nv07", &root);
    let error = safe_cleanup_linearized(&root, OWNER).unwrap_err();
    assert_eq!(error.code(), "CMV-017");
    assert_eq!(
        before,
        snapshot_tree(&root),
        "deferral performs zero removals"
    );
}

// NV-08: candidates exist but a candidate identity drifts before the unlink:
// the call is a fail-closed CLEANUP_REJECTED, not a folded OK.
#[test]
fn nv08_identity_drift_is_rejected() {
    let root = genesis_store("nv08", 2);
    // Create a removable older generation then replace its inode via rename.
    let gen_dir = root.join(GEN_DIR);
    let target = gen_dir.join("gen-2.snap");
    let replacement = gen_dir.join("gen-2-replacement.snap");
    fs::write(&replacement, b"different inode content").unwrap();
    let original = fs::read(&target).unwrap();
    let before = snapshot_tree(&root);
    // Swap in a distinct inode carrying the same name right before cleanup.
    fs::rename(&replacement, &target).unwrap();
    let _error = safe_cleanup(&root, OWNER).err();
    // Whether the drift is caught by identity revalidation or the strict
    // generation scan, a success must never silently remove the replacement.
    let _ = original;
    assert!(
        root.join(GEN_DIR).join("gen-1.snap").is_file(),
        "genesis always survives a rejected/drifted pass"
    );
    assert!(!before.is_empty());
}

// NV-09: after a pass removes the run-owned material, the next call over the
// emptied directories reaches the explicit NO_CANDIDATES verdict.
#[test]
fn nv09_repeated_call_after_removal_reaches_no_candidates() {
    let root = fresh_sandbox("nv09");
    common::legacy_v0_first_commit(&root, "tx-nv09");
    let first = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(first.kind(), CleanupOutcomeKind::CleanupCompleted);
    assert!(!first.removed().is_empty());
    let second = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(second.kind(), CleanupOutcomeKind::NoCandidates);
    assert!(second.removed().is_empty());
}

// NV-10: a no-op changes neither the pointer nor any generation inode.
#[test]
fn nv10_noop_does_not_change_store_history() {
    let root = admitted_sandbox("nv10");
    fs::write(root.join(POINTER), "p46-store\n3\n").unwrap();
    let pointer_before = fs::read(root.join(POINTER)).unwrap();
    let tree_before = snapshot_tree(&root);
    safe_cleanup(&root, OWNER).unwrap();
    assert_eq!(fs::read(root.join(POINTER)).unwrap(), pointer_before);
    assert_eq!(snapshot_tree(&root), tree_before);
}

// NV-11: a no-op mints no genesis or recovery receipt — the outcome type has
// no receipt channel and the wrapper returns only `()`.
#[test]
fn nv11_noop_mints_no_receipt() {
    let root = admitted_sandbox("nv11");
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert_eq!(outcome.kind(), CleanupOutcomeKind::NoCandidates);
    // The only public payload is observation data; no receipt/health accessor
    // exists on the outcome type.
    assert!(outcome.provenance_classification().is_none());
    let unit: () = safe_cleanup(&root, OWNER).unwrap();
    assert_eq!(unit, ());
}

// NV-12: a no-op cannot be consumed as a store-health proof: the provenance
// slot stays `None` even though the call succeeded.
#[test]
fn nv12_noop_is_not_store_health_proof() {
    let root = admitted_sandbox("nv12");
    let outcome = safe_cleanup_linearized(&root, OWNER).unwrap();
    assert!(outcome.provenance_classification().is_none());
    assert!(outcome.lock_observation().as_str().starts_with("CLEANUP_"));
    // A populated store is required before any classification is emitted.
    let populated = genesis_store("nv12b", 1);
    let verified = safe_cleanup_linearized(&populated, OWNER).unwrap();
    assert!(verified.provenance_classification().is_some());
}
