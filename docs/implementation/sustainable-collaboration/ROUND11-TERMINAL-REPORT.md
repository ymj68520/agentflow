# Managed Collaboration Runtime — Round 11 Terminal Report

Round: sustainable-collaboration round 11 (2026-11-27)
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made;
all changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — only tests directly related to
this round's modified files were executed.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. Audit findings confirmed and fixed

| # | Goal ref | Defect reproduced from source | Fix and evidence |
|---|---|---|---|
| 1 | §3 | A `prepared` instance could be advanced without `start`; illegal work amounts (`0`, over-cap) were silently clamped into range | `advance` now rejects `prepared` (`orchestration_instance_not_started`), zero and over-cap amounts (`orchestration_invalid_work_amount`), blocked and terminal phases; rejected calls perform zero work — `orchestration_lifecycle.rs` |
| 2 | §3 | Repeated `start`, out-of-order ops and post-close ops were not uniformly rejected | full operation matrix over `prepared/running/waiting/terminal/closed`; every mutating op on a closed instance returns `orchestration_instance_closed`; unknown ids return `unknown_orchestration_instance` — `orchestration_lifecycle.rs` (8 tests) |
| 3 | §3 | Coordinator-owned child runs could be driven or cancelled through ordinary `agent.task.*` ops, bypassing the ledger | session-layer ownership guard returns `orchestration_run_owned` / `orchestration_session_owned` for mutating ops; read-only observation stays legal — `owned_child_run_rejects_external_advancement_but_allows_read_only_observation` |
| 4 | §4 | `settle_reservation` clamped over-reservation facts away (`min` truncation), hiding integrity violations | actual over-reservation facts are recorded and latch `LedgerIntegrity::Violated`; a violated ledger refuses every further allocation — `orchestration_reservation.rs` |
| 5 | §4 | a repeated settlement only compared the latest call; conflicting facts were accepted | identical facts are an idempotent replay; same run with different facts returns `orchestration_settlement_conflict`; the original record is retained |
| 6 | §4 | run↔reservation binding had no reverse index; one run could bind two reservations | reverse `run_binding` index makes the relation one-to-one both ways (`orchestration_run_double_reservation`) |
| 7 | §4 | admission attempts and real starts shared one counter, so a refusal consumed a delegation slot | `admission_attempts`/`admission_refusals` are distinct from `delegations_used`/`tasks_started`; a refusal never consumes a start slot — `refused_admission_does_not_consume_a_real_start_slot` |
| 8 | §5 | `OrchestrationEngine::execute` dropped its local instance on stall/error/guard-limit, orphaning active child runs | three explicit exits: complete-and-report; bounded cancel/drain/settle-and-close; or explicit retain in a managed `OrchestrationHandoffStore` (`orchestration_handoff_retained`) — `orchestration_cleanup.rs` (7 tests) |
| 9 | §5 | a decisive budget refusal left a terminal child looking still-active, and a later cancel could overwrite the root failure | the controller is finalized before the collaboration fails; the latched `terminal_error` is independent of `cleanup_state` and survives a successful drain — `original_failure_reason_is_not_overwritten_by_cancel_cleanup` |
| 10 | §5 | `close` only checked the top-level phase | `close` now independently verifies zero active children **and** zero open reservations; shutdown records an honest cancellation summary instead of claiming a clean drain |
| 11 | §6 | no managed multi-collaboration scheduling existed | new `CollaborationSupervisor`: fair round-robin, per-round total action cap, cancellation priority, parked-instance queue handling, bounded active/history capacity and command-id/content idempotency — `collaboration_scheduler.rs` (8 tests) |
| 12 | §7 | no incremental observation contract | bounded derived event log with monotonic sequence, cursor pagination, explicit expiry and read-only live snapshots — `orchestration_observation.rs` (5 tests) |

## 2. What was built

### 2.1 Strict lifecycle and execution ownership

`orchestration_instance.rs` (3,212 lines) keeps the Round 10 stepper and
adds: an explicit `not_started` guard, work-amount validation (no clamp),
`Blocked`-phase rejection, a public `has_active_children`/`has_open_reservations`
pair, independent `CleanupState` (`not_needed/draining/cleaned/handed_off`),
latched failure history (`terminal_error` plus `extra_errors`), run/session
ownership predicates, and a 128-row derived event log.

Two collaborations sharing an agent get disjoint orchestration-owned
sessions (`orch-<execution>-<node>` names), disjoint run id sets and
independent ledgers; cancelling one never touches the other
(`two_collaborations_sharing_an_agent_keep_disjoint_identity_context_and_budget`).

### 2.2 Budget integrity ledger

`BudgetLedger` now carries `LedgerIntegrity { Healthy, Violated }`,
`IntegrityViolation` rows, admission-vs-start accounting and a reverse
run index. Over-reservation cannot occur through normal admission (the
worker envelope is tightened at bind time), so the integrity branch is a
defensive fact-level guarantee tested directly on the ledger; every
violation includes the reservation id, bound run, reserved vs actual
counts and is exposed in the workbench with a red integrity banner.

### 2.3 Orphan-safe facade and handoff repository

New module `collaboration_runtime.rs` (596 lines):

- `OrchestrationHandoffStore` — bounded (`MAX_ORCH_HANDOFFS = 16`),
  fail-closed, process-scoped and non-durable. A retained instance keeps
  owning every child run; it can be taken back and resumed or drained
  through the normal instance protocol, including a session op
  (`agent.orchestration.handoff.take`).
- `OrchestrationEngine::execute` now always terminates in one of the three
  safe states and never drops an owned instance.

### 2.4 Multi-collaboration supervisor

`CollaborationSupervisor` manages up to `SUPERVISED_INSTANCE_CAP = 32`
instances with a fair rotating cursor, a hard per-round cap
(`SUPERVISOR_MAX_ROUND_ACTIONS = 128`), cancellation-drain priority,
per-instance runnable flags (a parked instance is not re-polled within a
round; a new explicit scheduling tick re-admits it), a 64-row terminal
history and explicit command idempotency (`note_command`: same command id
must present the same content binding or it fails with
`orchestration_command_conflict`). It is an ordering layer only — it holds
no second business state machine.

### 2.5 Incremental observation and live snapshots

`observe_since(cursor, limit)` returns a bounded `EventPage` of derived
events (`prepared/started/advance/child_submitted/child_settled/
cancel_requested/closed/handed_off/integrity_violation`) with strict
monotonic sequence, idempotent repeat reads, an explicit
`orchestration_cursor_expired` signal once retention trims history, and
`derived=true / journal_event=false` markers so derived rows can never be
mistaken for canonical journal events. `live_snapshot` adds per-active-run
live consumption and remaining reservation slices.

### 2.6 Workbench and real browser runtime

`editor/orchestration.js` gains a `createManagedController` (serial
in-flight lock with `orch_request_in_flight` double-click protection,
generation-based stale response discard, client-only continue/stop, event
cursor), list-and-select rendering, derived event feed, live active-run
table, integrity/cleanup banners and source-mapped active node highlight.
`index.html` adds continue/stop, live snapshot, observe, list and run-
parameter controls; all element ids are optional so older harness pages
are unaffected.

## 3. Evidence (all commands targeted; `-j 1`, offline, locked)

| Log | Target | Result |
|---|---|---|
| 01-steppable_orchestration.log | `--test steppable_orchestration` | 14 passed |
| 02-orchestration_reservation.log | `--test orchestration_reservation` | 11 passed |
| 03-orchestration_session.log | `--test orchestration_session` | 6 passed |
| 04-orchestration_e2e.log | `--test orchestration_e2e` | 11 passed |
| 05-shared_budget_enforcement.log | `--test shared_budget_enforcement` | 9 passed |
| 06-budget_enforcement.log | `--test budget_enforcement` | 17 passed |
| 07-agent_collaboration_e2e.log | `--test agent_collaboration_e2e` | 9 passed |
| 08-e2e_scenarios.log | `--test e2e_scenarios` | 8 passed |
| 09-scheduler_hardening.log | `--test scheduler_hardening` | 5 passed |
| 10-project_workspace.log | `--test project_workspace` | 9 passed |
| 11-bridge_http.log | `--test bridge_http` | 3 passed |
| 12-lib.log | `--lib` | 51 passed |
| **13-orchestration_lifecycle.log** | **new** `--test orchestration_lifecycle` | **8 passed** |
| **14-orchestration_cleanup.log** | **new** `--test orchestration_cleanup` | **7 passed** |
| **15-collaboration_scheduler.log** | **new** `--test collaboration_scheduler` | **8 passed** |
| **16-orchestration_observation.log** | **new** `--test orchestration_observation` | **5 passed** |
| **17-orchestration_run_assets.log** | **new** `--test orchestration_run_assets` | **4 passed** |
| 18-run_repository.log | `--test run_repository` | 11 passed |
| 19-clippy.log | `clippy --all-targets -p af-composition` | 0 warnings, exit 0 |
| 20-fmt-check.log | `fmt --check -p af-composition` | exit 0 |
| 21-headless-orchestration-instance.log | regression, real af-bridge + real Chrome | `ORCH_INSTANCE_HEADLESS_OK` (12 checks) |
| 22-headless-orchestration-browser.log | regression, real Chrome DOM | `ORCH_BROWSER_HEADLESS_OK` (15 checks) |
| 23-headless-orchestration.log | regression, real af-bridge over HTTP | `ORCHESTRATION_HEADLESS_OK` |
| **24-headless-orchestration-runtime.log** | **new** real Chrome on the actual `index.html`, real CDP mouse/keyboard, real bridge requests | `ORCH_RUNTIME_HEADLESS_OK` (20 checks) |
| 25-headless-orchestration-check.log | regression, JS logic harness | `ORCH_EDITOR_HEADLESS_OK` |

Rust totals: **196 tests, 0 failures** across 17 integration targets plus
51 lib unit tests. The new Round 11 targets contribute 32 tests; the Round
10 targets were re-run unchanged and all still pass.

The new browser scenario opens the real editor page served from a local
zero-dependency static server in the real Google Chrome engine, operates
every control through `Input.dispatchMouseEvent` / `Input.insertText`, and
the page itself issues real loopback HTTP requests to a real `af-bridge`
subprocess. The CDP Fetch domain normalizes the browser `Origin` header
(the bridge's same-port loopback rule and bearer token are unchanged
server-side); it covers prepare→start→single steps→continue→succeeded→
close, a second instance through cancel→drain→close, real-click
two-instance switching, live snapshot, the derived event feed, disjoint
run identities and the controller serial/double-click guard.

## 4. Round 11 verdict gates

| Gate | Verdict | Basis |
|---|---|---|
| `LIFECYCLE_ADMISSION` | **TESTED** | operation matrix, illegal work amounts, repeated/closed/unknown ops, run/session ownership guards (13, 21, 24) |
| `EXECUTION_OWNERSHIP` | **TESTED** | disjoint sessions/runs/ledgers across shared agents, external-op rejection with read-only observation preserved (13, 24) |
| `BUDGET_INTEGRITY` | **TESTED** | no-truncation violations, conflict settlement, double-reservation rejection, admission-vs-start counters (02, 16) |
| `FAILURE_CLEANUP` | **TESTED** | facade drain/handoff paths, bounded handoff store, latched root cause, shutdown summary (14) |
| `MULTI_COLLABORATION_SCHEDULING` | **TESTED** | fair rounds, parking without busy poll, cancel priority, capacity/history/idempotency (15, 17) |
| `INCREMENTAL_OBSERVATION` | **TESTED** | cursor pagination/expiry, idempotent reads, derived markers, live consumption snapshot (16, 24) |
| `BROWSER_RUNTIME_CONTROL` | **TESTED** | real Chrome + real bridge full lifecycle and two-instance switching via real input (24) |
| `TARGETED_ACCEPTANCE` | **TESTED** | only directly-related targets executed; no workspace sweep; clippy/fmt clean; `FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY` |

## 5. Governance and non-changes

- No new external dependencies (`af-composition/Cargo.toml` untouched);
  no `unsafe` block added; the new module is safe Rust only.
- No opcode, journal event, runtime command count, HashV1 domain, ABI,
  golden or historical pin changed. The new session ops are experimental
  envelope extensions over the existing protocol, as in Round 10, and are
  not claimed as a frozen wire ABI.
- Bridge safeguards unchanged: 127.0.0.1-only bind, bearer token, Origin
  rule, 1 MiB body cap, path and timeout constraints.
- Same-run new input remains `BLOCKED_USE_FOLLOWUP_RUN`; cross-process
  replay remains blocked; the worktree stays `PENDING_FULL_REGRESSION`;
  workspace0019 artifacts and history are untouched; nothing was committed
  or pushed.

## 6. Honest limitations

- Over-reservation is unreachable through legal admission by construction
  (the child envelope is tightened at bind time), so the integrity-violation
  branch is verified at ledger level rather than via an end-to-end run; the
  guard remains as defense-in-depth and is fully exercised by direct tests.
- Facade path C (retain-and-handoff) is verified at store level and through
  the session take-back protocol; with the repository's 128-run/64-task
  caps, a natural workload cannot exhaust the 64-advance cleanup guard, so
  end-to-end path-B draining is the exercised facade behavior; both paths
  share one `retain` implementation.
- Model-adapter selection remains a runtime-level registration concern;
  per-run parameters cover entry input and tightening budget overrides,
  which re-bind under a fresh document digest and cannot exceed the
  immutable definition caps.
