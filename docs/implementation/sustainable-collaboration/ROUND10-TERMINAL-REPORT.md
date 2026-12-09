# Sustainable Collaboration / Steppable Orchestration — Round 10 Terminal Report

Round: sustainable-collaboration round 10 (2026-11-27)
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made;
all changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — only tests directly related to
this round's modified files were executed.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. Audit findings confirmed in the pre-round engine

The previous `OrchestrationEngine::execute` was a stateless loop that called
`AgentRuntime::delegate`, which itself hid a `run_task_to_terminal` loop. Five
concrete defects were reproduced from source and are now fixed:

| # | Defect (goal §5) | Old behaviour | Fix / evidence |
|---|---|---|---|
| 1 | Router hardcoded success | router report always `"succeeded"` even when the selected branch failed | router terminal mirrors the real branch terminal; unselected branch receives zero runs — `router_failing_branch_fails_parent_and_unselected_branch_never_runs` |
| 2 | Fan-out inferred success from "no error" | parent could adjudicate while children were still non-terminal | parent stays non-terminal until every child terminates; cancelled/failed child fails the fan — `fanout_parent_stays_non_terminal_until_every_child_terminates` |
| 3 | Overall terminal inferred from "no failed report" | success was the absence of failure rather than an explicit fact | `CollaborationPhase::Succeeded` only when every driver is explicitly done; `Failed`/`Cancelled`/`Blocked` are distinct adjudications |
| 4 | Missing upstream output silently fell back to entry input | `resolve_input` used `unwrap_or(entry_task)` | missing upstream is an explicit dependency failure; downstream never starts and the report states entry input is not a substitute — `missing_upstream_output_blocks_downstream_without_silent_entry_fallback` |
| 5 | Recovery erased prior run/delegation identity | retries returned early and discarded the failed attempt's run id | every attempt (worker/reviewer/recovery/route-branch/fan) is retained with distinct run, reservation and delegation ids — `supervision_recovers_and_retains_failed_worker_then_recovery_identities` |
| 6 | Metering counted only `outcome == "succeeded"` invocations | failed handler-entered calls were not charged against the shared envelope | settlement counts every `InvocationObservation` row (a row exists only when a handler was entered); pre-admission refusals have no row and are not charged — `orchestration_reservation.rs` (8 tests), failed-envelope e2e |

## 2. What was built

### 2.1 Stateful, retained `OrchestrationInstance` (new module)

`crates/af-composition/src/orchestration_instance.rs` (~2.4k lines) owns the
collaboration state and **only** orchestration-layer state; every run fact
stays in `AgentRuntime` / `RunRepository` / durability stores.

- Explicit phase machine: `Prepared → Running → Waiting → Blocked →
  Succeeded | Failed | Cancelled` (tokens `prepared/running/waiting/blocked/
  succeeded/failed/cancelled`). `Waiting` is a turn-cap park, never an input
  wait; `Blocked` is a decisive pre-dispatch refusal.
- `prepare / start / advance(max_actions) / inspect / cancel / close`, plus
  retained identity, bound document, per-step drivers, scheduling cursor,
  recovery history, results and reports.
- One advance performs at most `ORCH_MAX_ACTIONS_PER_ADVANCE = 32` business
  actions; one action is exactly one child submission, one bounded
  `advance_task`, or one cooperative `cancel_task`. There is no
  run-to-terminal call anywhere in the module.
- `inspect(&self)` is a pure read: it never calls the runtime, so repeated
  inspection starts zero business calls (asserted in Rust and over HTTP).
- All five patterns are steppers over the same task controller:
  Task (with bounded edge Retry/Route policies), Sequence (downstream
  activates only on a real upstream output), Router (one selected branch),
  Supervise (worker/reviewer/recovery identities retained), FanOut (fair
  round-robin cursor, explicit parent adjudication).

### 2.2 Reservation lifecycle ledger

`BudgetLedger` now keys unique reservation ids
(`<instance>:<task>:a<attempt>:s<global-ord>`) and drives an explicit
lifecycle `Reserved → Bound → Settled` (or `Reserved → Released`):

- a reservation binds exactly one child run; cross-run bind/settle is
  rejected (`orchestration_reservation_cross_run`);
- settlement is idempotent — a repeated settle for the same run returns the
  recorded counts without double-charging;
- partial preparation failure and cancellation release every still-unbound
  reservation; bound runs settle with their real handler-entered counts;
- per-dimension `Some(0)` wants reserve nothing and are not gated, so a
  model-free tool-only task runs under a zero shared model budget while an
  unbounded child still fail-closes;
- the invariant `observed + reserved ≤ cap` holds on both axes at all times
  and is visible in `LedgerView` (including per-row lifecycle and
  `model_calls_remaining` / `tool_calls_remaining`).

### 2.3 Runtime primitives and the single execution path

- `AgentRuntime::submit_delegation` prepares/bootstraps a delegated run and
  records provenance immediately, without driving it to terminal;
  `refresh_delegation` completes the record from committed task facts.
- `OrchestrationEngine::execute` is now a thin facade: it builds an
  `OrchestrationInstance`, starts it and loops the same bounded `advance`
  mechanism with an explicit guard (`ORCH_EXECUTE_GUARD`). The old
  `EngineState`/delegate-loop implementation was deleted — one execution
  implementation remains.
- In-run pre-dispatch refusals against the shared envelope surface as an
  explicit `orchestration_budget_exhausted` error rather than being hidden
  behind a later generic step failure.

### 2.4 Cancellation and ownership

- `cancel` is idempotent, releases unbound reservations immediately, blocks
  every new submission/activation, and drains active child runs through
  legal cooperative `cancel_task` calls on subsequent advances; the
  collaboration reaches `cancelled` only after all children terminate.
- A failed collaboration still owning active children (e.g. partial fan-out
  refusal) can be cancelled; the earlier failure fact and all consumed
  budget/history are retained alongside the cancellation terminal.
- `close` is rejected while work remains active and, on a terminal instance,
  closes the owned agent sessions. Cancellation of one instance never touches
  another instance's runs (disjoint run-id sets asserted).

### 2.5 Session protocol and workbench

Seven new experimental SessionManager ops (same envelope/loopback
safeguards, no new wire ABI claim):
`agent.orchestration.instance.{prepare,start,advance,inspect,list,cancel,close}`.
`orchestration.js` gains `INSTANCE_OPS`, pure `instanceEnvelopes` builders and
a fact-sourced `renderInstance` (phase, active child runs, full history,
reservation rows, shared-budget remaining). `index.html` gains the instance
control panel; all element ids are optional, so existing harness pages are
unaffected.

## 3. Evidence (all commands targeted; `-j 1`, `--locked --offline`)

| Log | Target | Result |
|---|---|---|
| 01-steppable_orchestration.log | new stepper suite (goal §3–§7, §10 A–G), incl. recovery-exhaustion and recovery-phase cancellation | 14 passed |
| 02-orchestration_reservation.log | new reservation lifecycle suite (goal §6 A–G) | 8 passed |
| 03-orchestration_session.log | session envelope incl. 2 new instance lifecycle tests | 6 passed |
| 04-orchestration_e2e.log | pre-existing engine scenarios, unchanged contracts | 11 passed |
| 05-shared_budget_enforcement.log | shared envelope, zero-budget, fan-out refusal | 9 passed |
| 06-budget_enforcement.log | worker-side gate contracts | 17 passed |
| 07-agent_collaboration_e2e.log | collaboration primitives | 9 passed |
| 08-e2e_scenarios.log | end-to-end scenarios | 8 passed |
| 09-scheduler_hardening.log | cooperative scheduler | 5 passed |
| 10-project_workspace.log | project/orchestration surface | 9 passed |
| 11-bridge_http.log | loopback bridge safeguards | 3 passed |
| 12-lib.log | af-composition unit tests | 51 passed |
| 13-headless-orchestration-instance.log | **new** real af-bridge lifecycle + real Chrome DOM scenario | `ORCH_INSTANCE_HEADLESS_OK` (12 browser checks + full prepare→advance→inspect→succeeded and cancel→close over HTTP) |
| 14-headless-orchestration-browser.log | pre-existing Chrome orchestration panel | `ORCH_BROWSER_HEADLESS_OK` |
| 15-headless-orchestration-bridge.log | pre-existing bridge execution scenario | `ORCHESTRATION_HEADLESS_OK` |
| 16-clippy.log | `cargo clippy --all-targets -p af-composition` | 0 warnings |
| 17-fmt-check.log | `cargo fmt --check -p af-composition` | clean |

New tests added this round: **24 Rust tests** (14 + 8 + 2; the 14 include the recovery-exhaustion adjudication and the recovery-phase cancellation drain) plus one dedicated
real-Chrome/real-bridge headless scenario. Every pre-existing affected test
still passes, so the facade preserved the historical report/ledger contract.

## 4. Goal §12 verdicts

| Verdict | Status | Basis |
|---|---|---|
| STEPPABLE_ORCHESTRATION | **MET** | retained `OrchestrationInstance`, bounded advances, mid-state inspection with zero extra calls, prepare/start/advance/inspect/list/cancel/close all exercised over Rust and the loopback bridge |
| TERMINAL_STATE_CORRECTNESS | **MET** | explicit phase machine; router/fan-out/overall defect counter-tests; supervision recovery-exhaustion adjudges `failed` with all four run identities retained; failure is never inferred from an absence of error |
| DEPENDENCY_BINDING | **MET** | no entry-input fallback; downstream activates only on committed upstream output; missing dependency is an explicit failed report and the child run never starts |
| SHARED_BUDGET_ACCOUNTING | **MET** | handler-entered failed/succeeded calls both charged; pre-admission refusals uncharged; failed last-allowance blocks recovery before admission; tool-only tasks not gated by model budget |
| RESERVATION_LIFECYCLE | **MET** | unique ids, single-run binding, idempotent settle, cross-run rejection, unbound release on partial failure/cancel, full lifecycle rows in evidence JSON |
| COLLABORATION_CANCELLATION | **MET** | request vs effective terminal distinguished; idempotent cancel; fan-out/supervision drain, including an explicit recovery-phase cancellation test proving zero new repository runs after the request; no post-cancel submissions; close only after terminal; instance isolation |
| LIVE_WORKBENCH_CONTROL | **MET** | 7 session ops + instance panel + dedicated real-Chrome/CDP scenario driving start→single-step→mid observe→continue→succeeded and cancel→close |
| TARGETED_ACCEPTANCE | **MET** | only orchestration/bridge/budget affected targets ran; no workspace sweep; commands and outcomes recorded per test in `round10-logs/` |

## 5. Governance and unchanged contracts

- No new external dependency: `af-composition/Cargo.toml` untouched; no
  network, filesystem or provider primitive added.
- `#![forbid(unsafe_code)]` retained; no `unsafe` block introduced.
- No opcode, journal event, HashV1 domain, reducer microstep, plan wire ABI or
  runtime command added. The seven new ops are experimental session-protocol
  envelopes over existing legal runtime operations.
- Bridge stays 127.0.0.1-only with bearer token, loopback Origin check,
  1 MiB body cap and explicit shutdown; no new route outside `/api/session`.
- `WAITING_FOR_INPUT=BLOCKED_USE_FOLLOWUP_RUN`,
  `PAUSED=UNSUPPORTED_USE_COOPERATIVE_CANCEL`,
  `TURN_BUDGET_EXHAUSTED` vocabulary unchanged; no same-run input path was
  added and `TaskInputSnapshot` immutability is untouched.
- Cross-process replay remains BLOCKED; this round adds no persistence claim —
  instances are process-scoped, non-durable collaboration owners.
- No git commit/push performed; no P49-B/frozen artifact/golden/history
  directory modified.
