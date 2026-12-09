//! P36 TI-01..TI-16 durable transaction index and replay classification
//! (AF-PHASE-P36-EXECUTION@1 §4.5), migrated to the P43 authority plane.
//!
//! Every test performs real local file I/O in a fresh
//! `target/p36-durable-tx/<run>` sandbox. Genesis occupies generation 1; the
//! first business generation is 2. Replay still means "return the existing
//! logical commit": no new generation, no pointer move, no new protected fact.

#[path = "p36_common/mod.rs"]
mod p36_common;

use af_audit_runtime::dti::DurableTransactionIntegrityViolation as DTI;
use af_audit_runtime::durable::LocalDurableFaultPoint;
use af_audit_runtime::durable::{
    DurableCommitOutcome, DurableRecoveryVerdict, DurableTransactionError, DurableTransactionQuery,
    LocalDurableTransactionStore,
};
use p36_common::{
    OWNER, STORE, authority, empty_state, error_code, genesis_store, guard, open_v1,
    pointer_generation, sandbox,
};
use std::fs;

fn assert_dti(error: &DurableTransactionError, expected: DTI) {
    assert_eq!(
        error_code(error),
        expected.code(),
        "expected {}, observed {}",
        expected.code(),
        error_code(error)
    );
}

// TI-01: the first business commit on a genesis store publishes generation 2
// and registers exactly one durable index entry.
#[test]
fn ti01_first_commit_is_original_and_indexed() {
    let root = sandbox("ti01");
    let mut store = genesis_store(&root);
    let state = empty_state("ti01-material");
    let g = guard(&root, "ti01", 1);
    let receipt = store
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti01", None, 1)
        .unwrap();
    assert_eq!(receipt.outcome, DurableCommitOutcome::Original);
    assert_eq!((receipt.generation, receipt.state_revision), (2, 2));
    assert_eq!(store.indexed_transactions(), 1);
    assert_eq!(pointer_generation(&root), Some(2));
}

// TI-02: same transaction + same material replay returns the existing commit
// without a second generation, receipt or protected fact.
#[test]
fn ti02_same_tx_same_material_replay_creates_no_new_fact() {
    let root = sandbox("ti02");
    let mut store = genesis_store(&root);
    let state = empty_state("ti02-material");
    let first = {
        let g = guard(&root, "ti02-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti02", None, 1)
            .unwrap()
    };
    let second = {
        let g = guard(&root, "ti02-b", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti02", Some(2), 1)
            .unwrap()
    };
    assert_eq!(first.outcome, DurableCommitOutcome::Original);
    assert_eq!(second.outcome, DurableCommitOutcome::ReplayedExisting);
    assert_eq!(second.generation, 2, "replay must not advance generation");
    assert_eq!(second.receipt_identity, first.receipt_identity);
    assert_eq!(second.material_digest_hex, first.material_digest_hex);
    assert_eq!(store.indexed_transactions(), 1);
    assert_eq!(pointer_generation(&root), Some(2));
}

// TI-03: same transaction + different material conflicts and leaves the
// pointer at the original business generation.
#[test]
fn ti03_same_tx_different_material_conflicts() {
    let root = sandbox("ti03");
    let mut store = genesis_store(&root);
    {
        let g = guard(&root, "ti03-a", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("ti03-material-a"),
                "tx-ti03",
                None,
                1,
            )
            .unwrap();
    }
    let conflict = {
        let g = guard(&root, "ti03-b", 1);
        store.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("ti03-material-b"),
            "tx-ti03",
            Some(2),
            1,
        )
    };
    assert_dti(
        &conflict.unwrap_err(),
        DTI::SameTransactionDifferentMaterialConflict,
    );
    assert_eq!(pointer_generation(&root), Some(2));
    assert_eq!(store.indexed_transactions(), 1);
}

// TI-05/TI-06: different stream material under the same transaction identity
// changes the material digest and conflicts.
#[test]
fn ti05_06_same_tx_different_operation_or_stream_conflicts() {
    let root = sandbox("ti0506");
    let mut store = genesis_store(&root);
    {
        let g = guard(&root, "ti0506-a", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("ti0506-one"),
                "tx-shared",
                None,
                1,
            )
            .unwrap();
    }
    for label in ["ti0506-two", "ti0506-three"] {
        let g = guard(&root, &format!("ti0506-{label}"), 1);
        let error = store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state(label),
                "tx-shared",
                Some(2),
                1,
            )
            .unwrap_err();
        assert_dti(&error, DTI::SameTransactionDifferentMaterialConflict);
    }
    assert_eq!(pointer_generation(&root), Some(2));
}

// TI-07: same identity and material but a different authority revision is a
// re-binding conflict, not an idempotent replay.
#[test]
fn ti07_same_tx_same_material_authority_drift_conflicts() {
    let root = sandbox("ti07");
    let mut store = genesis_store(&root);
    let state = empty_state("ti07-material");
    {
        let g = guard(&root, "ti07-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti07", None, 1)
            .unwrap();
    }
    let g = guard(&root, "ti07-b", 1);
    let error = store
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti07", Some(2), 2)
        .unwrap_err();
    assert_dti(&error, DTI::SameTransactionDifferentMaterialConflict);
    assert_eq!(pointer_generation(&root), Some(2));
}

// TI-08: ACK loss after a durable commit still leaves a queryable fact; the
// replay returns the original ACK stage rather than re-executing.
#[test]
fn ti08_ack_lost_commit_is_recoverable_and_replay_safe() {
    let root = sandbox("ti08");
    let mut store = genesis_store(&root).with_fault(LocalDurableFaultPoint::AckLoss);
    let state = empty_state("ti08-material");
    let receipt = {
        let g = guard(&root, "ti08", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti08", None, 1)
            .unwrap()
    };
    assert_eq!(receipt.ack_stage, "ACK_LOST_AFTER_LOCAL_COMMIT");
    assert_eq!(pointer_generation(&root), Some(2));
    let g2 = guard(&root, "ti08-replay", 1);
    let replay = store
        .commit_with_local_store_authority(&authority(&root), &g2, &state, "tx-ti08", Some(2), 1)
        .unwrap();
    assert_eq!(replay.outcome, DurableCommitOutcome::ReplayedExisting);
    assert_eq!(replay.ack_stage, "ACK_LOST_AFTER_LOCAL_COMMIT");
    assert_eq!(pointer_generation(&root), Some(2));
}

// TI-09: a brand new handle recovering the sandbox replays the same
// transaction against the persisted index.
#[test]
fn ti09_reopen_then_replay_uses_persisted_index() {
    let root = sandbox("ti09");
    let state = empty_state("ti09-material");
    {
        let mut store = genesis_store(&root);
        let g = guard(&root, "ti09-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti09", None, 1)
            .unwrap();
    }
    let outcome = open_v1(&root);
    assert_eq!(outcome.verdict, DurableRecoveryVerdict::CommittedV1);
    let mut recovered = outcome.store.expect("v1 handle recovered");
    let g = guard(&root, "ti09-b", 1);
    let replay = recovered
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti09", Some(2), 1)
        .unwrap();
    assert_eq!(replay.outcome, DurableCommitOutcome::ReplayedExisting);
    assert_eq!(replay.generation, 2);
    assert_eq!(pointer_generation(&root), Some(2));
}

// TI-12/13: a truncated or tampered business snapshot fails closed as
// Corrupted; no empty index is fabricated.
#[test]
fn ti12_13_damaged_history_fails_closed_without_empty_index() {
    let root = sandbox("ti1213");
    let state = empty_state("ti1213-material");
    {
        let mut store = genesis_store(&root);
        let g = guard(&root, "ti1213-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ti1213", None, 1)
            .unwrap();
    }
    let snap = root.join("generations/gen-2.snap");
    let mut bytes = fs::read(&snap).unwrap();
    let original = bytes.clone();
    bytes.truncate(bytes.len() - 2);
    fs::write(&snap, bytes).unwrap();
    let damaged = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(damaged.verdict, "DURABLE_CORRUPTED");
    assert!(damaged.diagnostic.is_some());
    let mut tampered = original;
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    fs::write(&snap, tampered).unwrap();
    let tampered_outcome = af_audit_runtime::durable::classify_v1_static(&root, STORE).unwrap();
    assert_eq!(tampered_outcome.verdict, "DURABLE_CORRUPTED");
}

// TI-15: historical V0 data exists only through the TEST_ONLY fixture
// constructor; a V0-headed sandbox stays legacy-without-index and blocks V1
// admission.
#[test]
fn ti15_v0_head_is_legacy_without_index_and_blocks_v1_admit() {
    let root = sandbox("ti15");
    {
        let state = empty_state("ti15-material");
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            root.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state,
            "tx-legacy",
        )
        .unwrap();
    }
    let outcome = open_v1(&root);
    assert_eq!(
        outcome.verdict,
        DurableRecoveryVerdict::LegacyV0WithoutIndex
    );
    let admit_error =
        LocalDurableTransactionStore::admit(root.clone(), STORE.to_string(), OWNER.to_string(), 1)
            .unwrap_err();
    assert_dti(&admit_error, DTI::LegacyV0AssumedCompleteIndex);
}

// TI-16: no legal transaction identity means no receipt; an unknown query is
// an explicit UNKNOWN, never a minted commit or a NOT_APPLIED inference.
#[test]
fn ti16_no_identity_no_receipt_and_unknown_is_history_unknown() {
    let root = sandbox("ti16");
    let mut store = genesis_store(&root);
    let state = empty_state("ti16-material");
    let missing = {
        let g = guard(&root, "ti16", 1);
        store.commit_with_local_store_authority(&authority(&root), &g, &state, "", None, 1)
    };
    assert_dti(&missing.unwrap_err(), DTI::TransactionIdentityMissing);
    let malformed = {
        let g = guard(&root, "ti16-b", 1);
        store.commit_with_local_store_authority(
            &authority(&root),
            &g,
            &state,
            "tx with space",
            None,
            1,
        )
    };
    assert_dti(&malformed.unwrap_err(), DTI::TransactionIdentityMalformed);
    // Only the genesis generation exists; no business pointer advance.
    assert_eq!(pointer_generation(&root), Some(1));
    assert_eq!(
        store.query_transaction("never-committed"),
        DurableTransactionQuery::HistoryUnknown
    );
}

// TI-10: distinct business transactions each get their own receipt,
// generation and index entry; later commits build on the durable disk head.
#[test]
fn ti10_distinct_transactions_chain_on_disk_head() {
    let root = sandbox("ti10");
    let mut store = genesis_store(&root);
    for (index, tx) in ["tx-a", "tx-b", "tx-c"].into_iter().enumerate() {
        let g = guard(&root, &format!("ti10-{tx}"), 1);
        let receipt = store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state(&format!("ti10-{tx}")),
                tx,
                Some(index as u64 + 1),
                1,
            )
            .unwrap();
        assert_eq!(receipt.outcome, DurableCommitOutcome::Original);
        assert_eq!(receipt.generation, index as u64 + 2);
    }
    assert_eq!(store.indexed_transactions(), 3);
    assert_eq!(pointer_generation(&root), Some(4));
    let outcome = open_v1(&root);
    assert_eq!(outcome.generation, Some(4));
    let recovered = outcome.store.unwrap();
    assert_eq!(recovered.indexed_transactions(), 3);
}

// Guard lifecycle: releasing the guard before the commit keeps the no-lock
// failure-closed contract in the authority path as well.
#[test]
fn ti_guard_release_rejects_commit() {
    let root = sandbox("ti-guard");
    let mut store = genesis_store(&root);
    let mut g = guard(&root, "ti-guard", 1);
    g.release().unwrap();
    let error = store
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("ti-guard-m"),
            "tx-guard",
            None,
            1,
        )
        .unwrap_err();
    assert_eq!(error_code(&error), "KLV-013");
    let _ = &g;
}
