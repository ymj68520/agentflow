# Frozen reducer change proposal

Status: PROPOSAL_ONLY. Not implemented. Journal, reducer, opcode, HashV1, ABI and historical goldens were not edited.

RELEASE_READINESS remains RELEASE_BLOCKED.

## What was fixed without a frozen edit

FOREACH iteration 1 was created by `reducer::step(None)` on a committed no-fact scheduling turn. `create_child` does not emit a journal decision. `full_replay` previously walked only journal facts, so the later preparation fact failed with `preparation for unknown occurrence op3:branch.0/iter.1`.

The repair is in `crates/af-durability/src/recovery.rs`. When a full replay sees a committed turn with `external_seq = None`, it re-executes the existing `reducer::step(plan, state, None)` and verifies any recorded decisions. It does not dispatch commands, so invoke, permit consumption and handler side effects are not repeated. The first repair left checkpoint-tail on the fact walk. Round 2 below reconstructs the missing cursor from committed turn records without a checkpoint schema change.

Observed after the repair: foreach of 1, 2 and 3 items, a failed foreach, and foreach followed by parallel all report `recovery_matches = true`.

## Change 1 — SELECT parent terminal latch

### Minimal counterexample

A SELECT whose chosen child reaches `LifecyclePhase::Terminal` leaves `workflow_outcome = None`. The unselected branch is not invoked. Replay of the chosen branch matches. Nested HANDLE on the chosen branch also matches, and still does not latch the SELECT parent.

Reproduction: `select_failure_does_not_latch_and_unselected_branch_is_not_called` and `branch_selects_failure_handler_and_replays` in `crates/af-composition/tests/composed_workflows.rs`.

### Semantic difference

`select_transition` in `crates/af-reference-interpreter/src/reducer.rs` returns after `chosen` is set. It never inspects the chosen child again. `one_microstep` latches `workflow_outcome` only when the root instance itself is terminal. A SELECT root therefore stays active after its only child finishes.

### Compatibility

A correct latch would be a reducer change: after the chosen child is terminal, call the existing `finish_with` with that child's outcome, and do not start another case. Journal shape can stay the same if the latch is a deterministic microstep with no new event family. Historical journals that stopped before the latch would replay to a non-terminal SELECT, which is the current behavior. New runs would gain a terminal outcome. That is a semantic extension, not a journal rewrite, but it is still a frozen reducer edit and is not applied here.

## Change 2 — RETRY second failure starts an extra occurrence

### Minimal counterexample

`NodeKind::Retry` lowers to one zero delay, so the budget is 2 occurrences. If both attempts fail, the handler is invoked more than twice. The run does not report success. `RuntimeLimits::retry_exhaustion_reliable` is false.

Reproduction: `retry_exhaustion_creates_an_extra_occurrence_and_is_not_claimed`. A single retry that then succeeds still replays and is the only retry behavior this crate claims.

### Semantic difference

In `retry_transition`, `decision_made` is set true after the next occurrence is started. On the next failure the `decision_made` branch calls `start_next_occurrence` before the budget check. The budget check is therefore skipped for that turn, and occurrence 3 is created.

### Compatibility

The safe reducer edit is to test `occurrences_started >= budget` before `start_next_occurrence`, including in the `decision_made` branch, and then `finish_with` the last failure. No new opcode or journal family is required. Existing journals that already contain the extra occurrence must still replay; the change would stop new runs from creating it. That is a behavior change for new runs and is not applied.

## Explicitly not proposed

Parallel value join is not given a forged merge. Control join of sibling terminals is the supported capability. No new opcode, journal event, HashV1 domain or ABI number is requested by this proposal.

## Round 2 — precise patch, still not applied

Re-checked against `spec/execution/opcode-normative-sheets-v1.md` and the live reducer. The frozen source was not edited.

### SELECT

Spec: `select.inv.unique-case` and `select.inv.decision-journaled` are implemented. The terminal section says the chosen child must be closed, and the shared rule says terminal requires the forward outcome and closed children (`v6 §24.21`). The per-microstep table is `TODO-ARTIFACT-003`, not machine-frozen. The reducer returns from `select_transition` once `chosen` is set (`reducer.rs` around the `chosen.is_some()` guard) and never calls `finish_with`.

Observed Before, `select_success_does_not_latch_and_tail_matches_full_replay`:

- Expected after a legal latch: parent lifecycle `terminal`, `workflow_outcome=succeeded`.
- Actual: one `SelectCaseChosen`, unselected component called 0 times, parent instance stays `active` with no outcome, `workflow_outcome=None`.
- Full replay matches. In-process checkpoint tails match. That does not make the parent terminal.

`HANDLE` whose handler is a `SELECT` runs the chosen handler case and then waits. `handle_transition` finishes only when the handler occurrence is terminal, so the workflow outcome stays `None`. This is the same missing latch, not a second bug and not a composition-layer state machine.

Proposed reducer edit, not applied: when `chosen` is already set and that child is terminal, call the existing `finish_with` with the child outcome and copy `failure_type` onto the parent. Do not emit another journal event. `SELECT` is specified to produce only `SelectCaseChosen`.

Compatibility: old journals do not contain a latch event. Replaying them with the patched reducer would make a previously non-terminal SELECT terminal. That is a replay behavior change, not a journal rewrite. It needs an explicit migration decision.

### RETRY

Spec: `retry.inv.occurrence-budget` says the occurrence count is exactly `1 + len(delays)`. Composition lowers one zero delay, so the budget is 2.

Observed Before, `retry_exhaustion_is_three_calls_and_is_not_claimed`:

- Expected: 2 handler calls, 1 `RetryDecision`, 2 `TaskAttemptOutcome`, outcome `failed`.
- Actual: 3 calls to `flaky-tool`, all failed, 1 `RetryDecision`, 3 `TaskAttemptOutcome`, outcome `failed`.
- `RuntimeLimits.retry_exhaustion_reliable` stays false.

Cause: after a zero-delay `start_next_occurrence` clears `decision_made`, the following block sets it true again. The next failure takes the `decision_made` branch and starts occurrence 3 before the budget check. The third failure then hits the budget check and stops. A positive delay does not take this path. Empty `delays` (budget 1) also stops correctly, which is why `retry_separates_occurrences_and_exhausts_the_budget` does not catch it.

`finish_with` sets lifecycle and outcome only. It does not copy `failure_type`. `HANDLE` matches the direct child's `failure_type`. A RETRY parent therefore fails without the pin, and `retry_then_handle_does_not_add_a_handler_call_per_attempt` observes 3 flaky calls and 0 handler calls. That is not a successful HANDLE. It is a propagation gap in the same frozen function.

Proposed reducer edit, not applied:

1. Do not set `decision_made` after a zero-delay start that already cleared it.
2. In the `decision_made` branch, if `occurrences_started >= budget`, `finish_with` the last failure instead of `start_next_occurrence`.
3. When latching from a child, copy `failure_type` so a later HANDLE can match the pin. No new journal family.

Compatibility: journals that already contain the third occurrence's `TaskAttemptOutcome` will not replay under the patched reducer. The outcome fact names an occurrence the patched step will not create, and preparation then fails closed. Those journals need a migration or a versioned read. New runs would stop at 2. This was not applied, and the capability stays `UNRELIABLE`.

### Checkpoint tail — not a frozen protocol change

A no-fact scheduling turn does not advance `processed_journal_seq`, and the checkpoint snapshot has no turn number. Turn records already store `turn_no`, `processed_seq`, and `state_projection_digest`. Recovery now selects the latest turn at the checkpoint seq whose projection digest equals the checkpoint closure, then replays only later turns, including no-fact scheduling turns, without dispatching commands. A digest that leaves and returns at the same seq fails closed.

This does not add a checkpoint field, a journal event, or a HashV1 domain. It is an in-process store-model recovery. The durability crate still has no storage backend, so a fresh process cannot restore a checkpoint from bytes. That remains `BLOCKED`. Full replay success is not renamed into cross-process tail verification.

### Still not proposed

No parallel value join. No new opcode. No composition-layer terminal state machine. RELEASE_BLOCKED.
