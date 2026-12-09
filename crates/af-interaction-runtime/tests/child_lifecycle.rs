//! P7 ChildExecution lifecycle tests (SPEC P7 §12.C, directions 21–32):
//! ACK ≠ started, canonical Started/Terminal, irreversible terminal, owned
//! closure, cooperative cancel, cancel-before-start tombstone, duplicate
//! terminal idempotency/conflict, cross-run isolation, no detached child.

mod common;

use af_durability::{
    AckKind, CommandDispatchGeneration, CommandId, CommandSlotKey, DurabilityError,
};
use af_interaction_runtime::{ChildRuntimeError, ChildSidePhase, InteractionId, OwnershipError};
use af_ir::ComputationId;
use af_reference_interpreter::{
    ComputationOccurrence, EventPayload, InstanceKind, LifecyclePhase, TerminalOutcome,
};
use common::*;

fn subflow_state(h: &Harness) -> &af_reference_interpreter::CallSubflowState {
    let root = ComputationOccurrence::root(ComputationId::from_raw(1));
    let instance = h.store.state().instance(&root).expect("subflow root");
    match &instance.kind {
        InstanceKind::CallSubflow(state) => state,
        other => panic!("expected CallSubflow, got {other:?}"),
    }
}

fn root_lifecycle(h: &Harness) -> LifecyclePhase {
    let root = ComputationOccurrence::root(ComputationId::from_raw(1));
    h.store
        .state()
        .instance(&root)
        .map(|instance| instance.lifecycle)
        .expect("root exists")
}

fn journal_fact(h: &Harness, name: &str) -> bool {
    h.store
        .journal()
        .iter()
        .any(|event| event.event_type == name)
}

/// Direction 21: StartChildExecution ACK is NOT a start.
#[test]
fn start_ack_is_not_started() {
    let mut h = boot(Scenario::Subflow);
    let acks = {
        let records = h.dispatch(&[]);
        sync_services(&mut h, &records);
        records
    };
    assert!(
        acks.iter()
            .any(|record| record.command_type == "StartChildExecution"
                && record.ack == AckKind::Accepted),
        "start command durably accepted: {acks:?}"
    );
    assert_eq!(
        child_side_phase(&h, SUBFLOW_CHILD_RUN),
        Some(ChildSidePhase::StartRequested)
    );
    assert_eq!(
        subflow_state(&h).phase,
        af_reference_interpreter::ChildPhase::StartRequested
    );
    assert!(
        subflow_state(&h).child_run.is_none(),
        "no child run identity before the fact"
    );
    assert!(!journal_fact(&h, "ChildStarted"));
    assert_eq!(root_lifecycle(&h), LifecyclePhase::Active);
}

/// Direction 22: only the canonical ChildStarted fact enters started.
#[test]
fn child_started_fact_advances_started() {
    let mut h = boot(Scenario::Subflow);
    dispatch_and_sync(&mut h, &[]);
    let seq = submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    assert!(seq >= 2);
    assert_eq!(
        child_side_phase(&h, SUBFLOW_CHILD_RUN),
        Some(ChildSidePhase::Started)
    );
    assert_eq!(
        subflow_state(&h).phase,
        af_reference_interpreter::ChildPhase::Started
    );
    assert_eq!(
        subflow_state(&h).child_run.as_deref(),
        Some(SUBFLOW_CHILD_RUN)
    );
    assert_eq!(
        root_lifecycle(&h),
        LifecyclePhase::Active,
        "started is not terminal"
    );
}

/// Direction 23: ChildTerminal must be canonically accepted.
#[test]
fn child_terminal_is_canonical() {
    let mut h = boot(Scenario::Subflow);
    dispatch_and_sync(&mut h, &[]);
    submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    submit_child_terminal(&mut h, SUBFLOW_CHILD_RUN, TerminalOutcome::Succeeded, None);
    assert_eq!(
        child_side_phase(&h, SUBFLOW_CHILD_RUN),
        Some(ChildSidePhase::Terminal)
    );
    assert_eq!(
        subflow_state(&h).phase,
        af_reference_interpreter::ChildPhase::Terminal
    );
    assert_eq!(root_lifecycle(&h), LifecyclePhase::Terminal);
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::Succeeded)
    );
    h.assert_recovery_equivalence();
}

/// Direction 24: terminal is irreversible — a second terminal fact fails
/// closed; the exact same fact is a duplicate.
#[test]
fn child_terminal_irreversible() {
    let mut h = boot(Scenario::Subflow);
    dispatch_and_sync(&mut h, &[]);
    submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    // Build the terminal candidate once (before the side phase closes).
    let terminal = h
        .children
        .terminal_candidate(
            &h.run(),
            SUBFLOW_CHILD_RUN,
            TerminalOutcome::Succeeded,
            None,
        )
        .unwrap();
    let again = terminal.candidate.clone();
    let seq = h.submit_candidate(terminal.candidate);
    h.children
        .mark_terminal(&h.run(), SUBFLOW_CHILD_RUN, seq, TerminalOutcome::Succeeded)
        .unwrap();
    // Exact redelivery: deduped, no new fact.
    let order = h.offer_only(again);
    let outcome = h
        .store
        .admit_candidate(&h.fence, order)
        .expect("dedupe classification");
    assert!(matches!(
        outcome,
        af_durability::AppendOutcome::Duplicate { .. }
    ));
    // A distinct terminal fact (different EventKey) for the same terminal
    // child fails closed at the reducer.
    let mut bogus = EventPayload::ChildTerminal {
        child_run: SUBFLOW_CHILD_RUN.to_owned(),
        outcome: TerminalOutcome::Failed,
        output: None,
    };
    let order = h.offer_only(af_durability::ExternalSemanticCandidate {
        run_id: RUN_ID.to_owned(),
        source: "test".to_owned(),
        target: String::new(),
        execution_epoch: af_durability::ExecutionEpoch(0),
        event_key: "child-terminal/op1:#bogus".to_owned(),
        payload: std::mem::replace(&mut bogus, EventPayload::RunStarted),
        dedupe: af_durability::DedupeInput("bogus".to_owned()),
    });
    let error = h.admit_expecting_turn_failure(order);
    assert!(
        error.contains("never started") || error.contains("EventPayloadMismatch"),
        "{error}"
    );
}

/// Direction 25: parent cannot terminalize while an owned child is active;
/// the P7 invariant flags a tampered terminal owner.
#[test]
fn parent_terminal_requires_child_closure() {
    let mut h = boot(Scenario::Subflow);
    dispatch_and_sync(&mut h, &[]);
    submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    assert_eq!(h.store.state().workflow_outcome, None);
    // Real states stay legal throughout.
    af_interaction_runtime::check_all(&h.store).expect("invariants hold while open");
    // Tamper: parent terminal with an active child → violation.
    let mut tampered = h.store.state().clone();
    let root = ComputationOccurrence::root(ComputationId::from_raw(1));
    tampered.instance_mut(&root).expect("root").lifecycle = LifecyclePhase::Terminal;
    let error = af_interaction_runtime::check_interaction_invariants(&tampered)
        .expect_err("terminal owner with an open child is illegal");
    assert!(
        error.iter().any(|violation| {
            matches!(
                violation.invariant_id,
                "terminal_owner_no_active_owned_child" | "child_lifecycle_phase_consistency"
            )
        }),
        "{error:?}"
    );
}

/// Direction 26: parent cancel propagates a CancelChildExecution command and
/// moves the child to cancel_requested (cooperative; not terminal).
#[test]
fn parent_cancel_propagates_to_child() {
    let mut h = boot(Scenario::Subflow);
    dispatch_and_sync(&mut h, &[]);
    submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    h.submit_fact("run-cancel", EventPayload::RunCancelRequested);
    let acks = {
        let records = h.dispatch(&[]);
        sync_services(&mut h, &records);
        records
    };
    assert!(
        acks.iter()
            .any(|record| record.command_type == "CancelChildExecution"),
        "cooperative cancel emitted: {acks:?}"
    );
    assert_eq!(
        child_side_phase(&h, SUBFLOW_CHILD_RUN),
        Some(ChildSidePhase::CancelRequested)
    );
    assert_eq!(
        subflow_state(&h).phase,
        af_reference_interpreter::ChildPhase::CancelRequested
    );
    assert_eq!(
        root_lifecycle(&h),
        LifecyclePhase::Active,
        "cancel is not terminal"
    );
    // Closure: the cancelled child reports Cancelled through the canonical
    // path and the parent closes Cancelled.
    submit_child_terminal(&mut h, SUBFLOW_CHILD_RUN, TerminalOutcome::Cancelled, None);
    assert_eq!(
        h.store.state().workflow_outcome,
        Some(TerminalOutcome::Cancelled)
    );
}

/// Fix: the dispatch in the test above must sync side phases. (Kept as an
/// explicit witness: handler ACK ≠ terminal fact.)
#[test]
fn cancel_ack_is_not_terminal() {
    let mut h = boot(Scenario::Subflow);
    dispatch_and_sync(&mut h, &[]);
    submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    // Cancel accepted at the handler only (simulating out-of-band delivery).
    let outcome =
        h.children
            .on_cancel_accepted(&h.run(), SUBFLOW_CHILD_RUN, CommandDispatchGeneration(1));
    assert_eq!(
        outcome,
        af_interaction_runtime::ChildCancelOutcome::CancelRequested
    );
    assert_eq!(
        child_side_phase(&h, SUBFLOW_CHILD_RUN),
        Some(ChildSidePhase::CancelRequested)
    );
    assert!(
        !journal_fact(&h, "ChildTerminal"),
        "an ACK is never a terminal fact"
    );
    assert_eq!(root_lifecycle(&h), LifecyclePhase::Active);
}

/// Directions 28/29: cancel-before-start tombstones; a late start cannot
/// revive the child at handler, service or candidate layers.
#[test]
fn cancel_before_start_tombstone_blocks_late_start() {
    let mut h = boot(Scenario::Subflow);
    // Cancel arrives before the start command is delivered (out-of-order
    // physical delivery), through the P5 handler FSM.
    let cancel_slot = CommandSlotKey(format!("{SUBFLOW_CHILD_RUN}/child/cancel"));
    let cancel_id = CommandId::derive(&h.run(), &cancel_slot);
    let ack = h.handler.accept(
        &cancel_id,
        "CancelChildExecution",
        &cancel_slot,
        h.dispatch_gen,
    );
    assert_eq!(ack, AckKind::Accepted, "cancel-before-start tombstones");
    h.children
        .record_cancel_tombstone(&h.run(), SUBFLOW_CHILD_RUN, SUBFLOW_CHILD_RUN);
    // Deliver the now-late StartChildExecution from the outbox.
    let acks = h.dispatch(&[]);
    assert!(
        acks.iter()
            .any(|record| record.command_type == "StartChildExecution"
                && record.ack == AckKind::AlreadySatisfied),
        "late start is AlreadySatisfied: {acks:?}"
    );
    // Runtime layer refuses both re-acceptance and the started candidate.
    let error = h
        .children
        .on_start_accepted(
            &h.run(),
            SUBFLOW_CHILD_RUN,
            SUBFLOW_CHILD_RUN,
            h.dispatch_gen,
        )
        .expect_err("tombstoned");
    assert!(matches!(error, ChildRuntimeError::Tombstoned { .. }));
    let error = h
        .children
        .started_candidate(&h.run(), SUBFLOW_CHILD_RUN)
        .expect_err("no late ChildStarted candidate");
    assert!(matches!(error, ChildRuntimeError::Tombstoned { .. }));
    // No ChildStarted fact exists; the parent never believes it is running.
    assert!(!journal_fact(&h, "ChildStarted"));
}

/// Direction 30: duplicate terminal is idempotent; same key/different digest
/// conflicts.
#[test]
fn duplicate_terminal_idempotent_or_conflict() {
    let mut h = boot(Scenario::Subflow);
    dispatch_and_sync(&mut h, &[]);
    submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    let terminal = h
        .children
        .terminal_candidate(
            &h.run(),
            SUBFLOW_CHILD_RUN,
            TerminalOutcome::Succeeded,
            None,
        )
        .unwrap()
        .candidate;
    let seq = h.submit_candidate(terminal.clone());
    // Exact redelivery.
    let order = h.offer_only(terminal);
    let outcome = h.store.admit_candidate(&h.fence, order).unwrap();
    assert!(matches!(
        outcome,
        af_durability::AppendOutcome::Duplicate { journal_seq } if journal_seq == seq
    ));
    // Same EventKey, incompatible dedupe digest.
    let mut conflicting = EventPayload::ChildTerminal {
        child_run: SUBFLOW_CHILD_RUN.to_owned(),
        outcome: TerminalOutcome::Failed,
        output: None,
    };
    let order = h.offer_only(af_durability::ExternalSemanticCandidate {
        run_id: RUN_ID.to_owned(),
        source: "test".to_owned(),
        target: String::new(),
        execution_epoch: af_durability::ExecutionEpoch(0),
        event_key: format!("child-terminal/{SUBFLOW_CHILD_RUN}"),
        payload: std::mem::replace(&mut conflicting, EventPayload::RunStarted),
        dedupe: af_durability::DedupeInput("different-digest".to_owned()),
    });
    let error = h
        .store
        .admit_candidate(&h.fence, order)
        .expect_err("same key + different digest conflicts");
    assert!(matches!(error, DurabilityError::EventKeyConflict { .. }));
}

/// Direction 31: child identities do not cross runs; foreign candidates are
/// rejected at the canonical boundary.
#[test]
fn cross_run_child_identity_isolated() {
    let mut h = boot(Scenario::Subflow);
    dispatch_and_sync(&mut h, &[]);
    submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    // Same child_run string, different Run: ownership is independent.
    let other_run = af_durability::RunIdentity {
        run_id: "run-OTHER".to_owned(),
        epoch: af_durability::ExecutionEpoch(0),
    };
    h.children
        .on_start_accepted(
            &other_run,
            SUBFLOW_CHILD_RUN,
            SUBFLOW_CHILD_RUN,
            h.dispatch_gen,
        )
        .expect("independent run owns its own child id");
    assert_eq!(
        h.children.owner_of(&h.run(), SUBFLOW_CHILD_RUN),
        Some(SUBFLOW_CHILD_RUN)
    );
    // A candidate addressed to the foreign run cannot enter this journal.
    let foreign = af_durability::ExternalSemanticCandidate {
        run_id: "run-OTHER".to_owned(),
        source: "fake-child-runtime".to_owned(),
        target: SUBFLOW_CHILD_RUN.to_owned(),
        execution_epoch: af_durability::ExecutionEpoch(0),
        event_key: "child-start/op1:".to_owned(),
        payload: EventPayload::ChildStarted {
            child_run: SUBFLOW_CHILD_RUN.to_owned(),
        },
        dedupe: af_durability::DedupeInput("child-start-dedupe/op1:".to_owned()),
    };
    let error = h
        .store
        .offer_candidate(foreign)
        .expect_err("foreign-run fact rejected at ingress");
    assert!(matches!(error, DurabilityError::RunIdentityMismatch { .. }));
}

/// Direction 32: no detached children and exactly one parent per child.
#[test]
fn every_child_has_exactly_one_parent_no_detach() {
    let mut h = boot(Scenario::Subflow);
    // Parent-less registration is refused.
    let error = h
        .children
        .on_start_accepted(&h.run(), "detached:", "", h.dispatch_gen)
        .expect_err("detach forbidden");
    assert!(matches!(
        error,
        ChildRuntimeError::Ownership(OwnershipError::DetachedChildForbidden { .. })
    ));
    dispatch_and_sync(&mut h, &[]);
    assert_eq!(
        h.children
            .active_owned_children(&h.run(), SUBFLOW_CHILD_RUN),
        1
    );
    // A second parent for the same child is refused.
    let error = h
        .children
        .on_start_accepted(
            &h.run(),
            SUBFLOW_CHILD_RUN,
            "op9:other-parent",
            h.dispatch_gen,
        )
        .expect_err("single owner");
    assert!(matches!(
        error,
        ChildRuntimeError::Ownership(OwnershipError::AlreadyOwnedByOtherParent { .. })
    ));
    submit_child_started(&mut h, SUBFLOW_CHILD_RUN);
    submit_child_terminal(&mut h, SUBFLOW_CHILD_RUN, TerminalOutcome::Succeeded, None);
    assert_eq!(
        h.children
            .active_owned_children(&h.run(), SUBFLOW_CHILD_RUN),
        0,
        "closure: zero active owned children"
    );
    // Identity witness for the interaction module.
    let id = af_interaction_runtime::ChildExecutionId("child/op1:".to_owned());
    assert_eq!(id.category_witness(), "runtime-occurrence");
    let interaction = InteractionId("i".to_owned());
    assert_eq!(interaction.category_witness(), "runtime-occurrence");
}
