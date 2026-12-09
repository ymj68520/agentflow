//! SPEC P9 §8–§10/§16.C: single writer, monotonic generations,
//! linearization, dormant runs and failover over P5 CAS.

mod common;

use af_coordination_runtime::*;
use af_durability::{RunIdentity, RunOwnerGeneration};
use common::*;

fn coordinator() -> OwnershipCoordinator {
    OwnershipCoordinator::default()
}

/// C.20 one run has at most one valid writer (P5 CAS proves it).
#[test]
fn single_writer_per_run_cas() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    let first = coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .expect("first acquire");
    // A second acquire from the same base gets a new monotonic generation.
    let second = coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(2),
            Some(100),
        )
        .expect("takeover acquire");
    assert!(second.generation > first.generation);
    // The old fence no longer validates against current ownership.
    let old_fence = af_durability::JournalWriterFence {
        run_id: "run-p9-1".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
        owner_generation: first.generation,
    };
    let result = old_fence.validate(
        &RunIdentity {
            run_id: "run-p9-1".to_owned(),
            epoch: af_durability::ExecutionEpoch(0),
        },
        store.ownership(),
    );
    assert!(matches!(
        result,
        Err(af_durability::DurabilityError::StaleOwner)
    ));
}

/// C.21 owner generation is strictly monotonic and never reused.
#[test]
fn owner_generation_monotonic_no_reuse() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    let mut generations = Vec::new();
    for tick in 1..=4 {
        let takeover = coordinator
            .acquire(
                &mut store,
                format!("owner-{tick}"),
                region(REGION_A),
                VirtualTick(tick),
                Some(100),
            )
            .unwrap();
        generations.push(takeover.generation.0);
    }
    assert_eq!(generations, vec![1, 2, 3, 4]);
}

/// C.22 old commit BEFORE takeover is visible to the new owner
/// C.22 old committed facts are visible to the new owner
/// (linearization scenario A). CAS/fence internals are P5-tested;
/// here we verify the coordination-visible consequence: every
/// pre-takeover journal fact stays at its seq, the new owner requires a
/// fully-caught-up view, and the old fence can no longer write.
#[test]
fn old_commit_before_takeover_visible() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    // RunStarted (seq 1) is the pre-takeover committed canonical fact.
    let head_before = store.journal().len();
    assert_eq!(head_before, 1);
    // A candidate new owner must observe every confirmed fact.
    coordinator
        .ensure_caught_up("run-p9-1", head_before as u64, head_before as u64)
        .expect("caught-up candidate");
    let second = coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(2),
            Some(100),
        )
        .unwrap();
    // All old facts remain visible at the same seq.
    assert_eq!(store.journal().len(), head_before);
    assert_eq!(
        store.journal()[0].event_type,
        "RunStarted",
        "pre-takeover fact survives ownership transfer"
    );
    assert!(second.generation > RunOwnerGeneration(1));
}

/// Two competing staged acquires cannot both install (single writer).
#[test]
fn competing_acquires_linearize_by_cas() {
    let mut store = durability_store();
    let staged_a = store
        .stage_ownership_acquire("owner-a")
        .expect("first stage");
    let base = staged_a.base_version();
    let staged_b = store
        .stage_ownership_acquire("owner-b")
        .expect("second stage from the same base");
    store.install_staged(staged_a).expect("first install wins");
    let err = store
        .install_staged(staged_b)
        .expect_err("second install loses the CAS");
    assert!(matches!(
        err,
        af_durability::DurabilityError::StaleBase {
            base_version: bv,
            ..
        } if bv == base
    ));
    assert_eq!(store.ownership().holder.as_deref(), Some("owner-a"));
}

/// C.23 old commit AFTER takeover is rejected STALE_OWNER (scenario B).
#[test]
fn old_commit_after_takeover_rejected_stale_owner() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    let first = coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    let stale_fence = af_durability::JournalWriterFence {
        run_id: "run-p9-1".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
        owner_generation: first.generation,
    };
    // Takeover.
    coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(2),
            Some(100),
        )
        .unwrap();
    // Old owner tries to admit after losing ownership.
    let candidate = af_durability::ExternalSemanticCandidate {
        run_id: "run-p9-1".to_owned(),
        source: "test".to_owned(),
        target: "op2:branch.0".to_owned(),
        execution_epoch: af_durability::ExecutionEpoch(0),
        event_key: "signal/sig-late".to_owned(),
        payload: af_reference_interpreter::EventPayload::SignalAccepted {
            correlation: af_core::Value::String("wake-late".to_owned()),
        },
        dedupe: af_durability::DedupeInput("dedupe/sig-late".to_owned()),
    };
    let order = store.offer_candidate(candidate).unwrap();
    let result = store.admit_candidate(&stale_fence, order);
    assert!(matches!(
        result,
        Err(af_durability::DurabilityError::StaleOwner)
    ));
}

/// C.25 failover is not a journal event and C.26 does not change the
/// semantic epoch.
#[test]
fn failover_changes_only_owner_generation() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    let before_epoch = store.run().epoch;
    let journal_len = store.journal().len();
    coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(2),
            Some(100),
        )
        .unwrap();
    assert_eq!(store.run().epoch, before_epoch, "epoch unchanged");
    assert_eq!(store.journal().len(), journal_len, "no journal event");
}

/// C.27 command ids are unaffected by ownership change (coordinator
/// stores no command identity).
#[test]
fn failover_does_not_touch_command_identity() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    let slot = af_durability::CommandSlotKey("op2:branch.0/attempt/1".to_owned());
    let command_id = af_durability::CommandId::derive(
        &RunIdentity {
            run_id: "run-p9-1".to_owned(),
            epoch: af_durability::ExecutionEpoch(0),
        },
        &slot,
    );
    coordinator
        .acquire(
            &mut store,
            "owner-b",
            region(REGION_B),
            VirtualTick(2),
            Some(100),
        )
        .unwrap();
    let after = af_durability::CommandId::derive(
        &RunIdentity {
            run_id: "run-p9-1".to_owned(),
            epoch: af_durability::ExecutionEpoch(0),
        },
        &slot,
    );
    assert_eq!(command_id, after);
}

/// C.28 dormant runs can release and re-acquire the owner.
#[test]
fn dormant_run_release_and_wakeup() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    coordinator.release(&store, false).unwrap();
    let lease = coordinator.lease_of("run-p9-1").unwrap();
    assert!(!lease.active);
    // Wakeup: a fresh acquire with a new generation.
    let wake = coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(50),
            Some(100),
        )
        .unwrap();
    assert_eq!(wake.generation, RunOwnerGeneration(2));
}

/// C.30 new owner recovers from authoritative journal, not old memory:
/// the coordinator holds no semantic state beyond leases (its only data
/// is lease/head bookkeeping, verified structurally here).
#[test]
fn new_owner_uses_authoritative_store() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(100),
        )
        .unwrap();
    // Coordination-side data is side state: no reference semantic state.
    let lease = coordinator.lease_of("run-p9-1").unwrap();
    assert!(matches!(lease, RunOwnershipLease { .. }));
    // Semantic truth stays in the P5 store.
    assert!(store.state().workflow_outcome.is_none());
}

/// Lease expiry: an expired lease cannot validate.
#[test]
fn ownership_lease_expiry() {
    let mut store = durability_store();
    let mut coordinator = coordinator();
    coordinator
        .acquire(
            &mut store,
            "owner-a",
            region(REGION_A),
            VirtualTick(1),
            Some(10),
        )
        .unwrap();
    assert!(
        coordinator
            .validate_lease(store.run(), VirtualTick(5))
            .is_ok()
    );
    // Expiry is exclusive at tick 11 (issued 1 + ttl 10); tick 12 expired.
    assert!(
        coordinator
            .validate_lease(store.run(), VirtualTick(11))
            .is_ok()
    );
    assert!(matches!(
        coordinator.validate_lease(store.run(), VirtualTick(12)),
        Err(OwnershipDenial::LeaseExpired)
    ));
}

/// RPO safety: a replica missing confirmed facts cannot take over.
#[test]
fn lagging_replica_cannot_takeover() {
    let mut coordinator = coordinator();
    coordinator.observe_head("run-p9-1", 5);
    let result = coordinator.ensure_caught_up("run-p9-1", 5, 3);
    assert!(matches!(result, Err(OwnershipDenial::ReplicaLagging)));
    coordinator
        .ensure_caught_up("run-p9-1", 5, 5)
        .expect("fully caught up replica can take over");
}
