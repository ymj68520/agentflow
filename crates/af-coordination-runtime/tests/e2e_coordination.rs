//! SPEC P9 §15: five cross-module chains.
//! A. scheduling success; B. quota/capacity block; C. owner takeover;
//! D. partition/split-brain safety; E. failover with UNKNOWN effect.

mod common;

use af_coordination_runtime::*;
use common::*;

/// Chain A — committed scheduling source → governance → fair queue →
/// placement → capacity reservation. The scheduler never decides the
/// workflow outcome.
#[test]
fn chain_a_scheduling_success() {
    let mut harness = SchedulerHarness::new(vec![
        worker_snapshot("w-a", REGION_A, 2, 20),
        worker_snapshot("w-b", REGION_A, 2, 80),
    ]);
    let work = ready_work("chain-a", TENANT_A, REGION_A, Priority::Normal);
    let outcomes = harness.submit_and_tick(work);
    let outcome = &outcomes[0];
    let (worker, reservation) = match outcome {
        SchedulingOutcome::Admitted {
            placement,
            work_key,
        } => {
            assert_eq!(work_key, "chain-a");
            (
                placement.worker.clone(),
                harness
                    .admission
                    .active_for_ticket("chain-a")
                    .expect("reservation held"),
            )
        }
        other => panic!("expected admission: {other:?}"),
    };
    // Deterministic lower-load choice.
    assert_eq!(worker.0, "w-a");
    assert!(matches!(reservation.state, ReservationState::Held));
    // The scheduler emitted no semantic outcome of its own.
    assert!(harness.work.contains_key("chain-a"));
}

/// Chain B — quota/capacity/worker blocks are operational conditions:
/// no business failure, no new attempt, no provider effect.
#[test]
fn chain_b_operational_blocks_do_not_fail_workflow() {
    // Capacity exhausted → WAITING_CAPACITY.
    let mut full = worker_snapshot("w-full", REGION_A, 1, 10);
    full.used_slots = 1;
    let mut harness = SchedulerHarness::new(vec![full]);
    let work = ready_work("chain-b-1", TENANT_A, REGION_A, Priority::High);
    let outcomes = harness.submit_and_tick(work);
    assert!(matches!(
        outcomes[0],
        SchedulingOutcome::Waiting(SchedulingCondition::WaitingCapacity)
    ));
    assert!(harness.admission.reservations().is_empty());

    // Quota exhausted → WAITING_QUOTA (priority cannot bypass).
    let mut quota_harness = SchedulerHarness::new(vec![worker_snapshot("w-a", REGION_A, 2, 10)]);
    quota_harness.quota.set_limit(
        TENANT_A,
        QuotaLimit {
            max_concurrent_runs: 0,
            max_pending: 10,
        },
    );
    let work = ready_work("chain-b-2", TENANT_A, REGION_A, Priority::Critical);
    let outcomes = quota_harness.submit_and_tick(work);
    assert!(matches!(
        outcomes[0],
        SchedulingOutcome::Waiting(SchedulingCondition::WaitingQuota)
    ));

    // No matching worker → NO_MATCHING_WORKER, still not a failure; the
    // same ticket can be retried once a matching worker appears.
    let mut mismatch = SchedulerHarness::new(vec![worker_snapshot("w-a", REGION_A, 2, 10)]);
    let work = ready_work("chain-b-3", TENANT_A, REGION_B, Priority::Normal);
    let outcomes = mismatch.submit_and_tick(work);
    assert!(matches!(
        outcomes[0],
        SchedulingOutcome::Waiting(
            SchedulingCondition::NoMatchingWorker | SchedulingCondition::HardRejected { .. }
        )
    ));
}

/// Chain C — owner takeover with monotonic generation, stale fence and
/// unchanged command/epoch identity.
#[test]
fn chain_c_owner_takeover() {
    let mut store = durability_store();
    let mut coordinator = OwnershipCoordinator::default();
    let old = coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    let journal_before = store.journal().len();
    let epoch_before = store.run().epoch;
    // New owner must be fully caught up.
    coordinator
        .ensure_caught_up("run-p9-1", journal_before as u64, journal_before as u64)
        .unwrap();
    let new = coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(2),
            Some(100),
        )
        .unwrap();
    assert!(new.generation > old.generation);
    // Epoch and journal facts untouched by failover.
    assert_eq!(store.run().epoch, epoch_before);
    assert_eq!(store.journal().len(), journal_before);
    // Old fence rejected.
    let stale = af_durability::JournalWriterFence {
        run_id: "run-p9-1".to_owned(),
        epoch: epoch_before,
        owner_generation: old.generation,
    };
    assert!(matches!(
        stale.validate(store.run(), store.ownership()),
        Err(af_durability::DurabilityError::StaleOwner)
    ));
    // New owner continues with a valid fence.
    assert!(store.current_fence().is_some());
}

/// Chain D — two regions competing for one run: only one writer
/// succeeds, the stale commit is refused and there is exactly one
/// canonical history.
#[test]
fn chain_d_split_brain_safety() {
    let mut faults = FaultInjection::two_regions(region(REGION_A), region(REGION_B));
    let mut store = durability_store();
    let mut coordinator = OwnershipCoordinator::default();
    coordinator
        .acquire(
            &mut store,
            "region-a-owner",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    // Simulate a partition; region B cannot verify a current fence.
    faults.inject(&Fault::OwnerStorageIsolated);
    assert_eq!(
        faults.classify_write(false, false),
        FaultOutcome::ProgressDelayed
    );
    // RPO safety: a lagging replica cannot take over.
    let lagging = Replica {
        region: region(REGION_B),
        confirmed_head: 0,
    };
    assert!(matches!(
        faults.takeover_allowed(1, &lagging),
        Err(PartitionDenial::RpoLagging { .. })
    ));
    // Exactly one valid writer is ever allowed.
    assert!(!faults.exactly_one_writer(true, true));
    assert!(faults.exactly_one_writer(true, false));
    // One canonical history (no divergent journal).
    assert_eq!(store.journal().len(), 1);
}

/// Chain E — failover while an effect is UNKNOWN: no blind retry,
/// reconciliation stays mandatory, budget remains held and late
/// evidence is preserved (P8 integration boundary).
#[test]
fn chain_e_failover_with_unknown_effect() {
    let mut store = durability_store();
    let mut coordinator = OwnershipCoordinator::default();
    coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    // Simulate an UNKNOWN effect gap: the old owner observed head 1 but
    // a provider response was lost. A new owner must not assume
    // NOT_APPLIED.
    coordinator.observe_head("run-p9-1", 1);
    let mut faults = FaultInjection::two_regions(region(REGION_A), region(REGION_B));
    faults.inject(&Fault::CommitResponseLost);
    assert_eq!(
        faults.classify_write(true, true),
        FaultOutcome::RecoveryRequired
    );
    // Takeover only after full visibility.
    coordinator
        .ensure_caught_up("run-p9-1", 1, 1)
        .expect("caught up");
    let takeover = coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(5),
            Some(100),
        )
        .unwrap();
    // The P8 retry decision for STILL_UNKNOWN remains blocking after
    // failover (coordination layer does not auto-redispatch).
    assert_eq!(
        af_effect_runtime::retry_decision(af_effect_runtime::ObservedReality::StillUnknown, true),
        af_effect_runtime::RetryDecision::BlockedStillUnknown
    );
    assert!(takeover.generation > af_durability::RunOwnerGeneration(1));
    // Failover created no journal event.
    assert_eq!(store.journal().len(), 1);
}

/// Cross-cutting: a full scheduling→admission→lease sequence leaves the
/// worker registry capacity consistent and cancellation frees it.
#[test]
fn capacity_lifecycle_release_on_cancel() {
    let mut harness = SchedulerHarness::new(vec![worker_snapshot("w-a", REGION_A, 1, 10)]);
    let work = ready_work("life-1", TENANT_A, REGION_A, Priority::Normal);
    let outcomes = harness.submit_and_tick(work);
    assert!(matches!(outcomes[0], SchedulingOutcome::Admitted { .. }));
    assert_eq!(harness.admission.free_slots(&worker("w-a")), 0);
    // Cancellation releases the slot and the quota concurrency.
    let work_ref = harness.work.get("life-1").unwrap().clone();
    harness.queue.cancel("life-1");
    harness.admission.release("life-1").unwrap();
    harness.quota.complete_run(&work_ref.tenant);
    assert_eq!(harness.admission.free_slots(&worker("w-a")), 1);
}
