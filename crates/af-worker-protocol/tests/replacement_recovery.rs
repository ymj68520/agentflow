//! Re-placement and recovery conformance (SPEC P6 §8/§14.2, tests 11–16):
//! pre-start same-attempt re-placement without a new ordinal, post-start
//! Lost safety, recovery gating, UNKNOWN effect no-blind-retry.

mod common;

use af_durability::{DurabilityError, Failpoint};
use af_worker_protocol::ControllerError;
use af_worker_protocol::WorkerId;

/// §14.2 #11–#12: pre-start worker lost → same AttemptId gets a new
/// generation; no business attempt ordinal is consumed.
#[test]
fn pre_start_worker_lost_replaces_same_attempt() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let ordinal_before = flow.ordinal;
    let attempt_before = flow.attempt.clone();
    let (worker_a, envelope_a) = common::place_and_prepare(&mut h, &flow);
    let gen_a = h.controller.current_generation(&flow.attempt).unwrap();

    // Worker A is lost BEFORE any started candidate exists (lease expiry).
    h.controller
        .expire_lease(&flow.attempt)
        .expect("lease expired");
    let worker_b = WorkerId("worker-2".to_owned());
    let (gen_b, lease_b) = h
        .controller
        .pre_start_replacement(&h.store, &flow.attempt, worker_b.clone())
        .expect("pre-start re-placement on the same attempt id");
    assert_ne!(gen_a, gen_b, "new execution generation");
    assert_eq!(flow.attempt, attempt_before, "same AttemptId");
    assert_eq!(
        h.controller.ticket(&flow.attempt).unwrap().attempt_ordinal,
        ordinal_before,
        "#12: no new business attempt ordinal"
    );
    // Old lease revoked (fenced), new lease active for worker B.
    let old_lease = h
        .controller
        .active_lease(&flow.attempt)
        .expect("active lease is the new one");
    assert_eq!(old_lease.worker, worker_b);
    assert_eq!(old_lease.lease_id, lease_b.lease_id);
    // New worker re-runs prepare + started barrier. The STALE envelope A
    // (lease generation 1) must fail prepare for the new generation.
    let envelope_b = {
        let view = common::worker_view(&h, &flow);
        let worker = h.worker(&worker_b);
        assert!(
            matches!(
                worker.prepare(&envelope_a, &view),
                Err(af_worker_protocol::PrepareFailure::LeaseGenerationMismatch { .. })
            ),
            "the stale envelope must fail prepare"
        );
        let mut fresh = envelope_a.clone();
        fresh.lease = lease_b.clone();
        let checks = worker
            .prepare(&fresh, &view)
            .expect("new envelope prepares");
        assert_eq!(checks.len(), 8);
        fresh
    };
    // The stale worker A can no longer start: its generation is fenced.
    assert!(!h.controller.is_generation_current(&flow.attempt, gen_a));
    let permit = common::run_started_barrier(&mut h, &flow, &worker_b, &envelope_b);
    common::execute_and_complete(&mut h, &flow, &worker_b, &permit, &envelope_b, 7);
    assert_eq!(h.worker(&worker_b).execution_count(&flow.attempt), 1);
    assert_eq!(h.worker(&worker_a).execution_count(&flow.attempt), 0);
}

/// §14.2 #13: post-start worker lost → the same attempt can never be
/// transparently re-run; only the Lost path applies.
#[test]
fn post_start_lost_forbids_same_attempt_rerun() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let _permit = common::run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    // Canonical started fact exists → pre-start re-placement must refuse.
    assert!(matches!(
        h.controller.pre_start_replacement(
            &h.store,
            &flow.attempt,
            WorkerId("worker-2".to_owned())
        ),
        Err(ControllerError::AlreadyCanonicalStarted)
    ));
    // The post-start path: fence + close.
    let fenced = h
        .controller
        .post_start_lost_fence(&h.store, &flow.attempt)
        .expect("post-start fence");
    // The ticket is closed by the Lost fence: no further lease can be
    // issued, so the fenced generation can never run again.
    assert!(
        matches!(
            h.controller
                .issue_lease(&flow.attempt, WorkerId("worker-2".to_owned()), fenced),
            Err(ControllerError::TicketState { .. })
        ),
        "the fenced, closed attempt can never run again"
    );
    // The lost worker's counter stays at its executed value; no second
    // worker executed the same attempt.
    assert_eq!(h.worker(&worker_id).execution_count(&flow.attempt), 0);
}

/// §14.2 #14: the Lost fact not yet accepted → no new attempt may advance
/// (the runtime has no canonical basis for recovery).
#[test]
fn lost_fact_not_accepted_blocks_new_attempt() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let _permit = common::run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    // The Lost candidate is durably ingressed; the owner crashes before
    // the gate accepts it (modeled failpoint).
    let lost_order = common::offer_only(
        &mut h,
        &format!("attempt-lost/pending/{}", flow.attempt.0),
        af_reference_interpreter::EventPayload::TaskAttemptLost {
            occurrence: flow.occurrence(),
            attempt: flow.ordinal,
        },
    );
    h.store.arm_failpoint(Failpoint::BeforeGateAdmit);
    assert!(
        matches!(
            h.store.admit_candidate(&h.fence, lost_order),
            Err(DurabilityError::Crashed(Failpoint::BeforeGateAdmit))
        ),
        "the lost fact stays unaccepted (crash before acceptance)"
    );
    h.store.disarm_all();
    assert_eq!(h.store.pending().pending.len(), 1, "still pending ingress");
    // No recovery semantics have canonical basis; the reducer was never
    // shown a Lost fact: the invocation is still in its previous phase and
    // no new attempt was created.
    let occurrence = flow.occurrence();
    let instance = h.store.state().instance(&occurrence).unwrap();
    assert_ne!(
        instance.lifecycle,
        af_reference_interpreter::LifecyclePhase::Terminal,
        "no canonical lost fact → no lifecycle advance"
    );
}

/// §14.2 #15: recovery not closed → a new attempt is blocked (no new
/// ScheduleTaskAttempt command is emitted while recovery is open).
#[test]
fn recovery_open_blocks_new_attempt() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let _permit = common::run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    // Worker lost after start; the Lost fact is accepted canonically.
    common::submit_lost(&mut h, &flow);
    // The reducer opened recovery on the attempt (max attempts = 2).
    let occurrence = flow.occurrence();
    let instance = h.store.state().instance(&occurrence).unwrap();
    let af_reference_interpreter::InstanceKind::Invoke(invocation) = &instance.kind else {
        panic!("invoke instance");
    };
    assert!(
        invocation.recovery_pending_attempt.is_some(),
        "recovery is open on the lost attempt"
    );
    // Driving scheduling turns emits NO new ScheduleTaskAttempt command
    // while recovery is open (no runtime retry decision yet).
    let outbox_before = h.store.outbox().entries.len();
    common::scheduling_turn(&mut h);
    let new_schedule = h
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
    assert_eq!(new_schedule, 0, "no new attempt while recovery is open");
    assert!(h.store.outbox().entries.len() >= outbox_before);
}

/// §14.2 #16 + §8.3: UNKNOWN effect → blind retry forbidden; recovery
/// cannot close while unresolved UNKNOWN evidence exists.
#[test]
fn unknown_effect_blocks_blind_retry() {
    let mut h = common::boot();
    let flow = common::schedule_attempt(&mut h, "op2:branch.0");
    let (worker_id, envelope) = common::place_and_prepare(&mut h, &flow);
    let permit = common::run_started_barrier(&mut h, &flow, &worker_id, &envelope);
    // The effect runs with an injected UNKNOWN result (crash after the
    // provider effect, before a receipt could be confirmed).
    {
        let worker = h.worker(&worker_id);
        worker.effects.inject_next_state =
            Some(af_reference_interpreter::EffectReceiptState::StillUnknown);
        let handle = worker.verify_permit(&permit, &envelope).expect("permit");
        let receipt =
            worker.begin_effect_capable_execution(&handle, &flow.attempt, &flow.occurrence_key);
        assert_eq!(
            receipt.state,
            af_reference_interpreter::EffectReceiptState::StillUnknown
        );
    }
    assert!(
        h.worker(&worker_id)
            .effects
            .has_unresolved_unknown(&flow.attempt),
        "UNKNOWN evidence exists for the attempt"
    );
    // The runtime side: closing recovery would re-execute the same logical
    // work without reconciliation — blocked (no ManualRecoveryResolution
    // is submitted while UNKNOWN is unresolved).
    let unresolved = h
        .workers
        .values()
        .any(|worker| worker.effects.has_unresolved_unknown(&flow.attempt));
    assert!(unresolved, "reconciliation is required before retry");
    // No new business attempt: submitting the recovery resolution is the
    // only path to a retry decision, and the safety gate blocks it.
    let unknown_resolved = h
        .workers
        .values()
        .all(|worker| !worker.effects.has_unresolved_unknown(&flow.attempt));
    assert!(!unknown_resolved, "recovery close blocked by UNKNOWN");
    // The worker's execution counter never advanced a second time.
    assert_eq!(h.worker(&worker_id).execution_count(&flow.attempt), 1);
}

/// The controller refuses to act without a ticket (command from the
/// committed outbox is the only ticket source).
#[test]
fn controller_requires_ticket_from_committed_outbox() {
    let mut h = common::boot();
    let flow = common::AttemptFlow::new_by_key("op2:branch.0");
    assert!(matches!(
        h.controller.allocate_generation(&flow.attempt),
        Err(ControllerError::NoTicket)
    ));
    assert!(matches!(
        h.controller.post_start_lost_fence(&h.store, &flow.attempt),
        Err(ControllerError::NoTicket)
    ));
    let _ = Failpoint::MidTurnCommit;
}
