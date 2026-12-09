# Round 13 — user graph harness

HEAD remains `af141eaa3b3c45cb7aad2b683792efc5c79cc327`. No commit, no push, no new dependency, no `unsafe`, no opcode / journal event / hash domain / ABI change. Formal generation stays `workspace0019`. This tree is `PENDING_FULL_REGRESSION`.

`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`

`RELEASE_READINESS=RELEASE_BLOCKED`

`P49-B=NOT_AUTHORIZED`

## What was actually wrong

`assemble_user_harness` checked a fixed part list and a fixed edge list, then called `react()`. The user's graph did not decide the plan. That path is gone. A parts checklist is refused with `harness_graph_required`. A `template` field is refused with `harness_template_refused`. A `while` / `dynamic_while` is refused with `dynamic_while_unsupported`. Kinds outside the existing composition IR are refused with `harness_ir_rejected`.

The compiler lowers the declared nodes and typed data edges through `HarnessBuilder` onto the existing `NodeKind` set and the frozen opcodes. It does not call `react()`. `explicit_react_document` is a document factory: the ReAct-shaped nodes are in the file. Assembly lowers those nodes. It is not a hidden rewrite of an arbitrary graph.

## What lowering does

- Business nodes (`model` / `agent` / `tool` / `parser` / `prompt` / `context`) become `INVOKE` on an admitted simulator behavior. No new behavior was added.
- Control nodes (`sequence`, `select` / `branch` / `decision`, `retry`, `handle`, `foreach` / `loop`, `parallel`) use the existing opcodes. Parallel value join is refused.
- `foreach` / `loop` lowers to existing `ITERATE` (constant items or a source edge). This is not a native `while`.
- `bounded_loop` is compile-time unrolling of the user's turn and continue path, capped at `HARNESS_MAX_ROUNDS` (16). The marker is `COMPILE_TIME_BOUNDED_UNROLLING`. Nested bounded unrolling is refused (`bounded_loop_nested_rejected`). Zero steps are refused; zero entry is an unselected `SELECT`, which was tested.
- Module instances expand through the existing module library. A missing module is refused by that library.
- Profile ids on nodes are recorded as bindings. They do not create a second admission store. Sealing remains the existing agent profile seal.
- Source map lists user node → lowered node ids and the existing opcode token. `trace_invocations` copies handler inputs and the handler reply from `InvocationObservation` (model `in`/`context`, tool arguments, model/tool output). `studio.harness.trace` also reads `SelectCaseChosen` from the existing journal and loop item/local bindings from the run store. A collaboration child run is read from the agent repository when the composition session store does not have that run id. The events are not copied into a second journal. Uninvoked nodes are omitted. It does not call a handler and does not invent events.

`component_contract` is the shared kind table for harness, agent and workflow authoring. Ports and opcodes come from the existing catalog.

## Verdicts

| Token | Verdict | Evidence |
|---|---|---|
| GENERAL_PURPOSE_HARNESS | TESTED | User nodes/edges lower onto existing IR. Not a new runtime. Non-expressible graphs are refused, not rewritten. |
| USER_GRAPH_SEMANTICS | TESTED | Two models and two tools follow the declared sequence. Reversing the sequence changes plan digest, call order and bound output. Deleting nodes changes the plan. An unselected branch makes zero calls. |
| UNIFIED_COMPONENT_CONTRACT | TESTED | One contract table. Illegal behavior, illegal capability, `record` port, and conflicting component version are refused. Prefix change changes the registry digest and the bound output. `two_model_nodes_keep_distinct_profiles_in_one_harness` binds `search-first` and `echo-route` to two model nodes of one user harness; the compile bindings name each node, and one run selects `search` for one and `echo` for the other without either seal replacing the other. |
| CUSTOM_LOOP_BODY | PARTIAL | Case C is tested. A user `foreach` under a `sequence` reaches reducer terminal `succeeded` and invokes `a` then `b`. `ITERATE` inside `ITERATE` still has no terminal after 6 advances; that close was not invented. There is no native `while`. |
| TYPED_DATAFLOW | TESTED | Field access reads an envelope field (`args=tides`) from an admitted string. Index 1 of `alpha,beta,gamma` binds `beta`. The output map names `pick`, `nth` and `both`; `both` is `map:beta|tides`. A JSON object string is refused with `json_string_is_not_record` and is not a native record. No new Value type, wire ABI, or hash domain. |
| ASSET_DEPENDENCY_BINDING | TESTED | One harness is referenced by agents `alpha` and `beta`; delete is `asset_referenced`. `admit_dependencies` refuses a missing module and a harness cycle. The old run configuration keeps its digest. A new run reads the edited asset, is assembled and sealed again, and follows the new call order. Project files are not the runtime store. |
| VISUAL_HARNESS_AUTHORING | TESTED | Same-origin Studio and `/usr/bin/google-chrome`. `palette-profile-chrome.log` configures AdapterProfile `echo-route` on the dragged model/tool/context/loop/module graph and runs it. `palette-step-chrome.log` steps that same graph once and cancels it. Backend observe kinds are `prepared,started,child_submitted,advance,cancel_requested`. There is no `while`. |
| END_TO_END_USER_CREATION | TESTED | Case D is `same_user_harness_two_agents_keep_distinct_profiles`: one user harness, two agents, profiles `search-first` and `echo-route`. Shared plan digest is unchanged. Seal digests differ and survive both runs. The same task selects `search` for one agent and `echo` for the other. Case E nests `scope-mod`. The palette Chrome path is `palette-profile-chrome.log`. Nested `ITERATE` still does not close; that limit stays under `CUSTOM_LOOP_BODY`. |
| TARGETED_ACCEPTANCE | TESTED | `user_graph_harness` 10/10 earlier. Later filters were rerun only after their source changed. Case E exit 0, 1 passed, 16 filtered, 4s. Case H exit 0, 39s. |

## Case E

Executed as `case_e_nested_module_types_and_local_scope`. The harness is a user graph, not `react()`. It nests existing module `scope-mod` as `left` and `right` under sequence `main`, and keeps an outer tool whose local id is also `echo`.

Matching string edges admit. `left__echo` receives `in=tides` and `context=brief`. `right__echo` receives `in=currents` and `context=long`. Outer `echo` receives `in=shore` and no context. Setting sealed slot `left__in-style=terse` changes only the left instance. Run input `style` is `undeclared_run_input`. An `int64` producer into string port `topic` is `port_type_mismatch`. Port `nope` is `module_port_unknown`. Binding `nope` to an `int64` parameter is `module_param_type_mismatch`.

Provenance keeps `left__echo` on instance path `left` and origin `scope-mod@1.0.0`. Outer `echo` has an empty instance path. Flattened ids are disjoint. Lowering token is `module_expansion`, not a new opcode and not `while`.

This does not drag a module in Chrome. That authoring gap stays outside this filter.

## Case H

Executed. Script: `crates/af-composition/editor/headless-studio-case-h.mjs`. Chrome: `/usr/bin/google-chrome`. Bridge: `af-bridge --studio` on `127.0.0.1`. The script sends CDP mouse and key events only. It does not POST a harness.

`harness_graph.js` was missing from the studio file allowlist, so the page could not see `AfHarnessGraph`. That name was added and the debug `af-bridge` binary was rebuilt. No release build.

The empty canvas was cleared in the browser. Real drags created `sequence-1`, `input-2` and `agent-3`. A real port drag connected `input-2.out` to `agent-3.in`. The sequence child checkbox and the adapter prefix field were set through the inspector. Prefix `canvas` is in the saved harness file. The saved document does not contain `react_model`.

Save, agent registration, collaboration prepare, `workflow.compile`, start and advance all went through the page buttons. The collaboration finished `succeeded`. The task result was `canvas:tides`. Observe read run `run-canvas-h-0001` from the agent repository. The trace has one invocation: `agent-3`, input `in=tides`, handler output `canvas:tides`. `sequence-1` and `input-2` are not in that invocation list. Reopen listed the harness, agent and orchestration assets and read the same three nodes back.

The sealed run-parameter key is the input node id (`input-2`), not the display name `task`. The page sends that id. It does not invent a second parameter domain.

Log: `round13-logs/case-h-chrome.log`. Exit 0. Duration 39s. Screenshot: `round13-logs/case-h-chrome.png`.

A later same-origin Chrome scenario drags a fresh graph, locates `agent-3` from precheck (`unreachable` / `missing_input`), rejects budget text `nope`, then sets `model_calls` to 4. After connect, save, agent and a two-step collaboration, one `advance` leaves phase `running` and cancel sets `cancel_requested=true` with phase `waiting`. The script does not POST a harness. Log: `round13-logs/budget-step-chrome.log`. Exit 0. Duration 36s.

## Tests actually run

New target, whole binary allowed:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness -- --test-threads=1`

Exit 0. 10 passed. Log: `round13-logs/user_graph_harness.log`.

Affected old cases only:

- `user_harness_rejects_template_name_and_empty_parts`
- `profile_config_changes_tool_selection_and_stops_after_final`
- `same_harness_two_agents_keep_distinct_profile_results`
- `sealed_profile_is_stable_when_the_store_gains_a_new_version`
- `project_round_trip_keeps_asset_references`

Each exit 0. Logs in `round13-logs/`.

After `studio.harness.trace` learned to read a collaboration run from the agent repository, only the affected trace case was rerun:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness trace_records_ports_branch_and_carry_without_inventing_calls -- --test-threads=1`

Exit 0. 1 passed, 11 filtered. Duration 15s. Log: `round13-logs/trace_ports_branch_carry.log`.

Case C, new filter only:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness case_c_observation_reaches_next_model_and_final_stops -- --test-threads=1`

Exit 0. 1 passed, 12 filtered. Duration 5s. Log: `round13-logs/case_c_observation_final.log`. The second model context contained the first tool reply `obs=search:tides`. After `action=final`, the only later calls were `parser-s2` and the selected `finish-s2`.

Typed projections, new filter only:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness field_element_and_output_map_stay_on_admitted_strings -- --test-threads=1`

Exit 0. 1 passed, 13 filtered. Duration 32s. Log: `round13-logs/typed_field_element_map.log`.

Asset binding, new filter only:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness asset_binding_multi_agent_cycle_and_new_run -- --test-threads=1`

Exit 0. 1 passed, 14 filtered. Duration 4s. Log: `round13-logs/asset_binding_multi_agent.log`.

Loop budget exhaustion, new filter only:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness loop_budget_refuses_later_calls_and_nested_iterate_stays_open -- --test-threads=1`

Exit 0. 1 passed, 15 filtered. Duration 4s. Log: `round13-logs/loop_budget_refusal.log`. The second model and the second tool are refused by the existing budget gate and are not invoked. Nested `ITERATE` is still not terminal after 6 advances.

Case E, new filter only:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness case_e_nested_module_types_and_local_scope -- --test-threads=1`

Exit 0. 1 passed, 16 filtered. Duration 4s. Log: `round13-logs/case_e_nested_module.log`. The user harness now copies an instance `bindings` object into the existing `ModuleInstance` map. That is not a new value type or a second scope store. The workflow JSON does not contain `while`.

Loop cancel, recovery, explicit carry and total invocation budget, new filter only:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness user_loop_cancel_recovery_carry_and_total_budget -- --test-threads=1`

Exit 0. 1 passed, 17 filtered. Duration 5s. Log: `round13-logs/loop_cancel_recovery_carry_budget.log`. The carry edge is compile-time unrolling. The recovery branch is the existing HANDLE. Cancellation uses `before_start` and `cancel_run` before the body. `invocations: 1` refuses the next foreach item with `budget == "invocations"`. No `while` was added.

Foreach cancel after one item, new filter only:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness foreach_cancel_after_one_item_skips_the_rest -- --test-threads=1`

Exit 0. 1 passed, 18 filtered. Duration 27s. Log: `round13-logs/foreach_mid_cancel.log`. After item `a` reaches a terminal attempt, `cancel_run` ends `cancelled` and does not invoke item `b`. A second scenario cancels after `TaskAttemptStarted` and also does not invoke `b`. The outbox keeps `CancelTaskAttempt` after the answer is admitted; a second offer of that EventKey is skipped. The foreach stops remaining items when cancel is already requested and no iteration is active. That is not a while.

Sequence foreach terminal, nested ITERATE still open, new filter only:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness sequence_foreach_reaches_terminal_and_nested_iterate_stays_open -- --test-threads=1`

Exit 0. 1 passed, 19 filtered. Duration 6s. Log: `round13-logs/sequence_foreach_terminal.log`. The sequence child is a user `foreach` with items `a,b`. `advance_run` latches `succeeded` and the handler sees `a` then `b`. The nested `foreach` body is another `foreach`; after 6 advances `terminal` is still absent. No `while` was added.

Palette drag, loop condition and nested module:

`CHROME_BIN=/usr/bin/google-chrome node crates/af-composition/editor/headless-studio-palette-loop.mjs`

Exit 0. Duration 35s. Log: `round13-logs/palette-loop-chrome.log`. Chrome dragged `model`, `tool`, `context`, `loop` and `module`. The loop items are `a,b` and the body is `module-5`, an instance of existing `palette-mod`. The page sealed that module through `module.seal` after connect. The script did not POST a harness. The saved document has no `while` and no `react_model`.

Palette typed ports, budget, compile and run:

`CHROME_BIN=/usr/bin/google-chrome node crates/af-composition/editor/headless-studio-palette-typed.mjs`

Exit 0. Log: `round13-logs/palette-typed-chrome.log`. Chrome dragged `loop`, `sequence`, `model`, `context`, `tool`, `module` and `input` from the palette. The sequence is the loop body because the existing validator rejects a non-input node with no control parent. The input is present so the existing collaboration button can admit its task under the input node id. Loop items are `a,b`. Typed edges are `loop.item -> model.in`, `model.out -> context.in`, `context.out -> tool.in`, and `tool.out -> module.topic`. Budgets are `model_calls=4`, `tool_calls=8`, `invocations=16`, `loop_iterations=4`. The page buttons saved the canvas, created the agent, joined the collaboration, compiled, and ran. `compile-canvas compiled=true`. `run-collab phase=succeeded`, run `run-palette-typed-0001`, result `ctx:|thought:b`. That string is the context join of the model prefix and the second loop item. The script did not POST a harness and did not call `reactShapedHarness()`. There is no `while`. Later pointer events cleared the sequence children after the edges were drawn; the script checked those children again through the inspector before save. The saved file and the run use that restored list. Nested `ITERATE` was not closed.

Observe and reopen on that same dragged graph:

`CHROME_BIN=/usr/bin/google-chrome node crates/af-composition/editor/headless-studio-palette-observe.mjs`

Exit 0. Log: `round13-logs/palette-observe-chrome.log`. The page observe button read the collaboration events and `studio.harness.trace`. The trace is `terminal=succeeded` and includes `user_node=model-3` with input `a` and handler output `thought:a`, then `user_node=context-4` with input `thought:a` and output `ctx:|thought:a`. Sequence, input, and loop ids are not fabricated as invocations. The page reopen button read the saved project back: nodes `loop-1:loop,sequence-2:sequence,model-3:model,context-4:context,tool-5:tool,module-6:module,input-7:input` and `edges=4`. The script did not POST a harness. There is no `while`.

AdapterProfile on that dragged graph:

`CHROME_BIN=/usr/bin/google-chrome node crates/af-composition/editor/headless-studio-palette-profile.mjs`

Case D, same user harness on two agents:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness same_user_harness_two_agents_keep_distinct_profiles -- --test-threads=1`

Exit 0. 1 passed, 20 filtered. Duration 6s. Log: `round13-logs/case_d_two_agents.log`. The harness is assembled once. `search-agent` seals `search-first` and selects `search`. `echo-agent` seals `echo-route` and selects `echo` on the same task `weather report`. A later run of the search agent still selects `search`. The shared plan digest is unchanged. There is no `while`.

Two model nodes of one user harness, distinct profiles:

`cargo test --locked --offline -j 1 -p af-composition --test user_graph_harness two_model_nodes_keep_distinct_profiles_in_one_harness -- --test-threads=1`

Exit 0. 1 passed, 21 filtered. Duration 6s. Log: `round13-logs/two_model_nodes_distinct_profiles.log`. Nodes `left` and `right` in one harness name `search-first` and `echo-route` through different components. The compile binding list is `left/model-search/search-first` and `right/model-echo/echo-route`. One run of `weather report` produces two decision traces: `model-search` selects `search` with the `search-first` digest, `model-echo` selects `echo` with the `echo-route` digest. The instance seal still holds both components after the run. The shared plan digest is unchanged. There is no `while`, and nested `ITERATE` was not closed.

Exit 0. Log: `round13-logs/palette-profile-chrome.log`. The page registered `echo-route` and the model inspector stored that profile id. `compile-canvas` reports `compiled=true profiles=echo-route`. Create-agent sealed the profile. The run succeeded with `ctx:|action=tool&tool=search&args=b`. The trace shows model input `a` and handler output `action=tool&tool=search&args=a`, which is the profile default tool, not the unbound prefix `thought:`. Reopen still has `edges=4` and the same node kinds. The script did not POST a harness. There is no `while`.

Budget, validation location, one advance and cancel:

`CHROME_BIN=/usr/bin/google-chrome node crates/af-composition/editor/headless-studio-budget-step.mjs`

Exit 0. Duration 36s. Log: `round13-logs/budget-step-chrome.log`.

Case H:

`CHROME_BIN=/usr/bin/google-chrome node crates/af-composition/editor/headless-studio-case-h.mjs`

Exit 0. Duration 39s. Log: `round13-logs/case-h-chrome.log`.

`cargo clippy` was not run this round. Full workspace regression was not run.

## Non-claims

- A fixed template generator is not an arbitrary graph compiler.
- Compile-time unrolling is not a native loop. Case C uses that unrolling; it does not add `while`.
- A JSON string is not a native record. Field access and list-element binding are views over admitted strings.
- The deterministic local simulator and sealed adapter profiles are not a production agent platform.
- Project files are not the runtime store.
- Nested `ITERATE` not reaching terminal is a reference-reducer limit, not a new loop opcode.
- Cancelling a user foreach after one completed item now uses the existing cancel drain. A repeated `CancelTaskAttempt` answer is not admitted again. Remaining items are not started. This is not a while.
- Case E is a directed harness test. It is not a native loop. The Chrome nested-module path is `palette-loop-chrome.log`, not Case E.
- `palette-typed-chrome.log` compiles and runs the dragged model/tool/context/loop/module graph through the page. The sequence under the loop is the existing control parent, not a new opcode. The result `ctx:|thought:b` is a simulator string, not a production agent platform. There is no `while`.
- `palette-observe-chrome.log` observes that same kind of dragged graph from the backend trace and reopens the saved project. It does not configure an AdapterProfile. It does not close nested `ITERATE` and it does not add `while`.
- `palette-profile-chrome.log` configures AdapterProfile `echo-route` on that graph through the page. Compile records `profiles=echo-route`. The real model output is `action=tool&tool=search&args=a`, the profile default tool, not `thought:`. This is still the local simulator plus the sealed profile decision, not a production agent platform. There is no `while`.
- `palette-step-chrome.log` steps that same profile-bound graph once and cancels it. The backend observe kinds are `prepared,started,child_submitted,advance,cancel_requested`. `cancel_requested=true` and `phase=waiting` come from the orchestration instance, not from a page-invented event. There is no `while`. Nested `ITERATE` is still not closed.
- The deliverable contains the full `crates/af-composition` source and test tree, the tracked source diffs, `Cargo.lock`, and the directed logs under `round13-logs`. It is not a hand-picked file subset. `CUSTOM_LOOP_BODY` remains `PARTIAL` because nested `ITERATE` still has no terminal. That close was not invented.
