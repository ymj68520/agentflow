//! P37 CP-01..CP-08 capacity budget and fail-closed quota enforcement
//! (AF-PHASE-P37-EXECUTION@1 §8/§17D).
//!
//! File and snapshot limits are exercised with real sandbox I/O; the 64 MiB
//! sandbox total and 1000-transaction limits are additionally checked through
//! the pure capacity evaluator because the physical 128-file budget binds
//! first in a real run. Every rejection leaves pointer, facts and permits
//! untouched, and no rejection ever deletes protected history.

#[path = "p37_common/mod.rs"]
mod p37_common;

use af_audit_runtime::durable::{
    CapacityCounters, DurableRecoveryVerdict, evaluate_budget_pressure, evaluate_commit_capacity,
    observe_counters,
};
use af_audit_runtime::hrv::HistoryRetentionViolation as HRV;
use p37_common::{
    STORE, authority, commit_distinct, empty_state, genesis_store, guard, open_v1, sandbox,
};

const FOUR_MIB: u64 = 4 * 1024 * 1024;

// CP-01: approaching the 128-file budget is observed from real disk counters.
#[test]
fn cp01_file_budget_approached_with_real_counters() {
    let root = sandbox("cp01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "cp01", 120);
    let counters = observe_counters(&root, STORE).unwrap();
    assert!(
        counters.file_count >= 120,
        "observed {}",
        counters.file_count
    );
    assert!(counters.transaction_count == 120);
    assert!(counters.sandbox_bytes > 0);
    assert!(counters.head_snapshot_bytes > 0);
}

// CP-02: exhausting the file budget fails closed with DLV-039; no pointer move
// and no protected fact growth occur on the rejected commit.
#[test]
fn cp02_file_budget_exhaustion_fails_closed() {
    let root = sandbox("cp02");
    let mut store = genesis_store(&root);
    let mut last_generation = 1; // genesis occupies generation 1.
    let mut error_code = None;
    for index in 1..=130 {
        let tx = format!("tx-cp02-{index}");
        let state = empty_state(&format!("cp02-{index}"));
        let g = guard(&root, &format!("cp02-g{index}"), 1);
        match store.commit_with_local_store_authority(&authority(&root), &g, &state, &tx, None, 1) {
            Ok(receipt) => last_generation = receipt.generation,
            Err(error) => {
                error_code = Some(error.code().to_string());
                break;
            }
        }
    }
    assert_eq!(error_code.as_deref(), Some("DLV-039"));
    assert_eq!(store.generation(), last_generation);
    assert_eq!(
        p37_common::pointer_generation(&root),
        Some(last_generation),
        "pointer must not advance on quota rejection"
    );
    // Reopening still yields the same coherent head and business fact count.
    let recovered = open_v1(&root);
    assert_eq!(recovered.verdict, DurableRecoveryVerdict::CommittedV1);
    // Genesis carries no business index entry, so facts equal gen minus one.
    assert_eq!(
        recovered.store.unwrap().indexed_transactions(),
        usize::try_from(last_generation).unwrap() - 1
    );
}

// CP-03: a snapshot approaching the effective byte ceiling is accepted and its
// real size observed. The idempotency key is persisted in three encoded planes
// (record core, consumption append identity, index record identity; measured
// ~3.0x), and the 1 MiB index frame sub-limit (MAX_INDEX_BYTES) binds before the
// nominal 4 MiB snapshot cap, so the physically reachable ceiling is ~3 MiB.
#[test]
fn cp03_snapshot_approaches_effective_byte_ceiling() {
    let root = sandbox("cp03");
    let mut store = genesis_store(&root);
    let state = p37_common::large_state("cp03", 900_000);
    let g = guard(&root, "cp03", 1);
    let receipt = store
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-cp03", None, 1)
        .expect("sub-limit snapshot accepted");
    let size = std::fs::metadata(
        root.join("generations")
            .join(format!("gen-{}.snap", receipt.generation)),
    )
    .unwrap()
    .len();
    assert!(size > 2_500_000, "observed snapshot {size}");
    assert!(size <= FOUR_MIB + 4096);
    let counters = observe_counters(&root, STORE).unwrap();
    evaluate_commit_capacity(counters, size, true).expect("head itself fits");
}

// CP-04: an over-limit encoding is rejected at runtime (DLV-037, here via the
// 1 MiB index frame sub-limit) and the literal 4 MiB snapshot boundary maps to
// HRV-025 in the capacity evaluator; nothing is published.
#[test]
fn cp04_snapshot_over_limit_rejected() {
    let root = sandbox("cp04");
    let mut store = genesis_store(&root);
    let state = p37_common::large_state("cp04", 1_100_000);
    let g = guard(&root, "cp04", 1);
    let error = store
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-cp04", None, 1)
        .unwrap_err();
    assert_eq!(error.code(), "DLV-037");
    // The rejected business commit leaves the genesis head at generation 1.
    assert_eq!(p37_common::pointer_generation(&root), Some(1));
    // The literal 4 MiB snapshot boundary through the P37 evaluator is HRV-025.
    let counters = observe_counters(&root, STORE).unwrap();
    let hrv = evaluate_commit_capacity(counters, FOUR_MIB + 4097, true).unwrap_err();
    assert_eq!(hrv, HRV::SnapshotByteBudgetExhausted);
}

// CP-05/CP-06: the 1000-transaction budget is machine-checked even though the
// physical file budget binds first in an actual run (evidence level: in-memory
// runtime enforcement of the same constant the store uses).
#[test]
fn cp05_cp06_transaction_budget_enforced_in_evaluator() {
    let near = CapacityCounters {
        sandbox_bytes: 1024,
        file_count: 10,
        transaction_count: 999,
        head_snapshot_bytes: 256,
        reclaimable_bytes: 0,
        reclaimable_files: 0,
    };
    assert!(evaluate_commit_capacity(near, 256, true).is_ok());
    let exhausted = CapacityCounters {
        transaction_count: 1000,
        ..near
    };
    let error = evaluate_commit_capacity(exhausted, 256, true).unwrap_err();
    assert_eq!(error, HRV::TransactionCountBudgetExhausted);
    // A replay (not a new transaction) does not consume the budget.
    assert!(evaluate_commit_capacity(exhausted, 256, false).is_ok());
}

// CP-07: budget pressure with no reclaimable candidate fails closed HRV-032;
// the forbidden history-deletion path stays named HRV-030.
#[test]
fn cp07_no_reclaimable_candidate_fails_closed() {
    let counters = CapacityCounters {
        sandbox_bytes: 1024,
        file_count: 128,
        transaction_count: 40,
        head_snapshot_bytes: 256,
        reclaimable_bytes: 0,
        reclaimable_files: 0,
    };
    let error = evaluate_budget_pressure(counters, 256, true).unwrap_err();
    assert_eq!(error, HRV::NoReclaimableCandidateUnderBudget);
    assert_eq!(
        af_audit_runtime::durable::forbidden_history_deletion_code().code(),
        "HRV-030"
    );
}

// CP-08: after a capacity rejection the store stays writable for legal sizes
// and no fact/permit/pointer changed during the rejection.
#[test]
fn cp08_rejection_causes_zero_growth_then_legal_commit_succeeds() {
    let root = sandbox("cp08");
    let mut store = genesis_store(&root);
    let oversized = p37_common::large_state("cp08-big", 1_100_000);
    let g = guard(&root, "cp08-bad", 1);
    assert_eq!(
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &oversized,
                "tx-cp08-bad",
                None,
                1
            )
            .unwrap_err()
            .code(),
        "DLV-037"
    );
    assert_eq!(p37_common::pointer_generation(&root), Some(1));
    assert_eq!(store.generation(), 1);
    drop(g);

    let legal = empty_state("cp08-legal");
    let g = guard(&root, "cp08-good", 1);
    let receipt = store
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &legal,
            "tx-cp08-good",
            Some(1),
            1,
        )
        .unwrap();
    assert_eq!(receipt.generation, 2);
    assert_eq!(p37_common::pointer_generation(&root), Some(2));
    assert_eq!(store.indexed_transactions(), 1);
}

// The 64 MiB sandbox total is enforced through the evaluator with real
// constant equality against the store-level budget.
#[test]
fn cp_sandbox_total_budget_is_hrv_026() {
    let counters = CapacityCounters {
        sandbox_bytes: af_audit_runtime::durable::MAX_SANDBOX_BYTES - 100,
        file_count: 4,
        transaction_count: 2,
        head_snapshot_bytes: 128,
        reclaimable_bytes: 0,
        reclaimable_files: 0,
    };
    let error = evaluate_commit_capacity(counters, 1024, true).unwrap_err();
    assert_eq!(error, HRV::SandboxByteBudgetExhausted);
}
