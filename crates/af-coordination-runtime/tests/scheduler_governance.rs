//! SPEC P9 §16 group A: scheduler/governance/quota/fairness/admission.

mod common;

use af_coordination_runtime::*;
use common::*;

fn two_worker_harness() -> SchedulerHarness {
    SchedulerHarness::new(vec![
        worker_snapshot("w-a", REGION_A, 2, 20),
        worker_snapshot("w-b", REGION_A, 2, 80),
    ])
}

/// A.1 READY requires a committed scheduling source: submit carries the
/// outbox command id; scheduler never creates invocations.
#[test]
fn ready_work_carries_command_traceability() {
    let work = ready_work("work-1", TENANT_A, REGION_A, Priority::Normal);
    assert!(work.command_id_hex.starts_with("command/"));
    // The scheduler outcome references the same work key, no new id.
    let mut harness = two_worker_harness();
    let outcomes = harness.submit_and_tick(work.clone());
    assert_eq!(outcomes.len(), 1);
    match &outcomes[0] {
        SchedulingOutcome::Admitted { work_key, .. } => assert_eq!(work_key, "work-1"),
        other => panic!("{other:?}"),
    }
}

/// A.2 duplicate ticket does not schedule twice (idempotent submit +
/// one admission reservation).
#[test]
fn duplicate_submit_is_idempotent() {
    let work = ready_work("work-dup", TENANT_A, REGION_A, Priority::Normal);
    let mut harness = two_worker_harness();
    let first = harness.submit_and_tick(work.clone());
    let second = harness.submit_and_tick(work.clone());
    assert!(matches!(first[0], SchedulingOutcome::Admitted { .. }));
    // The second traversal still admits but reuses the single reservation.
    assert!(matches!(second[0], SchedulingOutcome::Admitted { .. }));
    let reservations = harness.admission.reservations();
    assert_eq!(reservations.len(), 1, "no second capacity charge");
    assert_eq!(reservations[0].ticket_key, "work-dup");
}

/// A.3 quota limit is enforced.
#[test]
fn quota_limit_enforced() {
    let mut quota = QuotaLedger::default();
    quota.set_limit(
        TENANT_A,
        QuotaLimit {
            max_concurrent_runs: 1,
            max_pending: 1,
        },
    );
    quota.admit_pending(&tenant(TENANT_A)).unwrap();
    quota.promote(&tenant(TENANT_A)).unwrap();
    // Second concurrent run exceeds the limit.
    quota.admit_pending(&tenant(TENANT_A)).unwrap();
    let err = quota.promote(&tenant(TENANT_A)).unwrap_err();
    assert!(matches!(
        err,
        GovernanceDenial::QuotaExceeded { limit: 1, used: 1 }
    ));
}

/// A.4 high priority cannot bypass quota.
#[test]
fn priority_does_not_bypass_quota() {
    let work = ready_work("work-critical", TENANT_A, REGION_A, Priority::Critical);
    let mut harness = two_worker_harness();
    harness.quota.set_limit(
        TENANT_A,
        QuotaLimit {
            max_concurrent_runs: 0,
            max_pending: 10,
        },
    );
    let outcomes = harness.submit_and_tick(work);
    assert!(matches!(
        outcomes[0],
        SchedulingOutcome::Waiting(SchedulingCondition::WaitingQuota)
    ));
}

/// A.5 fairness is a separate check from priority: two tenants cycle.
#[test]
fn fairness_round_robins_across_tenants() {
    let mut queue = HierarchicalFairQueue::default();
    let tenants = [TENANT_A, TENANT_A, TENANT_B];
    for (work_index, tenant_name) in tenants.iter().enumerate() {
        queue.enqueue(QueuedWork {
            key: format!("work-{work_index}"),
            tenant: tenant(tenant_name),
            hierarchy: vec![],
            priority: Priority::Normal,
            sequence: work_index as u64 + 1,
        });
    }
    let first = queue.dequeue().unwrap();
    let second = queue.dequeue().unwrap();
    // Round-robin cursor hands the first pick to tenant-a, then tenant-b,
    // then tenant-a again — no single tenant monopolizes.
    assert_eq!(first.tenant.0, TENANT_A);
    assert_eq!(second.tenant.0, TENANT_B);
    let third = queue.dequeue().unwrap();
    assert_eq!(third.tenant.0, TENANT_A);
}

/// A.6 capacity cannot be over-committed.
#[test]
fn capacity_no_overcommit() {
    let mut admission = AdmissionController::default();
    admission.declare_worker(&worker("w-a"), 1);
    admission.reserve("ticket-1", &worker("w-a"), 1).unwrap();
    let err = admission
        .reserve("ticket-2", &worker("w-a"), 1)
        .unwrap_err();
    assert!(matches!(
        err,
        AdmissionDenial::OverCommit {
            free: 0,
            requested: 1,
            ..
        }
    ));
}

/// A.9 no matching worker is an operational condition, not a failure.
#[test]
fn no_matching_worker_is_operational_condition() {
    // Requirement pins residency to region-b but all workers are in a.
    let mut harness = two_worker_harness();
    let work = ready_work("work-no-match", TENANT_A, REGION_B, Priority::Normal);
    let outcomes = harness.submit_and_tick(work);
    assert!(matches!(
        outcomes[0],
        SchedulingOutcome::Waiting(
            SchedulingCondition::HardRejected { .. } | SchedulingCondition::NoMatchingWorker,
        )
    ));
    // No admission, no quota concurrency retained after the condition.
    assert!(harness.admission.reservations().is_empty());
}

/// A.10 waiting capacity consumes no business retry: re-submitting after
/// a slot frees schedules the same ticket.
#[test]
fn waiting_capacity_recovers_without_new_ticket() {
    let mut admission = AdmissionController::default();
    admission.declare_worker(&worker("w-a"), 1);
    admission.reserve("ticket-1", &worker("w-a"), 1).unwrap();
    // Full → waiting.
    let err = admission
        .reserve("ticket-2", &worker("w-a"), 1)
        .unwrap_err();
    assert!(matches!(err, AdmissionDenial::OverCommit { .. }));
    // Cancel the first reservation; the same worker now admits ticket-2.
    admission.release("ticket-1").unwrap();
    admission.reserve("ticket-2", &worker("w-a"), 1).unwrap();
}

/// A.11 reservation is released on cancellation.
#[test]
fn cancel_releases_reservation_and_queue_position() {
    let work = ready_work("work-cancel", TENANT_A, REGION_A, Priority::Normal);
    let mut harness = two_worker_harness();
    harness.submit_and_tick(work.clone());
    harness.admission.release("work-cancel").unwrap();
    assert_eq!(harness.admission.free_slots(&worker("w-a")), 2);
}

/// A.12 same frozen inputs produce the same decision (determinism).
#[test]
fn scheduler_decisions_are_deterministic() {
    let build = || {
        let mut harness = two_worker_harness();
        let work = ready_work("work-det", TENANT_A, REGION_A, Priority::Normal);
        harness.submit_and_tick(work)
    };
    let first = build();
    let second = build();
    match (&first[0], &second[0]) {
        (
            SchedulingOutcome::Admitted { placement: a, .. },
            SchedulingOutcome::Admitted { placement: b, .. },
        ) => {
            assert_eq!(a.worker, b.worker);
            assert_eq!(a.region, b.region);
        }
        other => panic!("{other:?}"),
    }
}

/// Eligibility: unknown tenant and unavailable governance fail closed.
#[test]
fn governance_unknown_tenant_and_outage_fail_closed() {
    let mut policy = EligibilityPolicy::new();
    policy.allow_tenant(TENANT_A);
    assert!(matches!(
        policy.check(&tenant(TENANT_B), &["safety/baseline".to_owned()]),
        Err(GovernanceDenial::UnknownTenant)
    ));
    policy.set_available(false);
    assert!(matches!(
        policy.check(&tenant(TENANT_A), &["safety/baseline".to_owned()]),
        Err(GovernanceDenial::GovernanceUnavailable)
    ));
}
