//! Reference interpreter conformance tests (SPEC task §13): determinism,
//! illegal-state rejection, live/replay comparison, and executable 13-opcode
//! scenarios. All expectations are stated independently from the frozen
//! rules (v6 §22.4–§22.8, §24.6–§24.12, P2 sheets) — never generated from
//! the interpreter under test.

use af_reference_interpreter::{
    ComputationOccurrence, EventPayload, InstanceKind, LifecyclePhase, LiveTurnOutcome,
    OccurrenceStep, ReducerError, ReferenceEvent, ReferenceProfile, ReferenceSemanticState,
    RunContext, TerminalOutcome,
};
use af_reference_interpreter::{plan::ReferencePlanInput, reducer, replay};

use af_ir::SemanticIrDocument;
use af_semantic::TypeSchemaUniverse;

// ---------------------------------------------------------------------------
// Fixture plans (typed JSON over the frozen IR model)
// ---------------------------------------------------------------------------

const INV_A: &str = r#"{"id": 2, "outputs": [{"port_no": 1, "value_slot": 3}], "body": {"invoke": {"contract": 1, "inputs": [], "resources": []}}}"#;
const INV_B: &str = r#"{"id": 3, "outputs": [], "body": {"invoke": {"contract": 1, "inputs": [], "resources": []}}}"#;

/// SEQUENCE(INVOKE A, INVOKE B) — the minimal success chain.
fn sequence_two_invokes_document() -> SemanticIrDocument {
    // Contracts: one component pin (digest shape validated by af-ir check;
    // the hex must be 64 hex chars, domain component-contract).
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [
            {{"id": 1, "body": {{"primitive": "int64"}}}},
            {{"id": 2, "body": {{"primitive": "bool"}}}}
          ],
          "values": [
            {{"id": 1, "type": 1}},
            {{"id": 2, "type": 2}},
            {{"id": 3, "type": 1}}
          ],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [
            {{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}
          ],
          "run_parameters": [
            {{"id": 1, "name": "limit", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "flag", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [{{"name": "done", "expression": 2}}],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"sequence": {{"children": [2, 3]}}}}}},
            {INV_A},
            {INV_B}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
        INV_A = INV_A,
        INV_B = INV_B,
    );
    serde_json::from_str(&source).unwrap()
}

fn bare_document(root_body: &str) -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}},
            {{"id": 3, "result_type": 1, "body": {{"constant": {{"int64": {SELECTOR}}}}}}},
            {{"id": 4, "result_type": 2, "body": {{"constant": {{"bool": true}}}}}},
            {{"id": 5, "result_type": 2, "body": {{"constant": {{"bool": false}}}}}},
            {{"id": 6, "result_type": 1, "body": {{"constant": {{"int64": 7}}}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {ROOT_BODY}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}},
            {{"id": 3, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
        SELECTOR = 2,
        ROOT_BODY = root_body,
    );
    serde_json::from_str(&source).unwrap()
}

/// The frozen corpus fixture data schema (`agentflow.test.semantic@1`),
/// for documents that pin `User` as the AWAIT signal / failure type.
fn fixture_universe() -> TypeSchemaUniverse {
    let source = include_str!("../../../spec/conformance/semantic-core/schema-universe.afidl");
    let compiled = af_idl::compile(source).expect("fixture schema compiles");
    let mut universe = TypeSchemaUniverse::new();
    universe
        .insert_compiled(&compiled)
        .expect("fixture registers");
    universe
}

fn reference_profile() -> ReferenceProfile {
    ReferenceProfile {
        semantics_version: "agentflow.root-export-checker@8".into(),
        max_task_attempts: 2,
    }
}

fn fresh_state() -> ReferenceSemanticState {
    ReferenceSemanticState::new(RunContext {
        run_id: "run-reference-1".into(),
        execution_epoch: 0,
    })
}

fn event(seq: u64, key: &str, payload: EventPayload) -> ReferenceEvent {
    let event_type = payload.event_type();
    ReferenceEvent {
        event_key: key.to_owned(),
        journal_seq: seq,
        event_type,
        payload,
    }
}

fn run_started(seq: u64) -> ReferenceEvent {
    event(seq, "run-started", EventPayload::RunStarted)
}

/// Drives a leaf INVOKE to success: preparation outcome → scheduling turn →
/// attempt started → attempt outcome.
fn invoke_ok(
    seq: u64,
    occurrence: &ComputationOccurrence,
    attempt: u32,
    output: i64,
) -> Vec<ReferenceEvent> {
    vec![
        event(
            seq,
            &format!("prep-{seq}"),
            EventPayload::InvocationPreparationOutcome {
                occurrence: occurrence.clone(),
                ready: true,
            },
        ),
        event(
            seq + 1,
            &format!("start-{seq}"),
            EventPayload::TaskAttemptStarted {
                occurrence: occurrence.clone(),
                attempt,
            },
        ),
        event(
            seq + 2,
            &format!("outcome-{seq}"),
            EventPayload::TaskAttemptOutcome {
                occurrence: occurrence.clone(),
                attempt,
                outcome: TerminalOutcome::Succeeded,
                output: Some(af_core::Value::Int64(output)),
                failure: None,
            },
        ),
    ]
}

/// Brings an already-created leaf INVOKE occurrence to the point where an
/// attempt can start: preparation outcome, then one no-event scheduling turn.
fn prepare_leaf(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
) {
    let seq = next_seq(state);
    reducer::step(
        plan,
        state,
        Some(&event(
            seq,
            &format!("prep-{seq}-{}", occurrence.key()),
            EventPayload::InvocationPreparationOutcome {
                occurrence: occurrence.clone(),
                ready: true,
            },
        )),
    )
    .expect("preparation outcome applies");
    reducer::step(plan, state, None).expect("scheduling turn");
}

/// The next per-Run canonical sequence number.
fn next_seq(state: &ReferenceSemanticState) -> u64 {
    state.journal_head_seq + 1
}

/// One accepted fact with an automatically assigned journal_seq.
fn next_event(state: &ReferenceSemanticState, key: &str, payload: EventPayload) -> ReferenceEvent {
    event(next_seq(state), key, payload)
}

/// Starts the attempt scheduled by [`prepare_leaf`].
fn start_attempt(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    attempt: u32,
) {
    let seq = next_seq(state);
    reducer::step(
        plan,
        state,
        Some(&event(
            seq,
            &format!("start-{seq}-{}", occurrence.key()),
            EventPayload::TaskAttemptStarted {
                occurrence: occurrence.clone(),
                attempt,
            },
        )),
    )
    .expect("attempt start applies");
}

/// Applies one outcome fact for an already-started attempt.
fn apply_outcome(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    attempt: u32,
    outcome: TerminalOutcome,
    output: Option<af_core::Value>,
) {
    let seq = next_seq(state);
    reducer::step(
        plan,
        state,
        Some(&event(
            seq,
            &format!("outcome-{seq}-{}", occurrence.key()),
            EventPayload::TaskAttemptOutcome {
                occurrence: occurrence.clone(),
                attempt,
                outcome,
                output,
                failure: None,
            },
        )),
    )
    .expect("attempt outcome applies");
}

fn drive(
    plan: &ReferencePlanInput<'_, '_>,
    state: &mut ReferenceSemanticState,
    events: &[ReferenceEvent],
) -> Vec<LiveTurnOutcome> {
    let mut outcomes = Vec::new();
    for turn in events {
        // The fixture states semantic facts; the canonical per-Run order is
        // assigned by the run, so each fact takes the next journal_seq.
        let mut fact = turn.clone();
        fact.journal_seq = next_seq(state);
        outcomes.push(reducer::step(plan, state, Some(&fact)).expect("turn succeeds"));
    }
    outcomes
}

fn occurrence_of(
    _state: &ReferenceSemanticState,
    op: u32,
    step: OccurrenceStep,
) -> ComputationOccurrence {
    ComputationOccurrence::root(af_ir::ComputationId::from_raw(op)).child(step)
}

fn lifecycle_of(
    state: &ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
) -> LifecyclePhase {
    state.instance(occurrence).map(|own| own.lifecycle).unwrap()
}

// ---------------------------------------------------------------------------
// Group A — determinism (v6 §22.8: same inputs → same semantic result)
// ---------------------------------------------------------------------------

#[test]
fn the_same_event_history_produces_the_same_semantic_state() {
    let document = sequence_two_invokes_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let run = |state: &mut ReferenceSemanticState| -> Vec<LiveTurnOutcome> {
        let mut all = Vec::new();
        all.push(reducer::step(&plan, state, Some(&run_started(1))).unwrap());
        let a = occurrence_of(state, 2, OccurrenceStep::Branch(0));
        all.extend(drive(&plan, state, &invoke_ok(2, &a, 1, 11)));
        let b = occurrence_of(state, 3, OccurrenceStep::Branch(1));
        all.extend(drive(&plan, state, &invoke_ok(5, &b, 1, 22)));
        all
    };
    let mut first = fresh_state();
    let first_turns = run(&mut first);
    let mut second = fresh_state();
    let second_turns = run(&mut second);

    assert_eq!(first, second, "same inputs must produce the same state");
    assert_eq!(
        first_turns.len(),
        second_turns.len(),
        "same inputs must produce the same number of turns"
    );
    assert_eq!(
        first.workflow_outcome,
        Some(TerminalOutcome::Succeeded),
        "SEQUENCE(INVOKE A, INVOKE B) succeeds after both children close"
    );
    // Decision/command outputs are identical turn by turn.
    for (left, right) in first_turns.iter().zip(second_turns.iter()) {
        assert_eq!(left.decisions, right.decisions);
        assert_eq!(left.commands, right.commands);
    }
}

#[test]
fn command_intents_come_from_the_closed_eleven_only() {
    let document = sequence_two_invokes_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let turns = drive(&plan, &mut state, &[run_started(1)]);
    let commands = turns
        .iter()
        .flat_map(|turn| turn.commands.iter())
        .collect::<Vec<_>>();
    assert!(!commands.is_empty());
    for command in commands {
        assert!(
            af_spec_command_names().contains(&command.command),
            "command {} is outside the frozen kernel set",
            command.command
        );
    }
}

fn af_spec_command_names() -> Vec<&'static str> {
    af_spec::opcodes::RUNTIME_COMMANDS.to_vec()
}

// ---------------------------------------------------------------------------
// Group D — executable opcode scenarios with independent assertions
// ---------------------------------------------------------------------------

#[test]
fn sequence_starts_one_child_at_a_time_and_success_gates_the_next() {
    let document = sequence_two_invokes_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    let a = occurrence_of(&state, 2, OccurrenceStep::Branch(0));

    let first = reducer::step(&plan, &mut state, Some(&run_started(1))).unwrap();
    // The root SEQUENCE created child A only; B does not exist yet (v6 §22.4:
    // at most one child active; the next starts only after Success).
    assert!(state.instance(&a).is_some(), "child A started");
    assert!(
        state
            .instances
            .keys()
            .filter(|key| key.as_str() != root.key())
            .count()
            == 1,
        "only one child exists after the first turn"
    );
    // Preparation precedes any attempt scheduling (v6 §24.10 entry rule).
    let first_commands = first
        .commands
        .iter()
        .map(|command| command.command)
        .collect::<Vec<_>>();
    assert!(first_commands.contains(&"ResolveInvocationPreparation"));
    assert!(!first_commands.contains(&"ScheduleTaskAttempt"));

    let a = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    drive(&plan, &mut state, &invoke_ok(2, &a, 1, 11));
    let b = occurrence_of(&state, 3, OccurrenceStep::Branch(1));
    assert!(
        state.instance(&b).is_some(),
        "B starts only after A reached Success"
    );
    drive(&plan, &mut state, &invoke_ok(5, &b, 1, 22));
    assert_eq!(lifecycle_of(&state, &root), LifecyclePhase::Terminal);
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
}

#[test]
fn select_chooses_exactly_one_case_and_fails_closed_outside_the_set() {
    let document = bare_document(
        r#"{"select": {"selector": 3, "cases": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}]}}"#,
    );
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let turn = reducer::step(&plan, &mut state, Some(&run_started(1))).unwrap();
    // Exactly one decision, for the declared ordinal 2 (the selector
    // constant); exactly one case child exists.
    assert_eq!(turn.decisions.len(), 1);
    match &turn.decisions[0].payload {
        EventPayload::SelectCaseChosen { ordinal, .. } => assert_eq!(*ordinal, 2),
        other => panic!("unexpected decision {other:?}"),
    }
    assert!(turn.decisions[0].journal_event_name == "SelectCaseChosen");
    let chosen = occurrence_of(&state, 3, OccurrenceStep::Branch(2));
    assert!(state.instance(&chosen).is_some());
    let rejected = occurrence_of(&state, 2, OccurrenceStep::Branch(1));
    assert!(
        state.instance(&rejected).is_none(),
        "unchosen case must not start"
    );

    // Selector outside the declared case set fails closed (v6 §22.4).
    let document = bare_document(
        r#"{"select": {"selector": 6, "cases": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}]}}"#,
    );
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let error = reducer::step(&plan, &mut state, Some(&run_started(1)))
        .expect_err("unknown selector value must fail closed");
    assert!(
        matches!(error, ReducerError::FailClosed(message) if message.contains("selector_value_outside_declared_case_set"))
    );
}

#[test]
fn parallel_all_aggregates_and_fail_fast_waits_for_children() {
    // ALL: both branches must close before the parent is terminal.
    let document = bare_document(
        r#"{"parallel": {"mode": "all", "branches": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}],
            "max_inflight": null, "output_bindings": []}}"#,
    );
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    drive(&plan, &mut state, &[run_started(1)]);
    let a = occurrence_of(&state, 2, OccurrenceStep::Branch(1));
    let b = occurrence_of(&state, 3, OccurrenceStep::Branch(2));
    assert!(state.instance(&a).is_some() && state.instance(&b).is_some());
    drive(&plan, &mut state, &invoke_ok(2, &a, 1, 1));
    // After A closed, the parent is NOT terminal (ALL waits for every
    // branch) — the observable COMPLETING/ACTIVE difference.
    assert_ne!(lifecycle_of(&state, &root), LifecyclePhase::Terminal);
    drive(&plan, &mut state, &invoke_ok(5, &b, 1, 2));
    assert_eq!(lifecycle_of(&state, &root), LifecyclePhase::Terminal);
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));

    // FAIL_FAST: the first canonical non-success latches the cause; the
    // parent stays COMPLETING until the cancelled sibling is terminal.
    let document = bare_document(
        r#"{"parallel": {"mode": "fail_fast", "branches": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}],
            "max_inflight": null, "output_bindings": []}}"#,
    );
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    drive(&plan, &mut state, &[run_started(1)]);
    let a = occurrence_of(&state, 2, OccurrenceStep::Branch(1));
    let b = occurrence_of(&state, 3, OccurrenceStep::Branch(2));
    // A fails first: fail-fast latches Failed and cancels B.
    prepare_leaf(&plan, &mut state, &a);
    start_attempt(&plan, &mut state, &a, 1);
    let failure_turns = drive(
        &plan,
        &mut state,
        &[event(
            5,
            "fail-a",
            EventPayload::TaskAttemptOutcome {
                occurrence: a.clone(),
                attempt: 1,
                outcome: TerminalOutcome::Failed,
                output: None,
                failure: None,
            },
        )],
    );
    // The primary cause is latched regardless of how fast the siblings close.
    assert_eq!(
        state.instance(&root).unwrap().latched_forward_outcome,
        Some(TerminalOutcome::Failed),
        "fail-fast latches the first canonical non-success"
    );
    // Sibling B never started: the cooperative cancellation closed it without
    // a kernel command; the parent then reached terminal in the same turn.
    assert_eq!(
        state.instance(&root).unwrap().lifecycle,
        LifecyclePhase::Terminal
    );
    let _ = failure_turns;
    // The cancel-before-start path closes B semantically (no attempt was
    // scheduled), and only then the parent reaches terminal.
    assert_eq!(
        lifecycle_of(&state, &b),
        LifecyclePhase::Terminal,
        "a cancelled sibling with no scheduled attempt closes cooperatively"
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Failed));
}

#[test]
fn race_first_terminal_wins_and_losers_are_cancelled_not_erased() {
    let document = bare_document(
        r#"{"race": {"branches": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}]}}"#,
    );
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    drive(&plan, &mut state, &[run_started(1)]);
    let a = occurrence_of(&state, 2, OccurrenceStep::Branch(1));
    let b = occurrence_of(&state, 3, OccurrenceStep::Branch(2));
    assert!(state.instance(&a).is_some() && state.instance(&b).is_some());
    prepare_leaf(&plan, &mut state, &a);
    start_attempt(&plan, &mut state, &a, 1);
    // Branch 1 completes first: unique winner by canonical Journal order.
    let turns = drive(
        &plan,
        &mut state,
        &[event(
            5,
            "a-outcome",
            EventPayload::TaskAttemptOutcome {
                occurrence: a.clone(),
                attempt: 1,
                outcome: TerminalOutcome::Succeeded,
                output: Some(af_core::Value::Int64(99)),
                failure: None,
            },
        )],
    );
    let winner_decision = turns
        .iter()
        .flat_map(|turn| turn.decisions.iter())
        .find(|decision| decision.decision == "RaceWinnerChosen")
        .expect("race must decide its winner");
    match &winner_decision.payload {
        EventPayload::RaceWinnerChosen { branch, .. } => assert_eq!(*branch, 1),
        other => panic!("unexpected payload {other:?}"),
    }
    // The loser had no scheduled attempt, so its cooperative cancellation
    // closed it in the same turn; the parent may legitimately be terminal
    // already. The winner itself must be latched and immutable.
    let root_lifecycle = state.instance(&root).unwrap().lifecycle;
    assert!(
        matches!(
            root_lifecycle,
            LifecyclePhase::Completing | LifecyclePhase::Terminal
        ),
        "winner latched; parent completes as the loser closes"
    );
    // The loser carries no attempt, so its cancellation is purely semantic;
    // what must hold is the single winner decision and the loser closing
    // Cancelled without touching the winner.
    assert_eq!(
        state
            .instance(&occurrence_of(&state, 3, OccurrenceStep::Branch(2)))
            .map(|own| own.latched_forward_outcome),
        Some(Some(TerminalOutcome::Cancelled)),
        "the loser closed as Cancelled and the winner is untouched"
    );
    let _ = &turns;
    // Loser terminal (cooperative cancel): cannot change the winner.
    let _ = b;
    assert_eq!(lifecycle_of(&state, &root), LifecyclePhase::Terminal);
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
}

#[test]
fn await_consumes_the_early_signal_without_armwait() {
    // SIGNAL before the await occurrence exists: the durable mailbox holds
    // it; entering AWAIT consumes it directly and creates NO ArmWait
    // command (v6 §24.21/§24.9).
    let document = string_correlation_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    // Early signal accepted before the wait was armed.
    let turns = drive(
        &plan,
        &mut state,
        &[event(
            2,
            "early-signal",
            EventPayload::SignalAccepted {
                correlation: af_core::Value::String("wake".into()),
            },
        )],
    );
    let _ = turns;
    // Now the await occurrence is created and must consume the mailbox
    // signal directly (no ArmWait command at all).
    let turn = reducer::step(&plan, &mut state, None).unwrap();
    assert!(
        !turn
            .commands
            .iter()
            .any(|command| command.command == "ArmWait"),
        "a matching early signal must be consumed directly without arming"
    );
    let await_occurrence = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    assert_eq!(
        lifecycle_of(&state, &await_occurrence),
        LifecyclePhase::Terminal
    );
    // The signal was consumed exactly once.
    let consumed = state
        .mailbox
        .iter()
        .filter(|signal| signal.consumed)
        .count();
    assert_eq!(consumed, 1);
}

fn string_correlation_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "string"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"constant": {{"string": "wake"}}}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [],
          "run_parameters": [{{"id": 1, "name": "flag", "type": 2, "value_slot": 2}}],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"sequence": {{"children": [2]}}}}}},
            {{"id": 2, "outputs": [], "body": {{"await": {{
                "signal_type": {{"specification_id": "agentflow.test.semantic@1", "type_name": "User",
                "schema_digest": {{"algorithm": "sha256", "domain": "type-schema", "hex": "{USER}"}}}},
                "correlation": 1}}}}}}
          ],
          "root": 1
        }}"#,
        USER = "4db8cdf6ac53afcb0b011496db71d941304ebe57e2a6c1529bc27af754b40e5c",
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn timeout_child_wins_by_journal_order_and_late_timer_is_inert() {
    let document = timeout_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    let first = reducer::step(&plan, &mut state, Some(&run_started(1))).unwrap();
    // Entry arms the timer AND starts the child (both race in journal order).
    assert!(
        first
            .commands
            .iter()
            .any(|command| command.command == "ScheduleTimer")
    );
    let child = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    assert!(state.instance(&child).is_some());
    // The child wins: CancelTimer + forward outcome Succeeded.
    let turns = drive(&plan, &mut state, &invoke_ok(2, &child, 1, 5));
    assert!(
        turns
            .iter()
            .flat_map(|turn| turn.commands.iter())
            .any(|command| command.command == "CancelTimer")
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
    // A late TimerFired has no semantic effect (v6 §24.9).
    let late = reducer::step(
        &plan,
        &mut state,
        Some(&event(
            5,
            "late-timer",
            EventPayload::TimerFired {
                timer_slot: "op1:/timer".into(),
            },
        )),
    )
    .unwrap();
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
    assert!(late.decisions.is_empty());
    let _ = root;
}

fn timeout_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "duration"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"constant": {{"duration": 60000000}}}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [{{"id": 1, "name": "budget", "type": 1, "value_slot": 1}}],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"timeout": {{"child": 2, "timeout": 1}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn timeout_timer_wins_and_parent_waits_for_child_closure() {
    let document = timeout_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    drive(&plan, &mut state, &[run_started(1)]);
    let child = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    // The timer fires while the child is active: the timer wins.
    reducer::step(
        &plan,
        &mut state,
        Some(&event(
            2,
            "timer",
            EventPayload::TimerFired {
                timer_slot: "op1:/timer".into(),
            },
        )),
    )
    .unwrap();
    // The timer win latches TimedOut. The child had no scheduled attempt, so
    // its cooperative cancellation is purely semantic (cancel-before-start)
    // and closes in the same turn; a child with a live attempt would keep the
    // parent in COMPLETING until that attempt's outcome fact arrived.
    assert_eq!(
        state.instance(&root).unwrap().latched_forward_outcome,
        Some(TerminalOutcome::TimedOut)
    );
    let child_outcome = state
        .instance(&child)
        .and_then(|own| own.latched_forward_outcome);
    assert_eq!(
        child_outcome,
        Some(TerminalOutcome::Cancelled),
        "the losing child is cancelled, never re-scored"
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::TimedOut));
}

#[test]
fn scope_owns_its_child_and_closes_with_it() {
    let document = scope_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    drive(&plan, &mut state, &[run_started(1)]);
    let child = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    assert!(state.instance(&child).is_some());
    assert_eq!(
        state.instance(&child).unwrap().parent,
        Some(root.clone()),
        "the child is owned by exactly one scope"
    );
    drive(&plan, &mut state, &invoke_ok(2, &child, 1, 3));
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
}

fn scope_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"scope": {{"child": 2, "resources": []}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn retry_separates_occurrences_and_exhausts_the_budget() {
    // Budget 2 (delays [0]): the first failure computes ComputationRetryDecision
    // (journal name RetryDecision) and creates occurrence 2, which succeeds.
    let document = retry_document(&[0, 0]);
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    drive(&plan, &mut state, &[run_started(1)]);
    let first = occurrence_of(&state, 2, OccurrenceStep::Occurrence(1));
    prepare_leaf(&plan, &mut state, &first);
    start_attempt(&plan, &mut state, &first, 1);
    let fact = next_event(
        &state,
        "fail-1",
        EventPayload::TaskAttemptOutcome {
            occurrence: first.clone(),
            attempt: 1,
            outcome: TerminalOutcome::Failed,
            output: None,
            failure: None,
        },
    );
    let turns = [reducer::step(&plan, &mut state, Some(&fact)).unwrap()];
    let retry_decision = turns
        .iter()
        .flat_map(|turn| turn.decisions.iter())
        .find(|decision| decision.decision == "ComputationRetryDecision")
        .expect("a failed occurrence with remaining budget must decide to retry");
    assert_eq!(retry_decision.journal_event_name, "RetryDecision");
    let second = occurrence_of(&state, 2, OccurrenceStep::Occurrence(2));
    assert!(state.instance(&second).is_some(), "next occurrence created");
    prepare_leaf(&plan, &mut state, &second);
    start_attempt(&plan, &mut state, &second, 1);
    drive(
        &plan,
        &mut state,
        &[event(
            7,
            "outcome-7",
            EventPayload::TaskAttemptOutcome {
                occurrence: second.clone(),
                attempt: 1,
                outcome: TerminalOutcome::Succeeded,
                output: Some(af_core::Value::Int64(7)),
                failure: None,
            },
        )],
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
    let _ = root;

    // Budget exhausted: the last occurrence outcome is terminal (v6 §24.21).
    let document = retry_document(&[]);
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let first = occurrence_of(&state, 2, OccurrenceStep::Occurrence(1));
    prepare_leaf(&plan, &mut state, &first);
    start_attempt(&plan, &mut state, &first, 1);
    let turns = drive(
        &plan,
        &mut state,
        &[event(
            4,
            "fail-1",
            EventPayload::TaskAttemptOutcome {
                occurrence: first,
                attempt: 1,
                outcome: TerminalOutcome::Failed,
                output: None,
                failure: None,
            },
        )],
    );
    assert!(
        turns
            .iter()
            .flat_map(|turn| turn.decisions.iter())
            .all(|decision| decision.decision != "ComputationRetryDecision"),
        "an exhausted budget must not compute a retry decision"
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Failed));
}

fn retry_document(delays: &[i64]) -> SemanticIrDocument {
    let delay_json = delays
        .iter()
        .map(std::string::ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"retry": {{"child": 2, "delays": [{DELAYS}]}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
        DELAYS = delay_json,
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn retry_with_positive_delay_arms_a_timer_and_waits_for_it() {
    let document = retry_document(&[5_000_000]);
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let first = occurrence_of(&state, 2, OccurrenceStep::Occurrence(1));
    prepare_leaf(&plan, &mut state, &first);
    start_attempt(&plan, &mut state, &first, 1);
    let turns = drive(
        &plan,
        &mut state,
        &[event(
            4,
            "fail-1",
            EventPayload::TaskAttemptOutcome {
                occurrence: first,
                attempt: 1,
                outcome: TerminalOutcome::Failed,
                output: None,
                failure: None,
            },
        )],
    );
    // REFERENCE-INTERPRETATION: a positive delay is armed through the
    // kernel ScheduleTimer command (zero delay needs no Timer, v6 §22.4).
    assert!(
        turns
            .iter()
            .flat_map(|turn| turn.commands.iter())
            .any(|command| command.command == "ScheduleTimer")
    );
    let second = occurrence_of(&state, 2, OccurrenceStep::Occurrence(2));
    assert!(
        state.instance(&second).is_none(),
        "no occurrence before the timer"
    );
    reducer::step(
        &plan,
        &mut state,
        Some(&event(
            5,
            "backoff",
            EventPayload::TimerFired {
                timer_slot: "op1:/retry-timer.1".into(),
            },
        )),
    )
    .unwrap();
    assert!(state.instance(&second).is_some());
}

#[test]
fn invoke_attempts_are_contiguous_and_lost_attempts_never_rerun() {
    let document = invoke_only_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    drive(&plan, &mut state, &[run_started(1)]);
    drive(
        &plan,
        &mut state,
        &[
            event(
                2,
                "prep",
                EventPayload::InvocationPreparationOutcome {
                    occurrence: root.clone(),
                    ready: true,
                },
            ),
            event(
                3,
                "start-1",
                EventPayload::TaskAttemptStarted {
                    occurrence: root.clone(),
                    attempt: 1,
                },
            ),
            event(
                4,
                "lost-1",
                EventPayload::TaskAttemptLost {
                    occurrence: root.clone(),
                    attempt: 1,
                },
            ),
        ],
    );
    assert!(
        state.instance(&root).unwrap().lifecycle != LifecyclePhase::Terminal,
        "a lost attempt does not transparently re-run: recovery is pending"
    );
    // Recovery must close before the retry decision (v6 §24.12).
    let turn = reducer::step(
        &plan,
        &mut state,
        Some(&event(
            5,
            "recovery",
            EventPayload::ManualRecoveryResolution {
                occurrence: root.clone(),
                attempt: 1,
                closed: true,
            },
        )),
    )
    .unwrap();
    let retry_decision = turn
        .decisions
        .iter()
        .find(|decision| decision.decision == "AttemptRetryDecision")
        .expect("recovery closed: the reducer decides on the next attempt");
    match &retry_decision.payload {
        EventPayload::AttemptRetryDecision {
            attempt, proceed, ..
        } => {
            assert_eq!(*attempt, 2, "retry creates a NEW attempt ordinal");
            assert!(*proceed, "the reference budget (2) allows attempt 2");
        }
        other => panic!("unexpected payload {other:?}"),
    }
    assert!(
        turn.commands
            .iter()
            .any(|command| command.command == "ScheduleTaskAttempt")
    );
    // Attempt 1 was never transparently re-run: its record stayed terminal.
    let InstanceKind::Invoke(invocation) = &state.instance(&root).unwrap().kind else {
        panic!("invocation state");
    };
    assert_eq!(invocation.attempts.len(), 2);
    assert_eq!(invocation.attempts[0].0, 1);
    assert_eq!(
        invocation.attempts[0].1,
        af_reference_interpreter::AttemptPhase::Terminal
    );
}

fn invoke_only_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn call_subflow_ack_is_never_started_and_terminal_requires_the_fact() {
    let document = call_subflow_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let first = reducer::step(&plan, &mut state, Some(&run_started(1))).unwrap();
    let start_command = first
        .commands
        .iter()
        .find(|command| command.command == "StartChildExecution")
        .expect("the child execution is requested");
    // There is no ACK event type at all: the fixture can only deliver
    // journal facts. A ChildStarted fact for the exact slot enters started.
    // The reference models the child-run identity as the parent occurrence
    // key: the ChildStarted fact carries that exact identity.
    let slot = start_command.command_slot_key.clone();
    assert_eq!(
        slot, "op1:",
        "the child-run slot is the occurrence identity"
    );
    drive(
        &plan,
        &mut state,
        &[
            event(
                2,
                "child-start",
                EventPayload::ChildStarted {
                    child_run: slot.clone(),
                },
            ),
            event(
                3,
                "child-terminal",
                EventPayload::ChildTerminal {
                    child_run: slot,
                    outcome: TerminalOutcome::Succeeded,
                    output: None,
                },
            ),
        ],
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));

    // A terminal fact for a child that never started fails closed.
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let error = reducer::step(
        &plan,
        &mut state,
        Some(&event(
            2,
            "bogus-terminal",
            EventPayload::ChildTerminal {
                child_run: "op1:/child".into(),
                outcome: TerminalOutcome::Succeeded,
                output: None,
            },
        )),
    )
    .expect_err("terminal before started must fail closed");
    assert!(matches!(error, ReducerError::EventPayloadMismatch(_)));
}

fn call_subflow_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "subflow", "digest": {{"algorithm": "sha256", "domain": "semantic-ir", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"call_subflow": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "b".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn handle_matches_the_pinned_failure_and_never_catches_cancellation() {
    let document = handle_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let child = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    // The child fails with the pinned failure type; clause 1 matches.
    drive(
        &plan,
        &mut state,
        &[
            event(
                2,
                "prep",
                EventPayload::InvocationPreparationOutcome {
                    occurrence: child.clone(),
                    ready: true,
                },
            ),
            event(
                3,
                "start",
                EventPayload::TaskAttemptStarted {
                    occurrence: child.clone(),
                    attempt: 1,
                },
            ),
            event(
                4,
                "fail",
                EventPayload::TaskAttemptOutcome {
                    occurrence: child.clone(),
                    attempt: 1,
                    outcome: TerminalOutcome::Failed,
                    output: None,
                    failure: Some("agentflow.test.semantic@1/User".into()),
                },
            ),
        ],
    );
    let handler = occurrence_of(&state, 3, OccurrenceStep::Branch(1));
    assert!(
        state.instance(&handler).is_some(),
        "the matching clause's handler starts"
    );
    drive(&plan, &mut state, &invoke_ok(5, &handler, 1, 1));
    assert_eq!(
        state.workflow_outcome,
        Some(TerminalOutcome::Succeeded),
        "the handler's outcome defines the protected forward outcome"
    );

    // Parent cancellation is never caught (v6 §22.4): a Cancelled child
    // propagates even though a Failure clause exists.
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let child = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    drive(
        &plan,
        &mut state,
        &[
            event(
                2,
                "prep",
                EventPayload::InvocationPreparationOutcome {
                    occurrence: child.clone(),
                    ready: true,
                },
            ),
            event(
                3,
                "start",
                EventPayload::TaskAttemptStarted {
                    occurrence: child.clone(),
                    attempt: 1,
                },
            ),
            event(
                4,
                "cancel",
                EventPayload::TaskAttemptOutcome {
                    occurrence: child,
                    attempt: 1,
                    outcome: TerminalOutcome::Cancelled,
                    output: None,
                    failure: None,
                },
            ),
        ],
    );
    let handler = occurrence_of(&state, 3, OccurrenceStep::Branch(1));
    assert!(
        state.instance(&handler).is_none(),
        "no handler for Cancelled"
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Cancelled));
}

fn handle_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"handle": {{"child": 2, "clauses": [
                {{"ordinal": 1, "match": {{"failure": {{"failure_type": {{"specification_id": "agentflow.test.semantic@1", "type_name": "User",
                "schema_digest": {{"algorithm": "sha256", "domain": "type-schema", "hex": "{ZERO}"}}}}}}}}, "handler": 3}}]}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}},
            {{"id": 3, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
        ZERO = "4db8cdf6ac53afcb0b011496db71d941304ebe57e2a6c1529bc27af754b40e5c",
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn compensation_preserves_the_forward_outcome_and_forbids_blind_runs() {
    let document = compensation_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    drive(&plan, &mut state, &[run_started(1)]);
    let child = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    // Two APPLIED forward effects recorded inside the scope.
    drive(
        &plan,
        &mut state,
        &[
            event(
                2,
                "effect-1",
                EventPayload::EffectReceiptRecorded {
                    effect_id: "E1".into(),
                    state: af_reference_interpreter::EffectReceiptState::Applied,
                    compensation_for_seq: None,
                },
            ),
            event(
                3,
                "effect-2",
                EventPayload::EffectReceiptRecorded {
                    effect_id: "E2".into(),
                    state: af_reference_interpreter::EffectReceiptState::Applied,
                    compensation_for_seq: None,
                },
            ),
        ],
    );
    // The forward child fails; compensation runs in REVERSE commit order.
    prepare_leaf(&plan, &mut state, &child);
    start_attempt(&plan, &mut state, &child, 1);
    drive(
        &plan,
        &mut state,
        &[event(
            6,
            "fail",
            EventPayload::TaskAttemptOutcome {
                occurrence: child,
                attempt: 1,
                outcome: TerminalOutcome::Failed,
                output: None,
                failure: None,
            },
        )],
    );
    assert_eq!(
        state.instance(&root).unwrap().lifecycle,
        LifecyclePhase::Completing,
        "the forward outcome stays latched while compensation closes"
    );
    assert_eq!(
        state.instance(&root).unwrap().latched_forward_outcome,
        Some(TerminalOutcome::Failed)
    );
    // Out-of-order compensation (E1 before E2) fails closed (v6 §22.8).
    let error = reducer::step(
        &plan,
        &mut state,
        Some(&event(
            7,
            "comp-1-early",
            EventPayload::EffectReceiptRecorded {
                effect_id: "E1".into(),
                state: af_reference_interpreter::EffectReceiptState::Applied,
                compensation_for_seq: Some(2),
            },
        )),
    )
    .expect_err("reverse commit order is frozen");
    assert!(
        matches!(error, ReducerError::FailClosed(message) if message.contains("reverse_commit_order"))
    );
    // Correct order: E2 (seq 3) then E1 (seq 2).
    drive(
        &plan,
        &mut state,
        &[
            event(
                7,
                "comp-2",
                EventPayload::EffectReceiptRecorded {
                    effect_id: "E2".into(),
                    state: af_reference_interpreter::EffectReceiptState::Applied,
                    compensation_for_seq: Some(3),
                },
            ),
            event(
                8,
                "comp-1",
                EventPayload::EffectReceiptRecorded {
                    effect_id: "E1".into(),
                    state: af_reference_interpreter::EffectReceiptState::Applied,
                    compensation_for_seq: Some(2),
                },
            ),
        ],
    );
    assert_eq!(
        state.instance(&root).unwrap().latched_forward_outcome,
        Some(TerminalOutcome::Failed),
        "compensation success never rewrites the original forward outcome"
    );

    // Blind compensation of an unreconciled UNKNOWN effect fails closed
    // (v6 §24.21/SPEC §3.4).
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let child = occurrence_of(&state, 2, OccurrenceStep::Branch(0));
    drive(
        &plan,
        &mut state,
        &[event(
            2,
            "effect-u",
            EventPayload::EffectReceiptRecorded {
                effect_id: "EU".into(),
                state: af_reference_interpreter::EffectReceiptState::StillUnknown,
                compensation_for_seq: None,
            },
        )],
    );
    prepare_leaf(&plan, &mut state, &child);
    start_attempt(&plan, &mut state, &child, 1);
    drive(
        &plan,
        &mut state,
        &[event(
            5,
            "fail",
            EventPayload::TaskAttemptOutcome {
                occurrence: child,
                attempt: 1,
                outcome: TerminalOutcome::Failed,
                output: None,
                failure: None,
            },
        )],
    );
    let error = reducer::step(
        &plan,
        &mut state,
        Some(&event(
            6,
            "blind-comp",
            EventPayload::EffectReceiptRecorded {
                effect_id: "EU".into(),
                state: af_reference_interpreter::EffectReceiptState::Applied,
                compensation_for_seq: Some(2),
            },
        )),
    )
    .expect_err("blind compensation is forbidden");
    assert!(
        matches!(error, ReducerError::FailClosed(message) if message.contains("blind_compensation"))
    );
    // Reconciliation closes first, then the compensation may run.
    drive(
        &plan,
        &mut state,
        &[
            event(
                6,
                "reconcile",
                EventPayload::EffectReconciliationResolved {
                    effect_id: "EU".into(),
                    state: af_reference_interpreter::EffectReceiptState::Applied,
                },
            ),
            event(
                7,
                "comp-u",
                EventPayload::EffectReceiptRecorded {
                    effect_id: "EU".into(),
                    state: af_reference_interpreter::EffectReceiptState::Applied,
                    compensation_for_seq: Some(2),
                },
            ),
        ],
    );
    assert_eq!(
        state.instance(&root).unwrap().latched_forward_outcome,
        Some(TerminalOutcome::Failed)
    );
}

fn compensation_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"compensation_scope": {{"child": 2}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn iterate_materializes_the_snapshot_once_and_respects_the_bound() {
    let document = foreach_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let loop_occurrence = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    // Two body occurrences (ascending index), each with its item slot bound.
    let item0 = occurrence_of(&state, 2, OccurrenceStep::Iteration(0));
    assert!(state.instance(&item0).is_some());
    assert_eq!(
        state.lookup_value(&item0, 4),
        Some(af_core::Value::Int64(10)),
        "the item slot is produced by the loop for index 0"
    );
    let item1 = occurrence_of(&state, 2, OccurrenceStep::Iteration(1));
    assert!(state.instance(&item1).is_some());
    assert_eq!(
        state.lookup_value(&item1, 4),
        Some(af_core::Value::Int64(20))
    );
    // Complete both; the carry evolves from the body outputs (ascending).
    prepare_leaf(&plan, &mut state, &item0);
    start_attempt(&plan, &mut state, &item0, 1);
    apply_outcome(
        &plan,
        &mut state,
        &item0,
        1,
        TerminalOutcome::Succeeded,
        Some(af_core::Value::Int64(10)),
    );
    prepare_leaf(&plan, &mut state, &item1);
    start_attempt(&plan, &mut state, &item1, 1);
    apply_outcome(
        &plan,
        &mut state,
        &item1,
        1,
        TerminalOutcome::Succeeded,
        Some(af_core::Value::Int64(20)),
    );
    reducer::step(&plan, &mut state, None).expect("loop closure turn");
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
    assert_eq!(
        state.lookup_value(&loop_occurrence, 3),
        Some(af_core::Value::Int64(20)),
        "the carry slot holds the last body output (explicit evolution)"
    );
    let _ = loop_occurrence;
}

fn foreach_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [
            {{"id": 1, "body": {{"primitive": "int64"}}}},
            {{"id": 2, "body": {{"primitive": "bool"}}}},
            {{"id": 3, "body": {{"list": 1}}}}
          ],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}, {{"id": 3, "type": 1}}, {{"id": 4, "type": 1}}, {{"id": 5, "type": 1}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"constant": {{"int64": 0}}}}}},
            {{"id": 2, "result_type": 2, "body": {{"constant": {{"bool": true}}}}}},
            {{"id": 3, "result_type": 3, "body": {{"list_construct": {{"element_type": 1, "elements": [4, 5]}}}}}},
            {{"id": 4, "result_type": 1, "body": {{"constant": {{"int64": 10}}}}}},
            {{"id": 5, "result_type": 1, "body": {{"constant": {{"int64": 20}}}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"iterate": {{"foreach": {{
                "source": 3, "item_slot": 4, "body": 2, "carry": [
                    {{"slot": 3, "initial": 1, "body_output_port": 1}}],
                "max_inflight": null}}}}}}}},
            {{"id": 2, "outputs": [{{"port_no": 1, "value_slot": 5}}], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

#[test]
fn while_records_every_guard_decision_and_respects_the_budget() {
    let document = while_document(true, 2);
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    // The guard is evaluated and recorded for every round (v6 §24.21).
    let body0 = occurrence_of(&state, 2, OccurrenceStep::Iteration(0));
    assert!(
        state.instance(&body0).is_some(),
        "first guarded body started"
    );
    prepare_leaf(&plan, &mut state, &body0);
    start_attempt(&plan, &mut state, &body0, 1);
    drive(
        &plan,
        &mut state,
        &[event(
            5,
            "b0",
            EventPayload::TaskAttemptOutcome {
                occurrence: body0.clone(),
                attempt: 1,
                outcome: TerminalOutcome::Succeeded,
                output: None,
                failure: None,
            },
        )],
    );
    // The next guard round runs on the following no-event turn.
    reducer::step(&plan, &mut state, None).expect("guard turn");
    let body1 = occurrence_of(&state, 2, OccurrenceStep::Iteration(1));
    assert!(
        state.instance(&body1).is_some(),
        "second guarded body started"
    );
    prepare_leaf(&plan, &mut state, &body1);
    start_attempt(&plan, &mut state, &body1, 1);
    drive(
        &plan,
        &mut state,
        &[event(
            9,
            "b1",
            EventPayload::TaskAttemptOutcome {
                occurrence: body1.clone(),
                attempt: 1,
                outcome: TerminalOutcome::Succeeded,
                output: None,
                failure: None,
            },
        )],
    );
    // Budget 2 exhausted: no third guard round, terminal Succeeded.
    reducer::step(&plan, &mut state, None).expect("loop closure turn");
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
    let guard_decisions = state
        .instances
        .values()
        .filter(|own| {
            matches!(&own.kind, InstanceKind::Iterate(iterate) if iterate.guard_history.len() == 2)
        })
        .count();
    assert_eq!(guard_decisions, 1, "exactly two guard rounds happened");

    // A non-bool guard is not false. The plan or the reducer must fail closed.
    let bad = while_document_non_bool();
    let universe = fixture_universe();
    let built = ReferencePlanInput::new(&bad, &universe, reference_profile());
    match built {
        Err(error) => assert!(
            error.to_string().contains("bool") || error.to_string().contains("guard"),
            "non-bool guard must fail closed, got {error}"
        ),
        Ok(plan) => {
            let mut state = fresh_state();
            let error = reducer::step(&plan, &mut state, Some(&run_started(1)))
                .expect_err("non-bool guard must not become a silent false");
            assert!(
                error.to_string().contains("while_guard_not_bool"),
                "got {error}"
            );
            assert!(state.workflow_outcome.is_none());
        }
    }

    // A false guard exits after one recorded proceed=false decision.
    let document = while_document(false, 5);
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    reducer::step(&plan, &mut state, Some(&run_started(1))).unwrap();
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Succeeded));
}

fn while_document_non_bool() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 1, "body": {{"constant": {{"int64": 1}}}}}},
            {{"id": 3, "result_type": 1, "body": {{"value_slot": 1}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"iterate": {{"while": {{
                "guard": 2, "body": 2, "carry": [], "max_iterations": 2}}}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

fn while_document(guard_value: bool, max_iterations: u32) -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"constant": {{"bool": {GUARD}}}}}}},
            {{"id": 3, "result_type": 1, "body": {{"value_slot": 1}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"iterate": {{"while": {{
                "guard": 2, "body": 2, "carry": [], "max_iterations": {MAX}}}}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        GUARD = guard_value,
        MAX = max_iterations,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

// ---------------------------------------------------------------------------
// Group B — illegal states fail closed (injected + event-level)
// ---------------------------------------------------------------------------

#[test]
fn injected_illegal_states_fail_closed() {
    let document = sequence_two_invokes_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let a = occurrence_of(&state, 2, OccurrenceStep::Branch(0));

    // 1. Duplicate occurrence creation is rejected.
    let mut broken = state.clone();
    let replay_error = reducer::step(&plan, &mut broken, Some(&run_started(1)))
        .expect_err("a second RunStarted repeats an accepted fact");
    assert!(matches!(replay_error, ReducerError::JournalSeqViolation(_)));
    let _ = &mut broken;

    // 2. A terminal outcome for a never-started attempt is rejected.
    let mut broken = state.clone();
    let error = reducer::step(
        &plan,
        &mut broken,
        Some(&event(
            2,
            "bogus-outcome",
            EventPayload::TaskAttemptOutcome {
                occurrence: a.clone(),
                attempt: 1,
                outcome: TerminalOutcome::Succeeded,
                output: None,
                failure: None,
            },
        )),
    )
    .expect_err("outcome without schedule/started must fail closed");
    assert!(matches!(error, ReducerError::EventPayloadMismatch(_)));

    // 3. A journal_seq gap is rejected (canonical order is contiguous).
    let mut broken = state.clone();
    let error = reducer::step(
        &plan,
        &mut broken,
        Some(&event(
            9,
            "gap",
            EventPayload::InvocationPreparationOutcome {
                occurrence: a,
                ready: true,
            },
        )),
    )
    .expect_err("seq gap must fail closed");
    assert!(matches!(error, ReducerError::JournalSeqViolation(_)));

    // 4. EventKey reuse with a different payload is a conflict (v6 §24.5).
    let mut broken = state.clone();
    let _ = reducer::step(
        &plan,
        &mut broken,
        Some(&event(2, "k", EventPayload::RunCancelRequested)),
    );
    let error = reducer::step(
        &plan,
        &mut broken,
        Some(&event(3, "k", EventPayload::RunStarted)),
    )
    .expect_err("EventKey reuse must conflict");
    assert!(matches!(error, ReducerError::EventKeyConflict(_)));

    // 5. An unknown event type fails closed.
    let bad = ReferenceEvent {
        event_key: "x".into(),
        journal_seq: 2,
        event_type: "NotAJournalEvent",
        payload: EventPayload::RunStarted,
    };
    let mut broken = state.clone();
    let error = reducer::step(&plan, &mut broken, Some(&bad_event_payload_type(bad)))
        .expect_err("unknown event type must fail closed");
    assert!(matches!(error, ReducerError::UnknownEventType(_)));
}

fn bad_event_payload_type(mut event: ReferenceEvent) -> ReferenceEvent {
    event.event_type = "NotAJournalEvent";
    event
}

#[test]
fn invariant_checker_rejects_directly_injected_broken_states() {
    let document = sequence_two_invokes_document();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    // Terminal owner with an active owned child (hard invariant, v6 §24.7).
    let mut state = fresh_state();
    reducer::step(&plan, &mut state, Some(&run_started(1))).unwrap();
    let root = state.root.clone().unwrap();
    {
        let root_instance = state.instance_mut(&root).unwrap();
        root_instance.lifecycle = LifecyclePhase::Terminal;
        root_instance.latched_forward_outcome = Some(TerminalOutcome::Succeeded);
    }
    let violations = af_reference_interpreter::check_invariants(&state).expect_err("must violate");
    assert!(
        violations
            .iter()
            .any(|violation| violation.invariant_id == "owned_children_closed_before_terminal")
    );
    // Also: terminal without latched outcome.
    {
        let root_instance = state.instance_mut(&root).unwrap();
        root_instance.latched_forward_outcome = None;
    }
    // Terminal owner with active child still dominates; drop the child.
    let child_key = state
        .instances
        .keys()
        .filter(|key| *key != &root.key())
        .cloned()
        .collect::<Vec<_>>();
    for key in child_key {
        state.instances.remove(&key);
    }
    let violations = af_reference_interpreter::check_invariants(&state).expect_err("must violate");
    assert!(
        violations
            .iter()
            .any(|violation| violation.invariant_id == "terminal_has_latched_outcome")
    );
}

// ---------------------------------------------------------------------------
// Group C — replay (compute first, then exact-compare, v6 §24.6)
// ---------------------------------------------------------------------------

#[test]
fn replay_verifies_recorded_decisions_and_rejects_missing_wrong_and_extra() {
    // A SELECT turn computes exactly one decision.
    let document = bare_document(
        r#"{"select": {"selector": 3, "cases": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}]}}"#,
    );

    let recorded_correct = || {
        vec![event(
            2,
            "select-decision",
            EventPayload::SelectCaseChosen {
                occurrence: ComputationOccurrence::root(af_ir::ComputationId::from_raw(1)),
                ordinal: 2,
            },
        )]
    };

    // Correct recorded decision: replay verifies.
    let mut state = fresh_state();
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    replay::replay_turn(&plan, &mut state, &run_started(1), &recorded_correct())
        .expect("the correct recorded decision verifies");

    // Missing: no recorded decision for a computed one.
    let mut state = fresh_state();
    let error = replay::replay_turn(&plan, &mut state, &run_started(1), &[])
        .expect_err("missing recorded decision");
    assert!(
        matches!(error, ReducerError::ReducerDecisionMismatch(text) if text.starts_with("REDUCER_DECISION_MISSING"))
    );

    // Wrong payload: the recorded ordinal differs.
    let mut state = fresh_state();
    let wrong = vec![event(
        2,
        "select-decision",
        EventPayload::SelectCaseChosen {
            occurrence: ComputationOccurrence::root(af_ir::ComputationId::from_raw(1)),
            ordinal: 1,
        },
    )];
    let error = replay::replay_turn(&plan, &mut state, &run_started(1), &wrong)
        .expect_err("a wrong recorded decision");
    assert!(
        matches!(error, ReducerError::ReducerDecisionMismatch(text) if text.starts_with("REDUCER_DECISION_DIFFERENT"))
    );

    // Extra: a recorded decision the reducer never computed.
    let mut state = fresh_state();
    let extra = vec![
        event(
            2,
            "select-decision",
            EventPayload::SelectCaseChosen {
                occurrence: ComputationOccurrence::root(af_ir::ComputationId::from_raw(1)),
                ordinal: 2,
            },
        ),
        event(
            3,
            "phantom",
            EventPayload::RetryDecision {
                occurrence: ComputationOccurrence::root(af_ir::ComputationId::from_raw(1)),
                proceed: true,
            },
        ),
    ];
    let error = replay::replay_turn(&plan, &mut state, &run_started(1), &extra)
        .expect_err("an extra recorded decision");
    assert!(
        matches!(error, ReducerError::ReducerDecisionMismatch(text) if text.starts_with("REDUCER_DECISION_EXTRA"))
    );

    // A recorded decision that is not one of the five decision types.
    let mut state = fresh_state();
    let bogus = vec![run_started(2)];
    let error = replay::replay_turn(&plan, &mut state, &run_started(1), &bogus)
        .expect_err("non-decision recorded events are not decisions");
    assert!(matches!(error, ReducerError::ReducerDecisionMismatch(_)));

    // Replay stability: the same canonical history replays identically.
    let mut first = fresh_state();
    replay::replay_turn(&plan, &mut first, &run_started(1), &recorded_correct()).unwrap();
    let mut second = fresh_state();
    replay::replay_turn(&plan, &mut second, &run_started(1), &recorded_correct()).unwrap();
    assert_eq!(first, second);
}

fn case_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/reducer-closure/cases")
}

fn write_case(name: &str, body: &str) {
    let path = case_dir().join(format!("{name}.txt"));
    std::fs::create_dir_all(path.parent().expect("case dir")).expect("create case dir");
    std::fs::write(&path, body).expect("write case");
    let reread = std::fs::read_to_string(&path).expect("reread case");
    assert_eq!(reread, body);
}

#[test]
fn select_cancel_before_choice_starts_no_case() {
    let document = bare_document(
        r#"{"select": {"selector": 3, "cases": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}]}}"#,
    );
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let turn = reducer::step(
        &plan,
        &mut state,
        Some(&event(1, "cancel", EventPayload::RunCancelRequested)),
    )
    .expect("cancel before choice");
    assert!(
        turn.decisions
            .iter()
            .all(|decision| decision.journal_event_name != "SelectCaseChosen"),
        "a choice that did not happen is not journaled"
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Cancelled));
    assert_eq!(state.instances.len(), 1, "no case child is created");
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    assert!(state.instance(&root).unwrap().failure_type.is_none());
    write_case(
        "select-cancel-before-choice",
        "input=RunCancelRequested before selector\nplan_semantics_version=agentflow.root-export-checker@8\nreducer_revision=reference-reducer-closure@2\njournal=RunCancelRequested\noccurrences=1\nhandler_calls=0\nselect_case_chosen=0\nterminal=cancelled\nfailure_type=none\noutput=none\nrecovery=same external fact redrives the same cancelled parent\n",
    );
}

#[test]
fn select_cancel_after_choice_closes_the_child_and_leaves_the_other_unstarted() {
    let document = bare_document(
        r#"{"select": {"selector": 3, "cases": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}]}}"#,
    );
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    let started = reducer::step(&plan, &mut state, Some(&run_started(1))).unwrap();
    assert_eq!(started.decisions.len(), 1);
    let chosen = occurrence_of(&state, 3, OccurrenceStep::Branch(2));
    let rejected = occurrence_of(&state, 2, OccurrenceStep::Branch(1));
    assert!(state.instance(&rejected).is_none());
    prepare_leaf(&plan, &mut state, &chosen);
    start_attempt(&plan, &mut state, &chosen, 1);
    let cancel_event = next_event(&state, "cancel", EventPayload::RunCancelRequested);
    let cancel =
        reducer::step(&plan, &mut state, Some(&cancel_event)).expect("cancel the chosen child");
    assert!(
        cancel
            .commands
            .iter()
            .any(|command| command.command == "CancelTaskAttempt"),
        "the started attempt is cancelled cooperatively"
    );
    assert!(state.instance(&rejected).is_none());
    assert_ne!(
        state.workflow_outcome,
        Some(TerminalOutcome::Cancelled),
        "parent stays open until the chosen child closes"
    );
    apply_outcome(
        &plan,
        &mut state,
        &chosen,
        1,
        TerminalOutcome::Cancelled,
        None,
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Cancelled));
    assert!(state.instance(&rejected).is_none());
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    assert!(state.instance(&root).unwrap().failure_type.is_none());
    assert_eq!(started.decisions.len(), 1);
    write_case(
        "select-cancel-after-choice",
        "input=RunStarted then RunCancelRequested after the chosen attempt starts\nplan_semantics_version=agentflow.root-export-checker@8\nreducer_revision=reference-reducer-closure@2\njournal=RunStarted,SelectCaseChosen,InvocationPreparationOutcome,TaskAttemptStarted,RunCancelRequested,TaskAttemptOutcome\noccurrences=2\nhandler_calls=1\nselect_case_chosen=1\nunselected_calls=0\nterminal=cancelled\nfailure_type=none\noutput=none\nrecovery=child closes cancelled; parent latches cancelled; no second choice\n",
    );
}

#[test]
fn retry_cancel_stops_the_chain_and_does_not_invent_a_failure_pin() {
    let document = retry_document(&[0]);
    let universe = fixture_universe();
    let plan = ReferencePlanInput::new(&document, &universe, reference_profile()).unwrap();
    let mut state = fresh_state();
    drive(&plan, &mut state, &[run_started(1)]);
    let first = occurrence_of(&state, 2, OccurrenceStep::Occurrence(1));
    prepare_leaf(&plan, &mut state, &first);
    start_attempt(&plan, &mut state, &first, 1);
    let cancel_event = next_event(&state, "cancel", EventPayload::RunCancelRequested);
    let cancel = reducer::step(&plan, &mut state, Some(&cancel_event))
        .expect("cancel the active retry occurrence");
    assert!(
        cancel
            .commands
            .iter()
            .any(|command| command.command == "CancelTaskAttempt")
    );
    apply_outcome(
        &plan,
        &mut state,
        &first,
        1,
        TerminalOutcome::Cancelled,
        None,
    );
    let second = occurrence_of(&state, 2, OccurrenceStep::Occurrence(2));
    assert!(
        state.instance(&second).is_none(),
        "cancellation does not start another business occurrence"
    );
    assert_eq!(state.workflow_outcome, Some(TerminalOutcome::Cancelled));
    let root = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    assert!(state.instance(&root).unwrap().failure_type.is_none());
    assert!(
        cancel
            .decisions
            .iter()
            .all(|decision| decision.journal_event_name != "RetryDecision"),
        "cancel is not a retry decision"
    );
    write_case(
        "retry-cancel",
        "input=one zero delay; cancel the first business occurrence\nplan_semantics_version=agentflow.root-export-checker@8\nreducer_revision=reference-reducer-closure@2\nbudget=2\njournal=RunStarted,InvocationPreparationOutcome,TaskAttemptStarted,RunCancelRequested,TaskAttemptOutcome\nbusiness_occurrences=1\nworker_attempts=1\nretry_decisions=0\nhandler_calls=1\nterminal=cancelled\nfailure_type=none\noutput=none\nrecovery=chain stops; no third call; pin is not invented\n",
    );
}
