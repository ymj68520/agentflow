# Round 14 terminal report

RELEASE_READINESS=RELEASE_BLOCKED.
FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY.
P49-B=NOT_AUTHORIZED.
Formal generation remains workspace0019. This tree stays PENDING_FULL_REGRESSION.
Cargo.lock was not modified. No new dependency, no unsafe, no commit.

## Verdicts

| Name | Verdict |
| --- | --- |
| NESTED_ITERATE | TESTED |
| ITERATION_RETIREMENT | TESTED |
| LOOP_CARRY_ISOLATION | TESTED |
| NATIVE_BOUNDED_WHILE | TESTED |
| CUSTOM_LOOP_HARNESS | TESTED |
| PROFILE_VERSION_BINDING | TESTED |
| GRAPH_EDIT_INTEGRITY | TESTED |
| LOOP_VISUAL_DEBUGGING | TESTED |
| REDUCER_REPLAY_COMPATIBILITY | TESTED |
| TARGETED_ACCEPTANCE | TESTED |

Cross-process semantic replay remains BLOCKED. Durable iterate machine schema (cursor, IterationGuardDecision payload, per-microstep table) remains unfrozen. Those gaps are not claimed as closed.

## Nested iterate

`sequence_foreach_reaches_terminal_and_nested_iterate_stays_open` previously advanced six turns and treated a missing terminal as a permanent open. That was not a deadlock proof.

The saved turn trace is `docs/implementation/sustainable-collaboration/round14-logs/nested-iterate-turns.txt`. Each turn records parent and child occurrence keys, `active`, `next_index`, `source_snapshot`, carry bindings, lifecycle, terminal outcome, outbox commands, and consumed journal keys. Turn 0 is waiting on `ResolveInvocationPreparation`, not a silent stall. Turn 3 retires outer index 0 once and starts index 1. Turn 6 closes `succeeded` with `retired=[0, 1]`. The same index is not retired again.

A two-by-two nested foreach calls the inner tool with `1,2,1,2`. A three-level foreach calls only the innermost item `x,x`. Twelve foreach items call once each, in index order, including indexes past 9. Failure stops later items. Cancel after one item does not start the rest. A one-call tool budget refuses the later items.

An empty constant foreach is refused before a run as `empty_loop` (`loop scan needs at least one admitted item`). That is not a zero-call success and not a silent skip. The earlier passing log is `round14_loops.txt`, test `empty_foreach_makes_no_business_call`. A single item `solo` is one occurrence `op2:iter.0`, one call, then stop. Live and replay match `d3d2ded1640972cd3a6197283377337c734a9787db4ba8daef812dec530501bb`. Record: `foreach-bounds.json`. First run exit 0, 0.934 seconds. Log: `round14_foreach_bounds.txt`.

Completed body outputs are applied once, in ascending iteration index, then recorded in `IterateState.retired`. They are not re-applied from string occurrence-key order.

## Native bounded while

User kind `bounded_while` lowers to `IterateBody::While`. It is not a fourteenth opcode and not compile-time unrolling. The guard is `carry == continue_token`, evaluated by the existing reducer against the bound carry slot.

- Initial carry `stop` against token `go`: zero tool calls, terminal succeeded.
- Prefix tool changes `go` to `pre:go`: one call, then the next guard is false.
- Echo keeps `go`: three calls, then the existing explicit-bound close (`Succeeded`). That close was already the reference interpretation of v6 §22.4. It was not redefined here.
- A non-bool guard is not treated as false. The while reference test fail-closes.
- A sequence body of Model then Tool lowers to `IterateBody::While`. The model reads the carry (`go`) and emits `thought:go`. The tool observation `obs:thought:go` is bound onto the sequence output and becomes the next carry. The next guard is false, so there is no third call. Log: `round14_while_chain_fix.txt`. Sequence success now copies the last child's output ports onto the sequence occurrence; without that, carry stayed at the initial value.
- A separate read of that committed shape, through `studio.harness.trace` and not a second fact log, is `while-observe.json`. Guard `0:true`, then the tool observation is the carry `obs:thought:go`, then guard `1:false`. The same record has level 1, that carry, and the pinned envelope `model_calls=2`, `tool_calls=2`, `invocations=4`, with observed counts 1, 1, and 2. A second trace matched the first. This is not a Chrome guard line.
- The longer body is Context → Model → Action → Tool on the same while reducer. Context join of the initial carry is `ctx:|go`. The model reads that context and emits `action=tool&tool=search&args=go`. The parser code is `1`, so the decision takes the tool case. The unselected final and unknown cases are not called. The tool observation `obs=search:go` is the next carry, and the next guard is `1:false`. Final then runs once from the run input and is the last call. The while local cannot feed Final: the compiler rejects that edge as `iterate_local_outside`. Record: `while-agent-chain.json`. The first two runs of that new target failed and are not passes.

While cancellation waits for owned bodies, then latches `Cancelled`. A failed body latches and does not start another round.

Two nested `bounded_while` nodes: the inner initial constant is `ignored`, and an edge from the outer `local` seeds the inner carry. The inner tool sees `alpha`, not `ignored`. Inner guards are `0:true`, then `1:false`. Record: `nested-while.json`. The first two runs of that new target failed and are not passes.

A `bounded_while` body is the existing module `carry-mod@1.0.0`. The module reads carry `go` and returns `mod:go`. That output is the next carry, and the next guard is false. One call, then stop. Record: `while-module.json`. First run exit 0.

Two observation rounds use the same while reducer. The default guard is still `carry == continue_token`. An optional `stop_token` lowers to the existing `Not(Equals(carry, stop_token))` expression. It is not a new opcode. Initial carry is `go`. The first model, seeing no observation, selects the search tool. That observation `obs=search:go` is written into the carry, and the next guard is still true. The second model reads that observation and selects the halt tool, which writes `stop`. The next guard is false. Eight calls, then stop. Guards are `0:true`, `1:true`, `2:false`. The guard slot is `1=String("stop")`. Other slots on the occurrence are ancestor copies of the round outputs, not a second guard. Record: `while-rounds.json`. The first test run failed an over-strict carry assertion and is not a pass (`round14_while_rounds_fail.txt`). The passing run is exit 0, 0.826 seconds. Log: `round14_while_rounds.txt`.

The while `local` port remains inside the body. Reading it from outside is still `iterate_local_outside`. When a later node reads `out`, lowering adds a distinct Iterate output port. On a successful close the reducer copies the final carry into that port and onto ancestors. A prefix body turns `go` into `seen:go` and the next guard is false. The following echo reads `seen:go` from that port and is the last call. Guards are `0:true`, `1:false`. Record: `while-output.json`. First run exit 0, 24.786 seconds. Log: `round14_while_output.txt`.

That export changes reducer semantics, so the pin is now `reference-reducer-closure@4`. It is not a new event and not a new hash domain. The source before `publish_while_export` is archived as `reducer.rs.closure-at-3`, SHA256 `1ad2d88fd5d08eaddd6d09b22f713e84144360912ed557d4d9339e3b3ca51704`. The source after it is archived as `reducer.rs.closure-at-4`, SHA256 `44df368157265c7a33abe0033f0597ecf3db00993e0f97b5722266c392d2731b`, matching the live reducer. Journals bound to `@1`, `@2`, or `@3` are refused as `HistoricalReducerRevisionUnbound` and are not replayed as `@4`. The while-output plan on `@4` has matching live and replay projections `fd576c107c73b8ec09a4c8c78aadf99ba572b1db268a7fc6f2474c106af45046`, and tail replay is verified. Record: `reducer-revision.json`. First run exit 0, 9.912 seconds. Log: `round14_reducer_revision.txt`.

An outer foreach over `alpha` and `beta` runs one inner while per item. The body is Context → Model → Parser → Decision(tool). The item edge feeds the model. The tool observation becomes the next carry, the next guard is false, and the following echo reads that observation. Alpha's tail reads `obs=search:alpha`. Beta's tail reads `obs=search:beta` and does not reuse alpha. The while frames are `op3:iter.0/branch.0` and `op3:iter.1/branch.0`. Each guard history is `0:true`, then `1:false`. Model plus tool calls are 4. The unknown branch is not called. Live and replay match `f8d4e0140d5d81cd2120a794ec2c49d187b3656dc1ff962703a359ec446cf760`. Record: `foreach-while-reason.json`. Three earlier runs of that new target failed and are not passes: export kind string, item-occurrence filter, then a closure lifetime. The passing run is exit 0. Cargo compiled in 0.86 seconds and finished the test in 0.08 seconds. Recorded invocation duration 0.968 seconds. Log: `round14_foreach_while_reason.txt`.

## Profile version

`profile_component_conflict` now compares profile id and version. The same component with the same id and a different version is rejected. An identical binding is kept once. `seal_profiles` refuses a later pair that would overwrite a different version or digest.

Runtime seals are component-level. The same component with a different profile id is `profile_component_conflict` (`round14_while_chain.txt`). Two agents can share one foreach harness and keep different profile seals. A finished run sealed to `search-first@1.0.0` is replayed after `2.0.0` is registered: replay makes zero handler calls, the live and replay projections match, and the decision log still carries only the original profile digest (`round14_while_chain.txt`, `sealed_run_replay_keeps_the_original_profile_digest`). A module expanded under foreach keeps its own tool output (`mod:alpha`, `mod:beta`).

Compile-time unrolling does not mint a per-round seal and does not rewrite the binding. A `bounded_loop` of two steps lowers `model` to `model-s1` and `model-s2` and keeps one binding, `loop-model` / `round-seal@1.0.0`. Both rounds decide with that sealed digest `c89bccf20f91aca3d56dbdf24d204f15643d925eda3629f7f2f154b8cea7a38f`. The first round selects `search`. The second round stops on the observation and does not select the later version's `echo` tool. Repeating the same seal keeps one digest. Putting `round-seal@2.0.0` on the same component inside the loop is `profile_component_conflict`. Sealing both versions is `profile_version_conflict`. Resealing the finished instance is `profile_swap_rejected`. Live and replay match `a8b0d016981fac6644dbd25305d3a7bb1deb6834f0503a49bf0db4ec8401065e`. Record: `profile-loop.json`. The first run of that new target failed to compile and is not a pass (`round14_profile_loop_compile_fail.txt`). The passing run is exit 0, 1.373 seconds. Log: `round14_profile_loop.txt`.

PROFILE_VERSION_BINDING stays TESTED on that contract: each expanded round uses the original component seal, the same binding is not overwritten, and a different version is rejected. A per-step profile seal was not added. That would be a second identity, not the existing runtime.

Module expansion uses the same component seal. A module body names `mod-model` / `round-seal@1.0.0`. Two instances expand to `left__model` and `right__model` and keep one binding. Both decisions use digest `c89bccf20f91aca3d56dbdf24d204f15643d925eda3629f7f2f154b8cea7a38f` and select `search`, not the later version's `echo`. A second body node that would bind `round-seal@2.0.0` to the same component is `profile_component_conflict` before expansion can drop the field. Sealing both versions is `profile_version_conflict`. Resealing the finished instance is `profile_swap_rejected`. Live and replay match `6b23b183a9e43bc78cc7a9c4f4b7478997bbcfa96ee9c41ca49038e2afe45b5b`. Record: `profile-module.json`. The first run failed an authoring-JSON assertion and is not a pass (`round14_profile_module_fail.txt`). The passing run is exit 0, 0.880 seconds. Log: `round14_profile_module.txt`.

## Graph edit and loop observation

Data-edge commit no longer rebuilds the inspector. Inspector rebuilds ignore control-child change events, and checklist updates are deferred so the same click cannot toggle the replacement checkbox.

`headless-studio-graph-tx.mjs` connects two data edges and records `CHILDREN_AFTER_EDGES ["model-2","tool-3"]`. Save and the existing reopen read-back keep those children. The four older palette scripts no longer re-check lost children. Undo, redo, parameter retention, module fold, stale-reference deletion, and move-then-compile are separate scenes.

`headless-studio-undo.mjs` drags a sequence, sets children `model-2,tool-3`, moves the model from `240px` to `320px`, then clicks Undo. The post-undo document, children, and layout match the pre-move snapshot. First run exit 1 was a health-log race and is not a pass (`undo-chrome-fail.log`). The passing log is `undo-chrome.log`, exit 0, 35.015 seconds.

`headless-studio-redo.mjs` repeats that edit, undoes it, then clicks Redo. The post-redo document, children `model-2,tool-3`, and layout (`model-2` at `320px,86px`) match the edited snapshot. First run exit 0, 33.771 seconds. Log: `redo-chrome.log`.

`headless-studio-params.mjs` edits only `continue_token` from `go` to `stop`. Identity, kind, empty body, `max_iterations=4`, `initial_carry=go`, and layout stay. First run exit 0, 32.800 seconds. Log: `params-chrome.log`.

`headless-studio-module-fold.mjs` seals `palette-mod@1.0.0`, collapses the instance, then expands it. Identity, version, and digest `4e336371bd15b1014d0b7fc84ec77de3b3f2c3ad32b9b23338edcb61e60737d6` stay on both the instance and the definition. First run exit 0, 33.301 seconds. Log: `module-fold-chrome.log`.

`headless-studio-delete-ref.mjs` puts `tool-3` in a sequence and connects `model-2.out` to `tool-3.in`, then deletes `tool-3`. The sequence children become empty, the edge is gone, and the document text no longer mentions `tool-3`. First run exit 0, 34.596 seconds. Log: `delete-ref-chrome.log`. `headless-studio-move-compile.mjs` compiles, moves `model-3` from `240px` to `330px`, and compiles again. Children stay `model-3,tool-4`. Edges stay the same. Plan digest stays `02df6f25373319d0760e64a9d2066c9999110a16f3ce9247d9b6d90c519d256f`. First run exit 0, 35.290 seconds. Log: `move-compile-chrome.log`.

`headless-studio-nested-loop.mjs` drags a nested FOREACH, binds `item`, sets tool and invocation budgets, saves, compiles, runs, observes, and reopens. The observe log is the real store projection, not a second fact log. Tool occurrences are `op3:iter.0/iter.0` and `op3:iter.1/iter.0`, both attempt 1, both input `1`, both succeeded. Carries are outer items `a` and `b`, and inner item `1` on both nested occurrences. The iterate cursor is in the same line: outer `op1:` level 1, snapshot `a,b`, `retired=[0,1]`; inner `op2:iter.0` and `op2:iter.1` level 2, snapshot `1`, `retired=[0]`. Level is the iterate frame plus ancestor `iter.` segments. `guards` is the committed while `guard_history`. This scene is foreach, so that list is empty. The foreach decision record is the cursor, not a fabricated guard.

The foreach pinned envelope is `tool_calls=4`, `invocations=8`. `model_calls=8` is the collaboration allowance tightening an unbounded document dimension, not a canvas budget. Observed counts on that scene are `tool_calls=2`, `invocations=2`, `loop_iterations=2`. The first observe re-run failed the level assertion because the frame was not counted; that log is `nested-loop-chrome-observe-fail.log` and is not a pass. The passing foreach log is `nested-loop-chrome.log`. The same item on a different occurrence is not `AdapterDuplicateCompletion`. The duplicate fingerprint now includes the occurrence key.

`headless-studio-while-observe.mjs` authors a bounded while, runs it, and reads the existing observe projection. The same line has `guards:["0:true","1:false"]`, level 1, carry `obs:go`, occurrence `op2:iter.0`, attempt 1, and budget `tool_calls=4`, `invocations=8`. One tool call, then the next guard is false. First two runs failed and are not passes. The passing log is `while-observe-chrome.log`, `WHILE_OBSERVE_OK`, exit 0, 37.807 seconds. `headless-studio-type-error.mjs` connects `tool-1.code` (int64) to `model-2.in` (string). The edge is rejected. The diagnostic is `[port_type_mismatch] tool-1.code int64 -> model-2.in string`, and the canvas locates `model-2` with class `error-located`. First run exit 0, 27.442 seconds. Log: `type-error-chrome.log`.

`headless-studio-unroll.mjs` shows the `bounded_while` inspector text `IterateBody::While，不是编译期展开`. The separate `react` template instantiates `model1` and `model2` and contains no `bounded_while` node. That is compile-time unrolling, not a native while. First two runs failed and are not passes. The passing log is `unroll-chrome.log`, `UNROLL_OK`, exit 0, 32.874 seconds.

## Reducer revision

Old source: `docs/implementation/reducer-closure/archive/reducer.rs.closure-at-1`
SHA256 `ac7dbc59cc81a84e87ab17b9190447a1e642baf9afc30058bd56de5efdd5ab0a`.

`@2` source: `docs/implementation/reducer-closure/archive/reducer.rs.closure-at-2`
SHA256 `8703444d7be5b631150b55b5341c6f1813686913398490a590b018bfc6a13f4b`.

Current source: `crates/af-reference-interpreter/src/reducer.rs`
SHA256 `44df368157265c7a33abe0033f0597ecf3db00993e0f97b5722266c392d2731b`.

`REDUCER_CLOSURE_REVISION` is `reference-reducer-closure@4`. A store bound to `@1`, `@2`, or `@3` does not match and is refused by the existing recovery check. The `@3` archive is `reducer.rs.closure-at-3`. `@3` copied a succeeded select child's declared output ports onto the select occurrence. `@4` adds the while export copy. Neither added a wire field or a hash domain. The matching live and replay proof is `reducer-revision.json`.

The new loop runs assert `recovery_matches`, equal live and full-replay projection hex, and checkpoint-tail agreement (`tail_replay_verified`, checked equals matched, tail idempotent). That is in-process Live, Full Replay, and Checkpoint-tail. Cross-process semantic replay remains BLOCKED.

## Tests actually run

Logs are under `docs/implementation/sustainable-collaboration/round14-logs/`.

- `cargo test --locked --offline -j 1 -p af-composition --test round14_loops` — 6 passed, then the remaining profile case passed on the follow-up filter. Exit 0 after the config-key fix.
- `cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness sequence_foreach_reaches_terminal_and_nested_iterate_stays_open` — 1 passed.
- `cargo test --locked --offline -j 1 -p af-reference-interpreter --test reference_semantics while_records_every_guard_decision_and_respects_the_budget` — 1 passed.
- `cargo test --locked --offline -j 1 -p af-reference-interpreter --test reference_semantics iterate_materializes_the_snapshot_once_and_respects_the_bound` — 1 passed.
- `node crates/af-composition/editor/headless-studio-graph-tx.mjs` — `GRAPH_TX_OK`.
- `node crates/af-composition/editor/headless-studio-undo.mjs` — first run exit 1. The undo comparison passed, but the health check read the log before connect. Not a pass. Log: `undo-chrome-fail.log`.
- `node crates/af-composition/editor/headless-studio-undo.mjs` — `UNDO_OK`. Exit 0. 35.015 seconds. Log: `undo-chrome.log`.
- `node crates/af-composition/editor/headless-studio-redo.mjs` — `REDO_OK`. Exit 0. 33.771 seconds. First run. Log: `redo-chrome.log`.
- `node crates/af-composition/editor/headless-studio-while-observe.mjs` — first run exit 1: node id `bounded_while-1` contains `_`. Not a pass. Log: `while-observe-chrome-fail.log`.
- `node crates/af-composition/editor/headless-studio-while-observe.mjs` — second run exit 1: collaboration task input was undeclared. Not a pass. Log: `while-observe-chrome-input-fail.log`.
- `node crates/af-composition/editor/headless-studio-while-observe.mjs` — `WHILE_OBSERVE_OK`. Exit 0. 37.807 seconds. Log: `while-observe-chrome.log`.
- `node crates/af-composition/editor/headless-studio-params.mjs` — `PARAMS_OK`. Exit 0. 32.800 seconds. First run. Log: `params-chrome.log`.
- `node crates/af-composition/editor/headless-studio-module-fold.mjs` — `MODULE_FOLD_OK`. Exit 0. 33.301 seconds. First run. Log: `module-fold-chrome.log`.
- `node crates/af-composition/editor/headless-studio-delete-ref.mjs` — `DELETE_REF_OK`. Exit 0. 34.596 seconds. First run. Log: `delete-ref-chrome.log`.
- `node crates/af-composition/editor/headless-studio-move-compile.mjs` — `MOVE_COMPILE_OK`. Exit 0. 35.290 seconds. First run. Log: `move-compile-chrome.log`.
- `node crates/af-composition/editor/headless-studio-type-error.mjs` — `TYPE_ERROR_OK`. Exit 0. 27.442 seconds. First run. Log: `type-error-chrome.log`.
- `node crates/af-composition/editor/headless-studio-unroll.mjs` — first run exit 1: the template click did not replace the canvas. Not a pass. Log: `unroll-chrome-fail.log`.
- `node crates/af-composition/editor/headless-studio-unroll.mjs` — second run exit 1: `bridge not connected`. Not a pass. Log: `unroll-chrome-click-fail.log`.
- `node crates/af-composition/editor/headless-studio-unroll.mjs` — `UNROLL_OK`. Exit 0. 32.874 seconds. Log: `unroll-chrome.log`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_nested_while` — first run exit 101: duplicate carry producer. Not a pass. Log: `round14_nested_while_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_nested_while` — second run exit 101: outer body had no string output. Not a pass. Log: `round14_nested_while_output_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_nested_while` — 1 passed. Exit 0. 1.510 seconds. Log: `round14_nested_while.txt`. Record: `nested-while.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_module` — 1 passed. Exit 0. 2.556 seconds. First run. Log: `round14_while_module.txt`. Record: `while-module.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_rounds` — first run exit 101: the guard slot was `stop`, but the assertion also rejected ancestor copies of the first observation. Not a pass. Log: `round14_while_rounds_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_rounds` — 1 passed after that assertion fix. Exit 0. 0.826 seconds. Log: `round14_while_rounds.txt`. Record: `while-rounds.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_output` — 1 passed. Exit 0. 24.786 seconds. First run. Log: `round14_while_output.txt`. Record: `while-output.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_reducer_revision` — 1 passed. Exit 0. 9.912 seconds. First run. Log: `round14_reducer_revision.txt`. Record: `reducer-revision.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_foreach_while_reason` — first run exit 101: the export kind is `loop`, not the string `foreach`. Not a pass. Log: `round14_foreach_while_reason_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_foreach_while_reason` — second run exit 101: the inner while path also contains `iter.0`, so the beta filter dropped the model. Not a pass. Log: `round14_foreach_while_reason_filter_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_foreach_while_reason` — third run exit 101: the item filter closure did not compile. Not a pass. Log: `round14_foreach_while_reason_compile_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_foreach_while_reason` — 1 passed after the item filter fix. Exit 0. Cargo compiled in 0.86 seconds and finished the test in 0.08 seconds. Recorded invocation duration 0.968 seconds. Log: `round14_foreach_while_reason.txt`. Record: `foreach-while-reason.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_profile_loop` — first run exit 101: the report borrow did not compile. Not a pass. Log: `round14_profile_loop_compile_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_profile_loop` — 1 passed after that borrow fix. Exit 0. 1.373 seconds. Log: `round14_profile_loop.txt`. Record: `profile-loop.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_foreach_bounds` — 1 passed. Exit 0. 0.934 seconds. First run. Log: `round14_foreach_bounds.txt`. Record: `foreach-bounds.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_profile_module` — first run exit 101: the authoring JSON still names module instances, so it does not contain the flattened ids. Not a pass. Log: `round14_profile_module_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_profile_module` — 1 passed after asserting expansion provenance. Exit 0. 0.880 seconds. Log: `round14_profile_module.txt`. Record: `profile-module.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_iterate_trace` — 5 passed. Exit 0. Trace files: `nested-iterate-turns.txt`, `three-level-turns.txt`, `fail-scan-turns.txt`, `cancel-scan-turns.txt`, `budget-scan-turns.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_harness_cases` — 5 passed. Exit 0. Covers outer foreach plus inner while, HANDLE recovery, while cancel, two-agent seals, and module-in-foreach isolation.
- `cargo test --locked --offline -j 1 -p af-composition --lib handler_rejects_duplicate_completion_but_allows_foreach_items` — 1 passed. Exit 0.
- `cargo build --locked --offline -j 1 -p af-composition --bin af-bridge` — exit 0.
- `node crates/af-composition/editor/headless-studio-nested-loop.mjs` — first observe projection run exit 1. Level counted path segments only, so the outer iterate showed 0 and the assertion failed. Not a pass. Log: `nested-loop-chrome-observe-fail.log`.
- `cargo build --locked --offline -j 1 -p af-composition --bin af-bridge` — exit 0 after the level fix.
- `node crates/af-composition/editor/headless-studio-nested-loop.mjs` — `NESTED_LOOP_OK`. Exit 0. 48.689 seconds. Log: `nested-loop-chrome.log`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_chain` — first run exit 101: profile-id conflict and sealed replay passed; the while chain failed because carry did not move. Not counted as a while-chain pass.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_chain while_model_tool_observation_updates_carry_then_stops` — 1 passed, 2 filtered. Exit 0. Log: `round14_while_chain_fix.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_observe` — 1 passed. Exit 0. 21.920 seconds. New target. Read-only trace of one committed while store. Log: `round14_while_observe.txt`. Record: `while-observe.json`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_agent_chain` — first run exit 101: Final reading the while local was `iterate_local_outside`. Not a pass. Log: `round14_while_agent_chain_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_agent_chain` — second run exit 101: the decision did not publish the tool observation, so carry stayed `go` and the run failed. Not a pass. Log: `round14_while_agent_chain_carry_fail.txt`.
- `cargo test --locked --offline -j 1 -p af-composition --test round14_while_agent_chain` — 1 passed after select output binding. Exit 0. 6.915 seconds. Log: `round14_while_agent_chain.txt`. Record: `while-agent-chain.json`.
- SHA256 list: `docs/implementation/sustainable-collaboration/round14-logs/SHA256SUMS`.

Zero-hit runs were not counted. The first `round14_loops` invocation failed to compile and is not a pass.

## Not claimed

Cross-process semantic replay. Re-execution of the four older palette Chrome scripts. Full workspace regression. Release. A per-step profile seal is not a second identity; `profile-loop.json` shows both expanded rounds using the original component seal, and a different version is rejected. The nested-foreach Chrome log has an empty `guards` list. The while Chrome log is the non-empty guard record. Type-error node location and compile-time unroll are not in that log.
