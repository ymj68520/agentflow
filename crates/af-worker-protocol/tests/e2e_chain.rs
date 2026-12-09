//! End-to-end internal execution chain (SPEC P6 §13): the full
//! P4 → P5 → P6 pipeline over SEQUENCE(INVOKE A, INVOKE B):
//!
//! 1. P4 reducer emits `ScheduleTaskAttempt` command intent.
//! 2. P5 AppendTurn commits the outbox command.
//! 3. P5 handler durably accepts (three-valued ACK).
//! 4. P6 SchedulingTicket created.
//! 5. FakeScheduler places a worker.
//! 6. AttemptController allocates generation + lease.
//! 7. FakeWorker passes the prepare gate.
//! 8. Worker submits the Started *candidate*.
//! 9. P5 Canonical Acceptance admits it into the journal.
//! 10. P6 verifies the StartPermit against the canonical fact.
//! 11. Exactly one effect-capable simulated execution (counter = 1).
//! 12. Output/evidence/terminal candidate produced.
//! 13. Through the P5 gate into the canonical journal.
//! 14. P4 advances the semantic state (sequence advances to B).
//! 15. Final attempt/invocation outcomes and state invariants verified.
//! 16. Recovery/replay consistency via P5 equivalence.
//!
//! Plus the mandated failure chain: post-start Lost with an UNKNOWN effect
//! — no unauthorized second business execution.

mod common;

use af_durability::SemanticStateProjection;
use af_reference_interpreter::{InstanceKind, LifecyclePhase, TerminalOutcome};
use af_worker_protocol::{OutcomeDecision, WorkerId};

/// The full success chain: both invocations run through the barrier
/// exactly once each, the sequence advances canonically, the workflow
/// reaches Succeeded, and replay equivalence holds.
#[test]
fn end_to_end_success_chain_a_then_b() {
    let mut h = common::boot();
    // ---- Invocation A (op2:branch.0) ----
    let flow_a = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_a, envelope_a) = common::place_and_prepare(&mut h, &flow_a);
    let permit_a = common::run_started_barrier(&mut h, &flow_a, &worker_a, &envelope_a);
    // Steps 10–11: permit verified at the execution entry; counter = 1.
    assert_eq!(
        h.worker(&worker_a).execution_count(&flow_a.attempt),
        0,
        "no execution before the barrier completes"
    );
    common::execute_and_complete(&mut h, &flow_a, &worker_a, &permit_a, &envelope_a, 11);
    assert_eq!(h.worker(&worker_a).execution_count(&flow_a.attempt), 1);
    // Step 14: A terminal; the sequence canonically created B.
    let a_occurrence = flow_a.occurrence();
    let instance_a = h.store.state().instance(&a_occurrence).unwrap();
    assert_eq!(instance_a.lifecycle, LifecyclePhase::Terminal);
    assert_eq!(
        instance_a.latched_forward_outcome,
        Some(TerminalOutcome::Succeeded)
    );

    // ---- Invocation B (op3:branch.1) ----
    let flow_b = common::schedule_attempt(&mut h, "op3:branch.1");
    assert_ne!(
        flow_a.invocation, flow_b.invocation,
        "B is a new logical invocation"
    );
    let (worker_b, envelope_b) = common::place_and_prepare(&mut h, &flow_b);
    let permit_b = common::run_started_barrier(&mut h, &flow_b, &worker_b, &envelope_b);
    common::execute_and_complete(&mut h, &flow_b, &worker_b, &permit_b, &envelope_b, 22);
    assert_eq!(h.worker(&worker_b).execution_count(&flow_b.attempt), 1);

    // Step 15: workflow outcome + final state.
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    let root = h.store.state().root.clone().unwrap();
    let root_instance = h.store.state().instance(&root).unwrap();
    assert_eq!(root_instance.lifecycle, LifecyclePhase::Terminal);
    // Attempt ordinals: each invocation ran attempt 1 exactly once.
    let a_invoke = match &h.store.state().instance(&a_occurrence).unwrap().kind {
        InstanceKind::Invoke(invocation) => invocation,
        other => panic!("invoke instance, got {other:?}"),
    };
    assert_eq!(
        a_invoke
            .attempts
            .iter()
            .map(|(ordinal, _)| *ordinal)
            .collect::<Vec<_>>(),
        vec![1],
        "#25: attempt ordinals contiguous from 1"
    );
    // Semantic invariants (P4 checker over the final state).
    af_reference_interpreter::check_invariants(h.store.state())
        .expect("state invariants hold after the full chain");
    // Journal integrity to the last fact.
    h.store
        .committed_journal_integrity()
        .expect("journal integrity");
    // Step 16: recovery/replay consistency (full replay == checkpoint+tail
    // == committed pointer).
    af_durability::recovery::verify_recovery_equivalence(&h.store, &h.plan, &h.plan_pin.clone())
        .expect("replay equivalence after the full chain");
    // The committed pointer equals canonical replay (owner memory ≠ truth).
    let full = af_durability::recovery::full_replay(&h.store, &h.plan).expect("full replay");
    assert_eq!(
        SemanticStateProjection::of(&full.state),
        SemanticStateProjection::of(h.store.state())
    );
    // Determinism (§14.4 #32): the same frozen input journal re-replays to
    // the identical projection.
    let full_again = af_durability::recovery::full_replay(&h.store, &h.plan).expect("replay 2");
    assert_eq!(
        SemanticStateProjection::of(&full.state),
        SemanticStateProjection::of(&full_again.state)
    );
}

/// The failure chain (SPEC P6 §13): post-start Lost + UNKNOWN effect —
/// no unauthorized second business execution anywhere in the pipeline.
#[test]
fn end_to_end_failure_chain_lost_worker_unknown_effect() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let permit = common::run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    // The effect ran ONCE with an injected UNKNOWN result; the worker then
    // vanished (no outcome fact ever arrives).
    {
        let worker = h.worker(&worker_id);
        worker.effects.inject_next_state =
            Some(af_reference_interpreter::EffectReceiptState::StillUnknown);
        let handle = worker.verify_permit(&permit, &envelope).expect("permit");
        worker.begin_effect_capable_execution(&handle, &flow.attempt, &flow.occurrence_key);
    }
    assert_eq!(h.worker(&worker_id).execution_count(&flow.attempt), 1);
    // Post-start Lost: canonical Lost fact; controller fences and closes.
    common::submit_lost(&mut h, &flow);
    h.controller
        .post_start_lost_fence(&h.store, &flow.attempt)
        .expect("post-start fence");
    // Same attempt cannot be re-placed (AlreadyCanonicalStarted).
    assert!(matches!(
        h.controller.pre_start_replacement(
            &h.store,
            &flow.attempt,
            WorkerId("worker-2".to_owned())
        ),
        Err(af_worker_protocol::ControllerError::AlreadyCanonicalStarted)
    ));
    // UNKNOWN effect: recovery cannot close (reconciliation protocol
    // missing) → the runtime cannot emit a retry decision → no attempt 2
    // is ever scheduled, no second execution happens.
    let unresolved = h
        .workers
        .values()
        .any(|worker| worker.effects.has_unresolved_unknown(&flow.attempt));
    assert!(unresolved, "UNKNOWN evidence pending reconciliation");
    let occurrence = flow.occurrence();
    {
        let instance = h.store.state().instance(&occurrence).unwrap();
        let af_reference_interpreter::InstanceKind::Invoke(invocation) = &instance.kind else {
            panic!("invoke instance");
        };
        assert!(
            invocation.recovery_pending_attempt.is_some(),
            "recovery is open"
        );
    }
    common::scheduling_turn(&mut h);
    let pending_schedules = h
        .store
        .outbox()
        .entries
        .values()
        .filter(|entry| {
            entry.command_type == "ScheduleTaskAttempt"
                && matches!(
                    entry.state,
                    af_durability::OutboxEntryState::Pending
                        | af_durability::OutboxEntryState::RetryableTransport
                )
        })
        .count();
    assert_eq!(
        pending_schedules, 0,
        "no blind retry while UNKNOWN is unresolved"
    );
    // The invocation never reached a false terminal: recovery semantics
    // keep it distinct from business failure (v6 §24.15).
    let instance = h.store.state().instance(&occurrence).unwrap();
    assert_ne!(instance.lifecycle, LifecyclePhase::Terminal);
    // Total business executions for the invocation: exactly one.
    let total_executions: u64 = h
        .workers
        .values()
        .map(|worker| worker.execution_count(&flow.attempt))
        .sum();
    assert_eq!(total_executions, 1, "no unauthorized repeat execution");
    // The outcome ledger never accepted an outcome for the lost attempt.
    assert_eq!(h.outcomes.accepted_of(&flow.attempt), None);
    let _ = OutcomeDecision::Accept;
}
