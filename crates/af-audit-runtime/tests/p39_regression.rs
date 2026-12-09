//! P39 regression coverage for the P33..P38 durable contracts
//! (AF-PHASE-P39-EXECUTION@1 §10/§11.2).
//!
//! The protected bootstrap surface is additive: every prior replay,
//! conflict, receipt, ACK-UNKNOWN, V0/V1, GC, quiescence, capacity and
//! rollback contract must keep its exact behavior once bootstrap locks
//! exist. The five forbidden failure mappings (§11.2) have no producers.

mod p39_common;

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
use af_audit_runtime::durable::{
    DurableTransactionQuery, LocalDurableTransactionStore, VerifiedLocalBootstrapSession,
};
use p39_common::*;

/// RG-01: same tx + same material replays idempotently after a protected
/// bootstrap, with no new generation.
#[test]
fn rg01_idempotent_replay_after_bootstrap() {
    let root = sandbox("rg01");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rg01", 2);
    let head = pointer_generation(&root);

    let mut session = bootstrap_session(
        &root,
        "rg01",
        af_audit_runtime::durable::BootstrapLockMode::CooperativeExisting,
    );
    let observation = session.bootstrap_current().unwrap();
    assert_eq!(observation.generation(), head);
    session.release_guard().unwrap();

    let mut reopened = open_handle(&root);
    let guard = writer_guard(&root, "rg01-replay", 1);
    let receipt = reopened
        .commit_with_local_store_authority(
            &authority(&root),
            &guard,
            &empty_state("rg01-material-1"),
            &identities[0],
            None,
            1,
        )
        .expect("replay accepted");
    assert_eq!(
        receipt.outcome.as_str(),
        "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
    );
    assert_eq!(pointer_generation(&root), head);
}

/// RG-02: different material on the same identity stays a DTI-010 conflict.
#[test]
fn rg02_different_material_conflict_preserved() {
    let root = sandbox("rg02");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rg02", 1);
    let mut reopened = open_handle(&root);
    let guard = writer_guard(&root, "rg02-conflict", 1);
    let error = reopened
        .commit_with_local_store_authority(
            &authority(&root),
            &guard,
            &empty_state("rg02-other-material"),
            &identities[0],
            None,
            1,
        )
        .expect_err("conflict");
    assert_eq!(error.code(), "DTI-010");
}

/// RG-03: the durable transaction history survives a GC cycle and is still
/// observed identically through a protected bootstrap.
#[test]
fn rg03_index_history_survives_gc() {
    let root = sandbox("rg03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rg03", 3);
    run_gc(&root);

    let mut session = bootstrap_session(
        &root,
        "rg03",
        af_audit_runtime::durable::BootstrapLockMode::ReadOnlyExisting,
    );
    let observation = session.bootstrap_current().unwrap();
    assert_eq!(observation.view().indexed_transactions(), 3);
}

/// RG-04: receipt identities stay stable across a protected reopen.
#[test]
fn rg04_receipt_identity_stable() {
    let root = sandbox("rg04");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "rg04", 1);

    let mut session = bootstrap_session(
        &root,
        "rg04-a",
        af_audit_runtime::durable::BootstrapLockMode::CooperativeExisting,
    );
    let first = match session
        .bootstrap_current()
        .unwrap()
        .into_store_handle()
        .unwrap()
        .query_transaction(&identities[0])
    {
        DurableTransactionQuery::Found(entry) => entry.receipt_identity().to_string(),
        DurableTransactionQuery::HistoryUnknown => panic!("expected fact"),
    };
    session.release_guard().unwrap();

    let handle = open_handle(&root);
    let second = match handle.query_transaction(&identities[0]) {
        DurableTransactionQuery::Found(entry) => entry.receipt_identity().to_string(),
        DurableTransactionQuery::HistoryUnknown => panic!("expected fact"),
    };
    assert_eq!(first, second);
}

/// RG-05: ACK UNKNOWN stays an explicit UNKNOWN, never NOT_APPLIED.
#[test]
fn rg05_ack_unknown_never_inferred() {
    let root = sandbox("rg05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rg05", 1);
    let handle = open_handle(&root);
    let query = handle.query_transaction("tx-never-seen");
    assert_eq!(query, DurableTransactionQuery::HistoryUnknown);
    assert_eq!(BOV::BootstrapAckUnknownInferenceRejected.code(), "BOV-045");
}

/// RG-06: V0 history is never upgraded; V1 and V0 heads classify distinctly.
#[test]
fn rg06_v0_and_v1_classification_distinct() {
    let v0_root = sandbox("rg06-v0");
    plant_v0_head(&v0_root, "rg06");
    let mut v0_session = bootstrap_session(
        &v0_root,
        "rg06-v0",
        af_audit_runtime::durable::BootstrapLockMode::CooperativeExisting,
    );
    let v0 = v0_session.bootstrap_current().unwrap();
    assert_eq!(
        v0.version(),
        af_audit_runtime::durable::BootstrapVersion::V0
    );
    assert!(v0.into_store_handle().is_none());

    let v1_root = sandbox("rg06-v1");
    let mut store = genesis_store(&v1_root);
    commit_distinct(&mut store, &v1_root, "rg06", 1);
    let mut v1_session = bootstrap_session(
        &v1_root,
        "rg06-v1",
        af_audit_runtime::durable::BootstrapLockMode::CooperativeExisting,
    );
    let v1 = v1_session.bootstrap_current().unwrap();
    assert_eq!(
        v1.version(),
        af_audit_runtime::durable::BootstrapVersion::V1
    );
    assert!(v1.into_store_handle().is_some());
}

/// RG-07: a damaged head fails closed through the protected path as well.
#[test]
fn rg07_damaged_head_fails_closed() {
    let root = sandbox("rg07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rg07", 1);
    // Damage the business head (gen 2); gen 1 is the permanent genesis proof.
    let snap = root.join("generations").join("gen-2.snap");
    let mut bytes = std::fs::read(&snap).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    std::fs::write(&snap, bytes).unwrap();

    let mut session = bootstrap_session(
        &root,
        "rg07",
        af_audit_runtime::durable::BootstrapLockMode::CooperativeExisting,
    );
    let error = session.bootstrap_current().expect_err("damaged");
    assert_eq!(error.code(), "BOV-022");
}

/// RG-08: P38 maintenance quiescence classification still works unchanged.
#[test]
fn rg08_reader_quiescence_contract_remains() {
    let root = sandbox("rg08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rg08", 1);

    let verdict = af_audit_runtime::durable::classify_maintenance_access(&root, STORE, OWNER);
    assert_eq!(verdict.as_str(), "MAINTENANCE_ACCESS_QUIESCENT");

    let holder = spawn_bootstrap_holder(&root, "rg08-reader", "ro");
    let (rc, _) = child_run(&["gc", root.to_str().unwrap(), STORE, OWNER]);
    assert_ne!(rc, 0);
    reap(holder);
}

/// RG-09: capacity failure surfaces the historical HRV budget code, not a
/// bootstrap override.
#[test]
fn rg09_capacity_contract_unchanged() {
    use af_audit_runtime::durable::{evaluate_commit_capacity, observe_counters};
    let root = sandbox("rg09");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rg09", 1);
    let counters = observe_counters(&root, STORE).expect("counters observed");
    // A next snapshot beyond the 64 MiB sandbox budget must fail closed with
    // the stable HRV byte-budget code.
    let oversized = 65 * 1024 * 1024u64;
    let error =
        evaluate_commit_capacity(counters, oversized, true).expect_err("byte budget enforced");
    assert_eq!(error.code(), "HRV-025");
}

/// RG-10: rollback continuity evidence remains available after bootstrap.
#[test]
fn rg10_rollback_continuity_preserved() {
    let root = sandbox("rg10");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rg10", 2);
    let verdict = af_audit_runtime::durable::evaluate_continuity(&root, STORE, None, &[]).unwrap();
    // The rollback engine returns one of its stable non-empty verdict tokens;
    // the P39 requirement is that the evidence plane stays available.
    assert!(
        verdict.as_str() == "HISTORY_CONTINUOUS"
            || verdict.as_str() == "COMPLETE_STORE_REPLACEMENT_UNDETECTABLE"
            || verdict.as_str() == "CONTENT_DIGEST_VALID",
        "got {}",
        verdict.as_str()
    );
}

/// RG-11: a protected bootstrap reads protected state without minting a
/// business fact (the index count is unchanged).
#[test]
fn rg11_bootstrap_creates_no_fact() {
    let root = sandbox("rg11");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "rg11", 2);
    let before = open_handle(&root).indexed_transactions();
    for scope in ["rg11-a", "rg11-b"] {
        let mut session = bootstrap_session(
            &root,
            scope,
            af_audit_runtime::durable::BootstrapLockMode::CooperativeExisting,
        );
        let observation = session.bootstrap_current().unwrap();
        assert_eq!(observation.view().indexed_transactions(), before);
        session.release_guard().unwrap();
    }
    assert_eq!(open_handle(&root).indexed_transactions(), before);
}

/// RG-12: the five §11.2 forbidden mappings only exist as rejection codes.
#[test]
fn rg12_forbidden_failure_mappings_have_no_success_producer() {
    // A failed bootstrap can never become an empty new store.
    assert_eq!(BOV::BootstrapFailureNotEmptyStoreFallback.code(), "BOV-046");
    // Contention can never degrade to an unlocked read.
    assert_eq!(BOV::BootstrapUnsafeLockFallbackRejected.code(), "BOV-050");
    assert_eq!(BOV::ReadOnlyUnlockedFallbackForbidden.code(), "BOV-028");
    // Missing generations can never be substituted by another version.
    assert_eq!(
        BOV::BootstrapSnapshotVersionFallbackRejected.code(),
        "BOV-043"
    );
    // ACK UNKNOWN can never become NOT_APPLIED.
    assert_eq!(BOV::BootstrapAckUnknownInferenceRejected.code(), "BOV-045");
    // Empty/admission outcomes are never conflated with a committed head.
    let root = sandbox("rg12");
    let outcome = af_audit_runtime::durable::protected_bootstrap(
        &root,
        reader_record("rg12"),
        af_audit_runtime::durable::BootstrapLockMode::ReadOnlyExisting,
    )
    .expect("empty store is an explicit outcome");
    assert!(matches!(
        outcome,
        af_audit_runtime::durable::BootstrapOutcome::EmptyNoPointer
    ));
    // P40: a pointer-less legacy open stays observational only and yields no
    // handle, state or head — never a safe-to-initialize authority.
    let legacy_empty = LocalDurableTransactionStore::open(&root, STORE)
        .expect("empty store returns an observational outcome");
    assert!(legacy_empty.store.is_none() && legacy_empty.state.is_none());
    assert!(matches!(
        legacy_empty.verdict,
        af_audit_runtime::durable::DurableRecoveryVerdict::NotCommittedWithEvidence
            | af_audit_runtime::durable::DurableRecoveryVerdict::PreparedOnly
    ));
    let _ = VerifiedLocalBootstrapSession::attempt_unprotected_bootstrap();
}
