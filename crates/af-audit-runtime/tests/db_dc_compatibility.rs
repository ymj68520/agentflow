//! P24 D-B/D-C compatibility regression tests (spec §14).
//!
//! The D-A in-process CAS never masquerades as cross-store atomicity:
//! split-store partial commits stay detectable, and the action-intent
//! outbox remains an internal candidate blocked behind a provider
//! idempotency contract. No second canonical journal is introduced.

use af_audit_runtime::closure::{P22Fault, simulate_da, simulate_db, simulate_dc};
use af_audit_runtime::transaction::{ActionIntentOutboxCandidate, db_partial_commit_markers};

#[test]
fn db_split_store_partial_commit_is_surfaced() {
    // Audit commits but the action store fails: the non-atomic window is
    // observable instead of being hidden behind an atomicity claim.
    let outcome = simulate_db(P22Fault::C23);
    assert!(outcome.non_atomic_window);
    assert!(!outcome.atomic_commit);
    assert_eq!(
        db_partial_commit_markers(),
        ["PARTIAL_COMMIT_DETECTED", "RECONCILIATION_REQUIRED"]
    );
}

#[test]
fn db_audit_only_commit_requires_reconciliation() {
    let outcome = simulate_db(P22Fault::C11);
    assert!(outcome.non_atomic_window);
    // The D-A design never shows this window for the same fault class.
    assert!(!simulate_da(P22Fault::C11).non_atomic_window);
}

#[test]
fn da_in_process_commit_has_no_partial_window() {
    for fault in P22Fault::ALL {
        let outcome = simulate_da(fault);
        // Only an explicit transaction interrupt (C22) breaks the model commit.
        assert!(
            !outcome.non_atomic_window,
            "D-A never presents a cross-store window"
        );
        assert_eq!(outcome.evidence_level, "MODEL_VERIFIED");
    }
}

#[test]
fn dc_outbox_is_not_a_second_journal_and_keeps_logical_action_id() {
    let mut outbox = ActionIntentOutboxCandidate::new();
    outbox.enqueue("action-x", "intent-digest");
    outbox.enqueue("action-x", "intent-digest");
    assert_eq!(
        outbox.len(),
        1,
        "one logical action id, redelivery reuses it"
    );
    let digest = outbox.redeliver("action-x", true).unwrap();
    assert_eq!(digest, "intent-digest");
}

#[test]
fn dc_redelivery_without_provider_contract_is_blocked() {
    let mut outbox = ActionIntentOutboxCandidate::new();
    outbox.enqueue("action-y", "digest");
    let error = outbox.redeliver("action-y", false).unwrap_err();
    assert_eq!(error.code(), "AEV-023");
    let missing = outbox.redeliver("unknown", true).unwrap_err();
    assert_eq!(missing.code(), "AEV-020");
}

#[test]
fn dc_simulation_treats_external_effect_as_non_atomic() {
    // Even with an atomically committed outbox, the external window stays
    // open without an idempotency contract.
    let outcome = simulate_dc(P22Fault::C21);
    assert!(outcome.non_atomic_window);
    let redelivery = simulate_dc(P22Fault::C24);
    assert!(redelivery.atomic_commit);
}

#[test]
fn split_commit_atomicity_overclaim_is_rejected_with_aev_code() {
    let error = af_audit_runtime::aev::AuthorityEnforcementError::SplitCommitAtomicityOverclaim {
        detail: "test".to_string(),
    };
    assert_eq!(error.code(), "AEV-022");
    // The P22 closure guard remains the model-level enforcement.
    assert!(af_audit_runtime::closure::reject_durable_atomicity_claim(true).is_err());
}
