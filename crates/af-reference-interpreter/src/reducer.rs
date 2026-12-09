//! The pure deterministic reducer: `step(Plan, Profile, State, Event?) ->
//! State' + Decisions* + Commands*`.
//!
//! Reads only explicit inputs (immutable plan/profile, semantic state,
//! accepted canonical facts, bound immutable values); never wall clock,
//! environment, registry, scheduler, policy, network, worker or filesystem
//! (v6 §22.8). Every transition is fail-closed on unknown inputs. Command
//! ACKs are not representable as events at all, so they can never break
//! quiescence or become semantic facts (v6 §24.6/§24.11).
//!
//! Reference interpretations of not-yet-frozen machine predicates are
//! marked `// REFERENCE-INTERPRETATION:` at the exact transition; the
//! corresponding `missing_machine_fields` stay listed as BLOCKED in the
//! sheets artifact and the phase report.

use crate::eval;
use crate::plan::ReferencePlanInput;
use crate::state::{
    AttemptPhase, CallSubflowState, ChildPhase, CommandPayload, CompensationEntry,
    CompensationPhase, CompensationState, ComputationInstanceState, ComputationOccurrence,
    EffectLedgerEntry, EffectReceiptState, EventPayload, HandleState, InstanceKind,
    InternalDecisionProposal, InvocationPhase, InvocationState, IterateState, LifecyclePhase,
    LiveTurnOutcome, MailboxSignal, OccurrenceStep, ParallelState, RaceState, RecordedDecision,
    ReducerError, ReferenceEvent, ReferenceSemanticState, RetryState, RuntimeCommandIntent,
    SelectState, SequenceState, TerminalOutcome, TimeoutState,
};
use af_core::Value;
use af_ir::{ComputationBody, ComputationId};
use af_spec::opcodes::JOURNAL_EVENT_FAMILY;

/// Reference-reducer revision for iteration retirement, bounded-while closure,
/// select output binding, and the while iterate export.
///
/// This is not a specification id, not a journal event, and not a new digest
/// domain. `agentflow.root-export-checker@8` and the envelope, payload, and
/// family version scopes do not identify this revision. Historical journals
/// bound to `reference-reducer-closure@1`, `@2`, or `@3` are refused; they are
/// not replayed as this revision. The `@1` source is retained at
/// `docs/implementation/reducer-closure/archive/reducer.rs.closure-at-1`.
/// The `@2` source is retained at
/// `docs/implementation/reducer-closure/archive/reducer.rs.closure-at-2`.
/// The `@3` source, before `publish_while_export`, is retained at
/// `docs/implementation/reducer-closure/archive/reducer.rs.closure-at-3`.
/// The `@4` source is retained at
/// `docs/implementation/reducer-closure/archive/reducer.rs.closure-at-4`.
pub const REDUCER_CLOSURE_REVISION: &str = "reference-reducer-closure@4";

/// Microstep budget for one Live Turn. A well-formed run over finite plans
/// reaches quiescence long before this; exceeding it is a determinism bug,
/// not a semantic result.
const MAX_MICROSTEPS: usize = 100_000;

/// One Live Turn (v6 §22.8): apply the accepted external fact, run
/// deterministic internal microsteps to quiescence, derive decision
/// proposals and command intents.
///
/// # Errors
/// [`ReducerError`] on any fail-closed condition; the state is left at the
/// last consistent point (event application is validated before mutation).
pub fn step(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    event: Option<&ReferenceEvent>,
) -> Result<LiveTurnOutcome, ReducerError> {
    let mut decisions = Vec::new();
    let mut commands = Vec::new();
    if let Some(event) = event {
        apply_event(plan, state, &mut commands, event)?;
    }
    run_to_quiescence(plan, state, &mut decisions, &mut commands)?;
    crate::invariants::check(state).map_err(|violations| {
        let details = violations
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        ReducerError::FailClosed(format!("state invariants: {details}"))
    })?;
    Ok(LiveTurnOutcome {
        decisions,
        commands,
    })
}

/// Drives enabled semantic microtransitions until quiescence: no enabled
/// microtransition remains without a new accepted external fact or
/// obligation resolution (v6 §22.8). Zero-progress loops are a hard error,
/// never silent termination.
///
/// # Errors
/// [`ReducerError::NonTerminating`] when the microstep budget is exhausted.
fn run_to_quiescence(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<(), ReducerError> {
    for _ in 0..MAX_MICROSTEPS {
        if !one_microstep(plan, state, decisions, commands)? {
            state.processed_journal_seq = state.journal_head_seq;
            return Ok(());
        }
    }
    Err(ReducerError::NonTerminating(
        "microstep budget exhausted before quiescence".into(),
    ))
}

/// Applies at most one enabled microtransition. Returns whether progress
/// was made. Scanning order is the canonical instance-key order; per-opcode
/// creation follows the frozen expansion orders (v6 §22.8).
fn one_microstep(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    // Root creation is the first microstep of a fresh run.
    if state.root.is_none() {
        let root_op = plan.document.root;
        let occurrence = ComputationOccurrence::root(root_op);
        state.instances.insert(
            occurrence.key(),
            new_instance(&occurrence, None, state.journal_head_seq, plan)?,
        );
        state.root = Some(occurrence.clone());
        // RunStarted is journal seq 1 by the fixture contract.
        return Ok(true);
    }

    // Workflow terminal observation.
    if let Some(root) = state.root.clone() {
        if state.workflow_outcome.is_none() {
            if let Some(instance) = state.instance(&root) {
                if instance.lifecycle == LifecyclePhase::Terminal {
                    state.workflow_outcome = instance.latched_forward_outcome;
                    return Ok(true);
                }
            }
        }
    }

    // Cooperative run cancellation sweep (after RunCancelRequested).
    if state.cancel_requested && cancellation_sweep(plan, state, commands)? {
        return Ok(true);
    }

    // Per-instance microtransitions in canonical key order.
    let keys: Vec<String> = state.instances.keys().cloned().collect();
    for key in keys {
        let Some(instance) = state.instances.get(&key).cloned() else {
            continue;
        };
        if instance.lifecycle == LifecyclePhase::Terminal {
            continue;
        }
        if instance_transition(plan, state, &instance, decisions, commands)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn new_instance(
    occurrence: &ComputationOccurrence,
    parent: Option<&ComputationOccurrence>,
    created_seq: u64,
    plan: &ReferencePlanInput<'_, '_>,
) -> Result<ComputationInstanceState, ReducerError> {
    let kind = match plan.body(occurrence.plan_op)? {
        ComputationBody::Invoke(_) => InstanceKind::Invoke(InvocationState {
            phase: InvocationPhase::Preparing,
            attempts: Vec::new(),
            preparation_requested: false,
            recovery_closed_through: 0,
            recovery_pending_attempt: None,
        }),
        ComputationBody::Await(_) => InstanceKind::Await(crate::state::AwaitState::default()),
        ComputationBody::CallSubflow(_) => InstanceKind::CallSubflow(CallSubflowState {
            phase: ChildPhase::StartRequested,
            child_run: None,
            requested_slot: occurrence.key(),
            start_requested: false,
        }),
        ComputationBody::Sequence(_) => InstanceKind::Sequence(SequenceState { next_child: 0 }),
        ComputationBody::Select(_) => InstanceKind::Select(SelectState { chosen: None }),
        ComputationBody::Parallel(_) => InstanceKind::Parallel(ParallelState {
            started: Vec::new(),
            fail_fast_latched: false,
        }),
        ComputationBody::Race(_) => InstanceKind::Race(RaceState {
            winner: None,
            cancellation_requested: false,
        }),
        ComputationBody::Iterate(_) => InstanceKind::Iterate(IterateState {
            source_snapshot: None,
            next_index: 0,
            guard_history: Vec::new(),
            active: Vec::new(),
            retired: Vec::new(),
            failure_latched: None,
        }),
        ComputationBody::Retry(_) => InstanceKind::Retry(RetryState {
            occurrences_started: 0,
            awaiting_timer: false,
            decision_made: false,
        }),
        ComputationBody::Timeout(_) => InstanceKind::Timeout(TimeoutState {
            timer_slot: format!("{}/timer", occurrence.key()),
            timer_won: false,
        }),
        ComputationBody::Handle(_) => InstanceKind::Handle(HandleState {
            matched: None,
            handler_occurrence: None,
        }),
        ComputationBody::Scope(_) => InstanceKind::Scope,
        ComputationBody::CompensationScope(_) => {
            InstanceKind::CompensationScope(CompensationState {
                phase: CompensationPhase::Forward,
                ledger: Vec::new(),
                forward_outcome: None,
            })
        }
    };
    Ok(ComputationInstanceState {
        occurrence: occurrence.clone(),
        lifecycle: LifecyclePhase::Active,
        latched_forward_outcome: None,
        parent: parent.cloned(),
        created_seq,
        cancel_requested: false,
        failure_type: None,
        kind,
    })
}

/// Creates one child occurrence (control-tree edge to `parent`).
#[allow(clippy::too_many_arguments)]
fn create_child(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    parent: &ComputationOccurrence,
    child_op: ComputationId,
    step: OccurrenceStep,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<ComputationOccurrence, ReducerError> {
    let occurrence = parent.child_of(child_op, step);
    if state.instances.contains_key(&occurrence.key()) {
        return Err(ReducerError::FailClosed(format!(
            "duplicate occurrence creation: {}",
            occurrence.key()
        )));
    }
    state.instances.insert(
        occurrence.key(),
        new_instance(&occurrence, Some(parent), state.journal_head_seq, plan)?,
    );
    // FOREACH body creation binds the item slot and seeds the loop's carry
    // slots once (the item slot is produced by the loop occurrence).
    if let Ok(ComputationBody::Iterate(af_ir::IterateBody::Foreach(foreach))) =
        plan.body(parent.plan_op)
    {
        let index = match step {
            OccurrenceStep::Iteration(index) => index,
            _ => 0,
        };
        let snapshot = state
            .instance(parent)
            .and_then(|instance| match &instance.kind {
                InstanceKind::Iterate(iterate_state) => iterate_state.source_snapshot.clone(),
                _ => None,
            });
        if let Some(Value::List(items)) = snapshot {
            if let Some(item) = items.get(usize::try_from(index).unwrap_or(usize::MAX)) {
                state.bind_value(&occurrence, foreach.item_slot.raw(), item.clone());
            }
        }
        let carry_seeded = state
            .values
            .get(&parent.key())
            .is_some_and(|bindings| !bindings.is_empty());
        if !carry_seeded {
            for binding in &foreach.carry {
                let value = eval::evaluate(plan, state, parent, binding.initial)?;
                state.bind_value(parent, binding.slot.raw(), value);
            }
        }
    }
    let _ = (decisions, commands);
    Ok(occurrence)
}

/// The first enabled transition for one instance, by opcode.
fn instance_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    match &instance.kind {
        InstanceKind::Invoke(_) => invoke_transition(plan, state, instance, decisions, commands),
        InstanceKind::Await(_) => await_transition(plan, state, instance, commands),
        InstanceKind::CallSubflow(_) => call_subflow_transition(plan, state, instance, commands),
        InstanceKind::Sequence(sequence) => {
            sequence_transition(plan, state, instance, sequence, decisions, commands)
        }
        InstanceKind::Select(select) => select_transition(plan, state, instance, select, decisions),
        InstanceKind::Parallel(parallel) => {
            parallel_transition(plan, state, instance, parallel, commands)
        }
        InstanceKind::Race(race) => {
            race_transition(plan, state, instance, race, decisions, commands)
        }
        InstanceKind::Iterate(iterate) => {
            iterate_transition(plan, state, instance, iterate, decisions, commands)
        }
        InstanceKind::Retry(retry) => {
            retry_transition(plan, state, instance, retry, decisions, commands)
        }
        InstanceKind::Timeout(timeout) => {
            timeout_transition(plan, state, instance, timeout, commands)
        }
        InstanceKind::Handle(handle) => {
            handle_transition(plan, state, instance, handle, decisions, commands)
        }
        InstanceKind::Scope => scope_like_transition(plan, state, instance, decisions, commands),
        InstanceKind::CompensationScope(compensation) => {
            compensation_transition(plan, state, instance, compensation)
        }
    }
}

// ---------------------------------------------------------------------------
// Leaf transitions
// ---------------------------------------------------------------------------

fn invoke_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let InstanceKind::Invoke(invocation) = &instance.kind else {
        return Ok(false);
    };
    match invocation.phase {
        InvocationPhase::Preparing if !invocation.preparation_requested => {
            request_preparation(state, instance, commands)
        }
        InvocationPhase::Ready => schedule_first_attempt(state, instance, commands),
        InvocationPhase::RecoveryBlocked => {
            // No retry decision is computed until the mandatory recovery of
            // the lost attempt is closed (v6 §24.12).
            let Some(pending) = invocation.recovery_pending_attempt else {
                return Ok(false);
            };
            if invocation.recovery_closed_through < pending {
                return Ok(false);
            }
            let next_attempt = u32::try_from(invocation.attempts.len())
                .unwrap_or(u32::MAX)
                .saturating_add(1);
            attempt_retry_decision(plan, state, instance, next_attempt, decisions, commands)
        }
        _ => Ok(false),
    }
}

fn request_preparation(
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let slot = format!("{}/preparation", occurrence.key());
    commands.push(RuntimeCommandIntent::new(
        "ResolveInvocationPreparation",
        slot,
        CommandPayload::ResolveInvocationPreparation {
            occurrence: occurrence.clone(),
        },
    )?);
    if let Some(own) = state.instance_mut(&occurrence) {
        if let InstanceKind::Invoke(invocation) = &mut own.kind {
            invocation.preparation_requested = true;
        }
    }
    Ok(true)
}

fn schedule_first_attempt(
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    commands.push(RuntimeCommandIntent::new(
        "ScheduleTaskAttempt",
        format!("{}/attempt.1", occurrence.key()),
        CommandPayload::ScheduleTaskAttempt {
            occurrence: occurrence.clone(),
            attempt: 1,
        },
    )?);
    if let Some(own) = state.instance_mut(&occurrence) {
        if let InstanceKind::Invoke(invocation) = &mut own.kind {
            invocation.phase = InvocationPhase::Attempting;
            invocation
                .attempts
                .push((1, AttemptPhase::ScheduleRequested));
        }
    }
    Ok(true)
}

fn attempt_retry_decision(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    next_attempt: u32,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    // REFERENCE-INTERPRETATION: the attempt-retry budget lives in the
    // AttemptEnvelope machine schema, which is not frozen; the reference
    // profile supplies it explicitly (test-only).
    let proceed = next_attempt <= plan.profile.max_task_attempts;
    decisions.push(InternalDecisionProposal::new(
        "AttemptRetryDecision",
        EventPayload::AttemptRetryDecision {
            occurrence: occurrence.clone(),
            attempt: next_attempt,
            proceed,
        },
    )?);
    if !proceed {
        if let Some(own) = state.instance_mut(&occurrence) {
            own.latched_forward_outcome = Some(TerminalOutcome::Failed);
            own.lifecycle = LifecyclePhase::Terminal;
            if let InstanceKind::Invoke(invocation) = &mut own.kind {
                invocation.phase = InvocationPhase::Terminal;
            }
        }
        return Ok(true);
    }
    commands.push(RuntimeCommandIntent::new(
        "ScheduleTaskAttempt",
        format!("{}/attempt.{next_attempt}", occurrence.key()),
        CommandPayload::ScheduleTaskAttempt {
            occurrence: occurrence.clone(),
            attempt: next_attempt,
        },
    )?);
    if let Some(own) = state.instance_mut(&occurrence) {
        if let InstanceKind::Invoke(invocation) = &mut own.kind {
            invocation.phase = InvocationPhase::Attempting;
            invocation.recovery_pending_attempt = None;
            invocation
                .attempts
                .push((next_attempt, AttemptPhase::ScheduleRequested));
        }
    }
    Ok(true)
}

fn await_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Await(await_body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    let armed = matches!(&state.instance(&occurrence).map(|own| &own.kind), Some(InstanceKind::Await(await_state)) if await_state.armed);
    // Entry / every pass: consult the early-signal mailbox first (v6 §24.21).
    let correlation = eval::evaluate(plan, state, &occurrence, await_body.correlation)?;
    let matching = state
        .mailbox
        .iter_mut()
        .find(|signal| !signal.consumed && signal.correlation == correlation);
    if let Some(signal) = matching {
        // A signal is consumed at most once (v6 §22.7).
        signal.consumed = true;
        if let Some(own) = state.instance_mut(&occurrence) {
            own.latched_forward_outcome = Some(TerminalOutcome::Succeeded);
            own.lifecycle = LifecyclePhase::Terminal;
        }
        return Ok(true);
    }
    if !armed {
        commands.push(RuntimeCommandIntent::new(
            "ArmWait",
            format!("{}/wait", occurrence.key()),
            CommandPayload::ArmWait {
                occurrence: occurrence.clone(),
            },
        )?);
        if let Some(own) = state.instance_mut(&occurrence) {
            if let InstanceKind::Await(await_state) = &mut own.kind {
                await_state.armed = true;
            }
        }
        return Ok(true);
    }
    Ok(false)
}

fn call_subflow_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    plan.body(instance.occurrence.plan_op)?;
    let slot = match state.instance(&instance.occurrence).map(|own| &own.kind) {
        Some(InstanceKind::CallSubflow(child))
            if child.phase == ChildPhase::StartRequested && !child.start_requested =>
        {
            child.requested_slot.clone()
        }
        _ => return Ok(false),
    };
    if !instance.cancel_requested {
        let occurrence = instance.occurrence.clone();
        commands.push(RuntimeCommandIntent::new(
            "StartChildExecution",
            slot.clone(),
            CommandPayload::StartChildExecution {
                occurrence: occurrence.clone(),
            },
        )?);
        if let Some(own) = state.instance_mut(&occurrence) {
            if let InstanceKind::CallSubflow(subflow) = &mut own.kind {
                subflow.start_requested = true;
            }
        }
        return Ok(true);
    }
    Ok(false)
}

// ---------------------------------------------------------------------------
// Control transitions
// ---------------------------------------------------------------------------

fn sequence_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    sequence: &SequenceState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Sequence(body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    if sequence.next_child == 0 {
        let child = create_child(
            plan,
            state,
            &occurrence,
            body.children[0],
            OccurrenceStep::Branch(0),
            decisions,
            commands,
        )?;
        let _ = child;
        if let Some(own) = state.instance_mut(&occurrence) {
            if let InstanceKind::Sequence(sequence) = &mut own.kind {
                sequence.next_child = 1;
            }
        }
        return Ok(true);
    }
    // The previous child must have reached Success before the next starts
    // (v6 §22.4); at most one child is active (v6 §24.21).
    let previous = child_occurrence(
        &occurrence,
        body.children[sequence.next_child - 1],
        sequence.next_child - 1,
    );
    let Some(previous_instance) = state.instance(&previous) else {
        return Ok(false);
    };
    if previous_instance.lifecycle != LifecyclePhase::Terminal {
        return Ok(false);
    }
    let previous_outcome = previous_instance
        .latched_forward_outcome
        .ok_or_else(|| ReducerError::FailClosed("terminal child without latched outcome".into()))?;
    if previous_outcome != TerminalOutcome::Succeeded {
        // REFERENCE-INTERPRETATION: a non-success child fails the sequence;
        // the sequence latches that outcome (success gates the next child).
        return Ok(finish_with(state, &occurrence, previous_outcome));
    }
    if sequence.next_child < body.children.len() {
        create_child(
            plan,
            state,
            &occurrence,
            body.children[sequence.next_child],
            OccurrenceStep::Branch(u32::try_from(sequence.next_child).unwrap_or(u32::MAX)),
            decisions,
            commands,
        )?;
        if let Some(own) = state.instance_mut(&occurrence) {
            if let InstanceKind::Sequence(sequence) = &mut own.kind {
                sequence.next_child += 1;
            }
        }
        return Ok(true);
    }
    // The sequence output interface is the last child's. Bind those ports on
    // this occurrence so a parent ITERATE can carry the real tool observation.
    bind_control_outputs(plan, state, &occurrence, &previous)?;
    Ok(finish_with(state, &occurrence, TerminalOutcome::Succeeded))
}

/// The occurrence of child number `index` created with branch ordinal
/// `index` — the reference creation order (canonical branch order).
fn child_occurrence(
    parent: &ComputationOccurrence,
    child_op: ComputationId,
    index: usize,
) -> ComputationOccurrence {
    parent.child_of(
        child_op,
        OccurrenceStep::Branch(u32::try_from(index).unwrap_or(u32::MAX)),
    )
}

fn finish_with(
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    outcome: TerminalOutcome,
) -> bool {
    if let Some(own) = state.instance_mut(occurrence) {
        own.latched_forward_outcome = Some(outcome);
        own.lifecycle = LifecyclePhase::Terminal;
    }
    true
}

fn select_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    select: &SelectState,
    decisions: &mut Vec<InternalDecisionProposal>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Select(body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    if let Some(ordinal) = select.chosen {
        // Chosen once. Do not emit another SelectCaseChosen and do not create
        // another child. The parent stays active until that child is terminal.
        let Some(case) = body.cases.iter().find(|case| case.ordinal.raw() == ordinal) else {
            return Err(ReducerError::FailClosed(
                "chosen select ordinal is not a declared case".into(),
            ));
        };
        let child = occurrence.child_of(case.child, OccurrenceStep::Branch(ordinal));
        let outcome = {
            let Some(child_instance) = state.instance(&child) else {
                return Err(ReducerError::FailClosed(
                    "chosen select child is missing".into(),
                ));
            };
            if child_instance.lifecycle != LifecyclePhase::Terminal {
                return Ok(false);
            }
            child_instance.latched_forward_outcome.ok_or_else(|| {
                ReducerError::FailClosed("terminal select child without outcome".into())
            })?
        };
        // SELECT latches the chosen child's forward outcome once that child is
        // closed (v6 §24.21). The sheet does not define a parent failure-pin
        // field, so failure_type is not copied. A HANDLE whose direct child is
        // SELECT cannot match a grandchild pin; that propagation stays BLOCKED.
        // The lowered select already mirrors the chosen child's output ports.
        // Bind those values so a parent sequence can carry the observation.
        // This is the same port copy sequence uses. It is not a new opcode.
        if outcome == TerminalOutcome::Succeeded {
            bind_control_outputs(plan, state, &occurrence, &child)?;
        }
        return Ok(finish_with(state, &occurrence, outcome));
    }
    // Cancel before a choice starts no case. Unchosen cases never start
    // (v6 §24.21). No SelectCaseChosen is emitted for a choice that did not happen.
    if instance.cancel_requested {
        return Ok(finish_with(state, &occurrence, TerminalOutcome::Cancelled));
    }
    let selector = eval::evaluate_int64(plan, state, &occurrence, body.selector)?;
    // Fail closed when the selector value is outside the declared case set;
    // the machine error classification is an open sheet field, so the
    // reference error is explicit here (v6 §22.4 closed case semantics).
    let Some(case_index) = body
        .cases
        .iter()
        .position(|case| i64::from(case.ordinal.raw()) == selector)
    else {
        return Err(ReducerError::FailClosed(
            "selector_value_outside_declared_case_set".into(),
        ));
    };
    let case = &body.cases[case_index];
    decisions.push(InternalDecisionProposal::new(
        "SelectCaseChosen",
        EventPayload::SelectCaseChosen {
            occurrence: occurrence.clone(),
            ordinal: case.ordinal.raw(),
        },
    )?);
    create_child(
        plan,
        state,
        &occurrence,
        case.child,
        OccurrenceStep::Branch(case.ordinal.raw()),
        decisions,
        &mut Vec::new(),
    )?;
    if let Some(own) = state.instance_mut(&occurrence) {
        if let InstanceKind::Select(select) = &mut own.kind {
            select.chosen = Some(case.ordinal.raw());
        }
    }
    Ok(true)
}

fn parallel_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    parallel: &crate::state::ParallelState,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Parallel(body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    // Fail-fast latched: no new work starts; parent stays COMPLETING until
    // every sibling is terminal (v6 §24.8).
    if parallel.fail_fast_latched {
        let all_terminal = state
            .instances
            .values()
            .filter(|candidate| candidate.parent.as_ref() == Some(&occurrence))
            .all(|candidate| candidate.lifecycle == LifecyclePhase::Terminal);
        if all_terminal {
            let outcome = state
                .instance(&occurrence)
                .and_then(|own| own.latched_forward_outcome)
                .unwrap_or(TerminalOutcome::Failed);
            return Ok(finish_with(state, &occurrence, outcome));
        }
        return Ok(false);
    }
    // FAIL_FAST latch: the first canonical non-success locks the primary
    // cause and requests sibling cancellation (v6 §22.4, §24.21).
    if body.mode == af_ir::ParallelMode::FailFast {
        if let Some(cause) = first_canonical_non_success(state, &occurrence) {
            if let Some(own) = state.instance_mut(&occurrence) {
                if let InstanceKind::Parallel(parallel) = &mut own.kind {
                    parallel.fail_fast_latched = true;
                }
                own.latched_forward_outcome = Some(cause);
                own.lifecycle = LifecyclePhase::Completing;
            }
            let active: Vec<ComputationOccurrence> = state
                .instances
                .values()
                .filter(|candidate| {
                    candidate.parent.as_ref() == Some(&occurrence)
                        && candidate.lifecycle != LifecyclePhase::Terminal
                })
                .map(|candidate| candidate.occurrence.clone())
                .collect();
            for sibling in active {
                request_child_cancellation(state, &sibling, commands)?;
            }
            return Ok(true);
        }
    }
    let active = active_child_count(state, &occurrence);
    let branch_count = u32::try_from(body.branches.len()).unwrap_or(u32::MAX);
    let bound = body.max_inflight.unwrap_or(branch_count);
    if u32::try_from(parallel.started.len()).unwrap_or(u32::MAX) < branch_count
        && u32::try_from(active).unwrap_or(u32::MAX) < bound
        && !instance.cancel_requested
    {
        let next = body
            .branches
            .iter()
            .find(|branch| !parallel.started.contains(&branch.ordinal.raw()))
            .ok_or_else(|| {
                ReducerError::FailClosed("parallel branch bookkeeping corrupt".into())
            })?;
        create_child(
            plan,
            state,
            &occurrence,
            next.child,
            OccurrenceStep::Branch(next.ordinal.raw()),
            &mut Vec::new(),
            commands,
        )?;
        if let Some(own) = state.instance_mut(&occurrence) {
            if let InstanceKind::Parallel(parallel) = &mut own.kind {
                parallel.started.push(next.ordinal.raw());
            }
        }
        return Ok(true);
    }
    // ALL aggregation: terminal only when every branch is terminal (v6
    // §24.21); the parent stays COMPLETING meanwhile.
    if body.mode == af_ir::ParallelMode::All {
        let started_all = parallel.started.len() == body.branches.len();
        let all_terminal = started_all
            && state
                .instances
                .values()
                .filter(|candidate| candidate.parent.as_ref() == Some(&occurrence))
                .all(|candidate| candidate.lifecycle == LifecyclePhase::Terminal);
        if all_terminal {
            // REFERENCE-INTERPRETATION: ALL succeeds only when every branch
            // succeeded; otherwise the first canonical non-success outcome
            // is latched (the frozen value-join table is an open field).
            let outcome = first_canonical_non_success(state, &occurrence)
                .unwrap_or(TerminalOutcome::Succeeded);
            return Ok(finish_with(state, &occurrence, outcome));
        }
    }
    Ok(false)
}

fn race_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    race: &RaceState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Race(body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    // Start every branch in canonical order (one microstep each).
    for branch in &body.branches {
        if !state.instances.contains_key(
            &child_occurrence(&occurrence, branch.child, branch.ordinal.raw() as usize).key(),
        ) {
            create_child(
                plan,
                state,
                &occurrence,
                branch.child,
                OccurrenceStep::Branch(branch.ordinal.raw()),
                decisions,
                commands,
            )?;
            return Ok(true);
        }
    }
    // FIRST_TERMINAL: the winner is decided by canonical terminal order.
    if race.winner.is_none() {
        for branch in &body.branches {
            let branch_occurrence =
                child_occurrence(&occurrence, branch.child, branch.ordinal.raw() as usize);
            let Some(branch_instance) = state.instance(&branch_occurrence) else {
                continue;
            };
            if branch_instance.lifecycle == LifecyclePhase::Terminal {
                let outcome = branch_instance.latched_forward_outcome.ok_or_else(|| {
                    ReducerError::FailClosed("terminal race branch without outcome".into())
                })?;
                decisions.push(InternalDecisionProposal::new(
                    "RaceWinnerChosen",
                    EventPayload::RaceWinnerChosen {
                        occurrence: occurrence.clone(),
                        branch: branch.ordinal.raw(),
                    },
                )?);
                if let Some(own) = state.instance_mut(&occurrence) {
                    if let InstanceKind::Race(race) = &mut own.kind {
                        race.winner = Some(branch.ordinal.raw());
                    }
                    own.latched_forward_outcome = Some(outcome);
                    own.lifecycle = LifecyclePhase::Completing;
                }
                // Loser cancellation is cooperative: request and wait.
                for loser in &body.branches {
                    if loser.ordinal.raw() == branch.ordinal.raw() {
                        continue;
                    }
                    let loser_occurrence =
                        child_occurrence(&occurrence, loser.child, loser.ordinal.raw() as usize);
                    request_child_cancellation(state, &loser_occurrence, commands)?;
                }
                return Ok(true);
            }
        }
        return Ok(false);
    }
    // Winner latched: terminal when every branch closed (loser effects are
    // never erased; the ledger is untouched by cancellation).
    let all_terminal = body.branches.iter().all(|branch| {
        state
            .instance(&child_occurrence(
                &occurrence,
                branch.child,
                branch.ordinal.raw() as usize,
            ))
            .is_some_and(|instance| instance.lifecycle == LifecyclePhase::Terminal)
    });
    if all_terminal {
        let outcome = state
            .instance(&occurrence)
            .and_then(|own| own.latched_forward_outcome)
            .ok_or_else(|| {
                ReducerError::FailClosed("race winner without latched outcome".into())
            })?;
        return Ok(finish_with(state, &occurrence, outcome));
    }
    Ok(false)
}

#[allow(clippy::too_many_lines)]
fn iterate_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    _iterate: &crate::state::IterateState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Iterate(loop_body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    // Retirement is shared. The caller's `iterate` snapshot is stale after it.
    retire_finished_iterations(plan, state, &occurrence)?;
    let iterate = match state.instance(&occurrence).map(|own| own.kind.clone()) {
        Some(InstanceKind::Iterate(iterate)) => iterate,
        _ => return Ok(false),
    };
    match loop_body {
        af_ir::IterateBody::Foreach(foreach) => {
            // Snapshot materializes exactly once (v6 §24.21).
            if iterate.source_snapshot.is_none() {
                let snapshot = eval::evaluate(plan, state, &occurrence, foreach.source)?;
                if !matches!(snapshot, Value::List(_)) {
                    return Err(ReducerError::Evaluation("foreach_source_not_list".into()));
                }
                if let Some(own) = state.instance_mut(&occurrence) {
                    if let InstanceKind::Iterate(iterate) = &mut own.kind {
                        iterate.source_snapshot = Some(snapshot);
                    }
                }
                return Ok(true);
            }
            // Fail-fast: no new iterations start after a failure latch.
            if iterate.failure_latched.is_some() {
                if iterate.active.is_empty() {
                    let outcome = iterate
                        .failure_latched
                        .unwrap_or(TerminalOutcome::Succeeded);
                    return Ok(finish_with(state, &occurrence, outcome));
                }
                return Ok(false);
            }
            let Value::List(items) = iterate
                .source_snapshot
                .clone()
                .unwrap_or(Value::List(Vec::new()))
            else {
                return Err(ReducerError::Evaluation("foreach snapshot lost".into()));
            };
            let bound = foreach
                .max_inflight
                .unwrap_or(u32::try_from(items.len()).unwrap_or(u32::MAX))
                .max(1);
            if usize::try_from(iterate.next_index).unwrap_or(usize::MAX) < items.len()
                && u32::try_from(iterate.active.len()).unwrap_or(u32::MAX) < bound
                && !instance.cancel_requested
            {
                // Ascending index order (v6 §22.8).
                let index = iterate.next_index;
                create_child(
                    plan,
                    state,
                    &occurrence,
                    foreach.body,
                    OccurrenceStep::Iteration(index),
                    decisions,
                    commands,
                )?;
                if let Some(own) = state.instance_mut(&occurrence) {
                    if let InstanceKind::Iterate(iterate) = &mut own.kind {
                        iterate.next_index += 1;
                        iterate.active.push(index);
                    }
                }
                return Ok(true);
            }
            if iterate.active.is_empty()
                && usize::try_from(iterate.next_index).unwrap_or(usize::MAX) >= items.len()
            {
                let outcome = iterate
                    .failure_latched
                    .unwrap_or(TerminalOutcome::Succeeded);
                return Ok(finish_with(state, &occurrence, outcome));
            }
            // Remaining items are not started after cancel. This is the existing
            // foreach stop, not a while and not a new close opcode.
            if instance.cancel_requested && iterate.active.is_empty() {
                return Ok(finish_with(state, &occurrence, TerminalOutcome::Cancelled));
            }
            Ok(false)
        }
        af_ir::IterateBody::While(while_body) => {
            // Cancellation waits for owned bodies, then latches Cancelled.
            // Unstarted rounds are not created (v6 §24.21).
            if instance.cancel_requested {
                if iterate.active.is_empty() {
                    return Ok(finish_with(state, &occurrence, TerminalOutcome::Cancelled));
                }
                return Ok(false);
            }
            // A body failure terminates the loop. Already-produced ordinals stay.
            if iterate.failure_latched.is_some() {
                if iterate.active.is_empty() {
                    let outcome = iterate.failure_latched.unwrap_or(TerminalOutcome::Failed);
                    return Ok(finish_with(state, &occurrence, outcome));
                }
                return Ok(false);
            }
            if iterate.active.is_empty() {
                if u32::try_from(iterate.guard_history.len()).unwrap_or(u32::MAX)
                    >= while_body.max_iterations
                {
                    // Existing reference interpretation of the explicit bound
                    // (v6 §22.4): exhaustion closes Succeeded without another
                    // guard round. This is not a newly invented success code.
                    publish_while_export(plan, state, &occurrence, &while_body.carry)?;
                    return Ok(finish_with(state, &occurrence, TerminalOutcome::Succeeded));
                }
                seed_unbound_carry(plan, state, &occurrence, &while_body.carry)?;
                let iteration = u64::try_from(iterate.guard_history.len()).unwrap_or(u64::MAX);
                let proceed = eval::evaluate(plan, state, &occurrence, while_body.guard)?;
                let Value::Bool(proceed) = proceed else {
                    return Err(ReducerError::Evaluation("while_guard_not_bool".into()));
                };
                // Every guard evaluation is recorded (v6 §24.21).
                decisions.push(InternalDecisionProposal::new(
                    "IterationGuardDecision",
                    EventPayload::IterationGuardDecision {
                        occurrence: occurrence.clone(),
                        iteration,
                        proceed,
                    },
                )?);
                if let Some(own) = state.instance_mut(&occurrence) {
                    if let InstanceKind::Iterate(iterate) = &mut own.kind {
                        iterate.guard_history.push((iteration, proceed));
                    }
                }
                if proceed {
                    create_child(
                        plan,
                        state,
                        &occurrence,
                        while_body.body,
                        OccurrenceStep::Iteration(iteration),
                        decisions,
                        commands,
                    )?;
                    if let Some(own) = state.instance_mut(&occurrence) {
                        if let InstanceKind::Iterate(iterate) = &mut own.kind {
                            iterate.active.push(iteration);
                        }
                    }
                } else {
                    publish_while_export(plan, state, &occurrence, &while_body.carry)?;
                    return Ok(finish_with(state, &occurrence, TerminalOutcome::Succeeded));
                }
                return Ok(true);
            }
            Ok(false)
        }
    }
}

/// Applies each newly terminal body once, in ascending iteration index.
///
/// A later microstep must not scan historical retired children and re-apply
/// their outputs. String occurrence-key order is not the ordinal order
/// (v6 §22.8, §24.21).
fn retire_finished_iterations(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
) -> Result<(), ReducerError> {
    let retired = state
        .instance(occurrence)
        .and_then(|own| match &own.kind {
            InstanceKind::Iterate(iterate) => Some(iterate.retired.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let mut finished = state
        .instances
        .values()
        .filter_map(|candidate| {
            if candidate.parent.as_ref() != Some(occurrence)
                || candidate.lifecycle != LifecyclePhase::Terminal
            {
                return None;
            }
            let OccurrenceStep::Iteration(index) =
                candidate.occurrence.path.steps().last().copied()?
            else {
                return None;
            };
            if retired.contains(&index) {
                return None;
            }
            Some((index, candidate.occurrence.clone()))
        })
        .collect::<Vec<_>>();
    finished.sort_by_key(|(index, _)| *index);
    for (index, body_occurrence) in finished {
        evolve_loop_carry(plan, state, occurrence, &body_occurrence)?;
        let cause = state
            .instance(&body_occurrence)
            .and_then(|own| own.latched_forward_outcome)
            .filter(|outcome| *outcome != TerminalOutcome::Succeeded);
        if let Some(own) = state.instance_mut(occurrence) {
            if let InstanceKind::Iterate(iterate) = &mut own.kind {
                if !iterate.retired.contains(&index) {
                    iterate.retired.push(index);
                }
                if cause.is_some() && iterate.failure_latched.is_none() {
                    iterate.failure_latched = cause;
                }
            }
        }
    }
    Ok(())
}

/// Binds each carry slot from its initial expression once. A guard that reads
/// carry must see this binding; a later body output replaces it.
fn seed_unbound_carry(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    carry: &[af_ir::LoopCarryBinding],
) -> Result<(), ReducerError> {
    for binding in carry {
        if state.lookup_value(occurrence, binding.slot.raw()).is_some() {
            continue;
        }
        let value = eval::evaluate(plan, state, occurrence, binding.initial)?;
        state.bind_value(occurrence, binding.slot.raw(), value);
    }
    Ok(())
}

/// Copies the final carry into a declared Iterate output and onto ancestors.
/// A later sequence sibling reads that export, not the carry slot. A plan
/// with no iterate outputs is unchanged, so older while plans keep their
/// previous bindings.
fn publish_while_export(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    carry: &[af_ir::LoopCarryBinding],
) -> Result<(), ReducerError> {
    let Some(definition) = plan.computation(occurrence.plan_op) else {
        return Ok(());
    };
    let Some(output) = definition
        .outputs
        .iter()
        .find(|port| port.port_no.raw() == 1)
    else {
        return Ok(());
    };
    let Some(binding) = carry.first() else {
        return Ok(());
    };
    let Some(value) = state.lookup_value(occurrence, binding.slot.raw()) else {
        return Ok(());
    };
    state.bind_value(occurrence, output.value_slot.raw(), value.clone());
    let mut cursor = state
        .instance(occurrence)
        .and_then(|instance| instance.parent.clone());
    while let Some(ancestor) = cursor {
        cursor = state
            .instance(&ancestor)
            .and_then(|instance| instance.parent.clone());
        state.bind_value(&ancestor, output.value_slot.raw(), value.clone());
    }
    Ok(())
}

/// Carries a finished loop-body iteration: evolves carry slots and removes
/// the active index. Called from child-completion application.
pub(crate) fn evolve_loop_carry(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    loop_occurrence: &ComputationOccurrence,
    body_occurrence: &ComputationOccurrence,
) -> Result<(), ReducerError> {
    let ComputationBody::Iterate(loop_body) = plan.body(loop_occurrence.plan_op)? else {
        return Ok(());
    };
    let carry = match loop_body {
        af_ir::IterateBody::Foreach(foreach) => &foreach.carry,
        af_ir::IterateBody::While(while_body) => &while_body.carry,
    };
    for binding in carry {
        if let Some(value) =
            child_output_value(plan, state, body_occurrence, binding.body_output_port)
        {
            state.bind_value(loop_occurrence, binding.slot.raw(), value);
        }
    }
    // Retire exactly this body's iteration index. The body occurrence's last
    // path step is the authoritative identity of the iteration it ran.
    let Some(OccurrenceStep::Iteration(index)) = body_occurrence.path.steps().last().copied()
    else {
        return Ok(());
    };
    if let Some(own) = state.instance_mut(loop_occurrence) {
        if let InstanceKind::Iterate(iterate) = &mut own.kind {
            iterate.active.retain(|active| *active != index);
        }
    }
    Ok(())
}

fn retry_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    retry: &RetryState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Retry(body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    let budget = u32::try_from(body.delays.len())
        .unwrap_or(u32::MAX)
        .saturating_add(1);
    // Cancel before the first occurrence starts no business occurrence.
    if retry.occurrences_started == 0 && instance.cancel_requested {
        return Ok(finish_with(state, &occurrence, TerminalOutcome::Cancelled));
    }
    // Entry: create occurrence 1 (increasing ordinal, v6 §22.8).
    if retry.occurrences_started == 0 {
        create_child(
            plan,
            state,
            &occurrence,
            body.child,
            OccurrenceStep::Occurrence(1),
            decisions,
            commands,
        )?;
        if let Some(own) = state.instance_mut(&occurrence) {
            if let InstanceKind::Retry(retry) = &mut own.kind {
                retry.occurrences_started = 1;
            }
        }
        return Ok(true);
    }
    let current = child_occurrence_for(&occurrence, body.child, retry.occurrences_started);
    let Some(current_instance) = state.instance(&current) else {
        return Ok(false);
    };
    if current_instance.lifecycle != LifecyclePhase::Terminal {
        return Ok(false);
    }
    let outcome = current_instance
        .latched_forward_outcome
        .ok_or_else(|| ReducerError::FailClosed("terminal retry child without outcome".into()))?;
    if outcome == TerminalOutcome::Succeeded {
        return Ok(finish_with(state, &occurrence, outcome));
    }
    // Cancellation stops the occurrence chain. It is not a retryable failure
    // and does not become a catchable pin (v6 §24.21).
    if outcome == TerminalOutcome::Cancelled || instance.cancel_requested {
        return Ok(finish_with(state, &occurrence, TerminalOutcome::Cancelled));
    }
    if retry.awaiting_timer {
        return Ok(false);
    }
    if retry.occurrences_started >= budget {
        // Budget is exactly 1 + len(delays). Check it before creating another
        // occurrence, including the timer-released path (retry.inv.occurrence-budget).
        return Ok(finish_retry_occurrence(
            state,
            &occurrence,
            &current,
            outcome,
        ));
    }
    if retry.decision_made {
        // The decision for this occurrence was already computed; the next
        // occurrence starts when the backoff timer released above.
        start_next_occurrence(
            plan,
            state,
            &occurrence,
            body.child,
            retry.occurrences_started,
            decisions,
            commands,
        )?;
        return Ok(true);
    }
    // Mandatory recovery must be closed before the next occurrence
    // (v6 §24.21). REFERENCE-INTERPRETATION: recovery is open exactly when
    // the failed subtree left an invocation in recovery_blocked.
    if recovery_open(state, &current) {
        return Ok(false);
    }
    decisions.push(InternalDecisionProposal::new(
        "ComputationRetryDecision",
        EventPayload::RetryDecision {
            occurrence: occurrence.clone(),
            proceed: true,
        },
    )?);
    // REFERENCE-INTERPRETATION: a zero delay retries immediately and
    // creates no Timer (v6 §22.4); a positive delay is armed through the
    // kernel ScheduleTimer command and waits for its TimerFired fact.
    let delay_index = usize::try_from(retry.occurrences_started)
        .unwrap_or(0)
        .saturating_sub(1);
    let delay = body.delays[delay_index];
    if delay.as_micros() == 0 {
        start_next_occurrence(
            plan,
            state,
            &occurrence,
            body.child,
            retry.occurrences_started,
            decisions,
            commands,
        )?;
    } else {
        let slot = format!(
            "{}/retry-timer.{}",
            occurrence.key(),
            retry.occurrences_started
        );
        commands.push(RuntimeCommandIntent::new(
            "ScheduleTimer",
            slot.clone(),
            CommandPayload::ScheduleTimer { timer_slot: slot },
        )?);
        if let Some(own) = state.instance_mut(&occurrence) {
            if let InstanceKind::Retry(retry) = &mut own.kind {
                retry.awaiting_timer = true;
                retry.decision_made = true;
            }
        }
    }
    // A zero delay already started the next occurrence and cleared
    // decision_made. Setting it true again made the following failure skip
    // the budget check and create an unbudgeted occurrence.
    Ok(true)
}

/// Latches RETRY with the last occurrence outcome. A `Failed` outcome copies
/// that occurrence's failure pin and nothing else, so a direct HANDLE can
/// match it. Success, cancellation and timeout do not become a catchable pin.
/// A failed occurrence with no pin stays unpinned (unknown is not catchable).
fn finish_retry_occurrence(
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    child: &ComputationOccurrence,
    outcome: TerminalOutcome,
) -> bool {
    let failure = (outcome == TerminalOutcome::Failed)
        .then(|| {
            state
                .instance(child)
                .and_then(|own| own.failure_type.clone())
        })
        .flatten();
    let progressed = finish_with(state, occurrence, outcome);
    if outcome == TerminalOutcome::Failed {
        if let Some(own) = state.instance_mut(occurrence) {
            own.failure_type = failure;
        }
    }
    progressed
}

fn start_next_occurrence(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    child: ComputationId,
    started: u32,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<(), ReducerError> {
    create_child(
        plan,
        state,
        occurrence,
        child,
        OccurrenceStep::Occurrence(started + 1),
        decisions,
        commands,
    )?;
    if let Some(own) = state.instance_mut(occurrence) {
        if let InstanceKind::Retry(retry) = &mut own.kind {
            retry.occurrences_started = started + 1;
            retry.awaiting_timer = false;
            retry.decision_made = false;
        }
    }
    Ok(())
}

fn child_occurrence_for(
    parent: &ComputationOccurrence,
    child_op: ComputationId,
    ordinal: u32,
) -> ComputationOccurrence {
    parent.child_of(child_op, OccurrenceStep::Occurrence(ordinal))
}

fn timeout_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    timeout: &TimeoutState,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Timeout(body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    let child = child_op_occurrence(&occurrence, body.child);
    let child_terminal = state
        .instance(&child)
        .is_some_and(|own| own.lifecycle == LifecyclePhase::Terminal);
    // Timer won: wait for child closure (v6 §22.4), then terminal TimedOut.
    if timeout.timer_won {
        if child_terminal {
            return Ok(finish_with(state, &occurrence, TerminalOutcome::TimedOut));
        }
        return Ok(false);
    }
    if !state.instances.contains_key(&child.key()) {
        // Entry: arm the timer and start the child; both race in canonical
        // Journal order (v6 §22.4).
        commands.push(RuntimeCommandIntent::new(
            "ScheduleTimer",
            timeout.timer_slot.clone(),
            CommandPayload::ScheduleTimer {
                timer_slot: timeout.timer_slot.clone(),
            },
        )?);
        create_child(
            plan,
            state,
            &occurrence,
            body.child,
            OccurrenceStep::Branch(0),
            &mut Vec::new(),
            commands,
        )?;
        return Ok(true);
    }
    if child_terminal {
        // Child won: cancel the timer, latch the child outcome. The cancel
        // command has its OWN CommandSlotKey (distinct CommandId per v6
        // §24.10); the P5 handler normalizes the `/cancel` suffix onto the
        // single timer target (v6 §24.11).
        commands.push(RuntimeCommandIntent::new(
            "CancelTimer",
            format!("{}/cancel", timeout.timer_slot),
            CommandPayload::CancelTimer {
                timer_slot: timeout.timer_slot.clone(),
            },
        )?);
        let outcome = state
            .instance(&child)
            .and_then(|own| own.latched_forward_outcome)
            .unwrap_or(TerminalOutcome::Failed);
        return Ok(finish_with(state, &occurrence, outcome));
    }
    Ok(false)
}

fn child_op_occurrence(
    parent: &ComputationOccurrence,
    child: ComputationId,
) -> ComputationOccurrence {
    parent.child_of(child, OccurrenceStep::Branch(0))
}

fn handle_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    handle: &crate::state::HandleState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::Handle(body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    if let Some(handler_occurrence) = handle.handler_occurrence.clone() {
        // The handler's outcome defines the protected forward outcome
        // (v6 §24.21); the protected child stays closed meanwhile.
        if state
            .instance(&handler_occurrence)
            .is_some_and(|own| own.lifecycle == LifecyclePhase::Terminal)
        {
            let outcome = state
                .instance(&handler_occurrence)
                .and_then(|own| own.latched_forward_outcome)
                .ok_or_else(|| {
                    ReducerError::FailClosed("terminal handler without outcome".into())
                })?;
            return Ok(finish_with(state, &occurrence, outcome));
        }
        return Ok(false);
    }
    let Some(child_instance) = state.instance(&child_op_occurrence(&occurrence, body.child)) else {
        // Entry: create the protected child.
        create_child(
            plan,
            state,
            &occurrence,
            body.child,
            OccurrenceStep::Branch(0),
            decisions,
            commands,
        )?;
        return Ok(true);
    };
    if child_instance.lifecycle != LifecyclePhase::Terminal {
        return Ok(false);
    }
    let outcome = child_instance
        .latched_forward_outcome
        .ok_or_else(|| ReducerError::FailClosed("terminal handle child without outcome".into()))?;
    match outcome {
        // Success passes through; parent Cancelled is never caught by a
        // clause (v6 §22.4, §24.21 — there is no cancelled matcher case).
        TerminalOutcome::Succeeded | TerminalOutcome::Cancelled => {
            Ok(finish_with(state, &occurrence, outcome))
        }
        TerminalOutcome::Failed | TerminalOutcome::TimedOut => {
            // Clause matching is a pure function of the child's terminal
            // condition (v6 §22.4), matched in HandlerOrdinal order.
            let failure = child_instance.failure_type.as_deref();
            for clause in &body.clauses {
                let matched = match &clause.matcher {
                    af_ir::HandleMatch::TimedOut(()) => outcome == TerminalOutcome::TimedOut,
                    af_ir::HandleMatch::Failure(match_spec) => {
                        // REFERENCE-INTERPRETATION: failure evidence carries
                        // its pinned schema identity as a string; matching
                        // compares the exact pinned schema coordinates.
                        outcome == TerminalOutcome::Failed
                            && failure.is_some_and(|failure| {
                                let parsed = parse_failure_ref(failure);
                                parsed.specification_id == match_spec.failure_type.specification_id
                                    && parsed.type_name == match_spec.failure_type.type_name
                            })
                    }
                };
                if matched {
                    let handler_occurrence = create_child(
                        plan,
                        state,
                        &occurrence,
                        clause.handler,
                        OccurrenceStep::Branch(clause.ordinal.raw()),
                        decisions,
                        commands,
                    )?;
                    if let Some(own) = state.instance_mut(&occurrence) {
                        if let InstanceKind::Handle(handle) = &mut own.kind {
                            handle.matched = Some(clause.ordinal.raw());
                            handle.handler_occurrence = Some(handler_occurrence);
                        }
                    }
                    return Ok(true);
                }
            }
            // No clause matched: the child outcome propagates.
            Ok(finish_with(state, &occurrence, outcome))
        }
    }
}

fn parse_failure_ref(identity: &str) -> af_semantic::TypeSchemaRef {
    // REFERENCE-INTERPRETATION: the reference carries failure pins as
    // `<specification_id>/<type_name>` strings; split on the last '/'.
    let (specification, type_name) = match identity.rsplit_once('/') {
        Some((specification, type_name)) => (specification.to_owned(), type_name.to_owned()),
        None => (identity.to_owned(), String::new()),
    };
    af_semantic::TypeSchemaRef {
        specification_id: specification,
        type_name,
        schema_digest: af_semantic::DigestRefValue {
            algorithm: String::new(),
            domain: String::new(),
            hex: String::new(),
        },
    }
}

fn scope_like_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    decisions: &mut Vec<InternalDecisionProposal>,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let child = match plan.body(occurrence.plan_op)? {
        ComputationBody::Scope(body) => body.child,
        ComputationBody::CompensationScope(body) => body.child,
        _ => return Ok(false),
    };
    let child_occurrence = child_op_occurrence(&occurrence, child);
    if !state.instances.contains_key(&child_occurrence.key()) {
        create_child(
            plan,
            state,
            &occurrence,
            child,
            OccurrenceStep::Branch(0),
            decisions,
            commands,
        )?;
        return Ok(true);
    }
    let child_terminal = state
        .instance(&child_occurrence)
        .is_some_and(|own| own.lifecycle == LifecyclePhase::Terminal);
    if child_terminal {
        let outcome = state
            .instance(&child_occurrence)
            .and_then(|own| own.latched_forward_outcome)
            .ok_or_else(|| {
                ReducerError::FailClosed("terminal scope child without outcome".into())
            })?;
        return Ok(finish_with(state, &occurrence, outcome));
    }
    Ok(false)
}

#[allow(clippy::too_many_lines)]
fn compensation_transition(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    instance: &ComputationInstanceState,
    compensation: &CompensationState,
) -> Result<bool, ReducerError> {
    let occurrence = instance.occurrence.clone();
    let ComputationBody::CompensationScope(body) = plan.body(occurrence.plan_op)? else {
        return Ok(false);
    };
    let child = child_op_occurrence(&occurrence, body.child);
    match compensation.phase {
        CompensationPhase::Forward => {
            if !state.instances.contains_key(&child.key()) {
                create_child(
                    plan,
                    state,
                    &occurrence,
                    body.child,
                    OccurrenceStep::Branch(0),
                    &mut Vec::new(),
                    &mut Vec::new(),
                )?;
                return Ok(true);
            }
            let child_terminal = state
                .instance(&child)
                .is_some_and(|own| own.lifecycle == LifecyclePhase::Terminal);
            if !child_terminal {
                return Ok(false);
            }
            // The forward phase closed: latch the forward outcome (it is
            // never rewritten) and open the compensation ledger from the
            // APPLIED forward effects, in commit order (v6 §22.8 reverses it
            // at execution time).
            let outcome = state
                .instance(&child)
                .and_then(|own| own.latched_forward_outcome)
                .ok_or_else(|| {
                    ReducerError::FailClosed("terminal compensation child without outcome".into())
                })?;
            let ledger = state
                .effects
                .iter()
                .filter(|entry| !entry.compensation_closed)
                .map(|entry| CompensationEntry {
                    commit_seq: entry.commit_seq,
                    effect_id: entry.effect_id.clone(),
                    needs_reconciliation: matches!(
                        entry.state,
                        EffectReceiptState::StillUnknown | EffectReceiptState::PartiallyApplied
                    ),
                    closed: false,
                })
                .collect::<Vec<_>>();
            let phase = if outcome == TerminalOutcome::Succeeded && ledger.is_empty() {
                return Ok(finish_with(state, &occurrence, outcome));
            } else if ledger.iter().any(|entry| entry.needs_reconciliation) {
                CompensationPhase::RecoveryBlocked
            } else {
                CompensationPhase::Compensating
            };
            if let Some(own) = state.instance_mut(&occurrence) {
                if let InstanceKind::CompensationScope(compensation) = &mut own.kind {
                    compensation.forward_outcome = Some(outcome);
                    compensation.ledger = ledger;
                    compensation.phase = phase;
                }
                own.latched_forward_outcome = Some(outcome);
                own.lifecycle = LifecyclePhase::Completing;
            }
            Ok(true)
        }
        CompensationPhase::StoppingForward | CompensationPhase::RecoveryBlocked => Ok(false),
        CompensationPhase::Compensating => {
            // The earliest-unclosed entry in reverse commit order must close
            // before later ones proceed (v6 §22.8 reverse order).
            let mut entries: Vec<usize> = compensation
                .ledger
                .iter()
                .enumerate()
                .filter(|(_, entry)| !entry.closed)
                .map(|(index, _)| index)
                .collect();
            entries.sort_by(|left, right| {
                compensation.ledger[*right]
                    .commit_seq
                    .cmp(&compensation.ledger[*left].commit_seq)
            });
            let Some(first) = entries.first() else {
                // All compensations and reconciliations closed; the original
                // forward outcome is preserved (v6 §24.21).
                let outcome = compensation.forward_outcome.ok_or_else(|| {
                    ReducerError::FailClosed("compensation without forward outcome".into())
                })?;
                return Ok(finish_with(state, &occurrence, outcome));
            };
            let entry = &compensation.ledger[*first];
            if entry.needs_reconciliation {
                // UNKNOWN/PARTIALLY_APPLIED block until reconciliation
                // closes; blind compensation is forbidden (v6 §24.21).
                return Ok(false);
            }
            Ok(false)
        }
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn active_child_count(state: &ReferenceSemanticState, occurrence: &ComputationOccurrence) -> usize {
    state
        .instances
        .values()
        .filter(|instance| {
            instance.parent.as_ref() == Some(occurrence)
                && instance.lifecycle != LifecyclePhase::Terminal
        })
        .count()
}

fn first_canonical_non_success(
    state: &ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
) -> Option<TerminalOutcome> {
    state
        .instances
        .values()
        .filter(|instance| {
            instance.parent.as_ref() == Some(occurrence)
                && instance.lifecycle == LifecyclePhase::Terminal
                && instance.latched_forward_outcome != Some(TerminalOutcome::Succeeded)
        })
        .min_by_key(|instance| instance.created_seq)
        .and_then(|instance| instance.latched_forward_outcome)
}

fn recovery_open(state: &ReferenceSemanticState, occurrence: &ComputationOccurrence) -> bool {
    state.instances.values().any(|instance| {
        instance.occurrence.path.key().starts_with(&occurrence.path.key())
            && matches!(&instance.kind, InstanceKind::Invoke(invocation) if invocation.phase == InvocationPhase::RecoveryBlocked)
    })
}

fn request_child_cancellation(
    state: &mut ReferenceSemanticState,
    child: &ComputationOccurrence,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<(), ReducerError> {
    let Some(own) = state.instance_mut(child) else {
        return Ok(());
    };
    own.cancel_requested = true;
    match &mut own.kind {
        InstanceKind::Invoke(invocation) => {
            let command = invocation
                .attempts
                .iter_mut()
                .rev()
                .find(|(_, phase)| {
                    *phase == AttemptPhase::Started || *phase == AttemptPhase::ScheduleRequested
                })
                .map(|(ordinal, phase)| {
                    *phase = AttemptPhase::CancelRequested;
                    *ordinal
                });
            if let Some(attempt) = command {
                commands.push(RuntimeCommandIntent::new(
                    "CancelTaskAttempt",
                    format!("{}/attempt.{attempt}/cancel", child.key()),
                    CommandPayload::CancelTaskAttempt {
                        occurrence: child.clone(),
                        attempt,
                    },
                )?);
            } else {
                // No attempt was ever scheduled: cancellation is purely
                // semantic (cancel-before-start), so the leaf closes as
                // Cancelled without a kernel command.
                invocation.phase = InvocationPhase::Terminal;
                own.latched_forward_outcome = Some(TerminalOutcome::Cancelled);
                own.lifecycle = LifecyclePhase::Terminal;
            }
        }
        InstanceKind::CallSubflow(subflow) => {
            if subflow.phase == ChildPhase::Started {
                subflow.phase = ChildPhase::CancelRequested;
                commands.push(RuntimeCommandIntent::new(
                    "CancelChildExecution",
                    format!("{}/child/cancel", child.key()),
                    CommandPayload::CancelChildExecution {
                        occurrence: child.clone(),
                    },
                )?);
            }
        }
        InstanceKind::Await(await_state) => {
            if await_state.armed {
                commands.push(RuntimeCommandIntent::new(
                    "CancelWait",
                    format!("{}/wait/cancel", child.key()),
                    CommandPayload::CancelWait {
                        occurrence: child.clone(),
                    },
                )?);
            }
        }
        InstanceKind::Timeout(timeout) => {
            commands.push(RuntimeCommandIntent::new(
                "CancelTimer",
                format!("{}/cancel", timeout.timer_slot),
                CommandPayload::CancelTimer {
                    timer_slot: timeout.timer_slot.clone(),
                },
            )?);
        }
        _ => {}
    }
    Ok(())
}

fn cancellation_sweep(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    commands: &mut Vec<RuntimeCommandIntent>,
) -> Result<bool, ReducerError> {
    let _ = plan;
    let mut acted = false;
    let keys: Vec<String> = state.instances.keys().cloned().collect();
    for key in keys {
        let Some(instance) = state.instances.get(&key).cloned() else {
            continue;
        };
        if instance.cancel_requested || instance.lifecycle == LifecyclePhase::Terminal {
            continue;
        }
        request_child_cancellation(state, &instance.occurrence, commands)?;
        acted = true;
    }
    Ok(acted)
}

/// The output-port value of a completed child occurrence (through its
/// `port_no → value_slot` bindings).
#[must_use]
pub fn child_output_value(
    plan: &ReferencePlanInput<'_, '_>,
    state: &ReferenceSemanticState,
    child: &ComputationOccurrence,
    port: af_ir::PortNo,
) -> Option<Value> {
    let def = plan.computation(child.plan_op)?;
    let binding = def.outputs.iter().find(|output| output.port_no == port)?;
    state.lookup_value(child, binding.value_slot.raw())
}

// ---------------------------------------------------------------------------
// Accepted-event application (the Reducer's event side)
// ---------------------------------------------------------------------------

/// Validates and applies one accepted canonical fact (v6 §24.5/§24.6):
/// family membership, payload/type agreement, journal_seq continuity,
/// EventKey conflict detection — then the semantic mutation. Decision
/// events are recorded for replay verification and are **never** applied as
/// semantic instructions (v6 §24.6).
fn apply_event(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    commands: &mut Vec<RuntimeCommandIntent>,
    event: &ReferenceEvent,
) -> Result<(), ReducerError> {
    if !JOURNAL_EVENT_FAMILY.contains(&event.event_type) {
        return Err(ReducerError::UnknownEventType(event.event_type.to_owned()));
    }
    if event.payload.event_type() != event.event_type {
        return Err(ReducerError::EventPayloadMismatch(format!(
            "declared type {} does not match payload type {}",
            event.event_type,
            event.payload.event_type()
        )));
    }
    if event.journal_seq != state.journal_head_seq + 1 {
        return Err(ReducerError::JournalSeqViolation(format!(
            "expected seq {}, got {} (head - processed must stay in {{0,1}})",
            state.journal_head_seq + 1,
            event.journal_seq
        )));
    }
    if let Some(first_seq) = state.processed_keys.get(&event.event_key) {
        return Err(ReducerError::EventKeyConflict(format!(
            "key {} was already accepted at seq {first_seq}",
            event.event_key
        )));
    }
    state.journal_head_seq = event.journal_seq;
    state
        .processed_keys
        .insert(event.event_key.clone(), event.journal_seq);

    match &event.payload {
        // Accepted facts with no frozen semantic effect on the control
        // path: RunStarted is implicit (seq 1), pause/resume only gate new
        // stimuli (their execution effect is not a frozen machine field),
        // MigrationApplied semantics need the epoch/manifest machine fields,
        // and a resolved runtime obligation is runtime-stage evidence.
        EventPayload::RunStarted
        | EventPayload::RunPauseRequested
        | EventPayload::RunResumeRequested
        | EventPayload::MigrationApplied
        | EventPayload::ObligationResolved { .. } => Ok(()),
        EventPayload::RunCancelRequested => {
            state.cancel_requested = true;
            Ok(())
        }
        // Effect receipts and reconciliation belong to the effect adapter
        // protocol; the reference only records their facts.
        EventPayload::InvocationPreparationOutcome { occurrence, ready } => {
            let Some(own) = state.instance_mut(occurrence) else {
                return Err(ReducerError::FailClosed(format!(
                    "preparation for unknown occurrence {}",
                    occurrence.key()
                )));
            };
            let InstanceKind::Invoke(invocation) = &mut own.kind else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "preparation outcome for non-invocation {}",
                    occurrence.key()
                )));
            };
            if invocation.phase != InvocationPhase::Preparing {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "preparation outcome while phase is not preparing ({})",
                    occurrence.key()
                )));
            }
            invocation.phase = if *ready {
                InvocationPhase::Ready
            } else {
                // Preparation refused: the invocation fails (reference).
                own.latched_forward_outcome = Some(TerminalOutcome::Failed);
                own.lifecycle = LifecyclePhase::Terminal;
                InvocationPhase::Terminal
            };
            Ok(())
        }
        EventPayload::TaskAttemptStarted {
            occurrence,
            attempt,
        } => {
            let Some(own) = state.instance_mut(occurrence) else {
                return Err(ReducerError::FailClosed(format!(
                    "attempt start for unknown occurrence {}",
                    occurrence.key()
                )));
            };
            let InstanceKind::Invoke(invocation) = &mut own.kind else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "attempt start for non-invocation {}",
                    occurrence.key()
                )));
            };
            match invocation
                .attempts
                .iter_mut()
                .find(|(ordinal, _)| ordinal == attempt)
            {
                Some((_, phase)) if *phase == AttemptPhase::ScheduleRequested => {
                    *phase = AttemptPhase::Started;
                    Ok(())
                }
                _ => Err(ReducerError::EventPayloadMismatch(format!(
                    "attempt {attempt} is not in schedule_requested for {}",
                    occurrence.key()
                ))),
            }
        }
        EventPayload::TaskAttemptOutcome {
            occurrence,
            attempt,
            outcome,
            output,
            failure,
        } => {
            let Some(own) = state.instance_mut(occurrence) else {
                return Err(ReducerError::FailClosed(format!(
                    "attempt outcome for unknown occurrence {}",
                    occurrence.key()
                )));
            };
            let InstanceKind::Invoke(invocation) = &mut own.kind else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "attempt outcome for non-invocation {}",
                    occurrence.key()
                )));
            };
            let Some((_, phase)) = invocation
                .attempts
                .iter_mut()
                .find(|(ordinal, _)| ordinal == attempt)
            else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "unknown attempt {attempt} for {}",
                    occurrence.key()
                )));
            };
            // A Started attempt completes normally; a CancelRequested
            // attempt closes through the same canonical path when the
            // worker's cooperative terminal outcome arrives (v6 §22.4:
            // cancellation waits for owned children to close; an
            // outstanding cancel notice cannot strand an attempt). Stale
            // *generation* outcomes are rejected separately, at the worker
            // protocol gate (v6 §22.9).
            if *phase != AttemptPhase::Started && *phase != AttemptPhase::CancelRequested {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "attempt {attempt} is not started for {}",
                    occurrence.key()
                )));
            }
            *phase = AttemptPhase::Terminal;
            invocation.phase = InvocationPhase::Terminal;
            if let Some(output) = output {
                bind_invocation_outputs(plan, state, occurrence, output)?;
            }
            let own = state
                .instance_mut(occurrence)
                .ok_or_else(|| ReducerError::FailClosed("occurrence vanished".into()))?;
            own.latched_forward_outcome = Some(*outcome);
            own.failure_type.clone_from(failure);
            own.lifecycle = LifecyclePhase::Terminal;
            Ok(())
        }
        EventPayload::TaskAttemptLost {
            occurrence,
            attempt,
        } => {
            let Some(own) = state.instance_mut(occurrence) else {
                return Err(ReducerError::FailClosed(format!(
                    "attempt loss for unknown occurrence {}",
                    occurrence.key()
                )));
            };
            let InstanceKind::Invoke(invocation) = &mut own.kind else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "attempt loss for non-invocation {}",
                    occurrence.key()
                )));
            };
            let Some((_, phase)) = invocation
                .attempts
                .iter_mut()
                .find(|(ordinal, _)| ordinal == attempt)
            else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "unknown attempt {attempt} for {}",
                    occurrence.key()
                )));
            };
            if *phase != AttemptPhase::Started {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "only a started attempt can be lost ({attempt} for {})",
                    occurrence.key()
                )));
            }
            // The same Attempt is never transparently re-run (v6 §24.12).
            *phase = AttemptPhase::Terminal;
            invocation.phase = InvocationPhase::RecoveryBlocked;
            invocation.recovery_pending_attempt = Some(*attempt);
            Ok(())
        }
        EventPayload::EffectReceiptRecorded {
            effect_id,
            state: receipt_state,
            compensation_for_seq,
        } => {
            if let Some(commit_seq) = compensation_for_seq {
                close_compensation(state, *commit_seq, effect_id, event.journal_seq)
            } else {
                state.effects.push(EffectLedgerEntry {
                    commit_seq: event.journal_seq,
                    effect_id: effect_id.clone(),
                    state: *receipt_state,
                    compensation_closed: false,
                });
                Ok(())
            }
        }
        EventPayload::EffectReconciliationResolved {
            effect_id,
            state: resolved_state,
        } => {
            let Some(entry) = state
                .effects
                .iter_mut()
                .find(|entry| &entry.effect_id == effect_id)
            else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "reconciliation for unknown effect {effect_id}"
                )));
            };
            entry.state = *resolved_state;
            Ok(())
        }
        EventPayload::SignalAccepted { correlation } => {
            // Mailbox ordered by journal_seq; CancelWait never deletes a
            // signal (v6 §24.9).
            state.mailbox.push(MailboxSignal {
                event_key: event.event_key.clone(),
                journal_seq: event.journal_seq,
                correlation: correlation.clone(),
                consumed: false,
            });
            Ok(())
        }
        EventPayload::TimerFired { timer_slot } => {
            // TIMEOUT winner by canonical Journal order: a timer that fires
            // while its child is active wins; a late TimerFired after the
            // child closed has no semantic effect (v6 §24.9).
            let mut winners: Vec<ComputationOccurrence> = Vec::new();
            let mut losers: Vec<ComputationOccurrence> = Vec::new();
            for instance in state.instances.values() {
                let InstanceKind::Timeout(timeout) = &instance.kind else {
                    continue;
                };
                if &timeout.timer_slot != timer_slot || timeout.timer_won {
                    continue;
                }
                let child_active = state.instances.values().any(|candidate| {
                    candidate.parent.as_ref() == Some(&instance.occurrence)
                        && candidate.lifecycle != LifecyclePhase::Terminal
                });
                if child_active {
                    winners.push(instance.occurrence.clone());
                    losers.extend(
                        state
                            .instances
                            .values()
                            .filter(|candidate| {
                                candidate.parent.as_ref() == Some(&instance.occurrence)
                            })
                            .map(|candidate| candidate.occurrence.clone()),
                    );
                }
            }
            if !winners.is_empty() {
                for winner in &winners {
                    if let Some(own) = state.instance_mut(winner) {
                        if let InstanceKind::Timeout(timeout) = &mut own.kind {
                            timeout.timer_won = true;
                        }
                        own.latched_forward_outcome = Some(TerminalOutcome::TimedOut);
                        own.lifecycle = LifecyclePhase::Completing;
                    }
                }
                for loser in &losers {
                    // Timer win: cooperative cancellation of the active child
                    // must emit the cancel commands (v6 §22.4 "timer wins,
                    // cancel child"); the commands join this turn's outbox.
                    request_child_cancellation(state, loser, commands)?;
                }
                return Ok(());
            }
            // Retry backoff release.
            for instance in state.instances.values_mut() {
                let InstanceKind::Retry(retry) = &mut instance.kind else {
                    continue;
                };
                if retry.awaiting_timer
                    && timer_slot.ends_with(&format!("/retry-timer.{}", retry.occurrences_started))
                {
                    retry.awaiting_timer = false;
                }
            }
            Ok(())
        }
        EventPayload::ChildStarted { child_run } => {
            // Only the ChildExecutionStarted journal fact enters started
            // (v6 §24.9); an ACK is not representable as an event at all.
            let Some(own) = state
                .instances
                .values_mut()
                .find(|instance| matches!(&instance.kind, InstanceKind::CallSubflow(subflow) if subflow.phase == ChildPhase::StartRequested && subflow.requested_slot == *child_run))
            else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "child start for no matching start_requested subflow (slot {child_run})"
                )));
            };
            if let InstanceKind::CallSubflow(subflow) = &mut own.kind {
                subflow.phase = ChildPhase::Started;
                subflow.child_run = Some(child_run.clone());
            }
            Ok(())
        }
        EventPayload::ChildTerminal {
            child_run,
            outcome,
            output,
        } => {
            let target = state
                .instances
                .values()
                .find(|instance| matches!(&instance.kind, InstanceKind::CallSubflow(subflow) if subflow.child_run.as_deref() == Some(child_run.as_str())))
                .map(|instance| instance.occurrence.clone());
            let Some(occurrence) = target else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "child terminal for unknown child run {child_run}"
                )));
            };
            {
                let own = state
                    .instance(&occurrence)
                    .ok_or_else(|| ReducerError::FailClosed("child occurrence vanished".into()))?;
                let InstanceKind::CallSubflow(subflow) = &own.kind else {
                    return Err(ReducerError::EventPayloadMismatch(
                        "child terminal for non-subflow".into(),
                    ));
                };
                if subflow.phase != ChildPhase::Started
                    && subflow.phase != ChildPhase::CancelRequested
                {
                    return Err(ReducerError::EventPayloadMismatch(format!(
                        "child terminal for a child that never started ({child_run})"
                    )));
                }
            }
            if let Some(output) = output {
                bind_invocation_outputs(plan, state, &occurrence, output)?;
            }
            let own = state
                .instance_mut(&occurrence)
                .ok_or_else(|| ReducerError::FailClosed("child occurrence vanished".into()))?;
            if let InstanceKind::CallSubflow(subflow) = &mut own.kind {
                subflow.phase = ChildPhase::Terminal;
            }
            own.latched_forward_outcome = Some(*outcome);
            own.lifecycle = LifecyclePhase::Terminal;
            Ok(())
        }
        EventPayload::SelectCaseChosen { .. }
        | EventPayload::RaceWinnerChosen { .. }
        | EventPayload::IterationGuardDecision { .. }
        | EventPayload::RetryDecision { .. }
        | EventPayload::AttemptRetryDecision { .. } => {
            // Replay verification input only: recorded decisions are never
            // semantic instructions (v6 §24.6). Exact comparison happens in
            // the replay driver.
            state.recorded_decisions.push(RecordedDecision {
                event_key: event.event_key.clone(),
                journal_seq: event.journal_seq,
                payload: event.payload.clone(),
            });
            Ok(())
        }
        EventPayload::ManualRecoveryResolution {
            occurrence,
            attempt,
            closed,
        } => {
            let Some(own) = state.instance_mut(occurrence) else {
                return Err(ReducerError::FailClosed(format!(
                    "manual recovery for unknown occurrence {}",
                    occurrence.key()
                )));
            };
            let InstanceKind::Invoke(invocation) = &mut own.kind else {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "manual recovery for non-invocation {}",
                    occurrence.key()
                )));
            };
            if !closed {
                return Err(ReducerError::FailClosed(
                    "a recovery resolution must close to proceed".into(),
                ));
            }
            if *attempt != invocation.recovery_closed_through + 1 {
                return Err(ReducerError::EventPayloadMismatch(format!(
                    "recovery resolution out of order (attempt {attempt})"
                )));
            }
            invocation.recovery_closed_through = *attempt;
            Ok(())
        }
    }
}

/// Copies a finished child's output ports onto the parent's declared ports.
/// Port numbers match; slot ids do not. This is the sequence output interface,
/// not a new opcode.
fn bind_control_outputs(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    parent: &ComputationOccurrence,
    child: &ComputationOccurrence,
) -> Result<(), ReducerError> {
    let Some(parent_def) = plan.computation(parent.plan_op) else {
        return Ok(());
    };
    let Some(child_def) = plan.computation(child.plan_op) else {
        return Ok(());
    };
    for binding in &parent_def.outputs {
        let Some(source) = child_def
            .outputs
            .iter()
            .find(|output| output.port_no == binding.port_no)
        else {
            continue;
        };
        let Some(value) = state.lookup_value(child, source.value_slot.raw()) else {
            continue;
        };
        state.bind_value(parent, binding.value_slot.raw(), value);
    }
    Ok(())
}

/// Binds an invocation's terminal output value onto its declared output
/// slots (single-output reference model; the frozen output-ref machinery is
/// v6 §22.9's durable refs, not materialized here).
fn bind_invocation_outputs(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    output: &Value,
) -> Result<(), ReducerError> {
    let Some(def) = plan.computation(occurrence.plan_op) else {
        return Err(ReducerError::UnresolvedPlanReference(format!(
            "computation {}",
            occurrence.plan_op.raw()
        )));
    };
    let mut ancestors = Vec::new();
    let mut cursor = state
        .instance(occurrence)
        .and_then(|instance| instance.parent.clone());
    while let Some(ancestor) = cursor {
        cursor = state
            .instance(&ancestor)
            .and_then(|instance| instance.parent.clone());
        ancestors.push(ancestor);
    }
    for binding in &def.outputs {
        // The producer occurrence owns the slot. Ancestors also receive it so a
        // dominating consumer can see it through the parent-chain walk. Slot
        // ids are document-unique; this does not merge a second value.
        state.bind_value(occurrence, binding.value_slot.raw(), output.clone());
        for ancestor in &ancestors {
            state.bind_value(ancestor, binding.value_slot.raw(), output.clone());
        }
    }
    Ok(())
}

/// Closes one compensation ledger entry. Guards the frozen rules: reverse
/// commit order, no compensation for unreconciled UNKNOWN/PARTIAL, no new
/// forward-ledger registration from a compensation receipt (v6 §22.10).
fn close_compensation(
    state: &mut ReferenceSemanticState,
    commit_seq: u64,
    effect_id: &str,
    receipt_seq: u64,
) -> Result<(), ReducerError> {
    let _ = receipt_seq;
    let Some(instance) = state
        .instances
        .values_mut()
        .find(|instance| matches!(&instance.kind, InstanceKind::CompensationScope(compensation) if compensation.ledger.iter().any(|entry| entry.commit_seq == commit_seq)))
    else {
        return Err(ReducerError::EventPayloadMismatch(format!(
            "compensation receipt for unknown forward commit seq {commit_seq}"
        )));
    };
    let InstanceKind::CompensationScope(compensation) = &mut instance.kind else {
        unreachable!("filtered above")
    };
    // Reverse order: the earliest-unclosed entry (by descending seq) must
    // be the one closing.
    let mut open: Vec<&CompensationEntry> = compensation
        .ledger
        .iter()
        .filter(|entry| !entry.closed)
        .collect();
    open.sort_by_key(|entry| std::cmp::Reverse(entry.commit_seq));
    let Some(next) = open.first() else {
        return Err(ReducerError::EventPayloadMismatch(
            "compensation receipt with no open compensation entries".into(),
        ));
    };
    if next.commit_seq != commit_seq {
        return Err(ReducerError::FailClosed(
            "compensation_receipt_out_of_reverse_commit_order".into(),
        ));
    }
    // The forward effect must be reconciled APPLIED before its compensation
    // closes (blind compensation forbidden, v6 §24.21).
    let forward = state
        .effects
        .iter()
        .find(|entry| entry.commit_seq == commit_seq && entry.effect_id == effect_id)
        .ok_or_else(|| {
            ReducerError::EventPayloadMismatch(format!(
                "compensation for unknown forward effect {effect_id}"
            ))
        })?;
    if matches!(
        forward.state,
        EffectReceiptState::StillUnknown | EffectReceiptState::PartiallyApplied
    ) {
        return Err(ReducerError::FailClosed(
            "blind_compensation_of_unreconciled_effect".into(),
        ));
    }
    let entry = compensation
        .ledger
        .iter_mut()
        .find(|entry| entry.commit_seq == commit_seq)
        .ok_or_else(|| ReducerError::FailClosed("compensation ledger lost entry".into()))?;
    entry.closed = true;
    if let Some(forward_entry) = state
        .effects
        .iter_mut()
        .find(|entry| entry.commit_seq == commit_seq && entry.effect_id == effect_id)
    {
        forward_entry.compensation_closed = true;
    }
    Ok(())
}
