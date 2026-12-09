//! Journal & Canonical Acceptance Gate conformance (SPEC P5 §4/§5/§13):
//! per-Run seq continuity, EventKey dedupe/conflict, RunStarted placement,
//! gate mutual exclusion, deterministic concurrency, crash-recoverable gate
//! state.

mod common;

use af_durability::{
    AcceptanceGate, AppendOutcome, DedupeInput, DurabilityError, ExecutionEpoch, Failpoint,
};
use af_ir::ComputationId;
use af_reference_interpreter::{ComputationOccurrence, EventPayload, OccurrenceStep};

/// The first SEQUENCE child carries its own plan op (op 2) — P4 occurrence
/// identity rule (`child_of(child_op, step)`).
fn root_child(step: OccurrenceStep) -> ComputationOccurrence {
    ComputationOccurrence::root(ComputationId::from_raw(2)).child(step)
}

/// `RunStarted` is fixed at seq 1; every later fact continues contiguously.
#[test]
fn run_started_is_seq1_and_journal_continuous() {
    let mut booted = common::boot();
    assert_eq!(booted.store.journal().len(), 1);
    assert_eq!(booted.store.journal()[0].event_type, "RunStarted");
    assert_eq!(booted.store.journal()[0].journal_seq, 1);
    common::admit_process_commit(
        &mut booted,
        2,
        common::candidate(
            "prep/op1:branch.0",
            EventPayload::InvocationPreparationOutcome {
                occurrence: root_child(OccurrenceStep::Branch(0)),
                ready: true,
            },
        ),
    );
    let journal = booted.store.journal();
    for (index, envelope) in journal.iter().enumerate() {
        assert_eq!(
            envelope.journal_seq,
            index as u64 + 1,
            "per-Run seq is contiguous from 1"
        );
    }
    assert_eq!(journal[1].event_key, "prep/op1:branch.0");
    // Identity separation: the event id is record identity, distinct from
    // key and seq.
    assert_ne!(journal[1].event_id, journal[1].event_key);
}

/// Same EventKey + same dedupe digest → Duplicate: the original event
/// identity and journal seq are kept, no second canonical fact.
#[test]
fn event_key_duplicate_keeps_original_identity() {
    let mut booted = common::boot();
    let fact = || {
        common::candidate(
            "timer/t1",
            EventPayload::TimerFired {
                timer_slot: "t1".to_owned(),
            },
        )
    };
    let seq = booted.store.offer_candidate(fact()).expect("ingress");
    assert!(matches!(
        booted.store.admit_candidate(&booted.fence, seq),
        Ok(AppendOutcome::Accepted { journal_seq: 2, .. })
    ));
    let journal_len = booted.store.journal().len();
    let resubmitted = booted.store.offer_candidate(fact()).expect("re-ingress");
    assert!(matches!(
        booted.store.admit_candidate(&booted.fence, resubmitted),
        Ok(AppendOutcome::Duplicate { journal_seq: 2 })
    ));
    assert_eq!(
        booted.store.journal().len(),
        journal_len,
        "no second canonical fact"
    );
    assert_eq!(
        booted.store.journal().last().unwrap().journal_seq,
        2,
        "original seq kept"
    );
}

/// Same EventKey + different dedupe digest → conflict, fail closed (never
/// last-write-wins).
#[test]
fn event_key_conflict_fails_closed() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(common::candidate(
            "timer/t1",
            EventPayload::TimerFired {
                timer_slot: "t1".to_owned(),
            },
        ))
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("first acceptance");
    let mut conflicting = common::candidate(
        "timer/t1",
        EventPayload::TimerFired {
            timer_slot: "t1".to_owned(),
        },
    );
    conflicting.dedupe = DedupeInput("different-payload-bytes".to_owned());
    let order2 = booted.store.offer_candidate(conflicting).expect("ingress");
    assert!(matches!(
        booted.store.admit_candidate(&booted.fence, order2),
        Err(DurabilityError::EventKeyConflict { key }) if key == "timer/t1"
    ));
    assert_eq!(booted.store.journal().len(), 2, "conflict changed nothing");
}

/// Different Runs never share an EventKey namespace: foreign identity or
/// epoch ingress is rejected at the store boundary.
#[test]
fn cross_run_ingress_rejected() {
    let mut booted = common::boot();
    let mut foreign = common::candidate(
        "timer/t1",
        EventPayload::TimerFired {
            timer_slot: "t1".to_owned(),
        },
    );
    foreign.run_id = "run-OTHER".to_owned();
    assert!(matches!(
        booted.store.offer_candidate(foreign.clone()),
        Err(DurabilityError::RunIdentityMismatch { .. })
    ));
    foreign.run_id = common::RUN_ID.to_owned();
    foreign.execution_epoch = ExecutionEpoch(3);
    assert!(matches!(
        booted.store.offer_candidate(foreign),
        Err(DurabilityError::EpochMismatch { .. })
    ));
    assert_eq!(
        booted.store.pending().pending.len(),
        0,
        "foreign facts never ingressed"
    );
}

/// The legal window `head - processed ∈ {0,1}` holds at every operation
/// boundary; the gate is derived, never stored.
#[test]
fn gate_window_legal_along_normal_flow() {
    let mut booted = common::boot();
    let check = |store: &af_durability::DurabilityStore, label: &str| {
        let gate = store.gate();
        assert!(
            gate.window_legal(),
            "window illegal after {label}: {gate:?}"
        );
        assert_eq!(
            gate,
            AcceptanceGate::derive(
                store.journal().last().map_or(0, |e| e.journal_seq),
                store.state().processed_journal_seq
            ),
            "gate is derived from authoritative data only"
        );
    };
    check(&booted.store, "boot");
    let order = booted
        .store
        .offer_candidate(common::candidate(
            "prep/op1:branch.0",
            EventPayload::InvocationPreparationOutcome {
                occurrence: root_child(OccurrenceStep::Branch(0)),
                ready: true,
            },
        ))
        .expect("ingress");
    check(&booted.store, "ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admit");
    check(&booted.store, "admit (gate closed, lag 1)");
    assert_eq!(booted.store.gate().head - booted.store.gate().processed, 1);
    common::build_and_commit_from_admitted(&mut booted, 2);
    check(&booted.store, "AppendTurn (gate open, lag 0)");
    assert_eq!(booted.store.gate().head - booted.store.gate().processed, 0);
}

/// Gate mutual exclusion: while one external fact is unprocessed, the next
/// candidate cannot cross and gains no canonical seq.
#[test]
fn gate_closed_blocks_second_candidate() {
    let mut booted = common::boot();
    let order_a = booted
        .store
        .offer_candidate(common::candidate(
            "timer/a",
            EventPayload::TimerFired {
                timer_slot: "a".to_owned(),
            },
        ))
        .expect("ingress a");
    let order_b = booted
        .store
        .offer_candidate(common::candidate(
            "timer/b",
            EventPayload::TimerFired {
                timer_slot: "b".to_owned(),
            },
        ))
        .expect("ingress b");
    booted
        .store
        .admit_candidate(&booted.fence, order_a)
        .expect("first admits");
    let head_after_a = booted.store.journal().len() as u64;
    assert!(matches!(
        booted.store.admit_candidate(&booted.fence, order_b),
        Err(DurabilityError::GateClosed { .. })
    ));
    assert_eq!(
        booted.store.journal().len() as u64,
        head_after_a,
        "closed gate assigns no canonical seq"
    );
    assert_eq!(
        booted.store.pending().pending.len(),
        1,
        "b stays durably pending"
    );
}

/// Two simultaneously arriving candidates cannot both cross the gate: both
/// staged from the same base, only one install wins (CAS linearization —
/// deterministic, no sleeps).
#[test]
fn two_concurrent_candidates_cannot_both_cross() {
    let mut booted = common::boot();
    let order_a = booted
        .store
        .offer_candidate(common::candidate(
            "timer/a",
            EventPayload::TimerFired {
                timer_slot: "a".to_owned(),
            },
        ))
        .expect("ingress a");
    let order_b = booted
        .store
        .offer_candidate(common::candidate(
            "timer/b",
            EventPayload::TimerFired {
                timer_slot: "b".to_owned(),
            },
        ))
        .expect("ingress b");
    let staged_a = booted.store.stage_admission(order_a).expect("stage a");
    let staged_b = booted.store.stage_admission(order_b).expect("stage b");
    booted
        .store
        .install_staged(staged_a)
        .expect("a wins the gate");
    assert!(matches!(
        booted.store.install_staged(staged_b),
        Err(DurabilityError::StaleBase { .. })
    ));
    let b_still_pending = booted
        .store
        .pending()
        .pending
        .iter()
        .any(|fact| fact.candidate.event_key == "timer/b");
    assert!(b_still_pending, "loser stays pending without a seq");
    assert_eq!(booted.store.journal().last().unwrap().event_key, "timer/a");
}

/// Concurrent duplicate EventKey submissions produce exactly one accepted
/// fact.
#[test]
fn concurrent_duplicate_eventkey_single_fact() {
    let mut booted = common::boot();
    let fact = || {
        common::candidate(
            "timer/dup",
            EventPayload::TimerFired {
                timer_slot: "dup".to_owned(),
            },
        )
    };
    let order_a = booted.store.offer_candidate(fact()).expect("ingress");
    let order_b = booted.store.offer_candidate(fact()).expect("ingress");
    let staged_a = booted.store.stage_admission(order_a).expect("stage a");
    let staged_b = booted.store.stage_admission(order_b).expect("stage b");
    booted.store.install_staged(staged_a).expect("first wins");
    // The second staged admission built on the same base CAS-fails.
    assert!(matches!(
        booted.store.install_staged(staged_b),
        Err(DurabilityError::StaleBase { .. })
    ));
    // A fresh admission of the same key classifies as duplicate.
    let order_c = booted.store.offer_candidate(fact()).expect("re-ingress");
    assert!(matches!(
        booted.store.admit_candidate(&booted.fence, order_c),
        Ok(AppendOutcome::Duplicate { journal_seq: 2 })
    ));
    let count = booted
        .store
        .journal()
        .iter()
        .filter(|envelope| envelope.event_key == "timer/dup")
        .count();
    assert_eq!(count, 1, "exactly one accepted fact for the EventKey");
}

/// After a modeled crash the gate state is recovered exactly from
/// authoritative data.
#[test]
fn gate_state_recoverable_after_crash() {
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(common::candidate(
            "timer/a",
            EventPayload::TimerFired {
                timer_slot: "a".to_owned(),
            },
        ))
        .expect("ingress");
    booted.store.arm_failpoint(Failpoint::MidExternalAppend);
    assert!(matches!(
        booted.store.admit_candidate(&booted.fence, order),
        Err(DurabilityError::Crashed(Failpoint::MidExternalAppend))
    ));
    booted.store.disarm_all();
    // Durable truth: the candidate is still pending, no seq consumed.
    assert_eq!(booted.store.pending().pending.len(), 1);
    let gate_before = booted.store.gate();
    // Recovery recomputes the same gate from the journal + processed seq.
    let gate_after = AcceptanceGate::derive(
        booted.store.journal().last().map_or(0, |e| e.journal_seq),
        booted.store.state().processed_journal_seq,
    );
    assert_eq!(gate_before, gate_after);
    // Re-admission after recovery succeeds with the canonical next seq.
    assert!(matches!(
        booted.store.admit_candidate(&booted.fence, order),
        Ok(AppendOutcome::Accepted { journal_seq: 2, .. })
    ));
}
