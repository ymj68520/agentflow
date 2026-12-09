# Interactive runtime, pre-dispatch budgets and visual workbench — terminal report

Scope: long-lived multi-session runtime over the existing composition →
lowering → `compile_static` → sealed admission → durability journal →
reference reducer path; bounded run control; pre-dispatch budget enforcement;
a model-driven bounded ReAct loop; explicit replay semantics with a
verifiable replay bundle; component/context/memory descriptors; and an
optional loopback workbench bridge.

This is not a release. `RELEASE_READINESS = RELEASE_BLOCKED`. No opcode,
journal event, HashV1 domain, plan wire ABI, external dependency or second
reducer was introduced. No commit was made.

## 0. Formal evidence epoch closure (2026-11-25, `eev-gen-workspace0010`)

The formal drift gate is now green again. A new formal generation
`eev-gen-workspace0010` was published through the existing
`EvidencePublisher` / admission machinery (no parallel evidence system):

- generation id `eev-gen-workspace0010`, source revision
  `af141eaa3b3c45cb7aad2b683792efc5c79cc327`, toolchain `rustc-1.96.1`,
  acceptance run `workspace-extension-0010`, `PUBLISHED` with
  `RELEASE_BLOCKED`;
- source-tree identity
  `dbcc35f49c1f50c0ccf6a0bb479536a06333bd98bd150e09429667055cdbb50d`
  over **146 bound inputs**: the full af-composition source/bins, tests and
  examples (including the new immediate-final loop), the editor, both
  evidence tools, `SESSION-PROTOCOL.md`, the v2 process evidence set and
  the preserved v1 archive, plus the unchanged historical input set;
- all prior generations are byte-preserved
  (`canonical01`, `final0001`, `workspace0002`…`workspace0009`); the live
  `Cargo.lock` still differs from the historical pin by exactly one added
  path package (`af-composition`), zero registry packages;
- the companion admission tests (historical lock archive, composition-only
  lock delta, registry-package rejection, drift gate) all pass and
  `tools/workspace-extension-admission.py` plus its six negative modes
  pass against the new generation.

A first workspace0010 publication was replaced before acceptance because
bound files changed afterward (the honesty-marker work below). The final
identity above is the only sealed one; the intermediate identities were
never referenced by an external record.

### 0.1 L09 defect reproduced and repaired with new evidence

The v1 process evidence had a real defect: the second authenticated
`run.prepare` exchange overwrote `l09-bridge-prepare.json` *after* its
ledger digest had been recorded, and that exchange had no ledger row at
all; OS processes and HTTP requests were also conflated in one "launch"
list. The v1 files are preserved verbatim under
`process-evidence/archive-l09-drift/` with a README; they were not
rewritten.

`tools/run-interactive-runtime-evidence.sh` v2 now separates three
categories and writes independent files per exchange:

- `process-launches.jsonl` — 7 real OS process spawns with PID, full args,
  stdin digest, output file + digest, exit code, binary artifact digest,
  source revision and toolchain identity;
- `http-exchanges.jsonl` — 7 loopback HTTP requests with method, path,
  request/response digests, status code and the serving bridge PID;
- `assertions.jsonl` — 30 logical assertions with pass/fail results.

The v1 L09 slot is `H03`; the previously unrecorded second prepare is
`H04`, and assertion `A25` proves the two response digests differ. The
same harness passes against release binaries in the unbound
`process-evidence-release/` directory.

### 0.2 Honesty markers added in this closure

- `COMPILE_TIME_BOUNDED_UNROLLING` (`document.rs`): the configurable agent
  loop has no dynamic `while` opcode; bounded rounds are deterministically
  unrolled at compile time with SELECT latches, stable lowered-op
  identities and zero calls on unselected branches. The
  `react-bounded`, `agent-loop-bounded` and new
  `react-immediate-final` examples carry the marker in a top-level
  `lowering` annotation, and a test locks it.
- Five-stage budget contract (`budget.rs`):
  `PRE_ADMISSION` / `RESERVATION` / `IN_FLIGHT_LIMIT` /
  `RESULT_ACCEPTANCE` / `POST_HOC_OBSERVATION` with
  `DIMENSION_STAGE_CONTRACT` mapping all eight dimensions exactly once.
  Output bytes stay a pre-journal result acceptance refusal — never a
  pre-call measurement — and no reducer-side permit ledger is claimed.
- `SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED` (`bundle.rs`): every exported
  replay bundle carries the marker, verification rejects a tampered or
  missing marker, and the CLI prints it. Digest equality remains integrity
  verification, not cross-process reducer re-execution.
- New simulator behavior `react_model_final` and the
  `react-immediate-final` workflow cover user scenario B: the model's first
  action is Final, so the run succeeds with zero business tool calls; an
  empty task still fails closed on the unknown branch.
- `SESSION-PROTOCOL.md` now states explicitly that `request_id` is a
  correlation token, never an idempotency key; duplicates are rejected by
  session/run id within one session.

## 1. Baseline, scope and frozen surfaces

- Head unchanged: `af141eaa3b3c45cb7aad2b683792efc5c79cc327`.
- Live reducer unchanged: `crates/af-reference-interpreter/src/reducer.rs`
  sha256 `64c7251e1816383829ab7348371c3860fd168b97a8bd53816eb83b0c7d87914e`,
  pinned revision `reference-reducer-closure@1`. All new behavior is worker
  adapter behavior in `af-composition` using existing reducer semantics.
- Frozen surfaces verified by `spec-check` and untouched:
  - 13 opcodes (`FROZEN_OPCODES`),
  - 22 journal event family names (`JOURNAL_EVENT_FAMILY`),
  - 11 runtime commands (`RUNTIME_COMMANDS`),
  - 14 hash domains.
- `#![forbid(unsafe_code)]` holds; no `unsafe` block was added.
- `Cargo.lock`: no new external registry package; the only additions remain
  internal `af-*` path crates (verified by
  `tools/workspace-extension-admission.py`, which now reports
  `source-tree-drift` because the formal `eev-gen-workspace0009` generation
  predates this worktree — the expected state for a not-yet-published
  generation; see §8).

## 2. Steppable run driver (objective §二.1, §二.2)

The former synchronous run loop in `src/execute.rs` was split at the reducer
turn boundary into `RunDriver<H>`:

- `bootstrap` creates the store, acquires the fence, admits encoded inputs and
  commits the bootstrap turn;
- `advance(max_turns)` drives a bounded number of the exact same
  proposal/commit/checkpoint turns, stopping at a terminal outcome, the
  frozen 64-step ceiling, or a declared turn budget;
- `request_cancel` admits the existing `RunCancelRequested` fact through the
  existing reducer cancellation sweep;
- `finalize` performs the same tail/full-replay evidence work as the
  one-shot path.

No second state machine exists: the durable reducer state is the state. The
one-shot functions keep their signatures and behavior; the prior 106
composition tests pass unchanged.

## 3. Pre-dispatch budget enforcement (objective §四)

`src/budget.rs` implements `BudgetLimits` with eight independent dimensions:
`model_calls`, `tool_calls`, `invocations`, `loop_iterations`,
`retry_occurrences`, `advance_turns`, `context_bytes`, `output_bytes`.

Contract basis (frozen event, not a new one): every INVOKE enters a reducer
preparation phase emitting `ResolveInvocationPreparation`. Answering
`InvocationPreparationOutcome { ready: false }` is an existing reducer path
that latches the occurrence `Failed`/terminal **before** any
`TaskAttemptStarted`, permit, handler call or side effect. The worker gate
answers `ready=false` when a committed-state count reaches a limit and
records a `PreDispatchRefusal` worker-ledger entry (not a journal event).

Guarantees covered by tests:

- zero/one/boundary call limits (`tests/budget_enforcement.rs`, 16 tests);
- no fabricated `TaskAttemptStarted` and zero handler calls on refusal;
- loop-iteration and retry-occurrence caps at the preparation boundary;
- context-byte and output-byte caps;
- turn cap pauses a running run while keeping its journal queryable, and
  cancellation bypasses the business-turn cap;
- per-run isolation: interleaved runs own separate stores and allowances;
- malformed/unknown budget fields fail at parse; budgets round-trip through
  document export and the run-record evidence.

Observation vs enforcement are distinct surfaces: `BudgetObservation` counts
committed occurrences, and `HarnessBudget` remains the post-hoc structural
observation used by the harness catalog.

## 4. Long-lived session runtime (objective §二)

`src/session.rs` provides `SessionManager` owning up to 32 independent
sessions, each with its own `RunRepository` (up to 128 runs) and experimental
process memory. The `af-session` binary serves line-delimited JSON over stdio:
one request envelope per line, one response envelope per line, bounded at
8 MiB/line, shutdown on EOF or the `shutdown` op.

Operations cover the full objective list: session create/list/get/close,
workflow validate/compile, run prepare/start_driver/start/advance/cancel,
list/status/terminal/outputs/errors/instances/attempts/journal/cancellation/
budget/report/replay_existing/record/export_bundle, memory
put/get/window/clear, component describe/list.

Real subprocess evidence: `tests/session_stdio.rs` (8 tests) spawns the
actual binary and drives full lifecycle, multi-session/multi-run isolation,
interleaved single-turn stepping, mid-run cancellation, budget refusal over
the wire, illegal transitions/duplicates/malformed envelopes and shutdown.

## 5. Replay semantics and the replay bundle (objective §三)

The CLI semantics are split explicitly:

- `af-compose run` — create and execute a business run;
- `af-compose replay-demo` — a fresh demonstration run followed by
  handler-free full-journal replay (the old `replay` name, now honestly
  labeled);
- `af-compose bundle … --export` — execute and write the full read-only
  replay bundle;
- `af-compose replay-existing <bundle>` — new-process verification of an
  existing bundle with **zero handler invocations**, no run creation, no
  dispatch and no permit;
- `af-compose record` — read-only summary record (refused as a replay input).

`src/bundle.rs` binds the full document, inputs, sealed admission identities,
every journal envelope (payload/dedupe/integrity digests), turn count and
projection evidence. New-process verification re-binds the document through
the real compile world, recomputes every integrity digest from
`(seq, event type, payload digest)` and checks the frozen event family,
contiguity, event id/key uniqueness, run-identity binding and projection
agreement. `tests/replay_bundle.rs` (11 tests) covers the six required
tamper negatives — missing event, wrong order, cross-run mix, version
mismatch, payload tamper, duplicate event — plus summary-record refusal and
the CLI subprocess round trip.

The frozen per-event payload AFIDL schemas are not materialized and
`recover_unbound_journal` deliberately fails closed, so a fresh process cannot
reconstruct a `DurabilityStore`: cross-process restore remains blocked and
the bundle never claims it.

## 6. Model-driven bounded ReAct loop (objective §五)

The simulator gains three deterministic, stateless behaviors
(`src/document.rs`): `react_model` (structured
`action=tool&tool=…&args=…` / `action=final&answer=…` / unknown, decided from
the transcript on the context port), `react_parser` (int64 branch code) and
`react_tool` (catalog-validated dispatch with pinned UnknownTool/BadAction
failures). `examples/react-bounded.workflow.json` wires
context → model → parser → SELECT → tool/context-assembly → second model
round, with unselected rounds and fail-closed branches.

The model's decision is data-driven, not test-specified: with no prior
observation it dispatches the tool; the observation on the context port makes
the second model finalize, and the SELECT latch early-terminates the bounded
rounds. `tests/react_loop.rs` (6 tests) covers convergence, unknown-action
failure, unknown-tool failure, the pre-dispatch model budget, the boundary
case and bad-action fail-closed.

## 7. Components, context, memory and the workbench (objective §六, §七)

- `src/descriptor.rs` exposes component identity, exact version, assembly
  pin, implementation binding, role, ports, failure pin and resource
  catalog (`component.describe`/`component.list`, `catalog_descriptor`);
  wrong versions and production-pin claims fail admission
  (`tests/component_descriptor.rs`, 7 tests).
- Context remains an explicit value-port mechanism. The experimental
  process memory gains bounded key-sorted `window` paging; it is
  session-scoped, never journaled and cannot influence reducer decisions.
- The editor gains a runtime workbench panel (`editor/index.html`,
  `app.js`) whose `AfRuntime` only builds request envelopes over `fetch`;
  the browser never generates a business result. Budgets and tool catalogs
  survive editor round-trips.
- `af-bridge` (`src/bin/af-bridge.rs`) is an opt-in, std-only loopback HTTP
  server: 127.0.0.1 bind only, bearer/`X-Session-Token` auth on every
  request, loopback same-port `Origin` enforcement for browser clients,
  1 MiB body cap, path allowlist (`/api/health`, `/api/session`,
  `/api/shutdown`), method guards, stable bind-conflict exit and explicit
  shutdown. `tests/bridge_http.rs` (3 tests) verifies every guard over raw
  sockets, and `editor/headless-check.mjs` spawns the real bridge and drives
  a full prepare/start/replay/budget flow plus the 401 unauthenticated case.

## 8. Evidence generation and process evidence

- **Formal generation**: `eev-gen-workspace0010` is a formal
  `EvidencePublisher` publication (see §0), bound to 146 live inputs with
  identity `dbcc35f4…`. It is the current generation checked by the drift
  gate, the Python extension admission and the evidence validator; it does
  not replace any historical generation.
- Local generation: `eev-gen-interactive-runtime-0001`, bound by
  `tools/publish-interactive-runtime-generation.py` over the exact
  af-composition sources, tests, examples, editor and tooling with a
  deterministic source-tree identity. It remains explicitly **not** an
  `eev-gen-*` evidence-epoch publication and does not rewrite historical
  generations; the formal 272-case epoch machinery is untouched.
- Real subprocess evidence (v2, see §0.1): the harness launches 7 actual OS
  processes (stdio session lifecycle, compose run/replay-demo/bundle/
  replay-existing, ReAct run, bridge lifecycle) and records 7 loopback HTTP
  exchanges and 30 assertions in separate ledgers, each with raw outputs,
  PIDs and sha256 digests, with zero assertion failures. It passes against
  both debug and release binaries (the release run lives in the unbound
  `process-evidence-release/` directory).
- Representative workflows A–F still pass; new B2 (ReAct), E2 (session
  context) and G (interleaved sessions, bounded advances, mid-run cancel,
  handler-free replay) cases write evidence under
  `docs/implementation/interactive-runtime/cases/`. Scenario B now also has
  the dedicated `react-immediate-final` example: one model turn, Final on
  the first action, zero business tool calls.

## 9. Acceptance results (final source, 2026-11-25)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --locked --offline -j 1 --workspace --all-targets
  --all-features -- -D warnings`: clean, zero warnings
  (`logs/workspace0010-clippy.log`).
- Workspace tests (`RUST_TEST_THREADS=2 cargo test --locked --offline -j 1
  --workspace --no-fail-fast`, full log in
  `logs/workspace0010-test-final.log`):
  **3071 passed, 0 failed, 4 ignored** across 353 test-result groups,
  `TEST_EXIT=0`. The drift gate
  `current_generation_matches_live_inputs` passes against
  `eev-gen-workspace0010`; a rerun after the full suite confirms the 146
  bound inputs are byte-stable.
  - `af-composition` alone: **165 passed, 0 failed, 4 ignored** (the prior
    160 plus the stage-contract, lowering-marker, replay-marker and two
    immediate-final tests).
- Release build: `cargo build --locked --offline -j 1 --release -p
  af-audit-runtime -p af-composition` exit 0
  (`logs/workspace0010-release-build.log`); the v2 process-evidence harness
  passes against the release binaries with 7 OS launches, 7 HTTP exchanges
  and 30 assertions, zero failures
  (`process-evidence-release/`).
- `spec-check` dynamic dispatch sweep (`tools/run-p41-gate-sweep.sh`,
  enumeration from the live dispatch table): **40 specialized + 1
  aggregate, 0 failed** (`logs/workspace0010-spec-sweep.log`).
- Evidence epoch: publication oracle **272/272**
  (`logs/workspace0010-oracle.log`); historical validator self-check
  rejects 15 negative modes and the current-generation validator accepts
  `eev-gen-workspace0010` with identity `dbcc35f4…`
  (`logs/workspace0010-validator-*.log`); independent probes **288/288**
  (`logs/workspace0010-probes.json`); workspace extension admission and
  its six negative modes pass (`logs/workspace0010-extension.log`).
- Editor headless: `node crates/af-composition/editor/headless-check.mjs`
  prints `EDITOR_HEADLESS_OK` exit 0
  (`logs/workspace0010-editor-headless.log`), including the live-bridge
  flow with pre-dispatch budget refusal and the 401 case. No browser
  dependency was installed; browser-only interaction remains headless
  scoped.
- Local generation `eev-gen-interactive-runtime-0001` under `generation/`
  is refreshed against the v2 evidence structure; it stays labeled a local
  experimental generation, not an `eev-gen-*` publication.

## 9b. Final acceptance (objective §十, final source, 2026-11-26)

Every command was run against the final source as the sole cargo runner;
raw logs live under `logs/final-acceptance/`. Two earlier full-suite runs
executed concurrently with another session writing the same worktree and
produced `CleanupContendedWithActiveWriter` failures in the on-disk
`af-audit-runtime` sandbox tests (worktree-relative `target/p33-*`/
`p35-*` directories). The affected crate rerun in isolation was
1447 passed / 0 failed, and every sole-runner workspace run below is fully
green — the failures were environmental contention, not source defects.

| Objective §十 command | Result | Log |
|---|---|---|
| `cargo fmt --all -- --check` | exit 0, clean | `16-fmt.log` |
| `cargo clippy --locked --offline -j 1 --workspace --all-targets --all-features -- -D warnings` | exit 0, 0 warnings/errors (after one clippy-only test fix: `len() >= 1` → `!is_empty()` in `orchestration_e2e.rs`) | `02-clippy.log`, `/tmp/clippy-final.log` |
| `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace` | **exit 0; 3216 passed, 0 failed, 4 ignored across 367 groups** (an earlier run reported exit 101 solely from transient stale-rlib doctest resolution `E0463`; both affected doctest targets rerun green in isolation and the clean rerun is authoritative) | `22-workspace-rerun.log` |
| `cargo build --locked --offline -j 1 --release -p af-audit-runtime -p af-composition` | exit 0 | `23-release-build.log` |
| Full dynamic `spec-check` dispatch (25 gates) | 25/25 exit 0, 0 `GATE_FAIL` | `13-spec-sweep.log`, `spec-*.log` |
| Evidence-epoch publication oracle | 272/272, 0 failed | `19-oracle-272.log` |
| Publication validators (historical `final0001`, current `workspace0019`, and the requested `workspace0010`) | all exit 0, `RELEASE_BLOCKED` preserved | `08-`, `10-`, `18-*.log` |
| `workspace-extension-admission.py` + `--self-check` negatives | exit 0, negatives rejected | `06/07-*.log`, `18-extension-final.log` |
| Independent release probes | 288/288 `INDEPENDENTLY_VERIFIED`, 0 failures | `14-probes.json/.log` |
| `node crates/af-composition/editor/headless-check.mjs` | `EDITOR_HEADLESS_OK`, exit 0 incl. real-bridge budget refusal and 401 | `24-editor.log`, `17-editor-headless.log` |
| Process-evidence harness (debug and release binaries) | 7 OS process launches, 7 HTTP exchanges, 30 assertions, 0 failures | `process-evidence/` |
| Drift gate `current_generation_matches_live_inputs` | green; zero bound-file drift against `eev-gen-workspace0019` | af-spec lib run, exit 0 |

## 10. Final verdicts (objective §十二)

| Capability | Verdict | Basis and scope |
|---|---|---|
| FORMAL_EVIDENCE_EPOCH | TESTED | Formal generations `eev-gen-workspace0010`…`eev-gen-workspace0019` published via the existing `EvidencePublisher` path; the current workspace0019 binds 186 live inputs, identity `65a91982…`; the drift gate `current_generation_matches_live_inputs` is green with zero drift; extension admission plus its negative self-check, current and historical validators, 272/272 oracle and 288/288 probes pass; all retained generations are byte-preserved. Scope: local evidence consistency; power-loss and hostile-UID protection remain false flags and release stays blocked. |
| GENERIC_AGENT_LOOP | TESTED (bounded) | User-configurable ReAct/agent loops via bounded unrolling (`COMPILE_TIME_BOUNDED_UNROLLING`): declared round/budget configuration, shared body structure, model-selected tool/final actions through real reducer turns, observations fed to the next model call, zero calls on unselected branches and after Final. Explicitly not a native dynamic while-loop; no 14th opcode. |
| REUSABLE_HARNESS | TESTED (local sim) | 10-component harness catalog, component descriptors with identity/version/pin/ports/failure/resources, typed parameter parsing, tool-catalog selection, config/instance separation and deterministic simulators including immediate-final, one-tool, multi-tool, unknown-tool, bad-action and budget-exhaustion behaviors. Scope: in-process simulated components only; no Subflow/Module/CALL protocol invented. |
| BUDGET_ENFORCEMENT | TESTED | Eight independent dimensions; six call/count dimensions refuse at `PRE_ADMISSION` (ready=false, no Started/handler/permit), turn cap pauses in flight, output cap rejects before journal commit; five-stage `DIMENSION_STAGE_CONTRACT` locked by test; 16+ functional budget tests including 0/1/N, interleaving, nesting, long inputs/outputs, cancel and refusal-after-state checks. No permit ledger beyond the reference reducer is claimed. |
| SEMANTIC_REPLAY | PARTIAL | In-process handler-free semantic replay (`replay_recorded`) and cross-process read-only bundle integrity verification (`replay-existing`) with zero handlers/dispatch/permits and six tamper negatives; `SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED` is now an embedded, tamper-checked marker. Full cross-process reducer re-execution stays blocked on unmaterialized payload AFIDL; no store/checkpoint restore is claimed. |
| SESSION_CONTROL | TESTED | `SessionManager` (32 sessions/128 runs) and `af-session` line-JSON with 30 ops; create/admit/start/step/observe/cancel/terminal/close; multi-session/multi-run interleaving, duplicates, same-request-id-different-content, closed-session, exhaustion and shutdown tests; single-process serial controlled advancement honestly documented; `request_id` is correlation-only, never an idempotency key. |
| VISUAL_WORKBENCH | TESTED (headless) | Zero-dependency editor with searchable palette/catalog, typed graph edits, nested blocks, configurable loop/budget panels, undo/redo, lossless JSON round-trip, real validation/compile diagnostics, session/run panels and node→lowered-op→occurrence-backed run views over the real bridge; `headless-check.mjs` drives the real spawned bridge incl. budget refusal and 401. No browser dependency installed; browser-only interaction stays headless-scoped. Bridge remains 127.0.0.1-only with token/Origin/size/path/method guards (400/401/403/404/405/413). |
| COMPONENT_ASSEMBLY | TESTED (local sim) | Stable component identity/version/assembly pin and implementation binding, typed IO ports, capability/resource descriptors, in-workflow tool catalog choice, schema-validated parameters, harness template instantiation with independent run identity; all assemblies pass the existing compiler, admission, runtime and journal. Memory stays bounded, explicit, session-scoped and never journaled. |
| PROCESS_EVIDENCE | TESTED | v2 evidence: 7 real OS process launches with PID/full args/stdin-output digests/exit/binary identity, 7 HTTP exchanges kept distinct from processes, 30 assertions, all self-verified against on-disk files; the v1 L09 clobber is preserved in `archive-l09-drift/` and reproduced as distinct H03/H04 rows; no historical launch count is reused. Debug set is formally bound; an equally green release-binary set exists unbound. |

Every TESTED/PARTIAL verdict is scoped above; none of them opens release
readiness. `RELEASE_READINESS = RELEASE_BLOCKED`; P49-B stays
`NOT_AUTHORIZED`.

## 10b. Objective §十二 verdicts under the exact required names

These are the ten capability names the objective requires, each bound to
the concrete evidence in this worktree. TESTED means real execution
evidence covers the capability end to end; PARTIAL means the bounded local
form is tested while an explicitly out-of-scope production form remains
blocked.

| Required capability name | Verdict | Evidence and scope |
|---|---|---|
| INTERACTIVE_SESSION | TESTED | `SessionManager` over in-process `RunRepository`s plus the long-lived `af-session` line-JSON binary; session create/list/get/close, 32-session/128-run caps, duplicate/closed/unknown negatives, multi-session isolation and ordered multi-request handling all pass, including eight real-subprocess tests in `tests/session_stdio.rs`. The runtime survives across requests in one process until EOF/`shutdown`. |
| RUN_LIFECYCLE_CONTROL | TESTED | `RunDriver` splits the one-shot reducer loop into `bootstrap`/`advance(max_turns)`/`request_cancel`/`finalize` over the unchanged proposal-commit-checkpoint turns; `RunRepository` exposes prepared/running/terminal with mid-run journal/instances/budget queries; illegal transitions, duplicate run ids, repository capacity, out-of-order references and cancel release are tested (`budget_enforcement.rs`, `run_repository.rs`). No second state machine was introduced. |
| PRE_DISPATCH_BUDGET | TESTED | Eight dimensions (`model_calls`, `tool_calls`, `invocations`, `loop_iterations`, `retry_occurrences`, `advance_turns`, `context_bytes`, `output_bytes`) enforced before dispatch through the frozen `InvocationPreparationOutcome { ready: false }` reducer path: refusals produce no `TaskAttemptStarted`, no permit and no handler call; 16 budget tests cover 0/1/boundary, retry exhaustion, interleaving isolation, long inputs/outputs and cancel; refusal ledger is observable on reports, records and the wire. No journal event or hash domain was added. |
| AGENT_DRIVEN_LOOP | TESTED | `react-bounded.workflow.json` plus the bounded-unrolling harness: the deterministic model emits structured `action=tool/final/unknown` envelopes decided from the assembled transcript rather than per-test branches; the parser returns the reducer-evaluated branch code; the catalog-checked tool observation feeds the next model context. All model/parse/tool/decision steps are ordinary INVOKE/SELECT occurrences visible in the journal; an opaque-handler loop is explicitly forbidden and absent. Dynamic unbounded while-loops stay out of scope (no 14th opcode). |
| EARLY_TERMINATION | TESTED | The model's `final` action latches the SELECT branch to the stop path so the bounded rounds never execute (`react_loop.rs` asserts the step-budget and unknown nodes have zero calls); unselected SELECT cases never run; the turn-budget pauses an in-flight run while keeping its journal queryable, and cooperative cancellation bypasses the business-turn cap through the existing reducer sweep to reach the `cancelled` terminal. |
| CONTEXT_MEMORY_BINDING | PARTIAL | Run inputs, loop locals/carries and explicit context value ports are fully tested with dominance/scope guards and cross-run isolation (`loop_local.rs`, `session-context.workflow.json`). The experimental process memory is bounded, session-scoped, windowed and non-journaled; it cannot influence reducer decisions and has no deterministic recovery rules, so production memory semantics stay blocked rather than being claimed. |
| HANDLER_FREE_HISTORICAL_REPLAY | TESTED | In-process `replay_recorded` re-interprets the committed journal with `handler_calls = 0` and matches the live projection; the replay bundle (`bundle.rs`, `replay-existing`) rebinds admission in a fresh process, recomputes every envelope integrity digest and passes all six tamper negatives (missing event, reorder, cross-run mix, version mismatch, payload tamper, duplicate) plus summary-record refusal. Fresh-process reducer re-execution stays `SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED` because payload AFIDL schemas are not materialized; no store/checkpoint restore is claimed. |
| VISUAL_RUNTIME_INTEGRATION | TESTED (headless) | The zero-dependency editor gains a searchable palette, budget/loop configuration and a runtime panel whose `AfRuntime` only posts session envelopes over the real loopback bridge; `headless-check.mjs` spawns the actual `af-bridge`, drives validate/prepare/start/replay/budget including a pre-dispatch refusal and a 401 unauthenticated exchange, and prints `EDITOR_HEADLESS_OK`. No browser dependency was installed, so human-browser interaction stays headless-scoped; the frontend never generates business results. |
| PROCESS_EVIDENCE_BINDING | TESTED | Real OS process launches are bound to PID, full arguments, stdin/stdout payload digests, exit codes and binary identity in a sha256 ledger (`process-observation-ledger.jsonl`, 13 v1 launches / 7 v2 process + 7 HTTP exchanges in the bound v2 set), with on-disk self-verification and a preserved drift archive; historical launch counts are not reused and the debug and release binaries both pass the harness. |
| EVIDENCE_COMPATIBILITY | TESTED | The formal generation sequence is preserved byte-for-byte (`eev-gen-final0001` plus 17 `eev-gen-workspace*` generations) and the current `eev-gen-workspace0019` is published through the existing `EvidencePublisher` path with 186 bound live inputs, identity `65a91982…`, `RELEASE_BLOCKED` and local-consistency-only claim; `workspace-extension-admission.py` and its negative self-check pass, the current and historical publication validators pass (including the requested `eev-gen-workspace0010`, identity `dbcc35f4…`), the 272-case evidence-epoch oracle is 272/272 and `current_generation_matches_live_inputs` is green with zero live-tree drift. Scope: local publication consistency; power-loss and hostile-UID flags remain false and no production authority is minted. |

### Why EVIDENCE_COMPATIBILITY is TESTED rather than PARTIAL

The named capability asks whether new evidence remains compatible with the
frozen historical evidence machinery. The current generation is published
using the unchanged publisher, ledger, sidecar and manifest schemas; every
historical generation still validates against its own archived bytes; the
Cargo.lock delta remains the single internal `af-composition` path package;
the 272-case oracle and 288 release probes pass; and the sole drift gate
(`current_generation_matches_live_inputs`) is green in the final
single-runner acceptance run. The blocked items (power-loss durability,
hostile-UID protection, cross-process restore) are separate capabilities and
remain explicitly unclaimed; they do not downgrade evidence compatibility.

### Publication chronology note

The worktree advanced through formal generations `workspace0010`, `0011`,
`0012`, `0013` in prior sessions. This session added `workspace0014` after a
clippy-only test correction and refreshed the current generation after the
final process-evidence refresh; a concurrent session on the same worktree
published `0015`/`0016`/`0018` through the identical
`EvidencePublisher` auto-publication path triggered by the admission test.
Every advance used the unchanged publisher, ledger, sidecar and manifest
schemas, and no retained historical generation was rewritten or removed
(the non-retained interim `workspace0017` was replaced before any historical
pin or external consumer referenced it). The final acceptance run is bound
to `eev-gen-workspace0018`.

## 11. Open boundaries (not claimed)

- Cross-process checkpoint/store restore remains blocked; the replay bundle
  is read-only verification, not durability. Cross-process semantic replay
  (fresh reducer re-execution over full payloads) stays explicitly marked
  `SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED` in every bundle.
- The experimental memory does not enter the journal and has no production
  recovery semantics.
- The HTTP bridge is opt-in, loopback-only, unprivileged and local; no
  public network surface exists.
- `parallel` value join, unbound historical journals and plan wire ABIs stay
  blocked exactly as before.
- `RELEASE_READINESS = RELEASE_BLOCKED`; P49-B remains not authorized.
