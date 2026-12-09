//! P37 RB-01..RB-12 rollback evidence boundaries
//! (AF-PHASE-P37-EXECUTION@1 §10/§17E).
//!
//! The tests deliberately distinguish four planes: valid bytes, valid
//! transaction history, current authoritative head, and detectability with
//! available evidence. A self-consistent full-store replacement without an
//! independent trust root stays UNDETECTABLE; no test or type emits
//! HOSTILE_ROLLBACK_PROTECTION / cryptographic authenticity / production
//! anti-rollback claims.

#[path = "p37_common/mod.rs"]
mod p37_common;

use af_audit_runtime::durable::{
    DurableTransactionQuery, FORBIDDEN_ROLLBACK_CLAIMS, HistoryContinuityVerdict,
    LocalObservedHeadEvidence, RollbackEvidenceLevel, evaluate_continuity,
};
use af_audit_runtime::hrv::HistoryRetentionViolation as HRV;
use p37_common::{STORE, commit_distinct, genesis_store, open_v1, sandbox};
use std::fs;

fn rollback_pointer_to(root: &std::path::Path, generation: u64) {
    fs::write(
        root.join("commit.pointer"),
        format!("{STORE}\n{generation}\n"),
    )
    .unwrap();
}

// RB-01: content digest damage is rejected as corrupted bytes.
#[test]
fn rb01_corrupted_snapshot_rejected() {
    let root = sandbox("rb01");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rb01", 2);
    let path = root.join("generations").join(format!("gen-{head}.snap"));
    let mut bytes = fs::read(&path).unwrap();
    bytes[20] ^= 0x01;
    fs::write(&path, bytes).unwrap();
    let verdict = evaluate_continuity(&root, STORE, None, &[]).unwrap();
    assert!(matches!(
        verdict,
        HistoryContinuityVerdict::CorruptedSnapshotRejected { .. }
    ));
    assert_eq!(verdict.as_str(), "CORRUPTED_SNAPSHOT_REJECTED");
}

// RB-02: a pointer naming a missing generation is a distinct rollback code.
#[test]
fn rb02_pointer_snapshot_missing() {
    let root = sandbox("rb02");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rb02", 2);
    let missing = root.join("generations").join(format!("gen-{head}.snap"));
    fs::remove_file(missing).unwrap();
    let verdict = evaluate_continuity(&root, STORE, None, &[]).unwrap();
    assert!(matches!(
        verdict,
        HistoryContinuityVerdict::PointerSnapshotMissing
    ));
    assert_eq!(verdict.code(), Some(HRV::RollbackPointerSnapshotMissing));
}

// RB-03/04: a local observer that saw generation N then encounters N-1.
#[test]
fn rb03_rb04_observed_head_regression_detected() {
    let root = sandbox("rb03");
    let mut store = genesis_store(&root);
    let (head, identities) = commit_distinct(&mut store, &root, "rb03", 3);
    let observed = LocalObservedHeadEvidence::observe(&root, STORE, 1).unwrap();
    assert_eq!(observed.observed_generation(), head);

    // Supervisor-equivalent second observation sequence, then pointer rollback.
    let supervisor_view = LocalObservedHeadEvidence::observe(&root, STORE, 2).unwrap();
    rollback_pointer_to(&root, head - 1);
    let verdict = evaluate_continuity(&root, STORE, Some(&observed), &[]).unwrap();
    match verdict {
        HistoryContinuityVerdict::LocalObservedHeadRegressionDetected {
            observed_generation,
            current_generation,
        } => {
            assert_eq!(observed_generation, head);
            assert_eq!(current_generation, head - 1);
        }
        other => panic!("expected regression, got {other:?}"),
    }
    assert_eq!(
        supervisor_view.observation_seq(),
        2,
        "independent observer evidence is separately retained"
    );
    assert_eq!(verdict.code(), Some(HRV::ObservedHeadRegressionDetected));
    let _ = identities;
}

// RB-05: a new process with only a self-consistent older store cannot prove
// rollback — the honest verdict is undetectable, not protection verified.
#[test]
fn rb05_self_consistent_replacement_undetectable_without_trust_root() {
    let root = sandbox("rb05");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rb05", 3);
    rollback_pointer_to(&root, head - 1);
    let verdict = evaluate_continuity(&root, STORE, None, &[]).unwrap();
    assert!(matches!(
        verdict,
        HistoryContinuityVerdict::SelfConsistentRollbackUndetectable
    ));
    assert_eq!(
        RollbackEvidenceLevel::NoIndependentTrustRoot.as_str(),
        "NO_INDEPENDENT_TRUST_ROOT"
    );
}

// RB-06: valid bytes that miss a known newer transaction are incomplete
// history when an observation exists; without one it stays insufficient.
#[test]
fn rb06_valid_bytes_but_incomplete_history() {
    let root = sandbox("rb06");
    let mut store = genesis_store(&root);
    let (head, identities) = commit_distinct(&mut store, &root, "rb06", 3);
    let newest = identities.last().unwrap().clone();
    let observed = LocalObservedHeadEvidence::observe(&root, STORE, 1).unwrap();
    rollback_pointer_to(&root, head - 1);

    // With an observer that saw gen N, pointing at N-1 is first and foremost
    // an observed regression. The incomplete-history branch for equal
    // generation numbers is covered by the in-crate rollback unit test.
    let with_observer =
        evaluate_continuity(&root, STORE, Some(&observed), std::slice::from_ref(&newest)).unwrap();
    assert!(matches!(
        with_observer,
        HistoryContinuityVerdict::LocalObservedHeadRegressionDetected { .. }
    ));
    // Without any observer the same missing identity is insufficient
    // evidence rather than a detection claim.
    let without_observer = evaluate_continuity(&root, STORE, None, &[newest]).unwrap();
    assert!(matches!(
        without_observer,
        HistoryContinuityVerdict::EvidenceInsufficient
    ));
}

// RB-07: pointer and index both rolled back is detected only with an observer.
#[test]
fn rb07_pointer_and_index_both_rolled_back() {
    let root = sandbox("rb07");
    let mut store = genesis_store(&root);
    let (head, _) = commit_distinct(&mut store, &root, "rb07", 3);
    let observed = LocalObservedHeadEvidence::observe(&root, STORE, 1).unwrap();
    // gen-(head-1) carries its own self-consistent older index.
    rollback_pointer_to(&root, head - 1);
    assert!(matches!(
        evaluate_continuity(&root, STORE, None, &[]).unwrap(),
        HistoryContinuityVerdict::SelfConsistentRollbackUndetectable
    ));
    assert!(matches!(
        evaluate_continuity(&root, STORE, Some(&observed), &[]).unwrap(),
        HistoryContinuityVerdict::LocalObservedHeadRegressionDetected { .. }
    ));
}

// RB-08: foreign store identity fails closed at the pointer layer.
#[test]
fn rb08_foreign_store_identity_rejected() {
    let root = sandbox("rb08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rb08", 2);
    fs::write(root.join("commit.pointer"), "foreign-store\n2\n").unwrap();
    let error = evaluate_continuity(&root, STORE, None, &[]).unwrap_err();
    assert_eq!(error, HRV::ReclamationForeignStoreIdentity);
}

// RB-09: after a rollback the same identity retake is flagged through the
// observer; without an observer the absence alone cannot be called rollback.
#[test]
fn rb09_post_rollback_identity_retake_classification() {
    let root = sandbox("rb09");
    let mut store = genesis_store(&root);
    let (head, identities) = commit_distinct(&mut store, &root, "rb09", 3);
    let newest = identities.last().unwrap().clone();
    let observed = LocalObservedHeadEvidence::observe(&root, STORE, 1).unwrap();
    rollback_pointer_to(&root, head - 1);

    // The rolled-back store no longer knows the newest identity. P40: the
    // handle is reconstructed through the guarded protected bootstrap.
    let recovered = open_v1(&root);
    let handle = recovered.store.unwrap();
    assert!(matches!(
        handle.query_transaction(&newest),
        DurableTransactionQuery::HistoryUnknown
    ));
    // Observer evidence turns that absence into a continuity verdict.
    let verdict = evaluate_continuity(&root, STORE, Some(&observed), &[newest]).unwrap();
    assert!(matches!(
        verdict,
        HistoryContinuityVerdict::ValidBytesButHistoryIncomplete { .. }
            | HistoryContinuityVerdict::LocalObservedHeadRegressionDetected { .. }
    ));
}

// RB-10: no verdict token may ever equal a forbidden production claim.
#[test]
fn rb10_forbidden_rollback_claims_remain_unreachable() {
    let tokens = [
        HistoryContinuityVerdict::Continuous.as_str(),
        HistoryContinuityVerdict::EvidenceInsufficient.as_str(),
        HistoryContinuityVerdict::SelfConsistentRollbackUndetectable.as_str(),
        "LOCAL_OBSERVED_HEAD_REGRESSION_DETECTED",
        "CORRUPTED_SNAPSHOT_REJECTED",
    ];
    for forbidden in FORBIDDEN_ROLLBACK_CLAIMS {
        assert!(
            !tokens.contains(&forbidden),
            "{forbidden} must be unproduced"
        );
    }
}

// RB-11: an ordinary (non-rollback) old receipt query still returns Found.
#[test]
fn rb11_normal_old_receipt_query_remains_found() {
    let root = sandbox("rb11");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rb11", 3);
    let handle = open_v1(&root).store.unwrap();
    for identity in &identities {
        assert!(matches!(
            handle.query_transaction(identity),
            DurableTransactionQuery::Found(_)
        ));
    }
    assert!(matches!(
        evaluate_continuity(&root, STORE, None, &[]).unwrap(),
        HistoryContinuityVerdict::SelfConsistentRollbackUndetectable
    ));
}

// RB-12: insufficient high-water evidence yields the explicit insufficient
// verdict, never a detection claim.
#[test]
fn rb12_insufficient_evidence_verdict() {
    let root = sandbox("rb12");
    let mut store = genesis_store(&root);
    let (head, identities) = commit_distinct(&mut store, &root, "rb12", 2);
    rollback_pointer_to(&root, head - 1);
    let verdict = evaluate_continuity(&root, STORE, None, &identities).unwrap();
    assert!(matches!(
        verdict,
        HistoryContinuityVerdict::EvidenceInsufficient
    ));
    assert_eq!(verdict.code(), Some(HRV::RollbackEvidenceInsufficient));

    // Healthy continuity with matching observation.
    rollback_pointer_to(&root, head);
    let observed = LocalObservedHeadEvidence::observe(&root, STORE, 9).unwrap();
    assert!(matches!(
        evaluate_continuity(&root, STORE, Some(&observed), &[]).unwrap(),
        HistoryContinuityVerdict::Continuous
    ));
}
