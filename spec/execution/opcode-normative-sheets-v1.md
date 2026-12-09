# 13 Kernel Opcode Normative Semantics Sheets — v1

> Status: draft. The frozen semantic constraints below are extracted from the
> frozen v1 baseline (`docs/agent-workflow-architecture-research-v6.md` §22.4,
> §22.5, §22.8, §22.9, §22.10, §24.2, §24.10, §24.11, §24.12, §24.21, §24.22 and
> the consolidated SPEC appendix A). Where a section states only
> principle-level constraints without a machine-level definition, the missing
> machine fields are listed explicitly in the machine projection
> (`spec/tables/opcode-normative-sheets.json`); such sections are NOT machine-frozen
> and must not be presented as complete executable semantics.
>
> Frozen identities: opcode names and case numbers are the frozen ABI of
> `agentflow.semantic.ir@1` `ComputationBody` (Stable ABI Number Registry,
> `spec/registry/abi-numbers.json`); they are drift-checked against this
> projection and against `crates/af-ir` by `af-spec` conformance tests.

## Status vocabulary

- `machine_frozen` — the section's content is fully machine-checkable today with
  existing frozen artifacts (AFIDL shapes, ABI registry, IR model).
- `frozen_constraints` — principle-level normative statements confirmed by the
  frozen baseline; machine-level fields are pending and listed as
  `missing_machine_fields` in the projection. These sections do not constitute a
  complete executable state machine (TODO-ARTIFACT-003).
- `blocked` — awaiting normative text (TODO-RETRIEVE). Unused in this revision.

## Shared invariants across all 13 control opcodes

<a id="opcode-shared-decisions"></a>

### Internal Semantic Decision closure

The Internal Semantic Decision set is closed. Exactly five internal decision concepts exist in v1 (v6 §24.21): INVOKE task retry → AttemptRetryDecision; SELECT → SelectCaseChosen; RACE → RaceWinnerChosen; WHILE guard → IterationGuardDecision; RETRY → ComputationRetryDecision. TIMEOUT, PARALLEL fail-fast, the HANDLE matcher and Scope closure must be reconstructed from Plan, State and the canonical Journal order; they introduce no hidden decision event.

Decision concept ↔ canonical Journal event name mapping, confirmed by the v1 core event family (v6 §22.5): AttemptRetryDecision is recorded as the AttemptRetryDecision event; SelectCaseChosen as SelectCaseChosen; RaceWinnerChosen as RaceWinnerChosen; IterationGuardDecision as IterationGuardDecision; ComputationRetryDecision is recorded under the frozen event name RetryDecision (v6 §22.5). Neither the concept names nor the event names may be renamed to force the mapping symmetric.

<a id="opcode-shared-terminal-rule"></a>

### Latched forward outcome is not lifecycle terminal

For every control computation, `forward outcome latched` is not `lifecycle terminal` (v6 §24.21). Terminal requires the forward outcome to be determined AND owned children, cancellation and mandatory recovery to be closed. Computation instances progress ACTIVE → COMPLETING → TERMINAL; the CompletionLatch is separate from the TerminalOutcome (v6 §22.4).

### No external I/O on the control path

Control opcodes do not execute external I/O. A control opcode only transforms Semantic State and produces Runtime Commands (v6 §24.21). External effects exist only on the frozen effect path EffectDeclaration → EffectIntent → EffectGrant → Resource Adapter → External Resource → EffectReceipt (v6 §22.10), behind the canonical TaskAttemptStarted barrier (v6 §24.12).

### Frozen expansion order, Live Turn and quiescence

Control expansion order is frozen (v6 §22.8): Sequence lexical order, Parallel/Race canonical branch order, Foreach ascending index, Retry increasing ordinal, Compensation reverse effect-commit journal_seq. This fixes the logical creation order only; it does not prescribe physical Worker completion order.

A Live Turn applies one accepted external fact, runs deterministic internal microsteps, computes and applies semantic decisions, advances to quiescence, derives execution requirements and command obligations, and commits append_turn atomically (v6 §22.8). Quiescence: no enabled semantic microtransition exists when no new accepted external fact or live requirement resolution is pending; a Command ACK never breaks quiescence. Live and Replay share one decision function: Live computes then records; Replay computes then verifies the recorded decision; a mismatch is JournalSemanticMismatch (v6 §22.8).

### Closed Runtime Command set and ACK semantics

The Kernel Runtime Command set is closed at exactly 11 commands (v6 §24.10): ResolveInvocationPreparation, ScheduleTaskAttempt, CancelTaskAttempt, ScheduleTimer, CancelTimer, ArmWait, CancelWait, StartChildExecution, CancelChildExecution, EvaluateRuntimeObligation, CancelRuntimeObligation. There is no RunTask/RunAgent/CallModel/CallTool/CallHTTP/CreateInteraction/ReconcileEffect/WriteJournal/MutateState escape hatch. A Command is a requested action, never a fact (v6 §22.6); Handler ACK is accepted/duplicate/already_satisfied only and never means Started or Terminal (v6 §24.11).

### Canonical Journal event family

The v1 core Journal event family (v6 §22.5): RunStarted, RunPauseRequested, RunResumeRequested, RunCancelRequested, MigrationApplied, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, TaskAttemptLost, EffectReceiptRecorded, EffectReconciliationResolved, SignalAccepted, TimerFired, ObligationResolved, ChildStarted, ChildTerminal, SelectCaseChosen, RaceWinnerChosen, IterationGuardDecision, RetryDecision, AttemptRetryDecision, ManualRecoveryResolution. Heartbeat, Progress, Worker assignment, TimerScheduled, WaitArmed, SequenceAdvanced, ValueBound and Command ACK never enter the Canonical Journal (v6 §22.5).

### Effect receipt states

Effect receipt states are frozen (v6 §22.10): NOT_APPLIED, APPLIED, PARTIALLY_APPLIED, UNKNOWN. UNKNOWN is not a Failure alias and must be reconciled first; reconciliation is a controlled effect returning APPLIED / NOT_APPLIED / PARTIALLY_APPLIED / STILL_UNKNOWN.

---

## INVOKE@1 — case_no 1

<a id="opcode-invoke"></a>

INVOKE calls an exact pinned component contract. Zero local children.

### Static Inputs

<a id="opcode-invoke-static_inputs"></a>

- Body variant `ComputationBody::invoke` case_no 1 of `agentflow.semantic.ir@1` (Stable ABI Number Registry); body shape `InvokeBody { contract, inputs, resources }` (af-ir model; spec/idl/semantic-ir.afidl).
- The contract is pinned by an exact digest: ContractRefKind::Component references resolve in the frozen `component-contract` HashV1 domain (af-ir ContractRefKind::digest_domain).
- Inputs are pure-expression bindings (`InputBinding { port_no, expression }`); resources are logical slot bindings; there are zero local children.

### Durable State Shape

<a id="opcode-invoke-durable_state_shape"></a>

- TaskInvocation and TaskAttempt are strictly distinguished; Task Retry creates a new Attempt, not a new Invocation (v6 §22.9).
- The AttemptEnvelope binds at minimum: Run/Epoch/Invocation/Attempt, Task Contract, Implementation ref, Input ref, ExecutionRequirements, Authority refs, ResourceHandle refs, Credential requirements, Usage/Recovery contract and Execution Lease (v6 §22.9).
- Canonical state carries Invocation/Attempt logical states and ComputationInstance states (v6 §22.7).

Missing machine fields (NOT machine-frozen):

- field-level AFIDL for the invocation/attempt instance state records
- machine schema of AttemptEnvelope fields beyond the frozen minimum-binding list

### Entry Rule

<a id="opcode-invoke-entry_rule"></a>

- Invocation preparation is requested with ResolveInvocationPreparation and its outcome is the InvocationPreparationOutcome journal fact (v6 §22.5, §24.10).
- ResolveInvocationPreparation has no cancel pair; a stale preparation goes stale via PreparationGeneration and state validation (v6 §24.11).
- Task attempts are requested with ScheduleTaskAttempt (v6 §24.10).

Missing machine fields (NOT machine-frozen):

- exact machine precondition predicate over state fields for scheduling the first attempt

### Deterministic Microsteps

<a id="opcode-invoke-deterministic_microsteps"></a>

- Microsteps run inside the frozen Live Turn order and control expansion order (v6 §22.8; shared sheet section).
- The Reducer reads only immutable Plan/Profile/State/Journal facts/Value refs (v6 §22.8).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (requires the Pure Reference Interpreter, TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-invoke-journal_dependencies"></a>

- The attempt lifecycle is journaled as TaskAttemptStarted / TaskAttemptOutcome / TaskAttemptLost facts (v6 §22.5).
- Task retry decisions are journaled as AttemptRetryDecision facts (v6 §22.5, §24.21).

Missing machine fields (NOT machine-frozen):

- per-event payload schemas (the JournalEventEnvelope is frozen at v6 §22.5; per-event_type payloads are not materialized)

### Internal Decisions

<a id="opcode-invoke-internal_decisions"></a>

- INVOKE task retry produces AttemptRetryDecision (v6 §24.21). This is the only internal decision INVOKE may produce.

### Runtime Commands

<a id="opcode-invoke-runtime_commands"></a>

- INVOKE emits only commands from the closed 11-command set (v6 §24.10).

### Cancellation

<a id="opcode-invoke-cancellation"></a>

- Cancellation is cooperative; a cancel request never equals revocation of already-dispatched external effects (SPEC §3.4).
- Cancel-before-start must establish a durable CANCEL_TOMBSTONE; a late Start after the tombstone cannot revive the target (v6 §24.11).
- Attempt Start/Cancel pairs use the frozen Handler target FSM ABSENT → ACTIVE → CANCEL_TOMBSTONE → TERMINAL (v6 §24.11).

### Failure / Timeout

<a id="opcode-invoke-failure_timeout"></a>

- After Started, a lost worker must fence and form TaskAttemptLost; the same Attempt is never transparently re-run (v6 §24.12).
- Stale-generation Terminal Outcomes are rejected, but trusted late EffectReceipt/UsageReceipt evidence is still recorded (v6 §22.9).

Missing machine fields (NOT machine-frozen):

- machine form of the TaskAttemptOutcome value set

### Recovery

<a id="opcode-invoke-recovery"></a>

- Whether to retry after TaskAttemptLost is decided by the Reducer only after recovery is closed, and retry creates a new AttemptId (v6 §24.12).
- Pre-start lease reassignment may reuse the same Attempt; post-Started loss may not (v6 §22.9).

Missing machine fields (NOT machine-frozen):

- machine rule for retry-count interaction with leases across owner failover

### Terminal

<a id="opcode-invoke-terminal"></a>

- Terminal Outcome must land durable input/output refs before commit (v6 §22.9).
- Terminal states are immutable (v6 §22.7).

### Replay

<a id="opcode-invoke-replay"></a>

- Replay verifies recorded AttemptRetryDecision facts against recomputation; mismatch is JournalSemanticMismatch (v6 §22.8).

### Conformance Vectors

<a id="opcode-invoke-conformance_vectors"></a>

- Static sheet conformance: SUITE-OPCODE-SHEETS-STATIC. Scenario vectors: the invoke cases of the opcode scenario corpus (scenario_specified). Runtime golden: draft_blocked (TODO-ARTIFACT-003) — no Reference Interpreter and no frozen state model exist.

### Invariants

<a id="opcode-invoke-invariants"></a>

- `invoke.inv.started-barrier` — No effect-capable component code runs before the canonical TaskAttemptStarted fact and the StartPermit (v6 §24.12). (v6 §24.12)
- `invoke.inv.attempt-ordinal` — Attempt ordinals are continuous and at most one business non-terminal Attempt exists per invocation (v6 §22.7 StateInvariantChecker). (v6 §22.7)
- `invoke.inv.task-retry-new-attempt` — Task retry creates a new AttemptId decided by the Reducer after recovery is closed; it never reuses or mutates the lost Attempt (v6 §24.12). (v6 §24.12)

---

## AWAIT@1 — case_no 2

<a id="opcode-await"></a>

AWAIT is a passive durable wait; it consults the early-signal mailbox first and has no implicit timeout.

### Static Inputs

<a id="opcode-await-static_inputs"></a>

- Body variant `ComputationBody::await` case_no 2; body shape `AwaitBody { signal_type: TypeSchemaRef, correlation: ExpressionId }` (af-ir).
- Zero local children; no built-in timeout — timeouts exist only by composition with TIMEOUT (af-ir model doc; v6 §24.21).

### Durable State Shape

<a id="opcode-await-durable_state_shape"></a>

- Canonical state contains Wait and pending Signal mailbox state (v6 §22.7).
- AWAIT suspends durably without occupying a Worker (SPEC §3.5).

Missing machine fields (NOT machine-frozen):

- AFIDL schema of the pending-wait record and the per-Run signal mailbox record

### Entry Rule

<a id="opcode-await-entry_rule"></a>

- On entry, AWAIT consults the early-signal mailbox first (v6 §24.21): a signal that arrived before the wait was armed is consumed from the durable mailbox instead of being lost.
- The wait is armed with ArmWait (v6 §24.10).

Missing machine fields (NOT machine-frozen):

- exact correlation-match predicate over signal payloads

### Deterministic Microsteps

<a id="opcode-await-deterministic_microsteps"></a>

- Mailbox consumption is a reducer microstep inside the Live Turn order (v6 §22.8).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-await-journal_dependencies"></a>

- Accepted signals are journaled as SignalAccepted after ingress validation, normalization and durable persistence (SPEC §3.5).

Missing machine fields (NOT machine-frozen):

- SignalAccepted payload schema

### Internal Decisions

<a id="opcode-await-internal_decisions"></a>

- AWAIT produces no internal semantic decision (v6 §24.21 closed set).

### Runtime Commands

<a id="opcode-await-runtime_commands"></a>

- AWAIT uses ArmWait/CancelWait only (v6 §24.10).

### Cancellation

<a id="opcode-await-cancellation"></a>

- CancelWait uses the Wait Start/Cancel pair with a durable cancel-before-start tombstone (v6 §24.11).

### Failure / Timeout

<a id="opcode-await-failure_timeout"></a>

- AWAIT has no implicit timeout (v6 §24.21); TIMEOUT(AWAIT(...)) is the only bound form.

### Recovery

<a id="opcode-await-recovery"></a>

- The suspended wait and unconsumed mailbox entries are reconstructable from the canonical Journal alone (SPEC §3.5 durable mailbox).

### Terminal

<a id="opcode-await-terminal"></a>

- AWAIT reaches terminal when a matching signal is consumed from the durable mailbox; a signal is consumed at most once (v6 §22.7 StateInvariantChecker).

### Replay

<a id="opcode-await-replay"></a>

- Mailbox consumption order is reconstructed from canonical Journal order (v6 §24.21).

### Conformance Vectors

<a id="opcode-await-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: await cases of the opcode scenario corpus, including the early-signal mailbox case. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-await-invariants"></a>

- `await.inv.early-signal-mailbox` — A signal accepted before the wait was armed is consumed from the durable mailbox; the early-signal race is resolved by the mailbox, never lost (SPEC §3.5; v6 §24.21). (SPEC §3.5; v6 §24.21)
- `await.inv.single-consumption` — A signal is consumed at most once (v6 §22.7 StateInvariantChecker). (v6 §22.7)
- `await.inv.no-implicit-timeout` — AWAIT has no implicit timeout; bounding requires explicit TIMEOUT composition (v6 §24.21). (v6 §24.21)

---

## SEQUENCE@1 — case_no 3

<a id="opcode-sequence"></a>

SEQUENCE composes children in list order; at most one child is active at any time.

### Static Inputs

<a id="opcode-sequence-static_inputs"></a>

- Body variant `ComputationBody::sequence` case_no 3; body shape `SequenceBody { children: Vec<ComputationId> }` (af-ir).
- The list order IS the semantic execution order and is never canonically re-sorted (af-ir model doc).

### Durable State Shape

<a id="opcode-sequence-durable_state_shape"></a>

- Per-child ComputationInstance states live in the canonical state (v6 §22.7).

Missing machine fields (NOT machine-frozen):

- machine schema of the per-child cursor / active-child record

### Entry Rule

<a id="opcode-sequence-entry_rule"></a>

- A child starts only when the previous child reached Success (v6 §22.4); at most one child is active at any time (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- machine predicate for 'active child'

### Deterministic Microsteps

<a id="opcode-sequence-deterministic_microsteps"></a>

- Sequence expands in lexical order (v6 §22.8).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-sequence-journal_dependencies"></a>

- No Sequence-specific decision or command exists; sequencing is reconstructed from Plan, State and canonical Journal order (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- the v1 core event family names no dedicated event for non-subflow computation terminalization; sequencing must be reconstructed from canonical Journal order (v6 §24.21) — the exact event/payload, if any, is an open machine field

### Internal Decisions

<a id="opcode-sequence-internal_decisions"></a>

- SEQUENCE produces no internal semantic decision (v6 §24.21).

### Runtime Commands

<a id="opcode-sequence-runtime_commands"></a>

- SEQUENCE emits no Sequence-specific command; child start/stop reuses each child's own commands (v6 §24.10).

### Cancellation

<a id="opcode-sequence-cancellation"></a>

- Cancelling SEQUENCE cancels the active child cooperatively; the CompletionLatch waits for owned children before terminal (v6 §22.4, §24.21).

### Failure / Timeout

<a id="opcode-sequence-failure_timeout"></a>

- A non-Success child stops the sequence: the next child never becomes active (v6 §22.4).

### Recovery

<a id="opcode-sequence-recovery"></a>

- The sequence position is reconstructable from canonical Journal order (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- machine field for the persisted cursor position

### Terminal

<a id="opcode-sequence-terminal"></a>

- Forward outcome latched is not lifecycle terminal; terminal requires owned children closed (v6 §24.21).

### Replay

<a id="opcode-sequence-replay"></a>

- Child order and advancement are reconstructed from the canonical Journal (v6 §22.8).

### Conformance Vectors

<a id="opcode-sequence-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: sequence cases of the opcode scenario corpus. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-sequence-invariants"></a>

- `sequence.inv.single-active-child` — At most one child of a SEQUENCE is active at any time (v6 §24.21). (v6 §24.21)
- `sequence.inv.order-not-resorted` — The children list order is the semantic execution order and is never re-sorted (af-ir model doc). (af-ir; v6 §22.8)
- `sequence.inv.success-gates-next` — The next child starts only after the previous child reached Success (v6 §22.4). (v6 §22.4)

---

## SELECT@1 — case_no 4

<a id="opcode-select"></a>

SELECT dispatches to exactly one case chosen by an int64 selector; the choice is a recorded semantic decision.

### Static Inputs

<a id="opcode-select-static_inputs"></a>

- Body variant `ComputationBody::select` case_no 4; body shape `SelectBody { selector: ExpressionId, cases: Vec<SelectCase{ordinal, child}> }` (af-ir).
- The selector is a pure expression of type int64 producing the exact case ordinal (af-ir).

### Durable State Shape

<a id="opcode-select-durable_state_shape"></a>

- The chosen case is part of the canonical state and is reconstructed from the SelectCaseChosen journal fact (v6 §22.5, §24.21).

Missing machine fields (NOT machine-frozen):

- machine schema of the chosen-case slot

### Entry Rule

<a id="opcode-select-entry_rule"></a>

- Exactly one case is chosen per execution; SelectCaseChosen is a semantic decision (v6 §22.4).

Missing machine fields (NOT machine-frozen):

- machine error kind for a selector value outside the declared case set (fail-closed is frozen; the error classification is not materialized)

### Deterministic Microsteps

<a id="opcode-select-deterministic_microsteps"></a>

- The selector is evaluated as a pure, bounded, deterministic, versioned expression (SPEC §2.3).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-select-journal_dependencies"></a>

- The chosen ordinal is recorded as a SelectCaseChosen journal fact (v6 §22.5).

Missing machine fields (NOT machine-frozen):

- SelectCaseChosen payload schema

### Internal Decisions

<a id="opcode-select-internal_decisions"></a>

- SELECT produces exactly SelectCaseChosen and no other internal decision (v6 §24.21).

### Runtime Commands

<a id="opcode-select-runtime_commands"></a>

- SELECT emits no Select-specific command; the chosen child starts through its own commands (v6 §24.10).

### Cancellation

<a id="opcode-select-cancellation"></a>

- Cancelling SELECT cancels the chosen child cooperatively; unchosen cases never started (v6 §24.21 general rules).

### Failure / Timeout

<a id="opcode-select-failure_timeout"></a>

- A selector value outside the declared closed case set is rejected, never silently repaired (closed case set, af-ir; fail-closed SPEC §4.2).

### Recovery

<a id="opcode-select-recovery"></a>

- The chosen case is rebuilt from the SelectCaseChosen fact during replay (v6 §22.8).

### Terminal

<a id="opcode-select-terminal"></a>

- Forward outcome latched is not lifecycle terminal; the chosen child must be closed (v6 §24.21).

### Replay

<a id="opcode-select-replay"></a>

- Replay recomputes the selector and verifies the recorded SelectCaseChosen; mismatch is JournalSemanticMismatch (v6 §22.8).

### Conformance Vectors

<a id="opcode-select-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: select cases of the opcode scenario corpus. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-select-invariants"></a>

- `select.inv.unique-case` — Exactly one case is chosen per SELECT execution (v6 §22.4). (v6 §22.4)
- `select.inv.decision-journaled` — SelectCaseChosen is a canonical journal fact verified on replay, never recomputed freely (v6 §22.5, §22.8). (v6 §22.5, §22.8)
- `select.inv.closed-case-set` — A selector value outside the declared case set fails closed (v6 §22.4 closed case semantics; SPEC §4.2 fail-closed). (v6 §22.4)

---

## PARALLEL@1 — case_no 5

<a id="opcode-parallel"></a>

PARALLEL runs owned branches under a completion mode (all / fail_fast) with a semantic concurrency bound and deterministic aggregation.

### Static Inputs

<a id="opcode-parallel-static_inputs"></a>

- Body variant `ComputationBody::parallel` case_no 5; body shape `ParallelBody { mode: ParallelMode(all|fail_fast), branches, max_inflight: Option<u32> (Some(0) invalid), output_bindings }` (af-ir).
- Output mapping is explicit: each parent output port is bound to one branch child's output port (af-ir ParallelOutputBinding).

### Durable State Shape

<a id="opcode-parallel-durable_state_shape"></a>

- Per-branch ComputationInstance states live in the canonical state (v6 §22.7).

Missing machine fields (NOT machine-frozen):

- machine schema of per-branch instance records and the aggregate buffer

### Entry Rule

<a id="opcode-parallel-entry_rule"></a>

- Branches are created in canonical branch order (v6 §22.8).

Missing machine fields (NOT machine-frozen):

- machine admission rule for branch starts under max_inflight

### Deterministic Microsteps

<a id="opcode-parallel-deterministic_microsteps"></a>

- ALL aggregates deterministically by child ordinal (v6 §24.21).
- Parallel expands in canonical branch order (v6 §22.8).

Missing machine fields (NOT machine-frozen):

- machine table of the value join performed by output bindings at terminal

### Journal Dependencies

<a id="opcode-parallel-journal_dependencies"></a>

- Branches that are task invocations journal TaskAttemptStarted/TaskAttemptOutcome facts (v6 §22.5).

Missing machine fields (NOT machine-frozen):

- as with SEQUENCE, no dedicated event name exists for non-subflow branch terminalization; branch closure is reconstructed from canonical Journal order (v6 §24.21)

### Internal Decisions

<a id="opcode-parallel-internal_decisions"></a>

- PARALLEL produces no internal semantic decision: the fail-fast primary cause is reconstructed from Plan/State/canonical Journal order (v6 §24.21).

### Runtime Commands

<a id="opcode-parallel-runtime_commands"></a>

- PARALLEL emits no Parallel-specific command; sibling cancellation reuses each child's own cancel command (e.g. CancelTaskAttempt for task children) (v6 §24.10).

### Cancellation

<a id="opcode-parallel-cancellation"></a>

- FAIL_FAST: the first canonical non-success latches the primary cause, cancels remaining siblings, and waits for their terminal closure (v6 §22.4, §24.21).
- Owned sibling closure is required before the parallel itself can reach terminal (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- machine rule fixing the order in which remaining siblings receive their cancel commands after the latch

### Failure / Timeout

<a id="opcode-parallel-failure_timeout"></a>

- The fail-fast latch is the first canonical non-success in journal order (v6 §22.4, §24.21); the journal_seq is a total order, so the latch is unique.

### Recovery

<a id="opcode-parallel-recovery"></a>

- Branch states, the latch and the aggregate are reconstructed from canonical Journal order (v6 §24.21).

### Terminal

<a id="opcode-parallel-terminal"></a>

- ALL waits for every branch; forward outcome latched is not lifecycle terminal (v6 §24.21).

### Replay

<a id="opcode-parallel-replay"></a>

- Replay rebuilds branch order, latch and aggregate from the canonical Journal (v6 §22.8).

### Conformance Vectors

<a id="opcode-parallel-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: parallel cases of the opcode scenario corpus, including the FAIL_FAST owned-closure case. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-parallel-invariants"></a>

- `parallel.inv.ordinal-aggregate` — ALL aggregates by child ordinal deterministically (v6 §24.21). (v6 §24.21)
- `parallel.inv.fail-fast-latch` — FAIL_FAST latches the first canonical non-success as the primary cause (v6 §22.4). (v6 §22.4)
- `parallel.inv.owned-closure-before-terminal` — Owned siblings must reach terminal closure before PARALLEL terminates, in both modes (v6 §24.21). (v6 §24.21)
- `parallel.inv.max-inflight-bound` — max_inflight is a semantic concurrency bound; Some(0) is invalid (af-ir). (af-ir)

---

## RACE@1 — case_no 6

<a id="opcode-race"></a>

RACE runs at least two branches; the first canonical terminal wins, and loser effects are never erased.

### Static Inputs

<a id="opcode-race-static_inputs"></a>

- Body variant `ComputationBody::race` case_no 6; body shape `RaceBody { branches: Vec<RaceBranch{ordinal, child}> }` (af-ir).
- At least two branches; one output interface; no winner policy in the IR (af-ir model doc).

### Durable State Shape

<a id="opcode-race-durable_state_shape"></a>

- The winner is part of the canonical state, reconstructed from the RaceWinnerChosen journal fact (v6 §22.5, §24.21).

Missing machine fields (NOT machine-frozen):

- machine schema of the winner slot and per-branch closure records

### Entry Rule

<a id="opcode-race-entry_rule"></a>

- Branches are created in canonical branch order (v6 §22.8).

### Deterministic Microsteps

<a id="opcode-race-deterministic_microsteps"></a>

- FIRST_TERMINAL: the winner is decided by canonical terminal order (v6 §24.21); journal_seq is a total per-Run order, so the winner is unique.

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-race-journal_dependencies"></a>

- The winner is recorded as a RaceWinnerChosen journal fact (v6 §22.5).

Missing machine fields (NOT machine-frozen):

- RaceWinnerChosen payload schema

### Internal Decisions

<a id="opcode-race-internal_decisions"></a>

- RACE produces exactly RaceWinnerChosen and no other internal decision (v6 §24.21).

### Runtime Commands

<a id="opcode-race-runtime_commands"></a>

- Loser cancellation reuses each child's own cancel command (v6 §24.10).

### Cancellation

<a id="opcode-race-cancellation"></a>

- Losers are cancelled cooperatively after the winner is latched; cancellation waits for loser terminal closure (v6 §24.21).

### Failure / Timeout

<a id="opcode-race-failure_timeout"></a>

- A loser's failure does not become the race outcome; only the winner's canonical terminal result does (v6 §22.4, §24.21).

### Recovery

<a id="opcode-race-recovery"></a>

- The winner and loser closure states are rebuilt from the canonical Journal (v6 §24.21).

### Terminal

<a id="opcode-race-terminal"></a>

- Race terminal requires winner result plus loser closure; loser effects are not erased by cancellation (v6 §24.21).

### Replay

<a id="opcode-race-replay"></a>

- Replay recomputes the winner from canonical terminal order and verifies the recorded RaceWinnerChosen (v6 §22.8).

### Conformance Vectors

<a id="opcode-race-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: race cases of the opcode scenario corpus, including the loser-effect-preservation case. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-race-invariants"></a>

- `race.inv.winner-unique` — The race winner is unique and decided by canonical terminal order (v6 §22.7, §24.21). (v6 §22.7, §24.21)
- `race.inv.loser-effects-preserved` — Loser effects are not erased by loser cancellation (v6 §24.21). (v6 §24.21)

---

## ITERATE@1 — case_no 7

<a id="opcode-iterate"></a>

ITERATE is the single loop opcode with two modes: FOREACH (snapshot source, ordinal results) and WHILE (pure guard, recorded decision, explicit budget).

### Static Inputs

<a id="opcode-iterate-static_inputs"></a>

- Body variant `ComputationBody::iterate` case_no 7; body shape `IterateBody` = `Foreach { source: ExpressionId, item_slot, body: ComputationId, carry, max_inflight: Option<u32> }` or `While { guard: ExpressionId, body: ComputationId, carry, max_iterations: u32 > 0 }` (af-ir).
- The two loop modes are members of one opcode, not a fourteenth kernel opcode (af-ir model doc).
- Loop-carried values are SSA-style `LoopCarriedBinding { slot, initial, body_output_port }` without mutation (af-ir).

### Durable State Shape

<a id="opcode-iterate-durable_state_shape"></a>

- Loop state is carried in canonical ComputationInstance state (v6 §22.7).

Missing machine fields (NOT machine-frozen):

- machine schema of the loop cursor, iteration index and carry slot bindings

### Entry Rule

<a id="opcode-iterate-entry_rule"></a>

- FOREACH materializes its source exactly once as a fixed snapshot (v6 §24.21).
- The WHILE guard is a pure expression and every guard evaluation is recorded as IterationGuardDecision (v6 §24.21).
- Every loop has an explicit bound: FOREACH max_inflight over a finite source; WHILE max_iterations > 0 — v1 has no unbounded while (v6 §22.4, af-ir).

Missing machine fields (NOT machine-frozen):

- machine form of the FOREACH source snapshot materialization

### Deterministic Microsteps

<a id="opcode-iterate-deterministic_microsteps"></a>

- Foreach expands in ascending index order (v6 §22.8).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-iterate-journal_dependencies"></a>

- WHILE guard evaluations are journaled as IterationGuardDecision facts (v6 §22.5).

Missing machine fields (NOT machine-frozen):

- IterationGuardDecision payload schema

### Internal Decisions

<a id="opcode-iterate-internal_decisions"></a>

- ITERATE produces exactly IterationGuardDecision (WHILE mode) and no other internal decision (v6 §24.21).

### Runtime Commands

<a id="opcode-iterate-runtime_commands"></a>

- ITERATE emits no Iterate-specific command; the loop body starts through its own commands (v6 §24.10).

### Cancellation

<a id="opcode-iterate-cancellation"></a>

- Cancelling ITERATE cancels the active body occurrence cooperatively; the CompletionLatch waits for owned body occurrences (v6 §24.21).

### Failure / Timeout

<a id="opcode-iterate-failure_timeout"></a>

- A body failure terminates the loop per the owning control semantics; results already produced keep their ordinals (v6 §22.4).

### Recovery

<a id="opcode-iterate-recovery"></a>

- The cursor, guard history and produced ordinals are reconstructable from the canonical Journal (v6 §24.21).

### Terminal

<a id="opcode-iterate-terminal"></a>

- FOREACH results aggregate by ascending ordinal (v6 §24.21); forward outcome latched is not lifecycle terminal (v6 §24.21).

### Replay

<a id="opcode-iterate-replay"></a>

- Replay recomputes guard decisions and verifies the recorded IterationGuardDecision facts (v6 §22.8).

### Conformance Vectors

<a id="opcode-iterate-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: iterate cases of the opcode scenario corpus. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-iterate-invariants"></a>

- `iterate.inv.foreach-snapshot-once` — The FOREACH source is materialized exactly once as a fixed snapshot (v6 §24.21). (v6 §24.21)
- `iterate.inv.while-guard-pure` — The WHILE guard is pure and every evaluation is recorded as IterationGuardDecision (v6 §24.21). (v6 §24.21)
- `iterate.inv.explicit-bound` — Every loop carries an explicit bound; v1 has no unbounded while (v6 §22.4). (v6 §22.4)
- `iterate.inv.ascending-index` — Foreach expands and aggregates in ascending index order (v6 §22.8, §24.21). (v6 §22.8)

---

## RETRY@1 — case_no 8

<a id="opcode-retry"></a>

RETRY re-executes one owned child as explicit computation occurrences; occurrence count is exactly 1 + len(delays), and the next occurrence requires the previous one terminal with mandatory recovery closed.

### Static Inputs

<a id="opcode-retry-static_inputs"></a>

- Body variant `ComputationBody::retry` case_no 8; body shape `RetryBody { child: ComputationId, delays: Vec<Duration> }` with each delay >= 0 (af-ir).
- Maximum occurrence count is exactly 1 + len(delays); the delay order is semantic and never re-sorted (af-ir model doc).

### Durable State Shape

<a id="opcode-retry-durable_state_shape"></a>

- Computation occurrences are distinct from task attempts (v6 §22.4).

Missing machine fields (NOT machine-frozen):

- machine schema of the occurrence counter and per-occurrence outcome records

### Entry Rule

<a id="opcode-retry-entry_rule"></a>

- The next occurrence is produced only when the previous occurrence is terminal AND mandatory recovery is closed (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- machine predicate for 'mandatory recovery closed'

### Deterministic Microsteps

<a id="opcode-retry-deterministic_microsteps"></a>

- Retry expands in increasing occurrence ordinal (v6 §22.8).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-retry-journal_dependencies"></a>

- Computation retry decisions are journaled as RetryDecision facts (v6 §22.5). The journal event name RetryDecision carries the ComputationRetryDecision concept of v6 §24.21.

Missing machine fields (NOT machine-frozen):

- RetryDecision payload schema

### Internal Decisions

<a id="opcode-retry-internal_decisions"></a>

- RETRY produces exactly ComputationRetryDecision (v6 §24.21), recorded under the frozen journal event name RetryDecision (v6 §22.5).

### Runtime Commands

<a id="opcode-retry-runtime_commands"></a>

- A zero delay is a legal immediate retry and creates no Timer (v6 §22.4).

Missing machine fields (NOT machine-frozen):

- machine rule whether a positive inter-occurrence delay is armed through ScheduleTimer or handled without a Timer; v6 §22.4 freezes only that a zero delay needs no Timer

### Cancellation

<a id="opcode-retry-cancellation"></a>

- Cancelling RETRY cancels the active occurrence cooperatively and stops the occurrence chain (v6 §24.21).

### Failure / Timeout

<a id="opcode-retry-failure_timeout"></a>

- Computation Retry and Task Attempt Retry are separate mechanisms (v6 §22.4): computation occurrences retry the whole child computation; task attempts retry inside INVOKE.

### Recovery

<a id="opcode-retry-recovery"></a>

- The occurrence counter and closed recoveries are reconstructable from the canonical Journal (v6 §24.21).

### Terminal

<a id="opcode-retry-terminal"></a>

- When the occurrence budget is exhausted, RETRY terminates with the last occurrence outcome; forward outcome latched is not lifecycle terminal (v6 §24.21).

### Replay

<a id="opcode-retry-replay"></a>

- Replay recomputes ComputationRetryDecision and verifies the recorded RetryDecision facts (v6 §22.8).

### Conformance Vectors

<a id="opcode-retry-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: retry cases of the opcode scenario corpus, including the occurrence-separation case. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-retry-invariants"></a>

- `retry.inv.occurrence-separation` — Computation occurrences and Task Attempts are separate retry mechanisms and never conflated (v6 §22.4). (v6 §22.4)
- `retry.inv.recovery-closed-gate` — The next occurrence starts only after the previous occurrence is terminal and mandatory recovery is closed (v6 §24.21). (v6 §24.21)
- `retry.inv.occurrence-budget` — The occurrence count is exactly 1 + len(delays) (af-ir). (af-ir)

---

## TIMEOUT@1 — case_no 9

<a id="opcode-timeout"></a>

TIMEOUT bounds one child by a duration-valued expression; the child-vs-timer winner is decided by canonical Journal order and is immutable.

### Static Inputs

<a id="opcode-timeout-static_inputs"></a>

- Body variant `ComputationBody::timeout` case_no 9; body shape `TimeoutBody { child: ComputationId, timeout: ExpressionId }` (af-ir).
- The bound is a duration-valued pure expression; no timer state lives in the IR (af-ir model doc).

### Durable State Shape

<a id="opcode-timeout-durable_state_shape"></a>

- Timers are runtime objects, not kernel primitives; TimerFired is the journal fact (v6 §22.5, SPEC §2.1).

Missing machine fields (NOT machine-frozen):

- machine schema of the armed-timer reference and winner slot

### Entry Rule

<a id="opcode-timeout-entry_rule"></a>

- TIMEOUT arms a timer and starts the owned child; both race in canonical Journal order (v6 §22.4, §24.21).

Missing machine fields (NOT machine-frozen):

- machine rule fixing whether the timer is armed before or concurrently with the child start

### Deterministic Microsteps

<a id="opcode-timeout-deterministic_microsteps"></a>

- The child-vs-timer winner is decided by canonical Journal order and is immutable (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-timeout-journal_dependencies"></a>

- A fired timer is journaled as TimerFired (v6 §22.5); TimerScheduled is explicitly NOT a journal fact (v6 §22.5).

Missing machine fields (NOT machine-frozen):

- TimerFired payload schema

### Internal Decisions

<a id="opcode-timeout-internal_decisions"></a>

- TIMEOUT produces no internal semantic decision; the winner is reconstructed from canonical Journal order (v6 §24.21).

### Runtime Commands

<a id="opcode-timeout-runtime_commands"></a>

- TIMEOUT uses ScheduleTimer/CancelTimer from the closed 11-command set (v6 §24.10).

### Cancellation

<a id="opcode-timeout-cancellation"></a>

- When the timer wins, the child is cancelled but the parent waits for the child's closure (v6 §22.4).
- Timer Start/Cancel pairs support the durable cancel-before-start tombstone (v6 §24.11).

### Failure / Timeout

<a id="opcode-timeout-failure_timeout"></a>

- A timer win yields the explicit TimedOut condition, which HANDLE can match; it is distinct from parent Cancellation (v6 §22.4).

### Recovery

<a id="opcode-timeout-recovery"></a>

- The armed timer reference and winner are rebuilt from the canonical Journal (v6 §24.21).

### Terminal

<a id="opcode-timeout-terminal"></a>

- The winner is immutable; after a timer win the parent may remain COMPLETING while the child closes — forward outcome latched is not lifecycle terminal (v6 §24.21).

### Replay

<a id="opcode-timeout-replay"></a>

- Replay reconstructs the winner from canonical Journal order; it is identical to the live winner by the shared decision function (v6 §22.8).

### Conformance Vectors

<a id="opcode-timeout-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: timeout cases of the opcode scenario corpus, including the journal-order race case. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-timeout-invariants"></a>

- `timeout.inv.journal-order-winner` — The child-vs-timer winner is decided by canonical Journal order (v6 §24.21). (v6 §24.21)
- `timeout.inv.winner-immutable` — The winner, once latched, is immutable (v6 §24.21). (v6 §24.21)
- `timeout.inv.child-closure-before-terminal` — After a timer win the child is cancelled but the parent waits for the child's closure (v6 §22.4). (v6 §22.4)

---

## HANDLE@1 — case_no 10

<a id="opcode-handle"></a>

HANDLE protects one child with an ordered, statically closed and disjoint matcher over Failure and explicit TimedOut; parent Cancelled is not catchable.

### Static Inputs

<a id="opcode-handle-static_inputs"></a>

- Body variant `ComputationBody::handle` case_no 10; body shape `HandleBody { child: ComputationId, clauses: Vec<HandleClause{ordinal, match: Failure(TypeSchemaRef)|TimedOut, handler}> }` (af-ir).
- The matcher set is deliberately closed with no `cancelled` case: parent cancellation is not an ordinary failure handler (af-ir model doc).

### Durable State Shape

<a id="opcode-handle-durable_state_shape"></a>

- The matched clause is canonical state, reconstructed from the Journal (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- machine schema of the matched-clause slot

### Entry Rule

<a id="opcode-handle-entry_rule"></a>

- The matcher is statically closed and disjoint (v6 §24.21).
- Handler clauses are ordered by HandlerOrdinal (af-ir).

Missing machine fields (NOT machine-frozen):

- machine reference to the static disjointness validation over clause failure types (the requirement is frozen; its validator anchor is not materialized in the IR checker surface)

### Deterministic Microsteps

<a id="opcode-handle-deterministic_microsteps"></a>

- Clause matching is a pure function of the child's terminal condition (v6 §22.4).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-handle-journal_dependencies"></a>

- HANDLE introduces no hidden decision event (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- no Handle-specific event exists in the v1 core event family; the matched clause is reconstructed from child terminal facts and canonical Journal order (v6 §24.21)

### Internal Decisions

<a id="opcode-handle-internal_decisions"></a>

- HANDLE produces no internal semantic decision (v6 §24.21).

### Runtime Commands

<a id="opcode-handle-runtime_commands"></a>

- HANDLE emits no Handle-specific command; handlers start through their own commands (v6 §24.10).

### Cancellation

<a id="opcode-handle-cancellation"></a>

- Parent Cancelled propagates through HANDLE and is never caught by a clause (v6 §22.4, §24.21).

### Failure / Timeout

<a id="opcode-handle-failure_timeout"></a>

- HANDLE handles Failure and the explicit TimedOut condition only (v6 §22.4); a TimedOut match is produced by TIMEOUT, not by HANDLE itself.

### Recovery

<a id="opcode-handle-recovery"></a>

- The matched clause and handler progress are rebuilt from the canonical Journal (v6 §24.21).

### Terminal

<a id="opcode-handle-terminal"></a>

- The handler's outcome defines the protected forward outcome; forward outcome latched is not lifecycle terminal (v6 §24.21).

### Replay

<a id="opcode-handle-replay"></a>

- Clause matching is recomputed deterministically from the child terminal condition on replay (v6 §22.8).

### Conformance Vectors

<a id="opcode-handle-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: handle cases of the opcode scenario corpus, including the parent-Cancelled-passthrough case. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-handle-invariants"></a>

- `handle.inv.closed-disjoint-matcher` — The matcher is statically closed and disjoint (v6 §24.21). (v6 §24.21)
- `handle.inv.cancelled-not-catchable` — Parent Cancelled is never caught by a handler clause (v6 §22.4, §24.21). (v6 §22.4, §24.21)
- `handle.inv.ordered-clauses` — Handler clauses are matched in HandlerOrdinal order (af-ir). (af-ir)

---

## SCOPE@1 — case_no 11

<a id="opcode-scope"></a>

SCOPE performs ownership/authority/resource/budget attenuation over one owned child; there is no implicit detach.

### Static Inputs

<a id="opcode-scope-static_inputs"></a>

- Body variant `ComputationBody::scope` case_no 11; body shape `ScopeBody { child: ComputationId, resources: Vec<ResourceSlotId> }` (af-ir).
- Statically owned logical resources are declared in the body (af-ir).

### Durable State Shape

<a id="opcode-scope-durable_state_shape"></a>

- The Scope tree is part of the canonical state via owning_scope_id (v6 §22.7).
- Child authority can only narrow, never widen (SPEC §4).

Missing machine fields (NOT machine-frozen):

- machine form of the attenuation record (depends on Authority Plane artifacts not yet materialized, SPEC appendix A §25.6)

### Entry Rule

<a id="opcode-scope-entry_rule"></a>

- SCOPE does only ownership/authority/resource/budget attenuation (v6 §22.4).

Missing machine fields (NOT machine-frozen):

- machine form of the attenuation predicate

### Deterministic Microsteps

<a id="opcode-scope-deterministic_microsteps"></a>

- Attenuation is computed from the Plan-declared resources and authority baseline (v6 §22.4).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-scope-journal_dependencies"></a>

- SCOPE introduces no decision event and no Scope-specific journal fact; scope structure is Plan-static and reconstructed with the Plan (v6 §24.21).

### Internal Decisions

<a id="opcode-scope-internal_decisions"></a>

- SCOPE produces no internal semantic decision (v6 §24.21).

### Runtime Commands

<a id="opcode-scope-runtime_commands"></a>

- SCOPE emits no Scope-specific command (v6 §24.10).

### Cancellation

<a id="opcode-scope-cancellation"></a>

- Scope cancellation cascades to the owned child; child lifecycle belongs to the Scope and there is no detached child (SPEC §3.5, v6 §24.21).

### Failure / Timeout

<a id="opcode-scope-failure_timeout"></a>

- SCOPE adds no failure semantics; child outcomes propagate to the parent unchanged (v6 §22.4).

### Recovery

<a id="opcode-scope-recovery"></a>

- Scope structure is Plan-static; the open scope set is rebuilt from the canonical Journal (v6 §24.21).

### Terminal

<a id="opcode-scope-terminal"></a>

- Scope closure requires the owned child closed; no hidden Scope decision exists (v6 §24.21).

### Replay

<a id="opcode-scope-replay"></a>

- Replay rebuilds scope structure from Plan plus canonical Journal order (v6 §22.8).

### Conformance Vectors

<a id="opcode-scope-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: scope cases of the opcode scenario corpus. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-scope-invariants"></a>

- `scope.inv.no-detach` — SCOPE never detaches its child; ordinary Scopes have no detached children (SPEC §3.5; v6 §24.21). (SPEC §3.5; v6 §24.21)
- `scope.inv.attenuation-only` — SCOPE only attenuates ownership/authority/resource/budget; child power can only narrow (v6 §22.4; SPEC §4). (v6 §22.4; SPEC §4)

---

## COMPENSATION_SCOPE@1 — case_no 12

<a id="opcode-compensation_scope"></a>

COMPENSATION_SCOPE makes its owned child compensation-recoverable: reverse-order compensation over APPLIED effects, reconciliation before compensation for UNKNOWN/PARTIAL, forward outcome preserved.

### Static Inputs

<a id="opcode-compensation_scope-static_inputs"></a>

- Body variant `ComputationBody::compensation_scope` case_no 12; body shape `CompensationScopeBody { child: ComputationId }` (af-ir).
- No compensation task list lives in the IR (af-ir model doc).

### Durable State Shape

<a id="opcode-compensation_scope-durable_state_shape"></a>

- Compensation/recovery state is part of the canonical state (v6 §22.7).
- The lifecycle is FORWARD → STOPPING_FORWARD → RECONCILING → COMPENSATING → RECOVERY_BLOCKED/TERMINAL (v6 §22.4).

Missing machine fields (NOT machine-frozen):

- machine schema of the compensation ledger entries and lifecycle phase record

### Entry Rule

<a id="opcode-compensation_scope-entry_rule"></a>

- Compensation targets exactly the APPLIED effects recorded by EffectReceiptRecorded facts (v6 §22.7 StateInvariantChecker).

Missing machine fields (NOT machine-frozen):

- machine transition predicate table for the lifecycle phases

### Deterministic Microsteps

<a id="opcode-compensation_scope-deterministic_microsteps"></a>

- Compensation runs in reverse canonical effect-commit journal_seq order (v6 §22.8, §24.21).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-compensation_scope-journal_dependencies"></a>

- Effect receipts and reconciliation resolutions are journal facts (v6 §22.5).

Missing machine fields (NOT machine-frozen):

- payload schemas for the three referenced events

### Internal Decisions

<a id="opcode-compensation_scope-internal_decisions"></a>

- COMPENSATION_SCOPE produces no internal semantic decision; reconciliation outcomes are effect evidence, and manual recovery is ManualRecoveryResolution (v6 §24.21, §22.5).

### Runtime Commands

<a id="opcode-compensation_scope-runtime_commands"></a>

- Compensation itself is a new EffectIntent with purpose=COMPENSATION executed on the effect path, not a kernel command (v6 §22.10).

### Cancellation

<a id="opcode-compensation_scope-cancellation"></a>

- Stopping the forward phase moves the lifecycle to STOPPING_FORWARD; the forward outcome stays latched while compensation closes (v6 §22.4, §24.21).

### Failure / Timeout

<a id="opcode-compensation_scope-failure_timeout"></a>

- UNKNOWN/PARTIALLY_APPLIED effects must be reconciled first; blind compensation is forbidden (v6 §24.21, SPEC §3.4).
- UNKNOWN is not a Failure alias; reconciliation is a controlled effect returning APPLIED / NOT_APPLIED / PARTIALLY_APPLIED / STILL_UNKNOWN (v6 §22.10).

### Recovery

<a id="opcode-compensation_scope-recovery"></a>

- A compensation action cannot modify old receipts and cannot register as a new forward-ledger compensation item (v6 §22.10).
- Reconciliation that cannot close leaves the scope in RECOVERY_BLOCKED; ManualRecoveryResolution is the human recovery path (v6 §22.4, §22.5).

### Terminal

<a id="opcode-compensation_scope-terminal"></a>

- The final outcome preserves the original forward result (v6 §24.21); terminal requires all compensations and reconciliations closed.

### Replay

<a id="opcode-compensation_scope-replay"></a>

- The APPLIED ledger, reconciliation outcomes and compensation order are rebuilt from the canonical Journal (v6 §24.21).

### Conformance Vectors

<a id="opcode-compensation_scope-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: compensation_scope cases of the opcode scenario corpus, including the UNKNOWN-reconcile-first and reverse-order cases. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-compensation_scope-invariants"></a>

- `compensation_scope.inv.reverse-commit-order` — Compensation executes in reverse canonical effect-commit journal_seq order (v6 §22.8, §24.21). (v6 §22.8, §24.21)
- `compensation_scope.inv.unknown-first-reconcile` — UNKNOWN/PARTIALLY_APPLIED effects block compensation until reconciliation closes; blind compensation is forbidden (v6 §24.21; SPEC §3.4). (v6 §24.21; SPEC §3.4)
- `compensation_scope.inv.forward-outcome-preserved` — The original forward outcome is preserved after compensation (v6 §24.21). (v6 §24.21)
- `compensation_scope.inv.applied-only-entries` — A compensation entry exists only for a known APPLIED effect (v6 §22.7 StateInvariantChecker). (v6 §22.7)

---

## CALL_SUBFLOW@1 — case_no 13

<a id="opcode-call_subflow"></a>

CALL_SUBFLOW starts an owned durable child run pinned by an exact semantic-ir digest; ACK is not Started and not Terminal.

### Static Inputs

<a id="opcode-call_subflow-static_inputs"></a>

- Body variant `ComputationBody::call_subflow` case_no 13; body shape `CallSubflowBody { contract, inputs, resources }` (af-ir).
- The subflow is pinned by an exact digest: ContractRefKind::Subflow references resolve in the frozen `semantic-ir` HashV1 domain (af-ir ContractRefKind::digest_domain).
- Zero local children; no detach (af-ir model doc; v6 §22.4).

### Durable State Shape

<a id="opcode-call_subflow-durable_state_shape"></a>

- The child is a durable execution boundary with its own lifecycle (v6 §24.21).
- Child lifecycle belongs to the parent Scope; v1 has no detached child (SPEC §3.5; v6 §22.4).

Missing machine fields (NOT machine-frozen):

- machine linkage between the child run identity and the parent computation instance (child admission fields)

### Entry Rule

<a id="opcode-call_subflow-entry_rule"></a>

- The child execution is requested with StartChildExecution (v6 §24.10).

Missing machine fields (NOT machine-frozen):

- machine admission mapping from StartChildExecution to the child Run's StartRun flow (v6 §24.4)

### Deterministic Microsteps

<a id="opcode-call_subflow-deterministic_microsteps"></a>

- The parent observes the child only through canonical journal facts (v6 §24.21).

Missing machine fields (NOT machine-frozen):

- per-microstep transition table (TODO-ARTIFACT-003)

### Journal Dependencies

<a id="opcode-call_subflow-journal_dependencies"></a>

- Child lifecycle facts are ChildStarted/ChildTerminal journal facts (v6 §22.5).

Missing machine fields (NOT machine-frozen):

- ChildStarted/ChildTerminal payload schemas

### Internal Decisions

<a id="opcode-call_subflow-internal_decisions"></a>

- CALL_SUBFLOW produces no internal semantic decision (v6 §24.21).

### Runtime Commands

<a id="opcode-call_subflow-runtime_commands"></a>

- CALL_SUBFLOW uses StartChildExecution/CancelChildExecution (v6 §24.10).

### Cancellation

<a id="opcode-call_subflow-cancellation"></a>

- Cancel-before-start establishes the durable CANCEL_TOMBSTONE; a late Start cannot revive the child (v6 §24.11).

### Failure / Timeout

<a id="opcode-call_subflow-failure_timeout"></a>

- Child failure is observed as a ChildTerminal fact; the parent's own semantics decide propagation (v6 §22.5, §24.21).

### Recovery

<a id="opcode-call_subflow-recovery"></a>

- The child boundary is rebuilt from the canonical Journal of the parent run (v6 §24.21).

### Terminal

<a id="opcode-call_subflow-terminal"></a>

- An ACK is not Child Started and not Child Terminal (v6 §24.21, §22.6): acceptance only proves durable takeover of the command.
- CALL_SUBFLOW terminal requires the child terminal closure (v6 §24.21).

### Replay

<a id="opcode-call_subflow-replay"></a>

- Child boundaries and terminal facts are reconstructed from the canonical Journal (v6 §22.8).

### Conformance Vectors

<a id="opcode-call_subflow-conformance_vectors"></a>

- Static: SUITE-OPCODE-SHEETS-STATIC. Scenario: call_subflow cases of the opcode scenario corpus, including the ack-is-not-started case. Golden: draft_blocked (TODO-ARTIFACT-003).

### Invariants

<a id="opcode-call_subflow-invariants"></a>

- `call_subflow.inv.ack-not-started` — A command ACK never means Child Started or Child Terminal (v6 §24.21; §22.6). (v6 §24.21; §22.6)
- `call_subflow.inv.owned-child-no-detach` — The subflow child is owned and durable; v1 has no detached child (SPEC §3.5; v6 §22.4). (SPEC §3.5; v6 §22.4)

