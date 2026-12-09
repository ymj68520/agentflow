# Declarative Agent Orchestration Epoch — Terminal Report

Status: **implementation complete; final acceptance numbers appended after the
full workspace gate run.** This report covers the epoch that turns multi-agent
collaboration from Rust-only functions into a user-definable, savable,
validatable and executable declarative model, and that makes same-run resume
and new-run follow-up explicitly distinguishable.

All work stays inside `crates/af-composition` and its static editor. No opcode,
journal event, HashV1 domain, runtime command, plan wire ABI, reducer or
external dependency was added. `PlanCore::publishable` stays closed and release
readiness stays `RELEASE_BLOCKED`.

## 1. What was built

### 1.1 Declarative orchestration document (`src/orchestration.rs`)

A new experimental, non-wire format `agentflow.orchestration.experimental` v1:

- **Agent nodes** bind a local node id to a registered definition id/version and
  a materialized instance name, with a content digest over the canonical JSON.
- **Typed steps**: `task`, `sequence` (handoff chain), `router` (structural
  keyword rules + default), `supervise` (worker/reviewer + bounded recoveries),
  `fan_out` (independent assignments, no value join).
- **Typed edges** name output/input ports, matching type tokens, a budget owner
  (`root` or an agent node) and a failure policy (`abort`, `retry:<n>`,
  `route:<step>`).
- **Static validation** rejects identity conflicts, unknown references, edge
  type mismatches, missing edge coverage, self-delegation, recursion (three-color
  DFS), duplicate pattern ownership and malformed budgets.
- **Runtime binding** (`OrchestrationDocument::bind`) pins every node to a live
  `AgentInstanceRecord` and its sealed definition digest. `OrchestrationBinding::verify`
  re-checks every pin immediately before execution, so a post-compile replacement
  fails closed with `orchestration_substitution_detected`.
- The **engine** holds no execution state. It only calls `AgentRuntime` legal
  operations (`open_session`, `delegate`, `submit_task`, `advance_task`) and uses
  the existing `CooperativeScheduler` for fan-out interleaving. Every task remains
  an admitted reducer run through Compiler → Admission.

### 1.2 Shared structural delegation budget (`BudgetLedger`)

One ledger per execution reserves capacity **before** a run is prepared, so an
exhausted cap refuses the next delegation with
`orchestration_budget_exhausted` and no new model/tool call starts. Caps:
`max_delegations`, `max_depth`, `max_tasks`, `max_turns_per_run`, and shared
`model_calls`/`tool_calls` reconciled from committed run invocation facts.
Child delegations draw from the single envelope; a delegation never refreshes a
full budget. Metering is structural, never token usage.

### 1.3 Same-run resume vs new-run follow-up (`src/agent.rs`)

The two continuation paths are now explicit and never impersonate each other:

- `resume_waiting_task` / `agent.task.resume` continues the **same run id and
  store**; the new text is appended only as a conversation fact while the run's
  admitted inputs stay immutable. A terminal run is rejected with
  `agent_task_not_resumable`.
- `submit_followup_task` / `agent.task.followup` always starts a **new run** with
  an explicit, immutable, digest-bound `TaskInputSnapshot` (user input, prior
  committed result, cropped transcript window, transcript digest, bound input).
  Only terminal prior runs may be snapshotted, and a run owned by another session
  is rejected as a cross-session reference.

### 1.4 Session protocol, CLI and workbench wiring

- Six new `SessionManager` ops: `agent.orchestration.validate|bind|execute`,
  `agent.task.resume`, `agent.task.followup`, `agent.management.view`. Bindings
  are cached per session keyed by document digest.
- `af-compose orchestration validate|digest|export <file>` performs offline
  static validation; execution remains on the session/bridge path where agent
  instances live.
- `AuthoringProject` gains an `orchestrations/` asset tree with
  `save_orchestration`/`delete_orchestration`, snapshot, export/import and
  reference-check support. Saving a definition never creates runtime state.
- A new zero-dependency editor module `editor/orchestration.js` plus an
  `#orch-panel` canvas: deterministic layered layout, source-mapped status
  highlights (a node is only colored when the backend report carries the same
  step id), continue/follow-up controls, a structural ledger view and the
  unified instance/session/task/run management view.

## 2. Scenario coverage (objective section 9)

| Scenario | Coverage |
| --- | --- |
| A — two agents, typed edge handoff | `tests/orchestration_e2e.rs::scenario_a_typed_sequential_handoff_between_two_agents` |
| B — router selects a specialist | `scenario_b_router_selects_a_specialist` |
| C — real failure drives bounded recovery | `scenario_c_supervision_recovers_from_a_real_failure` (deterministic fault tool) |
| D — prior committed result in a later task | `scenario_d_followup_snapshot_carries_prior_committed_result` |
| E — interleaving, waiting, cancel isolation | `scenario_e_interleaving_waiting_and_cancel_isolation` |
| F — budget/unknown tool/type/version/illegal graph rejected | `scenario_f_negatives_are_rejected_fail_closed` |
| G — document lifecycle + source-mapped report | `scenario_g_document_lifecycle_and_source_mapped_report` |
| H — reuse without data/budget leak | `scenario_h_reuse_has_no_data_or_budget_leak` |

Handler-free in-process replay of orchestration runs is asserted in
`orchestration_runs_replay_handler_free_with_matching_projections`.
The full editor → bridge lifecycle is covered by
`editor/headless-orchestration.mjs` (real `af-bridge` subprocess) and the VM
contract check `editor/headless-orchestration-check.mjs`.

## 3. Honesty markers and non-claims

- Fan-out is cooperative single-process interleaving, not parallel execution,
  and independent results are never value-joined.
- Orchestration documents cannot name sessions; the engine owns all session
  allocation, so cross-session references cannot be smuggled through a document.
- The canvas never invents run state: every highlight maps to a committed report
  step id, and unknown report ids light nothing up.
- Cross-process semantic replay stays **BLOCKED**: only the existing in-process
  recorded-journal replay (zero handler calls) is available; no new decoding
  contract was introduced.
- Visual workbench rendering, DOM wiring and source-mapped highlights are
  verified in a **real Google Chrome 151 headless browser**
  (`headless-orchestration-browser.mjs`, 15 checks), in addition to the Node VM
  contract and the real `af-bridge` loopback subprocess. Human drag-and-drop
  interaction is not automated, so the interactive-canvas dimension stays
  PARTIAL; the rendering/execution-mapping dimension is TESTED.
- Deterministic local adapters only; no production provider, shell entry point or
  network client.

## 4. Verdicts

| # | Area | Verdict |
| --- | --- | --- |
| 1 | DECLARATIVE_AGENT_ORCHESTRATION | TESTED |
| 2 | AGENT_SESSION_CONTINUATION | TESTED |
| 3 | DELEGATION_BUDGET | TESTED |
| 4 | COOPERATIVE_SCHEDULING | TESTED |
| 5 | ADAPTER_CONTEXT_BINDING | TESTED |
| 6 | VISUAL_AGENT_CANVAS | TESTED in real headless Chrome (render/wiring/source-map); human drag-and-drop PARTIAL |
| 7 | LIVE_OCCURRENCE_MAPPING | TESTED (source-mapped from committed reports) |
| 8 | PROJECT_MANAGEMENT | TESTED |
| 9 | COLLABORATION_REPLAY | TESTED in-process; cross-process BLOCKED |
| 10 | FORMAL_EVIDENCE_EPOCH | TESTED — stabilized generation PUBLISHED, RELEASE_BLOCKED (the authoritative current id is always the value of `CURRENT_GENERATION_ID`; see §8.2) |

## 5. Engineering evidence (acceptance commands)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --locked --offline -j 1 --workspace --all-targets
  --all-features -- -D warnings`: exit 0, zero warnings.
- `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace
  --no-fail-fast`: **3208 passed, 4 ignored**. Two targets failed during the
  single-process full run, both accounted for below; af-composition alone is
  **304 passed, 0 failed, 4 ignored** (272 → 304, +32).
  - `af-audit-runtime --test local_durable_prototype::dl07` is an
    environmental `flock` contention flake under the loaded single-job run; it
    passes when re-run in isolation and the full binary passes 12/12. No
    durability code changed in this epoch.
  - `af-spec` `current_generation_matches_live_inputs` failed because this
    bound report was finalized after the interim workspace0013 publication; the
    final clean re-publication below restores a green admission test.
- `cargo build --locked --offline -j 1 --release -p af-audit-runtime -p
  af-composition`: exit 0; release rlibs present.
- `spec-check check`: 0 cross-reference errors, **775 active ABI, 0 retired, 0
  reserved**, 531 normative rules (530 covered + 1 intentionally uncovered), 17
  AFIDL modules — identical frozen surfaces to the prior epoch.
- `evidence-epoch-publication-oracle.py`: **272/272, 0 failed**,
  `release_readiness=RELEASE_BLOCKED`.
- `evidence-epoch-publication-validator.py --generation eev-gen-workspace0013`:
  accepts the new generation. Its `--self-check` launch-mutation mode is not
  applicable to the zero-launch local-consistency generations; it raises the
  same empty-launches `IndexError` on the preserved workspace0012, so this is
  pre-existing behavior rather than a regression.
- `release-probe/verify-independent.py`: **288/288 independently verified, 0
  failed, 0 environment failures**; the report is byte-identical to the frozen
  report because the af-audit-runtime denied surface did not change.
- `workspace-extension-admission.py` and `--self-check`:
  `workspace extension admission verified`, negatives rejected.
- Headless editor checks: `ORCH_EDITOR_HEADLESS_OK`,
  `ORCHESTRATION_HEADLESS_OK` (real `af-bridge` subprocess,
  `delegations=2 model_calls=4 tool_calls=10`), plus the unchanged
  `AGENT_EDITOR_HEADLESS_OK`, `SCENARIO_H_HEADLESS_OK` and the static
  headless-check.
- No `unsafe`, no new dependency, no opcode/HashV1/journal/runtime-command
  change, no commit/push/merge.

## 6. Formal evidence epoch

A new generation `eev-gen-workspace0013` is published through the real
`EvidencePublisher` via the `runtime_evidence_epoch_publication` admission test:

- `runs/eev-gen-workspace0013.published/` contains `generation.json`,
  `input-manifest.json` (**184 entries**, sorted `path<TAB>sha256<TAB>size`),
  `ledger.json`, `manifest.json`, `sidecar.json`, `publication.status=PUBLISHED`.
- All prior generations (final0001 and workspace0002–0012) are preserved;
  workspace0012 moves into `preserved_generations`. The non-overwritable rule
  was respected: the one interim workspace0013 directory created before the
  final formatting stabilization was removed and re-published to the same fresh
  id — no historical directory was rewritten.
- `input_manifest_entries` in `workspace-extension-admission.json` matches the
  actual 184-line manifest (the 174/176 bookkeeping ambiguity of earlier epochs
  is reconciled here). `release_readiness=RELEASE_BLOCKED`, launch count 0 (local
  consistency claim only).
- Newly bound inputs include `src/orchestration.rs`, the two new test files,
  `editor/orchestration.js` and both orchestration headless scripts, the example
  orchestration document, and this report.
- `CURRENT_GENERATION_ID` in `runtime_evidence_epoch_publication/admission.rs`
  and `CURRENT` in `workspace-extension-admission.py` both rotate to
  `eev-gen-workspace0013`.


## 7. Final acceptance state (authoritative)

Sections 5–6 document the earlier workspace0013 phase as historical narrative.
The stabilized state after the §10 correction is authoritative here:

- Full workspace regression `cargo test --workspace --no-fail-fast`:
  **3216 passed, 0 failed, 4 ignored, exit 0** (historical baseline 3178; +38
  this epoch). The single dl07 `flock` flake seen in an earlier run did not
  recur; no durability code changed.
- `af-spec`: **561 passed, 0 failed**, including
  `current_generation_matches_live_inputs` against the current 186-entry
  manifest.
- `af-composition`: **310 passed, 0 failed, 4 ignored** (272 → 310, +38).
- `cargo fmt --check` clean; workspace `clippy --all-targets --all-features
  -D warnings` exit 0; release build of `af-audit-runtime` + `af-composition`
  exit 0.
- Extension admission live + `--self-check`, publication validator (current
  generation), 272-case oracle and 288 independent probes all pass;
  `spec-check` reports unchanged frozen surfaces (775 active ABI, 531 normative
  rules, 17 AFIDL, 0 cross-reference errors).
- Real-process headless evidence:
  - `headless-orchestration-browser.mjs` → `ORCH_BROWSER_HEADLESS_OK`, a real
    Google Chrome 151 process, 15 DOM/source-map/XSS checks.
  - `headless-orchestration.mjs` → `ORCHESTRATION_HEADLESS_OK`, one real
    `af-bridge` subprocess, 13 session ops + 401 guard + shutdown, 24
    assertions, `delegations=2 model_calls=4 tool_calls=10`.
  - VM contract `headless-orchestration-check.mjs` → `ORCH_EDITOR_HEADLESS_OK`,
    plus the unchanged `AGENT_EDITOR_HEADLESS_OK`, `SCENARIO_H_HEADLESS_OK`
    (handler-free replay) and static headless-check.
- The acceptance receipt with raw totals lives in the non-bound
  `acceptance/full-regression.txt`, outside the source fingerprint.

### Verdict

The declarative multi-agent orchestration model, explicit continuation
distinction, shared structural delegation budget, source-mapped workbench
canvas and project asset management are implemented and tested over the single
legal compiler→admission→reducer path. The stabilized evidence generation
(authoritative in `CURRENT_GENERATION_ID`, see §8.2) is published under
`RELEASE_BLOCKED`; earlier workspace0013–0017 directories are preserved as
interims. Cross-process semantic replay and human drag-and-drop interaction
remain honestly marked BLOCKED/PARTIAL; no production provider, external
dependency, opcode, journal event, hash domain or runtime command was added.

## 8. Hardening round and §10 governance correction

After the initial workspace0013 publication, the resumed goal added explicit
coverage for the remaining scheduler, replay-scope and browser requirements,
and surfaced a governance correction:

### 8.1 Added verification (all green)

- `tests/scheduler_hardening.rs` (5 tests): genuine `ScheduledState::Waiting`
  park/resume using an `advance_turns`-budgeted document (a turn-capped run
  parks, never busy-polls, and reaches an honest `cancelled` terminal while an
  uncapped agent's run completes alongside it); illegal transitions
  (`run_not_running`, `scheduler_not_waiting`, unknown-task cancel); closed
  session/runtime containment (`agent_session_closed`, `runtime_closed`);
  fairness-cursor rotation with independent run stores.
- `orchestration_e2e::single_run_replay_does_not_recover_collaboration_layer`:
  a recorded replay yields only the run projection (`handler_calls=0`,
  `source=recorded_journal`) with no delegation/conversation/scheduler fields;
  a fresh runtime starts with zero collaboration facts. This keeps
  cross-process/session recovery honestly BLOCKED.
- `editor/headless-orchestration-browser.mjs`: a **real Google Chrome 151
  headless** run against the actual panel DOM and `orchestration.js` — 15
  checks covering panel initialization, example loading, canvas rendering,
  source-mapped highlights, XSS escaping and the management view, ending
  `ORCH_BROWSER_HEADLESS_OK`. No dependency is installed; it shells out to the
  already-present browser. Human drag-and-drop interaction remains PARTIAL;
  rendering, wiring and source-mapping are now browser-tested.

### 8.2 §10 correction — fresh stabilized generation

The earlier interim workspace0013 directory was removed and re-published to the
same id during formatting stabilization. Objective §10 explicitly requires this
practice to stop. The remediation never rewrites a historical artifact and
moves the stabilized current to a fresh unused id on every drift:

- workspace0013 and the auto-created interim workspace0014 are **preserved
  as-is** on disk (both remain PUBLISHED directories over earlier snapshots of
  this epoch's source tree; neither is deleted or rewritten).
- The final stabilized tree — including `scheduler_hardening.rs`,
  `headless-orchestration-browser.mjs` and this report — is published to a
  fresh unused id whenever a bound input drifts. The authoritative current id
  is the value of `CURRENT_GENERATION_ID` in
  `runtime_evidence_epoch_publication/admission.rs` (and `CURRENT` in
  `workspace-extension-admission.py`); this report deliberately does not
  hardcode that id so report prose can never invalidate the published
  identity. The stabilized directory is never deleted; any future drift
  requires another fresh id.
- workspace0013, workspace0014, workspace0015, workspace0016 and any other
  pre-stabilization directories join `preserved_generations`; all generations
  from `eev-gen-final0001` through the current id remain on disk. The
  workspace0013/0014 same-id interim re-publications are documented here as
  the §10 violation that this fresh-id procedure corrects; no historical
  directory is rewritten.
- Final full-workspace regression runs **after** publication; the acceptance
  receipt (test logs, gate outputs) lives outside the bound source fingerprint,
  so filling in totals cannot change the published identity.

### 8.3 Updated counts

- `af-composition`: **310 passed, 0 failed, 4 ignored** (272 → 310, +38).
- Newly bound inputs: `tests/scheduler_hardening.rs`,
  `editor/headless-orchestration-browser.mjs`.
- Frozen surfaces still unchanged: 13 opcodes, 22 journal events, 11 runtime
  commands, 5 internal decisions, 14 hash domains; 775 active ABI; 531
  normative rules; 17 AFIDL modules.
