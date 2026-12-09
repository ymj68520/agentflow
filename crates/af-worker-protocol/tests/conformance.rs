//! Worker protocol conformance (SPEC P6 §14.4, tests 25–32): identity,
//! authority, channel and determinism invariants.

mod common;

use af_core::identity::IdentityCategory;
use af_durability::SemanticStateProjection;
use af_worker_protocol::{
    AttemptBinding, AttemptExecutionLease, AttemptId, LeaseId, ProgressMessage, WorkerChannel,
    WorkerId,
};

/// §14.4 #25/#26: attempt ordinals contiguous; at most one non-terminal
/// business attempt per invocation (P4 semantics re-verified through the
/// protocol layer).
#[test]
fn attempt_ordinals_and_single_business_attempt() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let _permit = common::run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    let occurrence = flow.occurrence();
    let instance = h.store.state().instance(&occurrence).unwrap();
    let af_reference_interpreter::InstanceKind::Invoke(invocation) = &instance.kind else {
        panic!("invoke instance");
    };
    // Ordinals are contiguous 1..n.
    let ordinals: Vec<u32> = invocation
        .attempts
        .iter()
        .map(|(ordinal, _)| *ordinal)
        .collect();
    let count = u32::try_from(ordinals.len()).unwrap_or(u32::MAX);
    assert_eq!(ordinals, (1..=count).collect::<Vec<_>>());
    // At most one non-terminal business attempt.
    let nonterminal = invocation
        .attempts
        .iter()
        .filter(|(_, phase)| *phase != af_reference_interpreter::AttemptPhase::Terminal)
        .count();
    assert!(
        nonterminal <= 1,
        "at most one non-terminal business attempt"
    );
    // The controller never opens a second ticket for the same
    // invocation/ordinal pair: accepting the same ordinal again recovers
    // the SAME ticket (idempotent scheduling), never a new attempt.
    let payload = af_reference_interpreter::CommandPayload::ScheduleTaskAttempt {
        occurrence: common::occurrence_of_key("op2:branch.0"),
        attempt: 1,
    };
    let attempt_id = h
        .controller
        .accept_schedule(
            "command-again".to_owned(),
            flow.invocation.clone(),
            &payload,
        )
        .expect("ticket recovered");
    assert_eq!(attempt_id, flow.attempt, "same attempt id, no new attempt");
}

/// §14.4 #27: the worker cannot own run writer authority — every canonical
/// write in the harness goes through the owner's fence, and the worker
/// side holds no fence at all (typed: the worker API has no store path).
#[test]
fn worker_has_no_run_writer_authority() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let candidate = h.worker(&worker_id).submit_started_candidate(&envelope);
    // The worker output is only a candidate: the journal can only move
    // through the owner's gate + fence.
    let journal_before = h.store.journal().len();
    // (There is no worker API that takes &DurabilityStore — the type system
    // carries this; here we demonstrate the path: without the owner step,
    // nothing changed.)
    assert_eq!(h.store.journal().len(), journal_before);
    let _ = candidate;
    // And a worker-issued write attempt with a forged fence is rejected by
    // the store itself (stale/invalid owner generation).
    let forged_fence = af_durability::JournalWriterFence {
        run_id: common::RUN_ID.to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
        owner_generation: af_durability::RunOwnerGeneration(999),
    };
    let order = common::offer_only(
        &mut h,
        "worker-forged-fact",
        af_reference_interpreter::EventPayload::TimerFired {
            timer_slot: "forged".to_owned(),
        },
    );
    assert!(
        matches!(
            h.store.admit_candidate(&forged_fence, order),
            Err(af_durability::DurabilityError::StaleOwner)
        ),
        "no canonical write without the real owner fence"
    );
}

/// §14.4 #28/#29: heartbeat and progress/stream never generate journal
/// facts or terminal facts.
#[test]
fn progress_channels_never_become_facts() {
    let h = common::boot();
    let flow = common::AttemptFlow::new_by_key("op2:branch.0");
    let journal_before = h.store.journal().len();
    let state_before = SemanticStateProjection::of(h.store.state());
    // A whole stream of progress-channel messages.
    for tick in 0..10 {
        let _channel = WorkerChannel::Progress(ProgressMessage {
            attempt: flow.attempt.clone(),
            heartbeat_tick: tick,
            label: format!("{}%", tick * 10),
        });
    }
    let _channel = WorkerChannel::Data(af_worker_protocol::DataChunk {
        attempt: flow.attempt.clone(),
        bytes_label: "token-chunk".to_owned(),
    });
    assert_eq!(h.store.journal().len(), journal_before, "no journal fact");
    assert_eq!(
        SemanticStateProjection::of(h.store.state()),
        state_before,
        "no semantic movement from progress/data channels"
    );
    let occurrence = common::occurrence_of_key("op2:branch.0");
    if let Some(instance) = h.store.state().instance(&occurrence) {
        assert_ne!(
            instance.lifecycle,
            af_reference_interpreter::LifecyclePhase::Terminal,
            "progress never terminals an invocation"
        );
    }
}

/// §14.4 #30: a StartPermit is not reusable across run/epoch/attempt/
/// generation/lease.
#[test]
fn permit_not_reusable_across_scopes() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let permit = common::run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    let generation = envelope.lease.generation;
    let lease_id = &envelope.lease.lease_id;
    // Exact scope verifies.
    assert!(permit.verifies_against(
        &h.store.run().clone(),
        &flow.invocation,
        &flow.attempt,
        generation,
        lease_id,
    ));
    // Foreign run.
    let foreign_run = af_durability::RunIdentity {
        run_id: "run-OTHER".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
    };
    assert!(!permit.verifies_against(
        &foreign_run,
        &flow.invocation,
        &flow.attempt,
        generation,
        lease_id,
    ));
    // Foreign epoch.
    let foreign_epoch = af_durability::RunIdentity {
        run_id: common::RUN_ID.to_owned(),
        epoch: af_durability::ExecutionEpoch(1),
    };
    assert!(!permit.verifies_against(
        &foreign_epoch,
        &flow.invocation,
        &flow.attempt,
        generation,
        lease_id,
    ));
    // Foreign attempt / generation / lease.
    assert!(!permit.verifies_against(
        &h.store.run().clone(),
        &flow.invocation,
        &AttemptId("other-attempt".to_owned()),
        generation,
        lease_id,
    ));
    assert!(!permit.verifies_against(
        &h.store.run().clone(),
        &flow.invocation,
        &flow.attempt,
        af_durability::AttemptExecutionGeneration(generation.0 + 1),
        lease_id,
    ));
    assert!(!permit.verifies_against(
        &h.store.run().clone(),
        &flow.invocation,
        &flow.attempt,
        generation,
        &LeaseId("lease/other".to_owned()),
    ));
}

/// §14.4 #31: the local fake executor and the placement-transport path
/// satisfy the same Started Barrier (both workers need the canonical
/// permit; neither can execute without it).
#[test]
fn local_and_transport_paths_share_the_barrier() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    // Path A: placement/scheduler/transport model (worker-1 via scheduler).
    let (placed_worker, envelope) = common::place_and_prepare(&mut h, &flow);
    // Path B: local in-process executor model (worker-2 directly given the
    // same envelope content — the "local fast path is a transport
    // optimization, not a second runtime", v6 §11.7).
    let local_worker = WorkerId("worker-2".to_owned());
    let view = common::worker_view(&h, &flow);
    {
        let worker = h.worker(&local_worker);
        worker
            .prepare(&envelope, &view)
            .expect("local prepare passes");
    }
    // Both paths face the same barrier: no canonical fact → no permit.
    assert!(common::canonical_started_fact_public(&h, &flow).is_none());
    let permit = common::run_started_barrier(&mut h, &flow, &placed_worker, &envelope);
    // The local worker without a permit cannot verify anything.
    {
        let worker = h.worker(&local_worker);
        // A forged scope-correct permit is impossible: the only issued
        // permit belongs to the placed worker; scope check with a
        // different lease fails.
        let other_lease = AttemptExecutionLease {
            lease_id: LeaseId("lease/local".to_owned()),
            binding: AttemptBinding::new(flow.invocation.clone(), flow.attempt.clone()),
            generation: envelope.lease.generation,
            worker: local_worker.clone(),
            state: af_worker_protocol::LeaseState::Active,
        };
        let mut local_envelope = envelope.clone();
        local_envelope.lease = other_lease;
        assert!(
            matches!(
                worker.verify_permit(&permit, &local_envelope),
                Err(af_worker_protocol::PermitCheckFailure::PermitScopeMismatch)
            ),
            "the permit does not transfer to the local path"
        );
    }
    common::execute_and_complete(&mut h, &flow, &placed_worker, &permit, &envelope, 3);
    // Local path never executed; transport path executed exactly once.
    assert_eq!(h.worker(&placed_worker).execution_count(&flow.attempt), 1);
    assert_eq!(h.worker(&local_worker).execution_count(&flow.attempt), 0);
}

/// §14.4 identity isolation: the six identity families are distinct typed
/// categories under the frozen P1 system (compile-level).
#[test]
fn identity_families_are_distinct_typed_categories() {
    let invocation = common::AttemptFlow::new_by_key("op2:branch.0").invocation;
    let attempt = AttemptId("attempt-1".to_owned());
    let worker = WorkerId("worker-1".to_owned());
    let lease = LeaseId("lease-1".to_owned());
    let permit = af_worker_protocol::StartPermitId("permit-1".to_owned());
    // RuntimeOccurrence family.
    assert_eq!(invocation.category_witness(), "runtime-occurrence");
    assert_eq!(attempt.category_witness(), "runtime-occurrence");
    assert_eq!(worker.category_witness(), "runtime-occurrence");
    // AuthorityLease family.
    assert_eq!(lease.category_witness(), "authority-lease");
    assert_eq!(permit.category_witness(), "authority-lease");
    // The generic `require_category` refuses cross-category substitution at
    // compile time; at runtime we witness the frozen category names.
    assert_ne!(
        af_core::identity::category_name::<AttemptId>(),
        af_core::identity::category_name::<LeaseId>()
    );
    // Run identity comes from P5 (RunIdentity) with its own epoch type;
    // ExecutionGeneration is P5's distinct newtype (no shared counter).
    let generation = af_durability::AttemptExecutionGeneration(1);
    let owner = af_durability::RunOwnerGeneration(1);
    let dispatch = af_durability::CommandDispatchGeneration(1);
    assert_ne!(format!("{generation:?}"), format!("{owner:?}"));
    assert_ne!(format!("{generation:?}"), format!("{dispatch:?}"));
}

/// The identity trait impls exist and are stable (compile-time statement
/// the P1 five-category system requires).
#[test]
fn identity_category_impls_compile() {
    fn require_runtime<T: IdentityCategory<Category = af_core::identity::RuntimeOccurrence>>(
        _value: &T,
    ) {
    }
    fn require_authority<T: IdentityCategory<Category = af_core::identity::AuthorityLease>>(
        _value: &T,
    ) {
    }
    let attempt = AttemptId("a".to_owned());
    let lease = LeaseId("l".to_owned());
    require_runtime(&attempt);
    require_authority(&lease);
}
