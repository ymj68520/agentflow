# Sustainable Collaboration / Interactive Orchestration — Terminal Report

Round: sustainable-collaboration (2026-11-27)
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made; all
changes are working-tree only)
Acceptance mode: **TARGETED_ACCEPTANCE** — only tests directly related to this
round's modified files were executed.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. What changed and why

### 1.1 Shared collaboration budget is now enforced before each business call

Audit finding: the shared `model_calls` / `tool_calls` envelope in
`orchestration.rs` was reconciled only **after** a child run finished
(`BudgetLedger::observe`), and the `budget` JSON carried by `delegate()` was
recorded as evidence but never enforced. Each child run could take the full
shared envelope, so interleaved runs could jointly overrun it.

Changes (all worker-side; no journal event, hash domain, opcode or reducer
microstep added):

- `budget.rs`
  - `BudgetLimits::tightened_by` — per-dimension minimum; a runtime override can
    only tighten the limits declared on the sealed workflow document, whose
    admission digest is untouched.
  - `BudgetLimits::parse_collaboration_envelope` — parses the delegation
    envelope (`model_calls`, `tool_calls`, `max_turns`, `metering`); unknown
    dimensions are rejected so a typo cannot become silently unenforced.
    `max_turns` stays the per-advance parameter and is deliberately **not**
    mapped onto the total-run `advance_turns` dimension (that made runs
    uncompletable; caught and fixed during this round).
- `runrepo.rs` — `RunRecord.runtime_budget`,
  `prepare_run_with_budget`; `start_driver_with_handler` now tightens the
  document gate with the override at the existing preparation boundary
  (`ready=false` still means no `TaskAttemptStarted`, no permit, no handler).
  New factual accessor `turn_cap_reached(run_id)`.
- `agent.rs` — `submit_task_with_budget`; `delegate` now parses and enforces its
  envelope through the preparation gate instead of merely recording it.
- `scheduler.rs` — `submit_with_budget` so interleaved fan-out runs each carry
  their reserved slice.
- `orchestration.rs` — `BudgetLedger` now holds reservations
  (`model_calls_reserved` / `tool_calls_reserved`, per-run reservation table):
  `reserve_allowance` reserves `min(child document cap, shared remainder)`
  before a run is prepared; `observe` reconciles committed facts and releases
  the reservation. Zero remaining allowance refuses before admission, so no
  handler runs and no run id is consumed. Failure/cancel never refreshes the
  envelope — consumed calls stay counted. `LedgerView` exposes the reserved
  counters as additive JSON evidence.

### 1.2 Explicit wait-state vocabulary

The old `SessionState::Waiting` conflated every non-terminal condition. New
derived, fact-only types in `agent.rs`:

- `TaskWaitReason` — `Advancing` / `TurnBudgetExhausted` / `Terminal{outcome}`
  with stable tokens (`advancing`, `turn_budget_exhausted`, `terminal`).
- `SessionWaitState` — `OpenIdle` / `TaskAdvancing` / `TaskTurnBudgetExhausted`
  / `AllTasksTerminal` / `Closed`.
- Markers `WAITING_FOR_INPUT_STATUS = BLOCKED_USE_FOLLOWUP_RUN` and
  `PAUSED_STATUS = UNSUPPORTED_USE_COOPERATIVE_CANCEL`. Same-run consumption of
  newly submitted text is not a supported contract: the admitted run input is
  immutable and digest-bound, so the supported user-text path remains the
  explicit follow-up run with its immutable `TaskInputSnapshot`. A turn cap is
  never reported as an input wait.
- Two read-only session ops: `agent.task.wait_reason`,
  `agent.session.wait_state`; each response includes the full five-state
  support matrix. The cooperative scheduler's `ScheduledState::Waiting` remains
  the `WAITING_FOR_RESULT` vocabulary.

### 1.3 Real pointer-driven workbench editing (visual drag-and-drop)

- `editor/app.js`
  - palette **drag-create**: press a palette chip, drag past a 6 px threshold
    (floating ghost), drop on the canvas to create the node at the drop point;
    plain click-to-add still works and a completed drag suppresses the
    duplicate click.
  - **port drag-connect**: press an output port, drag a live temporary SVG
    edge, drop on an input port; the existing `checkEdge` rules still decide
    legality (illegal drops flash and are rejected). Click-to-connect remains.
  - multi-select (shift-click), `Delete`/`Backspace` bulk delete, `Ctrl/⌘+C` /
    `Ctrl/⌘+V` duplication with fresh ids and rewired internal references,
    `Escape` clears the selection.
  - **two pre-existing editor bugs fixed**, both exposed by real mouse input:
    1. `startDrag` merged pointer origin and layout position under the same
       `x/y` keys, so the move delta collapsed to an absolute pointer
       coordinate — nodes jumped instead of moving by the drag delta.
    2. pointer-up handlers re-rendered (replaced) the node element before the
       compatibility `click` fired, silently breaking node selection; re-render
       now happens only after a real move, and port arming toggles classes in
       place.
- `editor/styles.css` — drag ghost, temporary edge, canvas `min-height` so the
  drag surface cannot collapse in small/headless windows.
- `editor/headless-drag-browser.mjs` (new) — zero-npm-dependency CDP driver
  (Node 22 built-in `WebSocket`/`fetch`) against real Google Chrome 151:
  every gesture is a sequence of real `Input.dispatchMouseEvent` /
  `Input.dispatchKeyEvent` / `Input.insertText` commands. `Runtime.evaluate`
  is used only to read geometry and DOM state — never to mutate the graph.

## 2. Targeted test ledger (all commands actually executed this round)

Logs: `docs/implementation/sustainable-collaboration/logs/`. Environment:
`cargo 1.96.1`, `--locked --offline -j 1`, repo-local `target/`, Chrome
`151.0.7922.71` headless. No full-workspace or whole-package unfiltered run was
started.

| # | Command (common prefix `cargo … -p af-composition`) | Exit | Time | Result |
|---|---|---|---|---|
| 01 | `cargo fmt -p af-composition -- --check` | 0 | 0.3 s | clean |
| 02 | `clippy --locked --offline -j 1 --all-targets -- -D warnings` | 0 | 0.2 s | 0 findings |
| 03 | `test --test shared_budget_enforcement` (new) | 0 | 0.9 s | 9 passed / 0 failed |
| 04 | `test --test agent_session_ops` | 0 | 0.8 s | 3 passed / 0 failed (+1 new) |
| 05 | `test --test orchestration_e2e` | 0 | 2.1 s | 11 passed / 0 failed |
| 06 | `test --test agent_collaboration_e2e` | 0 | 0.9 s | 9 passed / 0 failed |
| 07 | `test --test budget_enforcement` | 0 | 0.8 s | 17 passed / 0 failed |
| 08 | `test --test scheduler_hardening` | 0 | 0.7 s | 5 passed / 0 failed |
| 09 | `test --test run_repository` | 0 | 0.7 s | 11 passed / 0 failed |
| 10 | `test --test session_stdio` | 0 | 0.1 s | 8 passed / 0 failed |
| 11 | `test --test orchestration_session` | 0 | 0.1 s | 4 passed / 0 failed |
| 12 | `test --lib agent::tests` | 0 | 0.1 s | 11 passed / 0 failed (+2 new) |
| 13 | `test --lib orchestration` | 0 | 0.2 s | 11 passed / 0 failed |
| 14 | `test --lib budget` | 0 | 0.1 s | 2 passed / 0 failed |
| 15 | `test --lib scheduler` | 0 | 0.1 s | 3 passed / 0 failed |
| 16 | `node editor/headless-drag-browser.mjs` (new) | 0 | 5.9 s | 14/14 real-input checks, `DRAG_BROWSER_HEADLESS_OK` |
| 17 | `node editor/headless-orchestration-browser.mjs` | 0 | 15.7 s | `ORCH_BROWSER_HEADLESS_OK` |
| 18 | `node editor/headless-check.mjs` | 0 | 0.2 s | `EDITOR_HEADLESS_OK` |
| 19 | `node editor/headless-agent-workflow.mjs` | 0 | 0.1 s | `SCENARIO_H_HEADLESS_OK`, replay handler_calls=0 |
| 20 | `node editor/headless-orchestration.mjs` (real af-bridge subprocess) | 0 | 0.2 s | `ORCHESTRATION_HEADLESS_OK` |

Totals: **104 Rust test cases across 13 filtered targets, 0 failures, 0
ignored**; 12 newly added Rust tests (9 + 1 + 2); 14 new real-browser input
checks; all five browser scripts green. Test targets not listed above were not
executed this round and carry no fresh pass claim (`NOT_RUN_BY_POLICY`); the
historical 3216/0/4 workspace figure is retained only as `HISTORICAL_BASELINE`.

New-Rust-test inventory:

- `tests/shared_budget_enforcement.rs` — runtime override tightens an
  unbounded document gate; override cannot loosen a document gate; zero
  override admits no handler/`TaskAttemptStarted`; delegation envelope enforced
  at preparation (was previously decorative); unknown envelope dimension
  rejected; shared cap blocks the second delegation **before prepare**; zero
  shared budget prepares no run; healthy envelope reconciles with zero
  outstanding reservations; fan-out reservations constrain interleaved runs.
- `tests/agent_session_ops.rs::wait_reason_and_session_wait_state_expose_the_full_vocabulary`
  — advancing → cancel → terminal through session envelopes, vocabulary
  markers present, foreign run rejected.
- `agent.rs` inline — turn-cap reason vs advancing vs terminal/cancelled, and
  terminal reason with cross-session/unknown-run guards.

Real-browser checks (CDP, no DOM assignment or internal-JS actuation):
drag-create adds/selects/positions a node; head drag moves by the exact delta;
clear; two drag-created nodes; port drag adds exactly one edge with the real
port binding; shift multi-select; keyboard Delete; example load; Ctrl+C/V fresh
id; export → real file-input re-import round trip; real keyboard property edit.

## 3. Verdicts

| Area | Verdict | Evidence |
|---|---|---|
| `ORCHESTRATION_LIFECYCLE` | **TESTED** | Steppable driver/lifecycle from prior epochs re-verified green (#05, #09–#11, #13): prepare/start/advance/cancel/status, illegal transitions, multi-instance isolation, fan-out, supervisor recovery, session/stdio control. Terminal state still derives solely from child run facts. |
| `INTERACTIVE_INPUT` | **PARTIAL** | Supported distinctions now explicit and tested (#04, #12): `advancing` / `turn_budget_exhausted` / terminal roll-ups, same-run resume vs digest-bound follow-up run with strict guards. Same-run consumption of new user text remains **BLOCKED by contract** (`BLOCKED_USE_FOLLOWUP_RUN`); no conversation-append or re-execution is presented as an input wait. `PAUSED` unsupported; cooperative cancel is the stop path. |
| `SHARED_BUDGET_ENFORCEMENT` | **TESTED** | Pre-admission reservation + per-run tightening gate; refusal before prepare/handler/Started; fan-out interleaving, last-allowance contention, zero budget, no-refresh-on-failure (#03, #07, #13; `LedgerView` reserved counters). |
| `USER_DEFINED_HARNESS` | **TESTED** (historical) | Harness builder/templates/registry unchanged this round and exercised indirectly through every agent/orchestration test above; dedicated harness targets not re-run: `NOT_RUN_BY_POLICY` (HISTORICAL_BASELINE only). No new opcode; `COMPILE_TIME_BOUNDED_UNROLLING` marker retained. |
| `VISUAL_DRAG_AND_DROP` | **TESTED** | 14/14 checks through real CDP mouse/keyboard input against Chrome 151 (#16); click paths preserved (#17, #18). Two latent drag/selection bugs fixed. |
| `LIVE_EXECUTION_CONTROL` | **TESTED** | Real `af-bridge` subprocess flows (#19, #20): run/advance/cancel/replay, conversation, journal and budget observations from backend records; the browser never simulates execution state. |
| `SOURCE_MAPPING` | **TESTED** (historical + re-verified) | Source-mapped step reports and provenance covered by scenario G in #05 (green); handler-free replay with zero handler calls in #19. Cross-process semantic replay stays **BLOCKED** by contract (no independent-reducer encoding this round). |
| `TARGETED_ACCEPTANCE` | **TESTED** | This ledger: 20 commands, all real exit codes/timings, 0 failures; unlisted targets marked `NOT_RUN_BY_POLICY`; no historical number used as a current pass. |

Scenario mapping (objective §8): A=#05 handoff; B=#16 drag authoring + #04;
C=#20 bridge execution; D=#05 scenario E (waiting interleaving + cancel
isolation); E=#03 shared budget; F=#13 router/supervision recovery; G=#16
save/reopen round trip + #05 scenario G; H=#19 handler-free in-process replay.

## 4. Governance and boundaries

- 13 opcodes / 22 journal events / 11 runtime commands / 5 internal decisions /
  14 hash domains / formal ABI / AFIDL / historical goldens: unchanged. The two
  new entries are experimental `SessionManager` ops, not runtime commands.
- No new external dependency (`Cargo.toml`/`Cargo.lock` untouched by this
  round), no `unsafe`, no threads added, no commit/push/merge, no `fwq` access.
- Bridge constraints unchanged: 127.0.0.1, bearer token, Origin, request size,
  timeout and path limits; browser scripts use no npm package.
- No evidence generation published this round. The current published generation
  remains `eev-gen-workspace0019` (186 bound inputs). A new publication would
  require the full-regression gate, which the round policy forbids starting;
  therefore publication status is `PENDING_FULL_REGRESSION` and no PUBLISHED
  directory was touched.
- `RELEASE_READINESS=RELEASE_BLOCKED`; P49-B `NOT_AUTHORIZED`; production
  providers, C1/C2, cross-UID sockets, MAC, sudo/VM and real power loss remain
  prohibited and untouched.
