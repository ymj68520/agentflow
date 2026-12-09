# Semantics closure round

HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327`. No commit, push, or merge.

RELEASE_READINESS remains RELEASE_BLOCKED. P49-B remains NOT_AUTHORIZED. No C1/C2, cross-UID socket, MAC, power loss, sudo, VM, or production provider was used. No new dependency and no `unsafe`.

The local handler and `af-reference-interpreter` are not a production agent executor.

## Verdicts

| Claim | Result |
| --- | --- |
| COMPOSITION_EXECUTION_VERIFIED | NOT_VERIFIED |
| SELECT_TERMINAL_VERIFIED | NOT_VERIFIED |
| RETRY_BUDGET_VERIFIED | UNRELIABLE |
| FULL_REPLAY_VERIFIED | VERIFIED_FULL_REPLAY_OF_TESTED_SUPPORTED_WORKFLOWS |
| CHECKPOINT_TAIL_REPLAY_VERIFIED | VERIFIED_IN_PROCESS_STORE_MODEL_OF_TESTED_WORKFLOWS |
| EVIDENCE_GENERATION_COMPATIBLE | VERIFIED |
| FROZEN_CHANGE_REQUIRED | YES |
| PARTIAL_BLOCKED | YES |
| RELEASE_READINESS | RELEASE_BLOCKED |

Cross-process checkpoint restore is BLOCKED. The durability model has no storage backend. A fresh process that re-executes a workflow is not a restored checkpoint.

## What the spec requires

`spec/execution/opcode-normative-sheets-v1.md`:

- SELECT chooses exactly one case and journals `SelectCaseChosen`. The chosen child must be closed. Terminal requires a determined forward outcome and closed children. The per-microstep table is still `TODO-ARTIFACT-003`.
- RETRY occurrence count is exactly `1 + len(delays)` (`retry.inv.occurrence-budget`). Exhaustion terminates with the last occurrence outcome.
- PARALLEL ALL joins when every branch is terminal. Value join is an open field. This crate does not invent a merged value.
- A checkpoint is a derived cache. The journal is the semantic truth. The snapshot binds `processed_journal_seq` and a state closure. It has no turn number.

## What the reducer does

`select_transition` records `SelectCaseChosen`, creates the chosen child, sets `chosen`, and returns. A later step sees `chosen.is_some()` and returns without `finish_with`. The parent stays `active`. `workflow_outcome` stays `None` even after the chosen child is terminal. The unselected branch is not created.

`retry_transition` budget is `delays.len() + 1`. A zero-delay retry starts the next occurrence and then sets `decision_made` true again. The next failure takes that branch and calls `start_next_occurrence` before the budget check. Declared one retry (budget 2) therefore makes 3 calls, 1 `RetryDecision`, and 3 `TaskAttemptOutcome`, then stops as `failed`. Empty delays (budget 1) and a retry that succeeds on the second attempt stay inside budget. Those paths are not the defect.

`finish_with` sets lifecycle and outcome only. It does not copy `failure_type`. HANDLE matches the direct child's pin. A RETRY parent that fails has no pin, so a HANDLE wrapped around RETRY does not start the handler.

## What can be fixed without a frozen edit

Checkpoint-tail, in this in-memory store. A no-fact scheduling turn does not advance `processed_journal_seq` and writes no child-creation journal fact. The committed turn record already has `turn_no`, `processed_seq`, and `state_projection_digest`. `replay_checkpoint` uses the latest matching turn at the checkpoint seq as the cursor and replays only later turns, including no-fact scheduling turns, through `reducer::step(None)`. It does not dispatch commands. A digest that leaves and returns at the same seq fails closed. No checkpoint field, journal event, opcode, or HashV1 domain was added.

Composition API, also non-frozen:

- Catalog support status and a stable `catalog_document()` for a future editor.
- `diagnose()` reports every connection error it can, including `value_join_blocked` and `missing_input` together.
- Port type mismatch is rejected. Current ports are all `string`; the mismatch branch is unit-tested.
- `RunReport` records handler completions, instance lifecycle, and in-process tail status. Recovery does not append handler calls.

## What requires a frozen reducer edit

Both SELECT latch and RETRY budget. A composition-layer terminal machine was not built. The precise patch is in `docs/implementation/composition-epoch/FROZEN-REDUCER-CHANGE-PROPOSAL.md`. It was not applied. `closure_pins::frozen_reducer_migration_contrast_is_recorded_and_not_applied` writes `journals/migration-contrast.txt`: patch_applied=false, retry actual calls 3 versus expected-after-patch 2, select actual outcome `none` versus expected-after-patch `succeeded`. The test fails if those actuals are rewritten to the post-patch expectation.

## Observed matrix

| Workflow | Live | Full replay | In-process tail | Notes |
| --- | --- | --- | --- | --- |
| SELECT success | executed | matches | matches | parent stays `active`; other branch 0 calls |
| SELECT failure | executed | matches | matches | outcome `None`; unselected 0 calls |
| SELECT → HANDLE | executed | matches | matches, `tail_replay_verified` | `closure_pins::select_handle_tail_is_verified_and_journal_is_persisted`. Input `topic=storm`. Plan digest `3a917bbad99f2a0a3446010c674fb0f11a042b2d1ca649693ef71e2c0d3f44cb`; publish gate closed; blockers `runtime_obligation_template_idl_not_frozen,opcode_runtime_golden_draft_blocked,plan_core_wire_schema_not_frozen`. Journal `RunStarted, SelectCaseChosen, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome`. Parent `op1` stays `active`; chosen HANDLE succeeds; unselected call count 0. Process reopen is a fresh-process re-execution, not a restored store: different pid, same projection, `reopen_calls=flaky:1,recovery:1`, `reopen_scope=reexecuted_not_restored`. File `journals/select-handle.txt`. Expected after a latch patch is parent terminal / `succeeded`; actual is `none` |
| HANDLE → SELECT | executed | matches | matches, `tail_replay_verified` | `closure_pins::parallel_and_handle_select_reopen_match_the_parent_projection`. Input `topic=storm`. Plan digest `6008106cbb796065e0aaa63d874ac02c0585451ed76776813ed4d917ea6e5b7d`. Journal `RunStarted, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, SelectCaseChosen, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome`. Parent `op1` and SELECT `op3` stay `active`; unused call count 0. Process reopen is re-execution, not a restored store: different pid, same projection `aa709bd93914c91a8ce83f3ab1acdcfea4a2ceb42d3a75a35869693f0f80ed1a`, `reopen_calls=flaky:1,recovery:1,unused:0`, `reopen_scope=reexecuted_not_restored`. File `journals/handle-select.txt` |
| SELECT → FOREACH | executed | matches | matches, `tail_replay_verified` | `closure_pins::nested_select_and_handle_retry_reopen_match_the_parent_projection`. Items `alpha,beta`. Plan digest `a59150c2bf28fd550d0807f9d4c9818c3fd5d3e382ac016bd1a56366f7ffd457`. Journal `RunStarted, SelectCaseChosen, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome`. Parent stays `active`; other loop 0 calls. Process reopen is re-execution: same projection `705584fe511dcb91cf31b3042c3cd164b481a2b117fb0272e86f00d2f12c8660`, `reopen_calls=echo:2,other:0`, `reopen_scope=reexecuted_not_restored`. File `journals/select-foreach.txt` |
| SELECT → RETRY | executed | matches | matches, `tail_replay_verified` | Same test. Input `topic=storm`. Plan digest `cc56b16034e9785f1ff77ef1f60487c802c1bac55e43004fc4d61b4c8374c32f`. Journal `RunStarted, SelectCaseChosen, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, RetryDecision, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome`. Parent stays `active`; other branch 0 calls. Process reopen is re-execution: same projection `b6ee155fc97fe307490b1dcf8b5685161705c41c4fca0c16886031e42a366c8f`, `reopen_calls=flaky:2,other:0`, `reopen_scope=reexecuted_not_restored`. File `journals/select-retry.txt` |
| RETRY first success | succeeded | matches | matches | 1 call, 0 `RetryDecision` |
| RETRY one failure then success | succeeded | matches | matches | existing composition test |
| RETRY exhaustion | failed | matches | matches | 3 calls, 1 `RetryDecision`, 3 `TaskAttemptOutcome`; not claimed |
| RETRY → HANDLE | failed | matches | matches, `tail_replay_verified` | Same test. Input `topic=storm`. Plan digest `13f915d4a988bfab116224699179cf8c1735d3268808d0b2e99b2fa3ef5d42f3`. Journal `RunStarted, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, RetryDecision, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome`. Handler called 0 times because the pin is not copied. Process reopen is re-execution: same projection `640667487684050c94c559d04dd5524cfe5960b88351f7123d9ac134ea288dd9`, `reopen_calls=flaky:3,recovery:0`, `reopen_scope=reexecuted_not_restored`. File `journals/retry-handle.txt` |
| HANDLE → RETRY | succeeded | matches | matches, `tail_replay_verified` | Same test. Input `topic=storm`. Plan digest `e737c010dd3495c69d2827ba09533371fd537fd663b69364a8cc5997da53f48a`. Journal `RunStarted, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, RetryDecision, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome`. Protected child 1 call; handler 2 calls. Process reopen is re-execution: same projection `50dbd0850e71f400aeb7b9a89e7f3d5e35e4a56427dc5e490cc01303239480c2`, `reopen_calls=flaky:1,recovery:2`, `reopen_scope=reexecuted_not_restored`. File `journals/handle-retry.txt` |
| FOREACH 2 and 3 | succeeded | matches | matches | call count equals item count |
| FOREACH → RETRY | succeeded / failed | matches | matches, `tail_replay_verified` | `closure_pins::foreach_retry_reopen_matches_the_parent_projection`. Plan digest `af1caddd34c81134936d98deae91774e5173038f4ea9bddcfed7856d864b15cb`. Success: 2 `RetryDecision`, 4 calls, outcome `succeeded`, reopen projection `120d00f1a7d772e99b6e9f391c5fccdcac33ba0d90de73b3612fadbfe5bb0418`, `reopen_calls=echo:4`. Exhaustion journal `RunStarted, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, RetryDecision, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome`, 3 calls, outcome `failed`, beta not called, reopen projection `b1f9a1c1bfe03782eee30c2256b021c0cfc025664b5fdd6071a901238318bfe8`, `reopen_calls=echo:3`. Both are re-execution, not a restored store, `reopen_scope=reexecuted_not_restored`. Files `journals/foreach-retry-success.txt` and `journals/foreach-retry-exhaustion.txt` |
| PARALLEL control join | succeeded | matches | matches, `tail_replay_verified` | `closure_pins::parallel_and_handle_select_reopen_match_the_parent_projection`. Input `topic=shared`. Plan digest `88bece10abd9fad12b5e53f777e681bb53b1eae59c49f85813192477c6e52e87`. Journal `RunStarted, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome, InvocationPreparationOutcome, TaskAttemptStarted, TaskAttemptOutcome`. Outputs stay separate; value join blocked. Process reopen is re-execution, not a restored store: different pid, same projection `282acccdfa6e08ccfd2551c6f475fcf57a66ada322f4a349ea38507db69b78cb`, `reopen_calls=left:1,right:1`, `reopen_scope=reexecuted_not_restored`. File `journals/parallel.txt` |
| Checkpoint before a no-fact scheduling turn | durability fixture | matches | matches | outbox length unchanged by recovery; second tail identical |
| Process reopen | re-executed | projection matches parent | re-executed, not restored | different pid; no persisted store |

TAIL_REPLAY_VERIFIED here means the in-process store model. It does not mean a crashed process reloaded a checkpoint from disk.

## Evidence generation

`eev-gen-final0001` and `eev-gen-workspace0002` were not overwritten. Current generation is `eev-gen-workspace0003`. Source-tree identity `40a7c583c0cb82179ac062de284927783187059be24470cbdd903f925588ba11`. It has zero process launches. Those launches were not fabricated. Process evidence remains the historical generation's 32 launches. Cargo.lock identity is still checked. Historical lock pin `5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09`.

## Non-frozen work this round

- `crates/af-durability/src/recovery.rs`: cursor reconstruction for checkpoint tail.
- `crates/af-composition`: support catalog, diagnostics, invocation and instance observations, in-process tail observation.
- Tests: `semantics_closure.rs`, durability `checkpoint_before_nofact_scheduling_replays_without_a_second_dispatch`.

## Next round

The highest-value authorized change is still the frozen reducer patch: SELECT latch plus `failure_type` copy, and the zero-delay RETRY budget check, with a migration test that old extra-occurrence journals fail closed or replay under an explicit version. Do not apply it without that decision. Do not add gates. Do not forge parallel value join. Cross-process tail needs a storage backend authorization, not another cursor field.

## Acceptance

Filled from `docs/implementation/semantics-closure/logs/` after the suite below finishes. A non-zero exit is retained; it is not repaired by deleting tests or rewriting historical pins.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; log `logs/fmt-foreach-reopen.log` after `foreach_retry_reopen_matches_the_parent_projection` |
| `cargo clippy --locked --offline -j 1 --workspace --all-targets --all-features -- -D warnings` | exit 0; log `logs/clippy-foreach-reopen.log` after `foreach_retry_reopen_matches_the_parent_projection` |
| `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace` | exit 0; 2937 passed, 0 failed, 4 ignored; log `logs/workspace-test-foreach-reopen.log`; includes `foreach_retry_reopen_matches_the_parent_projection` |
| `cargo build --locked --offline -j 1 --release -p af-audit-runtime` | exit 0; log `logs/release-foreach-reopen.log` on the source that includes `foreach_retry_reopen_matches_the_parent_projection` |
| Dynamic spec-check sweep | one gate per process on the same source: 40 specialized + aggregate `check`; FAIL=0; `SWEEP_EXIT:0`; log `logs/gate-sweep-foreach-reopen.log`. Gate 41: 0 model errors; 8/8 projection byte match; RELEASE_BLOCKED |
| Evidence oracle | 272/272; exit 0; RELEASE_BLOCKED; log `logs/oracle-foreach-reopen.log` |
| Historical validator `--self-check` | 15 negative modes rejected; exit 0; log `logs/validator-historical-foreach-reopen.log` |
| Current generation validator | `eev-gen-workspace0003`; launch_count=0; RELEASE_BLOCKED; exit 0; log `logs/validator-current-foreach-reopen.log` |
| Extension self-check | negatives rejected; exit 0; log `logs/extension-foreach-reopen.log` |
| Release probes | 288/288 independently verified; 0 environment failures; exit 0; log `logs/probes-foreach-reopen.log` |
| Frozen reducer / journal / checkpoint / opcodes diff | 0 bytes versus the p35 and p36 workspace pins for `reducer.rs`, `journal.rs`, `checkpoint.rs`, `opcodes.rs`, and the opcode sheets; log `logs/frozen-diff-foreach-reopen.log`. These paths are untracked, so `git diff HEAD` is not the measurement |
