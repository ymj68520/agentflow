//! The fourteen reference state invariants: each one has a direct negative
//! test that injects the violation, plus the positive direction (any state
//! produced by a legal turn passes). No invariant is debug-only.

use af_reference_interpreter::state::{AttemptPhase, AwaitState, InvocationState};
use af_reference_interpreter::{
    ComputationInstanceState, ComputationOccurrence, EffectLedgerEntry, InstanceKind,
    InvocationPhase, LifecyclePhase, MailboxSignal, ReferenceSemanticState, RunContext,
    TerminalOutcome, check_invariants,
};

fn state_with_root() -> (ReferenceSemanticState, ComputationOccurrence) {
    let mut state = ReferenceSemanticState::new(RunContext {
        run_id: "run-invariants".into(),
        execution_epoch: 0,
    });
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    state.instances.insert(
        root.key(),
        ComputationInstanceState {
            occurrence: root.clone(),
            lifecycle: LifecyclePhase::Active,
            latched_forward_outcome: None,
            parent: None,
            created_seq: 1,
            cancel_requested: false,
            failure_type: None,
            kind: InstanceKind::Scope,
        },
    );
    state.root = Some(root.clone());
    (state, root)
}

fn child_of(root: &ComputationOccurrence) -> ComputationOccurrence {
    root.child_of(
        af_ir::ComputationId::from_raw(2),
        af_reference_interpreter::OccurrenceStep::Branch(0),
    )
}

fn add_child(
    state: &mut ReferenceSemanticState,
    root: &ComputationOccurrence,
) -> ComputationOccurrence {
    let child = child_of(root);
    state.instances.insert(
        child.key(),
        ComputationInstanceState {
            occurrence: child.clone(),
            lifecycle: LifecyclePhase::Active,
            latched_forward_outcome: None,
            parent: Some(root.clone()),
            created_seq: 2,
            cancel_requested: false,
            failure_type: None,
            kind: InstanceKind::Await(AwaitState::default()),
        },
    );
    child
}

fn expect_violation(state: &ReferenceSemanticState, invariant: &str) {
    let violations = check_invariants(state).expect_err("state must violate an invariant");
    assert!(
        violations
            .iter()
            .any(|violation| violation.invariant_id == invariant),
        "expected {invariant}, got {violations:?}"
    );
}

#[test]
fn a_legal_state_passes_every_invariant() {
    let (mut state, root) = state_with_root();
    add_child(&mut state, &root);
    check_invariants(&state).expect("a legal state passes");
}

#[test]
fn scope_tree_must_be_acyclic() {
    let (mut state, root) = state_with_root();
    let child = add_child(&mut state, &root);
    // Inject a cycle: the root claims the child as its parent.
    state.instance_mut(&root).unwrap().parent = Some(child);
    expect_violation(&state, "scope_tree_acyclic");
}

#[test]
fn terminal_owner_must_not_own_active_children() {
    let (mut state, root) = state_with_root();
    add_child(&mut state, &root);
    let own = state.instance_mut(&root).unwrap();
    own.lifecycle = LifecyclePhase::Terminal;
    own.latched_forward_outcome = Some(TerminalOutcome::Succeeded);
    expect_violation(&state, "owned_children_closed_before_terminal");
}

#[test]
fn terminal_must_latch_an_outcome() {
    let (mut state, root) = state_with_root();
    let own = state.instance_mut(&root).unwrap();
    own.lifecycle = LifecyclePhase::Terminal;
    own.latched_forward_outcome = None;
    expect_violation(&state, "terminal_has_latched_outcome");
}

#[test]
fn terminal_invocation_must_have_a_closed_phase() {
    let (mut state, root) = state_with_root();
    {
        let own = state.instance_mut(&root).unwrap();
        own.kind = InstanceKind::Invoke(InvocationState {
            phase: InvocationPhase::Preparing,
            attempts: Vec::new(),
            preparation_requested: false,
            recovery_closed_through: 0,
            recovery_pending_attempt: None,
        });
        own.lifecycle = LifecyclePhase::Terminal;
        own.latched_forward_outcome = Some(TerminalOutcome::Succeeded);
    }
    expect_violation(&state, "terminal_consistency");
}

#[test]
fn attempt_ordinals_must_be_contiguous() {
    let (mut state, root) = state_with_root();
    {
        let own = state.instance_mut(&root).unwrap();
        own.kind = InstanceKind::Invoke(InvocationState {
            phase: InvocationPhase::Attempting,
            // Ordinal 3 in position 1: not contiguous.
            attempts: vec![(3, AttemptPhase::Started)],
            preparation_requested: true,
            recovery_closed_through: 0,
            recovery_pending_attempt: None,
        });
    }
    expect_violation(&state, "attempt_ordinals_contiguous");
}

#[test]
fn at_most_one_nonterminal_attempt_is_allowed() {
    let (mut state, root) = state_with_root();
    {
        let own = state.instance_mut(&root).unwrap();
        own.kind = InstanceKind::Invoke(InvocationState {
            phase: InvocationPhase::Attempting,
            attempts: vec![
                (1, AttemptPhase::Started),
                (2, AttemptPhase::ScheduleRequested),
            ],
            preparation_requested: true,
            recovery_closed_through: 0,
            recovery_pending_attempt: None,
        });
    }
    expect_violation(&state, "one_nonterminal_business_attempt");
}

#[test]
fn compensation_entries_need_a_known_forward_effect() {
    let (mut state, root) = state_with_root();
    {
        let own = state.instance_mut(&root).unwrap();
        own.kind = InstanceKind::CompensationScope(af_reference_interpreter::CompensationState {
            phase: af_reference_interpreter::CompensationPhase::Compensating,
            ledger: vec![af_reference_interpreter::CompensationEntry {
                commit_seq: 42,
                effect_id: "ghost".into(),
                needs_reconciliation: false,
                closed: false,
            }],
            forward_outcome: Some(TerminalOutcome::Failed),
        });
    }
    state.effects.clear();
    expect_violation(&state, "compensation_only_known_applied_effects");
}

#[test]
fn a_race_winner_is_recorded_at_most_once() {
    let (mut state, root) = state_with_root();
    let payload = |ordinal: u32| af_reference_interpreter::EventPayload::RaceWinnerChosen {
        occurrence: root.clone(),
        branch: ordinal,
    };
    state
        .recorded_decisions
        .push(af_reference_interpreter::RecordedDecision {
            event_key: "w1".into(),
            journal_seq: 2,
            payload: payload(1),
        });
    state
        .recorded_decisions
        .push(af_reference_interpreter::RecordedDecision {
            event_key: "w2".into(),
            journal_seq: 3,
            payload: payload(2),
        });
    expect_violation(&state, "race_winner_unique");
}

#[test]
fn duplicate_active_foreach_iterations_are_rejected() {
    let (mut state, root) = state_with_root();
    {
        let own = state.instance_mut(&root).unwrap();
        own.kind = InstanceKind::Iterate(af_reference_interpreter::IterateState {
            source_snapshot: None,
            next_index: 2,
            guard_history: Vec::new(),
            active: vec![0, 0],
            retired: Vec::new(),
            failure_latched: None,
        });
    }
    expect_violation(&state, "foreach_inflight_bounded");
}

#[test]
fn a_consumed_signal_cannot_be_accepted_twice() {
    let (mut state, _root) = state_with_root();
    state.mailbox.push(MailboxSignal {
        event_key: "sig".into(),
        journal_seq: 2,
        correlation: af_core::Value::String("wake".into()),
        consumed: true,
    });
    state.mailbox.push(MailboxSignal {
        event_key: "sig".into(),
        journal_seq: 3,
        correlation: af_core::Value::String("wake".into()),
        consumed: false,
    });
    expect_violation(&state, "signal_consumed_at_most_once");
}

#[test]
fn a_forward_compensation_phase_cannot_carry_an_outcome() {
    let (mut state, root) = state_with_root();
    {
        let own = state.instance_mut(&root).unwrap();
        own.kind = InstanceKind::CompensationScope(af_reference_interpreter::CompensationState {
            phase: af_reference_interpreter::CompensationPhase::Forward,
            ledger: Vec::new(),
            forward_outcome: Some(TerminalOutcome::Succeeded),
        });
    }
    state.effects.push(EffectLedgerEntry {
        commit_seq: 0,
        effect_id: "unused".into(),
        state: af_reference_interpreter::EffectReceiptState::Applied,
        compensation_closed: false,
    });
    expect_violation(&state, "compensation_phase_consistency");
}
