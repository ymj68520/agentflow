# Sustainable Collaboration Round 9 — §8 Scenario Evidence Matrix

Round: sustainable-collaboration-round9 (2026-11-27)
Scope: map every objective §8 user-path scenario (A–H) to named, freshly
executed evidence; no production code changed in this round — this is the
audit/evidence closure requested after rounds 2–8 delivered the features.
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits).
Acceptance mode: **TARGETED_ACCEPTANCE** — one named Rust binary per scenario
row plus the editor scripts; no whole-package sweep.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY` ·
`RELEASE_READINESS=RELEASE_BLOCKED`.

## 1. Scenario A — custom harness with model/tool/loop/budget

Path: build a harness from model+tool components, configure bounded loop and
budgets.

| Evidence | Named tests / checks | Result |
|---|---|---|
| `react_loop` (9 tests) | `model_decides_tool_then_final_and_unselected_rounds_never_run`, `model_budget_boundary_of_two_converges`, `model_budget_of_one_refuses_the_second_model_before_started`, `bounded_examples_carry_the_compile_time_unrolling_marker`, `tool_outside_catalog_fails_with_the_pinned_unknown_tool_failure`, … | 9/9 passed |
| `budget_enforcement` (17 tests) | pre-dispatch refusal across all eight dimensions | 17/17 passed |
| Editor | round 6 CDP T14 (budgets/adapter/tool_catalog settings, 11 checks), round 4 harness asset actions | 136/136 CDP green |

## 2. Scenario B — multi-agent assembly with collaboration edges

Path: instantiate multiple agents with the same harness and connect them.

| Evidence | Named tests / checks | Result |
|---|---|---|
| `agent_collaboration_e2e` (9) | `scenario_a_agent_handles_two_consecutive_tasks`, `scenario_e_multi_agent_independent_outputs`, `scenario_c_router_routes_by_structured_input` | 9/9 passed |
| Editor | orchestration.js op-name VM tests (`headless-orchestration-check`), orchestration canvas CDP (15 checks) | all green |

## 3. Scenario C — compile and start a collaboration, observe state changes

| Evidence | Named tests / checks | Result |
|---|---|---|
| `orchestration_session` (4) | `orchestration_validates_binds_and_executes_over_session_envelopes`, `management_view_lists_instances_sessions_and_runs`, `orchestration_validation_and_budget_refusals_fail_closed` | 4/4 passed |
| `orchestration_e2e` (round 8, 11) | full bind→execute→step lifecycle | 11/11 passed |
| Editor | real bridge `headless-orchestration.mjs` → `ORCHESTRATION_HEADLESS_OK` | green |

## 4. Scenario D — one task waits while others continue; input/cancel control

| Evidence | Named tests / checks | Result |
|---|---|---|
| `scheduler_hardening` (5) | `waiting_task_parks_and_only_a_waiting_task_can_resume`, `turn_budgeted_run_parks_waiting_while_another_run_completes`, `fairness_cursor_rotates_and_runs_keep_independent_stores`, `illegal_transitions_on_terminal_and_unknown_tasks_fail_closed`, `closed_session_and_runtime_accept_no_new_calls` | 5/5 passed |
| `agent_session_ops` (round 8, 4) | foreign/terminal/duplicate input negatives | 4/4 passed |

## 5. Scenario E — shared budget exhaustion refuses subsequent calls

| Evidence | Named tests / checks | Result |
|---|---|---|
| `shared_budget_enforcement` (round 8, 9) | last-allowance contention, interleaving, zero-budget, cancel/failure recovery | 9/9 passed |
| `budget_enforcement` (17) | dimension-level refusals incl. output/context bytes | 17/17 passed |
| Editor | timeline budget/refusal rows (round 7 T15), settings precheck (round 6 T14) | CDP green |

## 6. Scenario F — worker failure → bounded supervisor recovery → reviewer

| Evidence | Named tests / checks | Result |
|---|---|---|
| `agent_collaboration_e2e` | `scenario_d_worker_failure_drives_bounded_recovery`, `scenario_d_supervisor_worker_reviewer_bounded_cycle` | passed |
| `e2e_scenarios` (8) | `scenario_c_review_failure_drives_limited_retry_then_recovery` plus module isolation/cancel cases | 8/8 passed |
| `orchestration_e2e` (round 8) | reviewer run + recovery delegation both recorded | 11/11 passed |

## 7. Scenario G — save workflow, close, reopen, validate and run

| Evidence | Named tests / checks | Result |
|---|---|---|
| `project_workspace` (9) | `project_lifecycle_creates_opens_and_keeps_the_manifest`, `orchestration_assets_save_reopen_validate_and_delete`, `export_and_import_round_trip_the_authoring_tree`, `snapshots_are_immutable_and_survive_later_edits`, `authoring_project_never_contains_runtime_run_data` | 9/9 passed |
| Editor | real file-input export/import round-trips in CDP T7/T13/T14/T16; local version snapshots (round 8) | 136/136 CDP green |

## 8. Scenario H — zero-handler in-process replay of an existing run

| Evidence | Named tests / checks | Result |
|---|---|---|
| `replay_audit` (4) | `module_workflow_replays_with_zero_handlers_and_matching_projection`, `replay_bundle_for_a_module_run_verifies_without_dispatch_or_permits`, `generated_react_harness_replays_identically` | 4/4 passed |
| Editor/bridge | `headless-agent-workflow.mjs`: `SCENARIO_H_HEADLESS_OK`, replay `handler_calls=0`, projection match; run-record replay panel | green |

## 9. Formal timed batch (this round)

Logs: `docs/implementation/sustainable-collaboration/round9-logs/`.

| # | Command | Exit | Time | Result |
|---|---|---|---|---|
| 01 | `cargo test … --test react_loop` | 0 | 1.4 s | 9 passed |
| 02 | `cargo test … --test budget_enforcement` | 0 | 0.7 s | 17 passed |
| 03 | `cargo test … --test agent_collaboration_e2e` | 0 | 0.2 s | 9 passed |
| 04 | `cargo test … --test orchestration_session` | 0 | 0.1 s | 4 passed |
| 05 | `cargo test … --test scheduler_hardening` | 0 | 0.7 s | 5 passed |
| 06 | `cargo test … --test e2e_scenarios` | 0 | 1.8 s | 8 passed |
| 07 | `cargo test … --test project_workspace` | 0 | 1.0 s | 9 passed |
| 08 | `cargo test … --test replay_audit` | 0 | 0.9 s | 4 passed |
| 09 | `node headless-check.mjs` (VM + bridge + CLI) | 0 | 0.2 s | `EDITOR_HEADLESS_OK` |
| 10 | `node headless-drag-browser.mjs` (real Chrome CDP) | 0 | 12.3 s | 136/136 |
| 11 | `node headless-agent-workflow.mjs` (real bridge) | 0 | 0.2 s | `SCENARIO_H_HEADLESS_OK` |

Totals: **65 fresh Rust scenario tests + 136 real-browser CDP checks, 0
failures**. Combined with round 8's 51 verdict-binary tests, every §8
scenario and every §12 verdict now has named fresh evidence. Unlisted
targets: `NOT_RUN_BY_POLICY`.

## 10. Source-diff inventory (rounds 2–9, working tree only)

Rust (round 2 only): new `crates/af-composition/src/observe.rs` (seven-state
read-only projection), session op `agent.task.observation` in `session.rs`;
inline tests in `agent.rs`; `agent_session_ops.rs`/`task_observation.rs`
test binaries. No opcode, journal event, runtime command, hash domain or ABI
change in any round; rounds 3–9 modified zero Rust files.

Editor (all rounds, zero npm dependencies, zero frameworks):

| File | Introduced | Purpose |
|---|---|---|
| `assets.js` | round 4 | unified asset library primitives |
| `scratch.js` | round 5 | nested control-block wrap/unwrap |
| `settings.js` | round 6 | budgets/adapter/tool_catalog/failure settings |
| `timeline.js` | round 7 | unified execution timeline normalization |
| `snapshots.js` | round 8 | local version snapshots |
| `modules.js` | extended r2/r3/r5 | undo history, module body edit, control-parent export |
| `app.js` | extended all rounds | panel wiring, sub-canvas, history, settings, timeline, snapshots |
| `agents.js`, `orchestration.js` | extended earlier | observation renderer, orchestration ops |
| `index.html`, `styles.css`, `README.md` | extended all rounds | panels, containment fixes, documentation |
| `headless-*.mjs` (7 scripts) | extended all rounds | VM/CDP/bridge evidence, 136 CDP checks T1–T16 |

Governance unchanged: no commit/push/merge, no `unsafe`, no `fwq`, bridge
loopback+token+Origin rules intact, `eev-gen-workspace0019` (186 inputs)
remains the current published generation, `PENDING_FULL_REGRESSION`,
`RELEASE_READINESS=RELEASE_BLOCKED`, P49-B `NOT_AUTHORIZED`.
