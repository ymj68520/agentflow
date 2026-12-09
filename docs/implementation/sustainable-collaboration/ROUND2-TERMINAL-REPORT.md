# Sustainable Collaboration Round 2 — Terminal Report

Round: sustainable-collaboration-round2 (2026-11-27)
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made; all
changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — only tests directly related to this
round's modified files were executed.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. What changed and why

Four work packages, each closing a concrete gap found against goal §3–§9. No
opcode, journal event, runtime command, hash domain or reducer microstep was
added; every new runtime surface is a pure derived projection over existing
facts.

### 1.1 WP1 — Workbench undo/redo now covers every graph mutation (goal §7.4)

Audit finding: the previous history captured only module encapsulation,
instance addition and template instantiation. Palette add, drag-create, node
move, edge connect/delete, bulk delete, paste, clear and inspector edits all
bypassed it; `importWorkflowJson` reset the stack on every apply, so the undo
button was effectively a no-op. There were also no keyboard shortcuts.

Changes (`editor/app.js`, `styles.css`, `headless-drag-browser.mjs`):

- New `editorHistory`: each entry snapshots the full workflow document **plus
  the canvas layout map and the node-id sequence**, so undo restores graph
  semantics and geometry together; 60-entry cap; redo stack clears on a fresh
  edit (no duplicate-id redo hazard).
- Every structural mutation now records its pre-state once per logical
  transaction (multi-select delete and paste are one entry each; node
  drag-move commits only when the pointer actually moved).
- `Ctrl/⌘+Z`, `Ctrl/⌘+Y` and `Ctrl/⌘+Shift+Z` shortcuts (text fields keep
  native editing keys); toolbar buttons reflect enabled/disabled state; the
  workflow-name edit commits one entry on change via a focus snapshot.
- File import/open still establishes a fresh history baseline.

### 1.2 WP2 — Unified fact-derived lifecycle observation (goal §9)

New `crates/af-composition/src/observe.rs`: one read-only projection joining
repository facts into a closed seven-token lifecycle vocabulary —
`prepared`, `running`, `waiting_turn_budget`, `budget_blocked`, `succeeded`,
`failed`, `cancelled` — plus call/occurrence/attempt counters, cancel facts,
the decisive refusal row, journal head seq and the unsupported-contract
markers (`waiting_for_input=BLOCKED_USE_FOLLOWUP_RUN`,
`paused=UNSUPPORTED_USE_COOPERATIVE_CANCEL`, orchestration-level
`not_started=skipped`).

Derivation rules (all fact-only): terminal outcome first; a failed terminal is
attributed to `budget_blocked` only when a pre-dispatch refusal is decisive and
zero handler attempts failed; non-terminal runs rank parked refusal above turn
cap above plain running. `observe_all` keeps multi-run isolation.

Surfaces:

- `AgentRuntime::task_observation` with session-ownership fail-closed guard
  (`agent_task_unknown` for foreign/unknown runs).
- Session protocol op `agent.task.observation` (`session.rs`), documented in
  `SESSION-PROTOCOL.md`.
- Editor `observe` button + lifecycle card (`agents.js`, `index.html`,
  `styles.css`) rendering the same row, with HTML escaping of untrusted ids.

### 1.3 WP3 — Interactive-input negative matrix completed (goal §4)

The existing guards covered terminal resume, empty input, closed sessions,
non-terminal follow-up snapshots and cross-session follow-ups. Added the two
missing explicit negatives (`agent.rs` inline test):

- same-run resume of a run owned by another agent session →
  `agent_task_unknown`; unknown run id → same guard;
- follow-up reusing an existing run id collides at the repository identity
  plane → `duplicate_run` (the prior run can never be silently replaced).

Same-run consumption of new user text remains **BLOCKED by contract**
(immutable digest-bound admitted input); the explicit digest-bound follow-up
run remains the supported path. No conversation append is presented as an
input wait.

### 1.4 WP4 — Module collapse/expand with sealed-body inspection (goal §7.6)

Module instance nodes gained a real click toggle (`app.js`, `styles.css`):
expanded view lists the sealed definition's body nodes/edges and the seal
status; collapsed view is the compact port card. State is view-only
(`collapsedModules`), cleared on document open/clear, and proven not to mutate
the workflow document (export-before/after byte-identical). Sealed internals
stay read-only by design — the supported edit path is re-encapsulation plus
the authoritative `module.seal` op; unsealed modules carry the honest hint that
validate rejects them.

## 2. Targeted test ledger (formal acceptance batch)

Logs: `docs/implementation/sustainable-collaboration/round2-logs/`.
Environment: `cargo 1.96.1`, `--locked --offline -j 1`, repo-local `target/`,
Google Chrome 151 headless, Node 22 built-in CDP transport (no npm package).
Every command was executed once for this ledger; all exit codes are real.

| # | Command | Exit | Time | Result |
|---|---|---|---|---|
| 01 | `cargo fmt -p af-composition -- --check` | 0 | 0.3 s | clean |
| 02 | `cargo clippy --locked --offline -j 1 -p af-composition --all-targets -- -D warnings` | 0 | 0.2 s | 0 findings |
| 03 | `cargo test … -p af-composition --test task_observation` (new) | 0 | 0.4 s | 8 passed / 0 failed |
| 04 | `… --test agent_session_ops` | 0 | 0.3 s | 4 passed (+1 new) |
| 05 | `… --test orchestration_session` | 0 | 0.4 s | 4 passed |
| 06 | `… --test session_stdio` | 0 | 0.2 s | 8 passed |
| 07 | `… --test orchestration_e2e` | 0 | 0.3 s | 11 passed |
| 08 | `… --test agent_collaboration_e2e` | 0 | 0.2 s | 9 passed |
| 09 | `… --lib agent::tests` (filtered) | 0 | 0.1 s | 12 passed (+1 new) |
| 10 | `node editor/headless-check.mjs` | 0 | 0.2 s | `EDITOR_HEADLESS_OK` |
| 11 | `node editor/headless-agent-check.mjs` | 0 | 0.0 s | `AGENT_EDITOR_HEADLESS_OK` (+observation renderer) |
| 12 | `node editor/headless-drag-browser.mjs` | 0 | 9.8 s | 45/45 real-input checks, `DRAG_BROWSER_HEADLESS_OK` |
| 13 | `node editor/headless-orchestration-browser.mjs` | 0 | 17.1 s | 15/15 checks, `ORCH_BROWSER_HEADLESS_OK` |
| 14 | `node editor/headless-orchestration.mjs` | 0 | 0.2 s | `ORCHESTRATION_HEADLESS_OK` |
| 15 | `node editor/headless-agent-workflow.mjs` | 0 | 0.1 s | `SCENARIO_H_HEADLESS_OK`, replay handler_calls=0 |

Totals: **56 Rust test cases across 7 filtered targets, 0 failures, 0 ignored**;
**60 real-browser assertions** (45 drag/undo/collapse + 15 orchestration), 0
failures; all six browser scripts green. New Rust tests: 10 (8 + 1 + 1).
New real-browser checks: 30 (24 undo/redo + 6 collapse/expand). Targets not
listed were not executed and carry no fresh pass claim
(`NOT_RUN_BY_POLICY`); the historical 3216/0/4 workspace figure remains
`HISTORICAL_BASELINE` only.

New-test inventory:

- `tests/task_observation.rs` — prepared zero-counter row; running → turn-cap
  `waiting_turn_budget`; succeeded with committed counts; zero-budget terminal
  projected as `budget_blocked` (refusal row, zero failed attempts); genuine
  handler failure stays `failed` with failed attempts; cancelled row with
  cancel facts; `observe_all` three-lifecycle isolation; unknown run fail-closed
  plus complete vocabulary matrix.
- `tests/agent_session_ops.rs::task_observation_joins_repository_facts_with_session_ownership`
  — running → cancelled observation over the real session envelope, vocabulary
  present, foreign run rejected.
- `agent.rs::resume_rejects_foreign_and_unknown_runs_and_followup_rejects_duplicate_id`
  — cross-session/unknown resume and follow-up identity collision.
- CDP T9 — undo/redo of create/connect/delete/move/paste/clear via real
  `Ctrl+Z`/`Ctrl+Y`/`Ctrl+Shift+Z`, toolbar buttons, redo-stack-clear and the
  60-entry cap. CDP T10 — module import through the real file input, real-click
  collapse/expand, sealed body contents, document byte-stability.
- `headless-agent-check.mjs` — observation renderer badges, counters, refusal
  row, flags and HTML-escaping of hostile run ids.

## 3. Verdicts

| Area | Verdict | Evidence |
|---|---|---|
| `ORCHESTRATION_LIFECYCLE` | **TESTED** | Re-verified green through the changed agent/session surfaces: #05, #06, #07, #08 (28 tests). Terminal state still derives solely from child run facts; no second state machine added. |
| `INTERACTIVE_INPUT` | **PARTIAL** | Full negative matrix now TESTED (#04, #09, WP3): foreign/unknown/terminal/empty/closed/non-terminal/duplicate identities all fail closed with stable codes. Same-run new-text consumption remains **BLOCKED by contract** (`BLOCKED_USE_FOLLOWUP_RUN`); the digest-bound follow-up run is the supported path and turn caps are never reported as input waits. |
| `SHARED_BUDGET_ENFORCEMENT` | **TESTED** | Pre-dispatch enforcement from the prior round unchanged; the new `budget_blocked` lifecycle token makes a decisive refusal observable as its own state instead of a generic failure (#03). |
| `USER_DEFINED_HARNESS` | **TESTED** (historical) | Harness builder/templates/registry untouched this round and exercised through every agent/orchestration target above; dedicated harness targets not re-run: `NOT_RUN_BY_POLICY`. No new opcode; `COMPILE_TIME_BOUNDED_UNROLLING` marker retained. |
| `VISUAL_DRAG_AND_DROP` | **TESTED** | 45/45 real CDP mouse/keyboard checks (#12): drag gestures plus full undo/redo and module collapse/expand; all graph mutations now history-backed. |
| `LIVE_EXECUTION_CONTROL` | **TESTED** | Real bridge subprocess flows green (#13–#15); new `agent.task.observation` serves backend-fact lifecycle rows to the workbench; the browser never simulates execution state. |
| `SOURCE_MAPPING` | **TESTED** | Observation row joins run → occurrences → attempts with counters and the decisive refusal; module provenance (authoring node → instance → lowered op → occurrence) unchanged and re-verified; single-run replay remains handler-free (#15, handler_calls=0). Cross-process semantic replay stays **BLOCKED** by contract. |
| `TARGETED_ACCEPTANCE` | **TESTED** | This ledger: 15 commands, real exit codes/timings, 0 failures; unlisted targets `NOT_RUN_BY_POLICY`; no historical number used as a current pass. |

## 4. Governance and boundaries

- 13 opcodes / 22 journal events / 11 runtime commands / 5 internal decisions /
  14 hash domains / formal ABI / AFIDL / historical goldens: unchanged.
  `agent.task.observation` is an experimental `SessionManager` op, not a
  runtime command.
- No new external dependency (`Cargo.toml`/`Cargo.lock` untouched this round),
  no `unsafe` (the new module is `forbid`-clean), no threads, no
  commit/push/merge, no `fwq` access.
- Bridge constraints unchanged: 127.0.0.1, bearer token, Origin, request size,
  timeout and path limits; browser scripts use no npm package.
- No evidence generation published. Current published generation remains
  `eev-gen-workspace0019` (186 bound inputs). Publication would require the
  full-regression gate which round policy forbids starting; status stays
  `PENDING_FULL_REGRESSION` and no PUBLISHED directory was touched.
- `RELEASE_READINESS=RELEASE_BLOCKED`; P49-B `NOT_AUTHORIZED`; production
  providers, C1/C2, cross-UID sockets, MAC, sudo/VM and real power loss remain
  prohibited and untouched.

## 5. Files changed this round

New: `crates/af-composition/src/observe.rs`,
`crates/af-composition/tests/task_observation.rs`,
`docs/implementation/sustainable-collaboration/round2-logs/` (15 logs),
this report.

Modified: `crates/af-composition/src/{lib,agent,session}.rs`,
`crates/af-composition/editor/{app.js,agents.js,index.html,styles.css,
headless-drag-browser.mjs,headless-agent-check.mjs}`,
`docs/implementation/interactive-runtime/SESSION-PROTOCOL.md`.
