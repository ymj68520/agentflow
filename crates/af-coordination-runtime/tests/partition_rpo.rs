//! SPEC P9 §13/§16.E: partition/split-brain/RPO and security
//! non-amplification across placement/failover.

mod common;

use af_coordination_runtime::*;
use common::*;

/// E.40 split-brain commit refused: exactly one of two owners holds a
/// valid current fence.
#[test]
fn split_brain_exactly_one_writer() {
    let faults = FaultInjection::two_regions(region(REGION_A), region(REGION_B));
    // Normal state: one valid, one stale.
    assert!(faults.exactly_one_writer(true, false));
    // Both invalid → no writer (safe, progress delayed).
    assert!(!faults.exactly_one_writer(false, false));
    // Both valid would be split-brain and must not occur.
    assert!(!faults.exactly_one_writer(true, true));
    // Lease-expiry fault forces at most one writer.
    let mut expired = FaultInjection::two_regions(region(REGION_A), region(REGION_B));
    expired.inject(&Fault::LeaseExpired);
    assert!(expired.exactly_one_writer(true, false));
    assert!(!expired.exactly_one_writer(true, true));
}

/// E.41 a replica missing confirmed facts cannot auto-takeover.
#[test]
fn lagging_replica_takeover_blocked() {
    let faults = FaultInjection::two_regions(region(REGION_A), region(REGION_B));
    let candidate = Replica {
        region: region(REGION_B),
        confirmed_head: 3,
    };
    let err = faults
        .takeover_allowed(5, &candidate)
        .expect_err("RPO lag blocks takeover");
    assert!(matches!(
        err,
        PartitionDenial::RpoLagging {
            canonical_head: 5,
            replica_head: 3
        }
    ));
    // A fully caught-up replica may take over.
    let caught_up = Replica {
        region: region(REGION_B),
        confirmed_head: 5,
    };
    faults.takeover_allowed(5, &caught_up).expect("caught up");
}

/// E.42 unverifiable fence fails closed (progress delayed, no history).
#[test]
fn unverifiable_fence_fails_closed() {
    let mut faults = FaultInjection::two_regions(region(REGION_A), region(REGION_B));
    faults.inject(&Fault::OwnerStorageIsolated);
    // Storage unreachable AND fence cannot be verified → blocked.
    let outcome = faults.classify_write(false, false);
    assert_eq!(outcome, FaultOutcome::ProgressDelayed);
    // Even with a locally-verifiable fence, storage isolation blocks.
    let outcome = faults.classify_write(false, true);
    assert_eq!(outcome, FaultOutcome::ProgressDelayed);
}

/// Inter-region routing fault isolates regions without affecting
/// same-region work.
#[test]
fn inter_region_routing_fault() {
    let mut faults = FaultInjection::two_regions(region(REGION_A), region(REGION_B));
    faults.inject(&Fault::InterRegionRoutingDown {
        from: region(REGION_A),
        to: region(REGION_B),
    });
    assert!(!faults.routing_open(&region(REGION_A), &region(REGION_B)));
    assert!(faults.routing_open(&region(REGION_A), &region(REGION_A)));
    faults.heal(&Fault::InterRegionRoutingDown {
        from: region(REGION_A),
        to: region(REGION_B),
    });
    assert!(faults.routing_open(&region(REGION_A), &region(REGION_B)));
}

/// E.43 full replay vs checkpoint+tail equivalence is guaranteed by the
/// P5 recovery model; here the coordination state itself is derived only
/// from the authoritative store (the coordinator holds no semantic
/// state to diverge).
#[test]
fn coordinator_holds_no_semantic_state() {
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
    // All coordination data lives in side structures; semantic state is
    // untouched by ownership changes.
    let semantic_head = store.state().journal_head_seq;
    coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(2),
            Some(100),
        )
        .unwrap();
    assert_eq!(store.state().journal_head_seq, semantic_head);
    assert_eq!(store.state().run.execution_epoch, 0u32);
}

/// E.44 failover never auto-dispatches an UNKNOWN effect: the
/// coordinator's takeover path changes owner generation only.
#[test]
fn failover_does_not_replay_unknown_effect() {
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
    let before = store.outbox().entries.len();
    coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(2),
            Some(100),
        )
        .unwrap();
    // No new outbox command is created by the ownership transition.
    assert_eq!(store.outbox().entries.len(), before);
}

/// E.45 region change does not migrate credentials: the coordination
/// layer has no credential handle at all (P8 broker stays the only
/// issuer); here we assert region never enters semantic identifiers.
#[test]
fn region_excluded_from_semantic_identity() {
    let result = invariants::verify_region_exclusion(
        &[
            "command/run-p9-1/op2:branch.0/attempt/1".to_owned(),
            "event/signal/1".to_owned(),
        ],
        &[REGION_A.to_owned(), REGION_B.to_owned()],
    );
    assert!(result.is_ok());
    let violated = invariants::verify_region_exclusion(
        &[format!("command/{REGION_A}/x")],
        &[REGION_A.to_owned()],
    );
    assert!(matches!(
        violated,
        Err(CoordinationViolation::RegionLeakedIntoSemanticIdentity)
    ));
}

/// E.46 placement never enlarges the effect grant: the scheduler has no
/// grant handle (compile-time), and reservations are capacity only.
#[test]
fn placement_does_not_touch_grants() {
    let mut admission = AdmissionController::default();
    admission.declare_worker(&worker("w-a"), 2);
    let reservation = admission.reserve("ticket-1", &worker("w-a"), 1).unwrap();
    // The reservation carries no security fields, only capacity.
    assert_eq!(reservation.slots, 1);
    assert!(matches!(reservation.state, ReservationState::Held));
}

/// E.47 quota and semantic budget stay separate (distinct ledgers and
/// distinct APIs).
#[test]
fn quota_budget_separation() {
    let quota = QuotaLedger::default();
    let budget = af_effect_runtime::SemanticBudget::new(vec![(
        af_usage::UsageMeterRef {
            catalog: "m".to_owned(),
            name: "n".to_owned(),
        },
        af_usage::UsagePhase::Forward,
        5,
    )]);
    invariants::verify_quota_budget_separation(&quota, &budget).expect("separate planes");
}

/// E.49 identical canonical journal yields identical semantic state:
/// ownership transitions do not mutate the semantic state pointer.
#[test]
fn ownership_transitions_preserve_semantic_pointer() {
    let mut store = durability_store();
    let mut coordinator = OwnershipCoordinator::default();
    let pointer_before = (
        store.state().journal_head_seq,
        store.state().processed_journal_seq,
    );
    for holder in ["a", "b", "c"] {
        coordinator
            .acquire(
                &mut store,
                holder,
                region(REGION_A),
                VirtualTick(1),
                Some(100),
            )
            .unwrap();
    }
    assert_eq!(
        (
            store.state().journal_head_seq,
            store.state().processed_journal_seq
        ),
        pointer_before
    );
}

/// E.50 local-vs-distributed equivalence: the single-process model
/// follows the same ReadyWork→Lease→Attempt→Outcome ordering regardless
/// of which simulated region hosts the owner.
#[test]
fn local_distributed_equivalent_ordering() {
    let decide = |owner_region: &str| {
        let mut store = durability_store();
        let mut coordinator = OwnershipCoordinator::default();
        let takeover = coordinator
            .acquire(
                &mut store,
                "owner",
                region(owner_region),
                VirtualTick(1),
                Some(100),
            )
            .unwrap();
        (
            takeover.generation.0,
            store.run().epoch.0,
            store.journal().len(),
        )
    };
    let in_a = decide(REGION_A);
    let in_b = decide(REGION_B);
    // Region changes the lease region only, not the semantic triple.
    assert_eq!(in_a.1, in_b.1);
    assert_eq!(in_a.2, in_b.2);
    assert_eq!(in_a.0, in_b.0);
}

/// Commit response lost → recovery required, not a silent success.
#[test]
fn commit_response_lost_requires_recovery() {
    let mut faults = FaultInjection::two_regions(region(REGION_A), region(REGION_B));
    faults.inject(&Fault::CommitResponseLost);
    assert_eq!(
        faults.classify_write(true, true),
        FaultOutcome::RecoveryRequired
    );
}
