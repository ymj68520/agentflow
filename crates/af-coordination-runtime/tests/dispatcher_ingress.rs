//! SPEC P9 §11/§12/§16.D: dispatcher fencing four cases, regional
//! candidate ingress and canonical ordering.

mod common;

use af_coordination_runtime::*;
use af_durability::{CommandDispatchGeneration, CommandId};
use common::*;

fn command_id(slot: &str) -> CommandId {
    CommandId::derive(
        &af_durability::RunIdentity {
            run_id: "run-p9-1".to_owned(),
            epoch: af_durability::ExecutionEpoch(0),
        },
        &af_durability::CommandSlotKey(slot.to_owned()),
    )
}

fn digest(byte: u8) -> [u8; 32] {
    [byte; 32]
}

/// D.31 stale dispatcher first acceptance is rejected.
#[test]
fn stale_fence_first_acceptance_rejected() {
    let mut coordinator = DispatcherCoordinator::new();
    coordinator.sync_watermark(CommandDispatchGeneration(5));
    let result = coordinator.deliver(
        &command_id("op2:branch.0/attempt/1"),
        digest(1),
        CommandDispatchGeneration(3),
    );
    assert!(matches!(
        result,
        DispatchDecision::RejectedStaleFence {
            presented: 3,
            watermark: 5
        }
    ));
}

/// D.32 identical duplicate after acceptance returns a duplicate ACK.
#[test]
fn duplicate_delivery_after_acceptance() {
    let mut coordinator = DispatcherCoordinator::new();
    let id = command_id("op2:branch.0/attempt/1");
    let first = coordinator.deliver(&id, digest(1), CommandDispatchGeneration(1));
    assert!(matches!(first, DispatchDecision::Accepted { .. }));
    let second = coordinator.deliver(&id, digest(1), CommandDispatchGeneration(1));
    match second {
        DispatchDecision::Duplicate { delivery } => {
            // Same transport identity as the first delivery.
            let DispatchDecision::Accepted {
                delivery: first_delivery,
                ..
            } = first
            else {
                unreachable!()
            };
            assert_eq!(delivery, first_delivery);
        }
        other => panic!("{other:?}"),
    }
}

/// D.33 same command with different payload is a conflict.
#[test]
fn same_command_different_payload_conflicts() {
    let mut coordinator = DispatcherCoordinator::new();
    let id = command_id("op2:branch.0/attempt/1");
    coordinator
        .deliver(&id, digest(1), CommandDispatchGeneration(1))
        .unwrap_accepted();
    let result = coordinator.deliver(&id, digest(2), CommandDispatchGeneration(1));
    assert!(matches!(result, DispatchDecision::PayloadConflict));
}

/// D.34 ACK loss: redelivery creates no new work (same command id).
#[test]
fn ack_lost_redelivery_is_safe() {
    let mut coordinator = DispatcherCoordinator::new();
    let id = command_id("op2:branch.0/attempt/2");
    coordinator
        .deliver(&id, digest(7), CommandDispatchGeneration(2))
        .unwrap_accepted();
    // The delivery ACK is lost; the same command is redelivered.
    let redelivery = coordinator.deliver(&id, digest(7), CommandDispatchGeneration(2));
    assert!(matches!(redelivery, DispatchDecision::Duplicate { .. }));
    assert!(coordinator.is_accepted(&id));
}

/// D.37/D.38 cross-run and cross-epoch candidates are rejected at ingress.
#[test]
fn ingress_rejects_cross_run_and_epoch() {
    let mut ingress = RegionalIngress::with_regions(vec![region(REGION_A), region(REGION_B)]);
    let run = af_durability::RunIdentity {
        run_id: "run-p9-1".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
    };
    ingress
        .ingress(&run, region(REGION_A), "signal/1")
        .expect("valid ingress");
    let denied = ingress.validate_target(&run, "run-other", af_durability::ExecutionEpoch(0));
    assert!(matches!(denied, Err(IngressDenial::RunMismatch { .. })));
    let denied = ingress.validate_target(&run, "run-p9-1", af_durability::ExecutionEpoch(2));
    assert!(matches!(denied, Err(IngressDenial::EpochMismatch { .. })));
}

/// D.39 repeated routing yields at most one canonical acceptance.
#[test]
fn duplicate_routing_dedupes_by_event_key() {
    let mut ingress = RegionalIngress::with_regions(vec![region(REGION_A), region(REGION_B)]);
    let run = af_durability::RunIdentity {
        run_id: "run-p9-1".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
    };
    let first = ingress
        .ingress(&run, region(REGION_A), "signal/dup")
        .unwrap();
    let duplicate = ingress.ingress(&run, region(REGION_B), "signal/dup");
    assert!(matches!(
        duplicate,
        Err(IngressDenial::Duplicate { ref existing }) if existing == &first
    ));
}

/// D.29 candidates can be staged when no owner exists.
#[test]
fn pending_ingress_without_owner() {
    let mut ingress = RegionalIngress::with_regions(vec![region(REGION_A)]);
    let run = af_durability::RunIdentity {
        run_id: "run-p9-1".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
    };
    let id = ingress
        .ingress(&run, region(REGION_A), "signal/pending")
        .unwrap();
    // No current owner: routing fails but the candidate stays pending.
    ingress.route(&id, None).unwrap();
    assert_eq!(ingress.get(&id).unwrap().state, IngressState::RoutingFailed);
    // Owner appears later; routing now succeeds.
    ingress.route(&id, Some(&region(REGION_A))).unwrap();
    assert!(matches!(
        ingress.get(&id).unwrap().state,
        IngressState::Routed { region: 0 }
    ));
}

/// Routing failure is not canonical acceptance (no journal fact).
#[test]
fn routing_failure_never_accepts() {
    let mut ingress = RegionalIngress::with_regions(vec![region(REGION_A)]);
    let run = af_durability::RunIdentity {
        run_id: "run-p9-1".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
    };
    let id = ingress.ingress(&run, region(REGION_A), "signal/x").unwrap();
    ingress.route(&id, Some(&region(REGION_B))).unwrap();
    assert_eq!(ingress.get(&id).unwrap().state, IngressState::RoutingFailed);
    // Still present in pending, never marked accepted.
    assert_eq!(ingress.pending().count(), 1);
}

/// Canonical order follows ingress sequence, not region arrival.
#[test]
fn canonical_ordering_by_sequence() {
    let mut ingress = RegionalIngress::with_regions(vec![region(REGION_A), region(REGION_B)]);
    let run = af_durability::RunIdentity {
        run_id: "run-p9-1".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
    };
    // Region B physically arrives first in the test, then region A.
    let b = ingress.ingress(&run, region(REGION_B), "signal/b").unwrap();
    let a = ingress.ingress(&run, region(REGION_A), "signal/a").unwrap();
    let order = ingress.canonical_order();
    assert_eq!(order, vec![&b, &a]);
}

/// Failover redelivery keeps the logical CommandId under a new fence.
#[test]
fn failover_redelivery_new_fence_same_command() {
    let mut coordinator = DispatcherCoordinator::new();
    let id = command_id("op2:branch.0/attempt/1");
    coordinator
        .deliver(&id, digest(1), CommandDispatchGeneration(1))
        .unwrap_accepted();
    let decision = coordinator.failover_redeliver(&id, CommandDispatchGeneration(2));
    match decision {
        DispatchDecision::Redelivery {
            new_delivery,
            generation,
        } => {
            assert_eq!(generation, CommandDispatchGeneration(2));
            assert_eq!(new_delivery.0, 2);
        }
        other => panic!("{other:?}"),
    }
    assert!(
        coordinator.is_accepted(&id),
        "no re-execution, one accepted command"
    );
}

trait UnwrapAccepted {
    fn unwrap_accepted(self);
}

impl UnwrapAccepted for DispatchDecision {
    fn unwrap_accepted(self) {
        assert!(matches!(self, DispatchDecision::Accepted { .. }));
    }
}
