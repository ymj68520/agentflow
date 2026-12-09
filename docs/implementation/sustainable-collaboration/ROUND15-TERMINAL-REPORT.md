# Round 15 terminal report

Development tree only. `workspace0019` is unchanged. No new opcode, journal event, runtime command, internal decision, hash domain, formal ABI, or dependency. Reducer revision remains `reference-reducer-closure@4`.

`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`

`RELEASE_READINESS=RELEASE_BLOCKED`

`P49-B=NOT_AUTHORIZED`

Cross-process semantic replay remains `BLOCKED`.

## What landed

Context, prompt, and memory operations are experimental INVOKE behaviors on the existing `context`, `prompt`, and `tool` kinds. They are graph nodes. They are not hidden inside the model handler. The string they emit is the port value the reducer passes to the next invoke. For an agent-role node, that port value is what `AdapterHandler` copies into `ModelRequest.task` / `ModelRequest.context`.

The model-facing value is an admitted string. A JSON object or array is refused. It is not a native record.

Sources are explicit: `run_input`, `module_local`, `loop_carry`, `conversation`, `memory_snapshot`, `tool_observation`, `prompt`, `model_context`. Nothing in this path reads `ExperimentalProcessMemory` or another session.

## Verdicts

| Gate | Status | Evidence |
|---|---|---|
| COMPOSABLE_CONTEXT | TESTED | Order and role filter change the model `in` port. Policy adapter finals only when the filtered task contains `answer`. |
| PROMPT_MESSAGE_BINDING | TESTED | One `@@pt` template is sealed on two agent definitions. Tasks `topic=tides` and `topic=harbor` instantiate `Decide tides` and `Decide harbor`. The policy adapter sees those strings. Missing parameter, int64, and JSON-object refusals remain in the earlier same-target test; that earlier run was not a raw redirect. |
| MEMORY_SNAPSHOT | TESTED | Digest and scope are checked at admission. A replaced digest is refused before the model. Process scratchpad is not read. A new accepted snapshot changes the next run. |
| MEMORY_PROPOSAL | PARTIAL | Proposal text is an invoke output with `accepted=false`. Ignoring it does not change the snapshot digest. Accepting it builds a new snapshot for a later run. Binding that output as `WorkflowOutputDecl` is refused: `outside_owner_boundary`. |
| TYPED_STATE_EXPRESSIONS | PARTIAL | `eq` drives SELECT and the unselected branch is not called. Field select and mixed-type equality are checked. `lt` is refused. `and`/`or` now select a graph branch in `and_or_conditions_select_a_graph_branch`; that does not close this gate. Arithmetic stays refused. While guard remains carry equality. |
| NESTED_LOOP_ACCOUNTING | PARTIAL | `loop_iterations` counts distinct `iter.` path segments. It does not count guard evaluations, and it does not count every nested body entry when segments collide. The contract is not frozen, so the reducer was not changed. Nested foreach+while made 2 tool calls and the observation matched that segment metric. |
| INTER_AGENT_CONTEXT_TRANSFER | PARTIAL | Reviewer visibility omits `private-history`; supervisor visibility keeps it. `same_definition_two_collaborations_do_not_share_context` runs one definition in two AgentRuntime collaborations; each supervisor sees only its own worker secret. That does not close this gate. Same-run new input remains `BLOCKED_USE_FOLLOWUP_RUN`. |
| VISUAL_CONTEXT_AUTHORING | PARTIAL | Three collaboration-button scenes ran through AgentRuntime. The sealed-snapshot scene authored source, memory read, prompt, model, condition, decision, tool, and state carry. `omitted-chips` authored Context Merge, Context Select, Context Window, and Memory Proposal with `tool_calls` 6 of 8. `undo-module` exercised undo, redo, module fold and unfold, a reseal, project save with the module, reopen, and an AgentRuntime run whose module body echo ran (`tool_calls` 1). Multi-select encapsulation was not exercised. That does not close this gate. |
| CONTEXT_REPLAY_BINDING | PARTIAL | `snapshot_run_prints_live_and_replay_projection` printed `live=4a78db104c314060a008fc206cd5eb93df59cbb17d274771e261ca6666679a2e` equal to `replay` and `tail`, scope `in_process_store_model`. That does not close this gate. Cross-process replay is still blocked. A proposal is not a committed fact. |
| TARGETED_ACCEPTANCE | TESTED | New target `round15_context` and one Chrome scene. Failures below are not passes. No workspace sweep. |

## Cases

| Case | Status | What ran |
|---|---|---|
| A | TESTED | `order=context,in` and `order=in,context` produce different model inputs. `roles=user` drops the tool segment. |
| B | TESTED | `two_agents_share_one_template_with_distinct_snapshots_and_refuse_over_budget_before_model`. Two agent definitions share `Decide {topic}`. `tide-agent` seals snapshot note `alpha-snap`; `harbor-agent` seals `beta-snap`. Tasks are `topic=tides` and `topic=harbor`. Model `in`/`context` are `Decide tides`/`alpha-snap` and `Decide harbor`/`beta-snap`. Sessions do not share transcripts. |
| C | PARTIAL | Outer foreach of two items and an inner bounded while stop after the body prefix changes the carry. Typed observation expressions were not added to the while guard. |
| D | PARTIAL | Reviewer input does not contain `private-history`. One definition in two collaborations does not cross secrets. Same-run new input remains `BLOCKED_USE_FOLLOWUP_RUN`. |
| E | TESTED | Snapshot key `alpha-first` is the model input. Scratchpad value `live-memory` is ignored. New snapshot `beta-first` changes the next run. |
| F | PARTIAL | Proposal is explicit and unaccepted. Accept builds the next snapshot. Workflow-output binding is blocked. |
| G | TESTED | The same filter submits a third instance with `model_calls: 0`. Memory read and prompt run. The model handler does not. Refusal is `model_calls`, node `model`, role `agent`, stage `pre_dispatch`, limit 0, observed 0. Earlier missing-parameter, type, scope, digest, `lt`, and `outside_owner_boundary` refusals are in the same target; those first runs were not raw redirects. |
| H | TESTED | Collaboration buttons ran the sealed-snapshot chain through AgentRuntime. Snapshot `input-3` is an input default. `tool_calls` observed 5, envelope 8. Model `in` is `Decide tides`. Memory read returned `tides`. Carry is `Decide tides`. Not `run.prepare`. |

## Chrome observation

The observe line quotes `studio.harness.trace` node inputs. It does not rebuild the prompt in the page.

```text
model_inputs=[{"node":"model-6","invocation":"op5:branch.3","inputs":{"context":"src=run_input;ref=task;role=user;body=topic=tides","in":"Decide tides"},"handler_output":"thought:src=run_input;ref=task;role=user;body=topic=tides:Decide tides"}]
```

The collaboration-button path admitted the chain after the snapshot was sealed as the `input-3` default and the executed tool nodes stayed within 8 calls. `run-collab phase=succeeded`, run `run-context-scene-0001`, result `Decide tides`. Trace budget: `tool_calls` 5 of 8, `model_calls` 1. Memory-read input kept the newline-separated snapshot. This scene did not call `run.prepare` / `run.start`. Earlier refusals (`missing_run_input`, stripped newlines, unreachable chips) are not passes.

The earlier `context-chain-run` trace remains a composition-session observation only. It is not evidence that AgentRuntime admitted the chain.

Raw AgentRuntime scene log: `docs/implementation/sustainable-collaboration/round15-logs/context-scene-agent-runtime.stdout`. Exit 0. Duration 47.865 seconds. Marker `AGENT_RUNTIME_BLOCKED_RECORDED`. Stderr was empty. The earlier `context-scene-chain-3.stdout` is kept and is not this pass.

## Commands

Passing runs, and the failures that are not passes:

- `cargo test --locked --offline -j 1 -p af-composition --test round15_context -- --test-threads=1` exited 101. Six tests passed. `policy_model_decides_from_the_filtered_model_request` failed on a bad occurrence comparison (`op3:branch.1` is the same structural path in two runs). Not a pass.
- The same filter after the assertion fix exited 0 in 0.03s. The other tests were not rerun.
- Binding the proposal to a workflow output failed with `outside_owner_boundary`. Not a pass.
- The snapshot test that records that refusal exited 0 in 0.06s.
- First Chrome scene exited 1 because the script waited for `join-step` while the page logged `join-collab phase=prepared`. Not a product failure and not a pass.
- Corrected Chrome scene exited 0: `CONTEXT_SCENE_OK`.

`cargo fmt -p af-composition` ran after the last passing snapshot test. It was not followed by another test run.

- First run of `two_agents_share_one_template_with_distinct_snapshots_and_refuse_over_budget_before_model` exited 101 in 0.341s. Compile error: `PolicyModelAdapter::new` returns `Result`. Not a pass. Raw log: `round15-logs/two-agents-budget.stderr`.
- The same filter after moving `.expect` onto the constructor exited 0 in 2.034s. One test passed. Seven were filtered out. Raw log: `round15-logs/two-agents-budget-2.stdout`. The other tests were not rerun.

- `control_ports_bind_the_chosen_child_and_do_not_replace_outer_slots` exited 0 in 3.040s. One test passed. Eight were filtered out. Raw log: `round15-logs/section7-control-ports.stdout`. The other tests were not rerun. This was the first run of that filter.
- `node crates/af-composition/editor/headless-studio-context.mjs` exited 0 in 47.865s. The collaboration buttons refused the chain before a handler: `missing_run_input: run input input-3 was not admitted`. Marker `AGENT_RUNTIME_BLOCKED_RECORDED`. Not a chain pass. Raw log: `round15-logs/context-scene-agent-runtime.stdout`. Stderr empty.
- `and_or_conditions_select_a_graph_branch` exited 0 in 2.430s. One test passed. Nine were filtered out. Raw log: `round15-logs/and-or-graph.stdout`. This does not change `TYPED_STATE_EXPRESSIONS` from `PARTIAL`. The other tests were not rerun.
- `snapshot_run_prints_live_and_replay_projection` exited 0 in 2.461s. One test passed. Ten were filtered out. Raw log: `round15-logs/projection-replay.stdout` prints `PROJECTION live=4a78db104c314060a008fc206cd5eb93df59cbb17d274771e261ca6666679a2e replay=4a78db104c314060a008fc206cd5eb93df59cbb17d274771e261ca6666679a2e`. Scope `in_process_store_model`. Cross-process was not run. This does not change `CONTEXT_REPLAY_BINDING` from `PARTIAL`. Not a `run.prepare` pass. The other tests were not rerun.
- First `reviewer_orchestration_omits_unauthorized_conversation` runs exited 101. Missing sequence edge, then depth cap, then the handoff was still plain text. Those are not passes. Raw logs: `role-context.stderr`, `role-context-2.stderr`, `role-context-3.stderr`.
- The same filter after projecting explicit sequence handoffs exited 0 in 15.822s. One test passed. Eleven were filtered out. Raw log: `round15-logs/role-context-4.stdout` prints `ROLE_CONTEXT reviewer_has_private=false supervisor_has_private=true`. This is AgentRuntime orchestration, not `run.prepare`. It does not change `INTER_AGENT_CONTEXT_TRANSFER` from `PARTIAL`. The other tests were not rerun.
- `same_definition_two_collaborations_do_not_share_context` exited 0 in 21.334s. One test passed. Twelve were filtered out. Raw log: `round15-logs/two-collab-isolation.stdout` prints `COLLISION alpha_sees_beta=false beta_sees_alpha=false`. This is AgentRuntime, not `run.prepare`. It does not change `INTER_AGENT_CONTEXT_TRANSFER` from `PARTIAL`. The other tests were not rerun.
- `node crates/af-composition/editor/headless-studio-context.mjs` after sealing the snapshot default and keeping executed tools within 8 exited 0 in 43.874s. `run-collab phase=succeeded`. Trace `tool_calls` 5, model `in=Decide tides`. Raw log: `round15-logs/context-scene-agent-runtime-5.stdout`. Marker `AGENT_RUNTIME_OBSERVED`. Earlier scene runs in this series are not passes. No Rust tests were rerun.
- First `omitted-chips` scene runs exited 1. Select wiring put merge on the wrong port; the dump then showed window and model missing required `in`. Those are not passes. Raw logs: `omitted-chips.stderr` (empty), `omitted-chips-2.stdout`, `omitted-chips-3.stdout`.
- `node crates/af-composition/editor/headless-studio-omitted-chips.mjs` after wiring window and model inputs exited 0 in 41.321s. `run-collab phase=succeeded`, run `run-omitted-chips-0001`. Merge, select, window, and proposal all succeeded. Trace `tool_calls` 6 of 8. Raw log: `round15-logs/omitted-chips-4.stdout`. Marker `OMITTED_CHIPS_OBSERVED`. This is AgentRuntime, not `run.prepare`. It does not change `VISUAL_CONTEXT_AUTHORING` from `PARTIAL`. No Rust tests were rerun.
- First `undo-module` scene run exited 1. Compile refused `harness_rejected: digest must be an ascii token` because the module instance had no sealed digest. Not a pass. Raw log: `round15-logs/undo-module.stdout`. Stderr empty.
- The rerun after resealing exited 1. The run itself succeeded but the assertion looked for the expanded echo in the trace node list, which has no user-node source binding. Assertion bug, not a pass. Raw log: `round15-logs/undo-module-2.stdout`.
- `node crates/af-composition/editor/headless-studio-undo-module.mjs` with the budget-observation assertion exited 0 in 38.891s. Undo restored the extra node, redo reapplied it, module fold toggled `−`/`+`, the project saved with the module and reopened, then `run-collab phase=succeeded` with `tool_calls` 1 inside the module body. Raw log: `round15-logs/undo-module-3.stdout`. Marker `UNDO_MODULE_OBSERVED`. This is AgentRuntime, not `run.prepare`. It does not change `VISUAL_CONTEXT_AUTHORING` from `PARTIAL`. No Rust tests were rerun.
- `two_agents_share_one_template_with_distinct_snapshots_and_refuse_over_budget_before_model` was rerun after adding projection prints (source change). Exited 0 in 17.206s. `TWO_AGENT_PROJECTION left_run=left-run live=ab5bf9ef89ee2fd191feec3c3d64bd8070c3fb3a9628c8f224c445bbfd9afff6` and `right_run=right-run live=448c3bc1842442261ccb5c6411c41e4fb99106cb24dfb7ac9344d412e0f38d6b`, each equal to its replay. Raw log: `round15-logs/two-agents-projection.stdout`. This does not change `CONTEXT_REPLAY_BINDING` from `PARTIAL`. The other tests were not rerun.

`Cargo.lock` was not modified. No new dependency.

## Section 7 audit

No reducer change. Revision stays `reference-reducer-closure@4`. `loop_iterations` is still the unfrozen distinct-`iter.` segment count. These conclusions are the existing reducer plus the saved chain trace and one new filtered run.

### IterateState.retired

`IterateState.retired` is the set of iteration indexes whose body output has already been applied to carry. `retire_finished_iterations` takes only terminal children whose last path step is `Iteration(index)`, skips indexes already in `retired`, sorts by numeric index, applies carry once, then pushes the index. It does not rescan retired children and it does not use string occurrence-key order. `evolve_loop_carry` then removes that index from `active`.

The chain trace for `while-1` shows `retired: [0]`, `active: []`, guards `0:true`, `1:false`. The new run shows the same once-only retirement on both whiles. A multi-index numeric-versus-string order case was not re-executed in this round. The rule is in the reducer. Round 14's nested-foreach assertion was not rerun.

### Sequence output propagation

A sequence mirrors only the last child's output ports onto new slot ids. An earlier child is not the sequence interface. On success of that last child, `bind_control_outputs` copies matching port numbers onto the sequence occurrence. A non-success child fails the sequence and does not bind. This is not "whatever node ran last."

Those mirrored slots are not inserted into the user edge table. `producer_slot` still refuses a data edge from a sequence. The parent while is what reads port 1. In the new run the while body was the sequence `early` then `late`. The while local and the following witness both received `late:outer-kept`, not `early:outer-kept`. The chain trace does not print a sequence occurrence's own output slot; it is not used as that proof.

### SELECT output binding

SELECT mirrors the common case interface. A port or type mismatch is `interface_mismatch` and does not lower. After the chosen child succeeds, the same port copy binds that child's outputs onto the SELECT occurrence. The unselected case is not started. A failure pin is not copied onto a parent HANDLE; that propagation stays `BLOCKED`.

The chain trace chose ordinal 1 (`while-1`). `tool-16`, the unselected while body, is absent from the invocation list. The new run chose `gate` ordinal 1 child `chosen`. `other` was not invoked. The parent while local and `gsee` received `chosen:outer-kept`. SELECT `out` is also not a user data edge; the parent while is the observation.

### While final Carry export

The carry slot stays `local`. An `out` slot is allocated only when a later node reads it. `publish_while_export` copies the first carry value into that port-1 slot and then onto ancestors. A plan with no iterate output is left unchanged.

The chain trace exports `Decide tides` on `while-1` local, with both bound slots holding that string, after guards `0:true`, `1:false`. The new run exports `late:outer-kept` from the sequence body and `chosen:outer-kept` from the SELECT body. Neither export is the initial `go` carry.

### Ancestor Slot leakage

`bind_invocation_outputs` copies each invoke output slot onto every ancestor. `publish_while_export` does the same for the while export slot. `lookup_value` walks the parent chain. Slot ids are allocated once per producer port, so the copy writes that same slot id. It does not replace a different outer input slot. A later iteration of the same producer overwrites that same slot on ancestors. An unselected branch never starts, so it cannot read a sibling slot. Dominance is a lowering check, not a second runtime fence: a document that already referenced another node's slot would see the ancestor copy.

The chain proposal input stayed `tides`, the memory-read value, not the while-local `Decide tides`. That edge is explicit, so it is not by itself a leak test. The new run is the controlled observation: after both loops exported their local values, `keep` still received `outer-kept` and `pick` still received `go`.

No new opcode, journal event, or reducer revision follows from this audit.

## Final manifest

Each listed path has one digest of its current bytes. The package contains the current source, this report, the raw logs `two-agents-budget-2`, `section7-control-ports`, `context-scene-agent-runtime`, and `and-or-graph` (`stdout`, `stderr`, `meta`), `two-agents-execution.json`, `projection-replay`, `role-context-4`, `two-collab-isolation`, `context-scene-agent-runtime-5`, `omitted-chips-4`, `undo-module-3`, and `two-agents-projection` (`stdout`, `stderr`, `meta`). That JSON records the assertions held by the passing two-agents run. Its `replay_projection` now carries the real hex printed by `two-agents-projection.stdout`; cross-process replay stays `BLOCKED`. It does not contain `run.prepare` / `run.start` scene logs, reconstructed transcripts, or the first compile-failure log. Those stay outside the final list. `PARTIAL` gates stay `PARTIAL`. Case H is the collaboration-button AgentRuntime run in `context-scene-agent-runtime-5`, not a `run.prepare` pass.

## Not claimed

- The simulator and policy adapter are not a production agent.
- Admitted strings are not native records.
- A proposal is not committed memory.
- `loop_iterations` was not redefined.
- Cross-process replay was not run.
- Workspace regression, spec sweep, oracle, and the 288 probes were not run.
- The successful collaboration-button run is AgentRuntime. `run.prepare` / `run.start` is not that pass. Earlier button refusals are not passes.
- `MEMORY_PROPOSAL`, `TYPED_STATE_EXPRESSIONS`, `NESTED_LOOP_ACCOUNTING`, `INTER_AGENT_CONTEXT_TRANSFER`, and `CONTEXT_REPLAY_BINDING` stay `PARTIAL`. The snapshot binding in the Rust test is a sealed input default, because `submit_task` admits only the task port. It is not a second runtime input API.
