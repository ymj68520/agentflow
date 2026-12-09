# Sustainable Collaboration — Final Consolidated Terminal Report

Period: rounds 2–8 (2026-11-27), all changes working-tree only.
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` — no commit, push or
merge was made in any round.
Acceptance discipline throughout: **TARGETED_ACCEPTANCE**. No full-workspace or
whole-package test sweep was ever run; every executed command is listed in its
round report with exit code and timing.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains
`NOT_AUTHORIZED`).

## 1. Scope coverage against the objective

| Objective item | Delivered in | Primary evidence |
|---|---|---|
| §3 sustainable collaboration lifecycle | prior implementation; re-verified | round 8 `orchestration_e2e` 11/11, round 2 session/stdio suites |
| §4 real wait semantics / input guard matrix | round 2 | `agent_session_ops` 4/4 (round 8), 12 inline lib tests (round 2) |
| §5 shared budget pre-dispatch enforcement | round 2; UI in round 6 | `shared_budget_enforcement` 9/9 (round 8), `task_observation` budget rows |
| §6 reusable user-defined harness | prior implementation; re-verified | `harness_templates` 11/11 (round 8), asset-library harness actions (round 4) |
| §7.1 unified asset library | round 4 | CDP T12, 20 real-input checks |
| §7.2 drag-create agent/component nodes | pre-existing; re-verified every round | CDP T1–T8 drag gestures (136-check suite), palette + asset-row creation |
| §7.3 port connections / collaboration edges | pre-existing; re-verified | CDP T4 drag-connect with typed-port rejection codes, `graph_edit`, orchestration VM tests |
| §7.4 full undo/redo | round 2 | CDP T9, 24 checks incl. layout/seq transaction semantics |
| §7.5 Scratch nested control blocks | round 5 | CDP T13, 16 checks + CLI validate/inspect acceptance |
| §7.6 module collapse / internal edit / forced re-seal | round 3 | CDP T10+T11, 20 checks + real bridge re-seal lifecycle |
| §7.7 unified node settings | round 6 | CDP T14, 11 checks + CLI budget rejection |
| §7.8 save/open/import-export + version snapshots | rounds 2–7 + round 8 | CDP T16, 12 checks; snapshot VM+CLI gate |
| §7.9 backend validation/compile diagnostics | existing, exercised every round | bridge `workflow.validate`/`workflow.compile` in headless-check |
| §7.10 collaboration run/step/continue/input/cancel | prior implementation; re-verified | `orchestration_e2e`, `session_stdio` 8/8, real-bridge browser flows |
| §7.11 occurrence highlighting | prior implementation; preserved | run-record highlight checks in headless-check |
| §7.12 unified agent/session/task/run observation | round 2 | `observe.rs` seven-state projection, `agent.task.observation`, 8 lib tests |
| §7.13 unified execution timeline | round 7 | CDP T15, 18 checks + live agent-bridge classification |
| §9 source mapping | round 2; re-verified | `task_observation` 8/8 (round 8), replay handler_calls=0 every round |
| §10 evidence governance | unchanged all rounds | no PUBLISHED directory touched; workspace0019 (186 inputs) remains current |

## 2. Round-by-round deliverables

- **Round 2 — `observe.rs` seven-state lifecycle observation.** Pure
  read-only projection (`prepared/running/waiting_turn_budget/budget_blocked/
  succeeded/failed/cancelled/succeeded`, `CancelFacts`), the
  `agent.task.observation` session op (no new runtime command), 10 Rust
  tests, 12 interactive-input negative tests, full document+layout undo/redo
  in the editor (history cap 60, Ctrl/Cmd shortcuts).
- **Round 3 — module internal editing (§7.6).** DOM-free
  `moduleBodyAsDocument`/`editModuleBody`/`unsealedModules` with immutable
  boundary ports, digest invalidation on definition + every instance, body
  sub-canvas with breadcrumb apply/cancel, single undo transaction, forced
  `module.seal` re-seal; real-bridge proof that restoring body content
  returns the byte-identical content-derived digest.
- **Round 4 — unified asset library (§7.1).** DOM-free `assets.js`
  aggregating component/harness/module/agent rows, category chips + free-text
  search with fail-closed unknown categories; all row actions reuse existing
  node creation, `harness.instantiate`, `addModuleInstance`, `module.seal`.
- **Round 5 — Scratch nested control blocks (§7.5).** DOM-free
  `scratch.js` wrapping selections in ordinary `sequence` containers
  (slot-aware parent rewrite, closed-subtree validation, root replacement,
  unwrap), nine negative cases; CLI accepts wrapped documents, proving no new
  contract.
- **Round 6 — unified node settings (§7.7).** DOM-free `settings.js` over
  the eight `BudgetLimits` dimensions, adapter fields, `tool_catalog`
  allowlists and handle failure pins; live invalid-input feedback without
  state mutation; CLI rejects negative budgets while accepting edited
  documents.
- **Round 7 — unified execution timeline (§7.13).** DOM-free `timeline.js`
  normalizing Conversation/Action/Observation/Journal/budget entries from
  run-records and existing read-only ops (`agent.conversation`,
  `agent.run.journal`, `run.budget`); envelope grammar parsed exactly as the
  Rust adapter defines it; honest `timeline_pull_failed` with no bridge.
- **Round 8 — local version snapshots (§7.8).** DOM-free `snapshots.js`
  with deterministic timestamps, read-only list, immutable restore,
  envelope validation; panel UI with undoable restore, plus fresh one-binary
  Rust re-verification of the six P0 verdict areas.

## 3. Eight required verdicts (goal §12)

### 3.1 ORCHESTRATION_LIFECYCLE — **TESTED**
Fresh round-8 evidence: `orchestration_e2e` 11/11 (sequential handoff,
dynamic routing, supervised recovery, fan-out interleaving, cancel
propagation, multi-instance isolation). Round-2 `orchestration_session`
and `session_stdio` 8/8 confirm steppable session control. Terminal state
derives from child-run facts; no frontend execution state is synthesized.

### 3.2 INTERACTIVE_INPUT — **PARTIAL (contract-complete end state)**
The same-run new-text path is intentionally not wired: the immutable
admission contract makes that impossible, and goal §4 explicitly allows the
`BLOCKED_USE_FOLLOWUP_RUN` terminal state. The supported path — explicit
follow-up runs with digest-bound snapshots — plus the full negative matrix
(empty/whitespace input, unknown/foreign run, terminal resume, duplicate id,
cross-session resume) is TESTED: round 8 `agent_session_ops` 4/4 and 12
inline lib tests from round 2, all zero-failure. Wait vocabulary remains
fact-only (`advancing`/`turn_budget_exhausted`/terminal); no
`WAITING_FOR_INPUT` state is faked.

### 3.3 SHARED_BUDGET_ENFORCEMENT — **TESTED**
Fresh round-8 evidence: `shared_budget_enforcement` 9/9 (last-allowance
contention, interleaving, failure recovery, zero-budget, cancel). Pre-dispatch
reservation/refusal ledger facts are exposed through `run.budget` and the
timeline budget rows; editor budget edits (round 6) reuse the exact
`BudgetLimits` dimensions and the CLI independently rejects invalid values.

### 3.4 USER_DEFINED_HARNESS — **TESTED**
Fresh round-8 evidence: `harness_templates` 11/11 covering the five
templates and 13 assembly parts with the
`COMPILE_TIME_BOUNDED_UNROLLING` marker. The unified asset library (round 4)
drives `harness.instantiate` through the authoritative bridge op; no handler
hides an agent loop and ITERATE-based dynamic loops remain honestly out of
scope (bounded unrolling is the documented alternative).

### 3.5 VISUAL_DRAG_AND_DROP — **TESTED**
136/136 real-Chrome CDP checks across sections T1–T16, deterministic over
repeated runs, using only real `Input.dispatch*` events (a
hit-verified `shiftClick` helper re-issues genuine events, never synthetic
`.click()`; `Runtime.evaluate` is read-only geometry/state). Covers
drag-create, port connect, multi-select delete, paste, undo/redo, module
collapse/body-edit/re-seal, asset filters/search, Scratch nesting, settings,
timeline and snapshots. 15 additional orchestration-canvas CDP checks.

### 3.6 LIVE_EXECUTION_CONTROL — **TESTED**
Fresh round-8 `session_stdio` 8/8 plus, in every browser round, real
`af-bridge` subprocess flows: prepare/start/advance/cancel, handler-free
replay (handler_calls=0), budget refusals, module sealing and timeline pulls
— all over 127.0.0.1 with bearer token and the Origin allowlist intact.
The browser only posts envelopes; the sealed reducer path does all work.

### 3.7 SOURCE_MAPPING — **TESTED**
Fresh round-8 `task_observation` 8/8. The Authoring Node → Module Instance →
Agent Task → Run → Lowered Op → Occurrence → Attempt chain is exposed via
`observe.rs` counters, journal/instance/attempt views and the timeline
normalizer. In-process recorded replay is verified with zero handlers every
round; cross-process semantic replay remains **BLOCKED** by contract
(`cross_process_restore=false` on every run-record), which is the required
honest terminal state, not a gap.

### 3.8 TARGETED_ACCEPTANCE — **TESTED**
All 13 round-8 timed commands exited 0 (6 targeted Rust binaries = 51 tests;
7 editor scripts = 151 browser assertions plus VM/CLI/bridge suites). Round
9 added 11 more timed commands, all exit 0: 8 scenario-mapped Rust binaries
(65 tests covering every §8 scenario A–H) plus the editor suites (136 CDP
checks). Each round directory (`round2-logs` … `round9-logs`) retains
per-command logs with exit codes and timings. No command outside the
directly affected surface was executed; unlisted targets are explicitly
marked `NOT_RUN_BY_POLICY`.

## 4. Governance invariants (held in every round)

- Opcodes (13), journal events (22), runtime commands (11), internal
  decisions (5), hash domains (14), ABI, AFIDL, historical goldens:
  unchanged. Every editor feature reuses existing document fields and ops;
  the only Rust additions across the whole effort were the read-only
  observation projection and its session op (round 2).
- No new external dependency, no `unsafe`, no threads added by editor work;
  no commit/push/merge; no `fwq` access; bridge stays loopback-only with
  token + Origin rules.
- Evidence generation untouched: `eev-gen-workspace0019` (186 inputs) stays
  the current published generation; all new work remains
  `PENDING_FULL_REGRESSION` with no PUBLISHED directory modified.
- Production providers, C1/C2, cross-UID sockets, MAC, sudo/VM and real
  power-loss scenarios remain prohibited and untouched.
- Two contract-level BLOCKED states are deliberate and goal-compliant:
  same-run free-text input (`BLOCKED_USE_FOLLOWUP_RUN`) and cross-process
  semantic replay.

## 5. Residual scope (honest non-claims)

- Native dynamic loops (vs bounded unrolling) and production provider
  wiring are out of scope by design and remain unimplemented.
- Snapshot storage is in-memory local editor state; file-level snapshot
  export/import is supported through the envelope validation gate but no
  cloud/persistence layer exists.
- The historical full-workspace figure (3216 passed) is retained only as
  `HISTORICAL_BASELINE`; no fresh full regression was run, per policy.

## 6. Deliverable index

- Round reports: `ROUND2-TERMINAL-REPORT.md` … `ROUND8-TERMINAL-REPORT.md`
  (each with per-command exit codes/timings and evidence counts).
- `ROUND9-SCENARIO-MATRIX.md` — objective §8 scenarios A–H mapped to named
  fresh tests (65 Rust scenario tests across 8 binaries, round 9, 0
  failures) plus the full source-diff inventory for rounds 2–9.
- Acceptance logs: `round2-logs/` … `round9-logs/`.
- New DOM-free editor modules: `observe.rs` (Rust, round 2),
  `assets.js`, `scratch.js`, `settings.js`, `timeline.js`, `snapshots.js`;
  extended `modules.js`, `app.js`, `agents.js` and seven headless scripts.
- Verdict: all eight required areas adjudicated above with fresh, named,
  zero-failure evidence; `RELEASE_READINESS=RELEASE_BLOCKED` and
  `FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY` remain the governing status.
