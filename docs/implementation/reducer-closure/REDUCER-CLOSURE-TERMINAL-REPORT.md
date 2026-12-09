# Reducer closure round

HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327`. No commit, push, or merge.

RELEASE_READINESS remains RELEASE_BLOCKED. P49-B remains NOT_AUTHORIZED. No C1/C2, cross-UID socket, MAC, power loss, sudo, VM, or production provider was used. No new registry dependency and no `unsafe`.

The local handler and `af-reference-interpreter` are not a production executor.

## Verdicts

| Claim | Result |
| --- | --- |
| SELECT_TERMINAL_VERIFIED | VERIFIED for success, failure, and cancellation on the reference reducer. The five nestings below were executed separately; they are not an unlisted blanket |
| RETRY_BUDGET_VERIFIED | VERIFIED for the persisted budgets, including delays length 2. `cases/retry-many-delays.txt`: delays `1,1`, budget 3, business occurrences 3, `RetryDecision` 2, handler 1, two `TimerFired`, live=replay=tail, tail 17/17. The generic `occurrences=6` line counts all instances, not the business budget |
| FAILURE_PROPAGATION_VERIFIED | PARTIAL |
| HISTORICAL_REPLAY_COMPATIBILITY_VERIFIED | PARTIAL |
| COMPOSITION_EXECUTION_VERIFIED | VERIFIED_REFERENCE_RUNTIME_NOT_PRODUCTION_EXECUTOR |
| FULL_REPLAY_VERIFIED | VERIFIED_FOR_TESTED_WORKFLOWS |
| CHECKPOINT_TAIL_REPLAY_VERIFIED | VERIFIED_IN_PROCESS_STORE_MODEL |
| EVIDENCE_GENERATION_COMPATIBLE | VERIFIED |
| RELEASE_READINESS | RELEASE_BLOCKED |

Cross-process checkpoint restore remains BLOCKED. A fresh process that re-executes is `REEXECUTED_NOT_RESTORED`, not a restored store.

## What changed

The authorized patch is in `crates/af-reference-interpreter/src/reducer.rs`. It does not add an opcode, journal event, runtime command, internal decision, Hash domain, ABI number, or golden.

- SELECT records one `SelectCaseChosen`, creates only the chosen child, and latches that child's forward outcome after the child is terminal. The parent does not finish before that. Unselected cases are not created.
- RETRY checks `occurrences_started >= 1 + len(delays)` before creating another occurrence, including the timer-released path. A zero-delay start no longer sets `decision_made` again. One declared retry therefore executes two business occurrences, not three.
- RETRY copies the last occurrence's failure pin onto itself only when that outcome is `Failed`. Success, cancellation, and timeout do not become a catchable pin. A failed occurrence with no pin stays unpinned.
- Cancellation before a SELECT choice starts no case and emits no `SelectCaseChosen`. Cancellation after a choice waits for the chosen child to close, then latches `cancelled`. The other case is not created.
- Cancellation of RETRY stops the occurrence chain. It does not start another business occurrence and does not emit `RetryDecision`.

Business occurrences are the RETRY child occurrences (`occ.N`). Worker attempts are the attempt ordinals inside one INVOKE. Those counters were not merged.

## What was not invented

SELECT and FOREACH sheets do not define a parent failure-pin field. Those parents latch a forward outcome and do not copy a failure pin. A HANDLE whose direct child is SELECT or FOREACH cannot match a grandchild pin. That propagation is BLOCKED.

The tested `SELECT→RETRY→HANDLE` and `FOREACH→RETRY→HANDLE` graphs put HANDLE directly around RETRY, which is the contract the sheet does define. Parallel value join remains BLOCKED. An empty FOREACH is still rejected before execution by `empty_loop`; that rejection is not claimed as a proof of the normative empty-loop outcome.

## Control nestings that were actually run

These are reference-runtime records, not a production executor. Each file has equal live, full-replay, and checkpoint-tail projections. `tail_verified=true`. Unlisted graphs are not claimed.

| Graph | Record | What ran | Terminal | Tail |
| --- | --- | --- | --- | --- |
| SELECT→HANDLE | `cases/select-handle.txt` | chosen HANDLE only; flaky 1, recovery 1, primary 0 | succeeded | 7/7 |
| HANDLE→SELECT | `cases/handle-select.txt` | handler SELECT chooses recovery; unused 0 | succeeded | 7/7 |
| SELECT→FOREACH | `cases/select-foreach.txt` | chosen loop calls echo twice; other loop 0 | succeeded | 9/9 |
| SELECT→RETRY | `cases/select-retry.txt` | one failure then success; other retry 0; one `RetryDecision` | succeeded | 7/7 |
| HANDLE→RETRY | `cases/handle-retry.txt` | child fails once; handler retry fails once then succeeds | succeeded | 10/10 |
| RETRY→HANDLE, unmatched pin | `cases/retry-handle-mismatch.txt` | two business failures; recovery 0 | failed | 7/7 |
| RETRY delays length 2 | `cases/retry-many-delays.txt` | budget 3; business occurrences 3; `RetryDecision` 2; handler 1; two `TimerFired` | succeeded | 17/17 |

`cases/retry-handle-mismatch.txt` uses `agentflow.test/other-failure`. The handler is not called. Success, cancel, and an unpinned failure are not rewritten into that pin. SELECT or FOREACH copying a grandchild failure pin remains BLOCKED.

## Historical compatibility

`VersionScope` is envelope, payload type, or specification family. Plan `semantics_version` on this path is `agentflow.root-export-checker@8`. Neither identifies reducer microsteps. SELECT journals before and after the latch can have the same event names, so journal shape is not a version.

New in-process runs record `reference-reducer-closure@1` when the store is created. Recovery accepts only that binding. A journal without it is refused with `HISTORICAL_REDUCER_REVISION_UNBOUND` and is not inspected to guess a version. Old extra-occurrence journals are therefore refused, not replayed as the corrected semantics and not replayed by a second runtime.

The before archive is `docs/implementation/reducer-closure/archive/`. It still records the pre-patch facts: retry actual calls 3, select actual outcome `none`, `patch_applied=false`. The p35 and p36 workspace pins still contain reducer md5 `393ef11c123171cf5f713e035ddd0216`. Those pin files were not rewritten. Live `reducer.rs` sha256 is `9b084db1620dc6ca29465884e84dffad9d7f61f957bb1c7fed39c25860000d94` and does not match the pins. That difference is the authorized migration, not a pin update.

The version extension proposal is `docs/implementation/reducer-closure/REDUCER-REVISION-EXTENSION-PROPOSAL.md`. Historical recovery stays refused until a ratified binding exists.

## Cancel and recovery observations

Reference-runtime records, not a production executor:

- `cases/select-cancel-before-choice.txt`: no case child, no `SelectCaseChosen`, terminal `cancelled`, failure pin none.
- `cases/select-cancel-after-choice.txt`: one choice, unselected calls 0, parent stays open until the child closes, then `cancelled`. The started attempt receives `CancelTaskAttempt`.
- `cases/retry-cancel.txt`: budget 2, one business occurrence, zero `RetryDecision`, terminal `cancelled`, failure pin none.

`cases/select-retry-handle-checkpoints.txt` is the required observation. It is a SELECT → HANDLE → RETRY run on the reference driver, not the SEQUENCE boot fixture and not a production executor. The lowered retry delay is 1 microsecond, so the reducer arms `ScheduleTimer` and waits. The driver commits that wait as a no-fact scheduling turn, then admits the `TimerFired` fact the command already asked for. It does not add an opcode, a journal event, or a second reducer. Zero-delay authoring is unchanged.

On that run the checkpoints are: before a fact turn (index 0, `processed_seq=2`), after that fact turn (index 1, `processed_seq=3`), before the no-fact wait (index 3, `processed_seq=6`), and after the no-fact wait (index 4, same seq). The wait does not change the semantic projection (`0bfee85c306ebf3e` on both sides). The distinct record is the later checkpoint index and turn 5 with `external_seq=none`. Each tail matches full replay. Two business occurrences run, then `TimerFired`, then the handler. One outbox command was dispatched and acked `Accepted`. A second dispatch returns `Duplicate` and does not add a delivery. Recovery does not change the outbox and does not call the permit issuer.

The reference store has no permit ledger, and the closed 11 commands do not include a permit command. After replay, `PermitIssuer` issued one `StartPermit` (`permit/1`) against this run's committed `TaskAttemptStarted` fact at journal seq 4. That is a worker-protocol barrier check, not a permit invented inside the reducer.

`cases/recovery-cursor.txt` and `cases/recovery-checkpoints.txt` remain the older SEQUENCE boot observations. They are not this workflow.

## Persisted end-to-end cases

Each file under `docs/implementation/reducer-closure/cases/` records input, plan digest, the static semantics version, the separate reducer revision, journal, occurrence count, handler calls, terminal state, outputs, and live/replay/tail projections.

- `research-tool-writer.txt`
- `select-success.txt` and `select-failure.txt`
- `retry-exhaustion-handle.txt`
- `foreach-retry-handle.txt`
- `foreach-parallel.txt`
- `nested-replay-tail.txt`

`nested-replay-tail.txt` has identical live, full-replay, and in-process tail projections. Tail scope is `in_process_store_model`.

## Ignored tests

The 4 ignored tests are worker binaries spawned by their parent pins. They are not skipped semantic cases.

- `closure_pins::select_handle_reopen_worker`
- `closure_pins::matrix_reopen_worker`
- `composed_workflows::composition_reopen_worker`
- `semantics_closure::semantics_reopen_worker`

## Evidence generation

`eev-gen-final0001`, `eev-gen-workspace0002`, and `eev-gen-workspace0003` were not overwritten. The current generation is `eev-gen-workspace0004`. Its source-tree identity is `00ec8cdb6a42364c50f126f23585d357d7dcc0f1c8efc2e8a3908dc0dbf93ce0`. It binds the live reducer, recovery, compiler plan, composition, the nesting case records, spec-check, and `Cargo.lock`. Its own launch count is 0. The 32 launches printed by Gate 41 are the historical generation's process evidence, not new launches of this generation.

## Acceptance

Filled from `docs/implementation/reducer-closure/logs/` after the commands below. A non-zero exit was retained on the earlier fail-fast run; that run stopped at the static-surface comment pin and was not used as the final count.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; log `logs/fmt-many-retry.log` |
| `cargo clippy --locked --offline -j 1 --workspace --all-targets --all-features -- -D warnings` | exit 0; log `logs/clippy-many-retry.log` |
| `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace` | exit 0; 2951 passed, 0 failed, 4 ignored; log `logs/workspace-test-many-retry.log` |
| `cargo build --locked --offline -j 1 --release -p af-audit-runtime` | exit 0; log `logs/final-acceptance.log` |
| Dynamic spec-check sweep | 40 specialized + aggregate `check`; PASS_COUNT 41; FAIL=0; `SWEEP_EXIT:0`; log `logs/gate-sweep.log`. Gate 41: 0 model errors; 3/3 verdicts; 8/8 projection byte match; RELEASE_BLOCKED. `process_launch_count=32` is the historical generation |
| Evidence oracle | 272/272; exit 0; RELEASE_BLOCKED; log `logs/oracle-final.log` |
| Historical validator `--self-check` | 15 negative modes rejected; exit 0; log `logs/validator-historical-final.log` |
| Current generation validator | `eev-gen-workspace0004`; launch_count=0; identity `00ec8cdb6a42364c50f126f23585d357d7dcc0f1c8efc2e8a3908dc0dbf93ce0`; RELEASE_BLOCKED; exit 0; log `logs/validator-current-final.log` |
| Preserved `eev-gen-workspace0003` validator | launch_count=0; identity `40a7c583c0cb82179ac062de284927783187059be24470cbdd903f925588ba11`; exit 0; log `logs/validator-workspace0003.log` |
| Extension self-check | negatives rejected; exit 0; log `logs/extension-final.log` |
| Release probes | 288/288 independently verified; 0 environment failures; exit 0; log `logs/probes-final.log` |
| Frozen surface | journal, checkpoint, opcodes, and opcode sheets match the p35 and p36 pins. `reducer.rs` does not, by the authorized migration. Pins were not rewritten. Log `logs/frozen-diff-nesting.log` |

## Stop

No further phase is started. RELEASE_BLOCKED.
