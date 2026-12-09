//! P36 AR-01..AR-12 ACK-unknown and recovery semantics
//! (AF-PHASE-P36-EXECUTION@1 §6), migrated to the P43 authority plane.
//!
//! The discipline is unchanged: a missing ACK never means NOT_APPLIED, a
//! pointer alone never proves a transaction, and recovery always consults the
//! durable transaction index. Every business commit now runs through the
//! sealed store authority; the deterministic fault injection points still
//! fire inside the reused commit algorithm. Genesis occupies generation 1, so
//! the first business generation is 2.

#[path = "p36_common/mod.rs"]
mod p36_common;

use af_audit_runtime::dti::DurableTransactionIntegrityViolation as DTI;
use af_audit_runtime::durable::LocalDurableFaultPoint;
use af_audit_runtime::durable::{
    DurableCommitOutcome, DurableRecoveryVerdict, DurableTransactionQuery,
};
use p36_common::{
    authority, empty_state, genesis_store, guard, open_v1, pointer_generation, sandbox,
};

fn assert_dti(error: &af_audit_runtime::durable::DurableTransactionError, expected: DTI) {
    assert_eq!(error.code(), expected.code());
}

// AR-01: a pre-rename fault publishes no new head; the pointer stays at the
// genesis generation and a later clean attempt is the original business commit.
#[test]
fn ar01_candidate_without_pointer_is_prepared_only() {
    let root = sandbox("ar01");
    let mut store = genesis_store(&root).with_fault(LocalDurableFaultPoint::BeforePointerRename);
    let g = guard(&root, "ar01", 1);
    let error = store
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("ar01-s"),
            "tx-ar01",
            None,
            1,
        )
        .unwrap_err();
    assert_eq!(error.code(), "DLV-022");
    drop(g);
    // The genesis head remains authoritative; no business generation took over.
    assert_eq!(pointer_generation(&root), Some(1));
    // Remove the faulted run's private tmp candidate and orphaned business
    // generation; the genesis proof (gen-1) and pointer stay untouched.
    for directory in ["tmp", "generations"] {
        let dir = root.join(directory);
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if directory == "generations"
                && path.file_name().is_some_and(|name| name == "gen-1.snap")
            {
                continue;
            }
            std::fs::remove_file(path).unwrap();
        }
    }
    // A clean retry from a restarted handle is an Original, proving the
    // faulted candidate registered no durable business fact.
    let mut retry = open_v1(&root).store.unwrap();
    let g2 = guard(&root, "ar01-retry", 1);
    let receipt = retry
        .commit_with_local_store_authority(
            &authority(&root),
            &g2,
            &empty_state("ar01-s"),
            "tx-ar01",
            Some(1),
            1,
        )
        .unwrap();
    assert_eq!(receipt.outcome, DurableCommitOutcome::Original);
    assert_eq!(pointer_generation(&root), Some(2));
}

// AR-02: a generation file published without a pointer move is not the head;
// the pointer keeps naming the genesis generation.
#[test]
fn ar02_orphan_generation_without_pointer_is_not_committed() {
    let root = sandbox("ar02");
    let mut store = genesis_store(&root).with_fault(LocalDurableFaultPoint::BeforePointerWrite);
    let g = guard(&root, "ar02", 1);
    assert!(
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("ar02-s"),
                "tx-ar02",
                None,
                1
            )
            .is_err()
    );
    drop(g);
    // The pointer never advanced past genesis even if a gen-2 file exists.
    assert_eq!(pointer_generation(&root), Some(1));
    assert!(root.join("generations/gen-2.snap").exists());
    let outcome = open_v1(&root);
    assert_eq!(outcome.verdict, DurableRecoveryVerdict::CommittedV1);
    assert_eq!(outcome.generation, Some(1));
}

// AR-03: a fault after the pointer rename leaves a locally committed head;
// real crash semantics stay out of scope.
#[test]
fn ar03_pointer_published_is_locally_committed_not_power_loss_claim() {
    let root = sandbox("ar03");
    let mut store = genesis_store(&root).with_fault(LocalDurableFaultPoint::FinalDirSyncFailure);
    let g = guard(&root, "ar03", 1);
    assert!(
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("ar03-s"),
                "tx-ar03",
                None,
                1
            )
            .is_err()
    );
    drop(g);
    let outcome = open_v1(&root);
    assert!(matches!(
        outcome.verdict,
        DurableRecoveryVerdict::CommittedV1 | DurableRecoveryVerdict::Corrupted(_)
    ));
}

// AR-04/AR-05: full local sync with ACK loss; a client that lost all memory
// recovers the same durable fact through the index at business generation 2.
#[test]
fn ar04_05_ack_lost_fact_is_recovered_not_re_executed() {
    let root = sandbox("ar0405");
    let state = empty_state("ar0405-s");
    let receipt = {
        let mut store = genesis_store(&root).with_fault(LocalDurableFaultPoint::AckLoss);
        let g = guard(&root, "ar0405", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ar0405", None, 1)
            .unwrap()
    };
    assert_eq!(receipt.ack_stage, "ACK_LOST_AFTER_LOCAL_COMMIT");
    let outcome = open_v1(&root);
    assert_eq!(outcome.verdict, DurableRecoveryVerdict::CommittedV1);
    let recovered = outcome.store.unwrap();
    match recovered.query_transaction("tx-ar0405") {
        DurableTransactionQuery::Found(entry) => {
            assert_eq!(entry.receipt_identity(), receipt.receipt_identity);
            assert_eq!(entry.commit_generation(), 2);
            assert_eq!(entry.ack_stage(), "ACK_LOST_AFTER_LOCAL_COMMIT");
        }
        DurableTransactionQuery::HistoryUnknown => panic!("durable fact must be found"),
    }
}

// AR-06: same identity and same material after recovery replays idempotently.
#[test]
fn ar06_recovered_same_tx_same_material_replays() {
    let root = sandbox("ar06");
    let state = empty_state("ar06-s");
    {
        let mut store = genesis_store(&root);
        let g = guard(&root, "ar06-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ar06", None, 1)
            .unwrap();
    }
    let mut recovered = open_v1(&root).store.unwrap();
    let g = guard(&root, "ar06-b", 1);
    let replay = recovered
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ar06", Some(2), 1)
        .unwrap();
    assert_eq!(replay.outcome, DurableCommitOutcome::ReplayedExisting);
    assert_eq!(pointer_generation(&root), Some(2));
}

// AR-07: same identity and different material after recovery conflicts.
#[test]
fn ar07_recovered_same_tx_different_material_conflicts() {
    let root = sandbox("ar07");
    {
        let mut store = genesis_store(&root);
        let g = guard(&root, "ar07-a", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("ar07-a"),
                "tx-ar07",
                None,
                1,
            )
            .unwrap();
    }
    let mut recovered = open_v1(&root).store.unwrap();
    let g = guard(&root, "ar07-b", 1);
    let error = recovered
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("ar07-b"),
            "tx-ar07",
            Some(2),
            1,
        )
        .unwrap_err();
    assert_dti(&error, DTI::SameTransactionDifferentMaterialConflict);
}

// AR-08/AR-09: a valid pointer over a damaged business head is a corruption
// verdict, never an empty-history retry; the genesis proof stays intact.
#[test]
fn ar08_09_damaged_index_fails_closed() {
    let root = sandbox("ar0809");
    {
        let mut store = genesis_store(&root);
        let g = guard(&root, "ar0809", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("ar0809-s"),
                "tx-ar0809",
                None,
                1,
            )
            .unwrap();
    }
    let snap = root.join("generations/gen-2.snap");
    let mut bytes = std::fs::read(&snap).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    std::fs::write(&snap, bytes).unwrap();
    let outcome = af_audit_runtime::durable::classify_v1_static(&root, p36_common::STORE).unwrap();
    assert_eq!(outcome.verdict, "DURABLE_CORRUPTED");
    assert!(outcome.diagnostic.is_some(), "the DTI code is retained");
}

// AR-10: after a writer handover, the original business fact remains
// queryable with the same receipt at its committed generation.
#[test]
fn ar10_takeover_query_returns_original_fact() {
    let root = sandbox("ar10");
    let original_receipt = {
        let mut store = genesis_store(&root);
        let g = guard(&root, "ar10-a", 1);
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &empty_state("ar10-s"),
                "tx-original",
                None,
                1,
            )
            .unwrap()
    };
    let handover = open_v1(&root).store.unwrap();
    let found = match handover.query_transaction("tx-original") {
        DurableTransactionQuery::Found(entry) => entry,
        DurableTransactionQuery::HistoryUnknown => panic!("original fact lost in handover"),
    };
    assert_eq!(found.receipt_identity(), original_receipt.receipt_identity);
    assert_eq!(found.commit_generation(), 2);
    assert_eq!(handover.generation(), 2);
}

// AR-11: nothing in the local recovery path mints a production durable ACK.
#[test]
fn ar11_provider_unknown_never_becomes_production_ack() {
    let root = sandbox("ar11");
    let mut store = genesis_store(&root);
    let g = guard(&root, "ar11", 1);
    let receipt = store
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &empty_state("ar11-s"),
            "tx-ar11",
            None,
            1,
        )
        .unwrap();
    for token in [
        receipt.ack_stage.as_str(),
        DurableRecoveryVerdict::CommittedV1.as_str(),
        DurableCommitOutcome::Original.as_str(),
    ] {
        assert!(!token.contains("PRODUCTION"));
        assert!(!token.contains("EXACTLY_ONCE"));
    }
    assert_eq!(
        store.query_transaction("provider-unknown"),
        DurableTransactionQuery::HistoryUnknown
    );
}

// AR-12: an old commit receipt presented after recovery matches the durable
// entry exactly; material drift is observable through the entry digest.
#[test]
fn ar12_old_receipt_matches_recovered_entry() {
    let root = sandbox("ar12");
    let state = empty_state("ar12-s");
    let receipt = {
        let mut store = genesis_store(&root);
        let g = guard(&root, "ar12-a", 1);
        store
            .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-ar12", None, 1)
            .unwrap()
    };
    let recovered = open_v1(&root).store.unwrap();
    let entry = match recovered.query_transaction("tx-ar12") {
        DurableTransactionQuery::Found(entry) => entry,
        DurableTransactionQuery::HistoryUnknown => panic!("entry missing"),
    };
    assert_eq!(entry.receipt_identity(), receipt.receipt_identity);
    assert_eq!(entry.material_digest_hex(), receipt.material_digest_hex);
    assert_ne!(entry.material_digest_hex(), "00");
}
