# User workflow run management, harness, and visual authoring — terminal report

Scope: in-process run/session management, minimal Agent Harness
componentization, bounded agent loops, context/budget boundaries, a static
visual editor, and representative user workflows A–F over the existing
composition → lowering → `compile_static` → sealed admission → durability
journal → reference reducer path.

This is not a release. `RELEASE_READINESS = RELEASE_BLOCKED`. No opcode, journal
event, HashV1 domain, plan wire ABI, external dependency, or second reducer was
introduced. No commit was made.

## 1. Baseline and source identity

- Head (unchanged): `af141eaa3b3c45cb7aad2b683792efc5c79cc327`
- New evidence generation: `eev-gen-workspace0009`
  - source-tree identity: `3f3c0c1445cf92a461eff59b31b6722145feb1ade3fde815096a1c042f383e2d`
  - 63 bound input paths (was 45 at workspace0008); prior generations
    `final0001`, `workspace0002`…`workspace0008` are preserved, not rewritten.
- Live reducer: `crates/af-reference-interpreter/src/reducer.rs`
  sha256 `64c7251e1816383829ab7348371c3860fd168b97a8bd53816eb83b0c7d87914e`,
  pinned revision constant `reference-reducer-closure@1`.
- `#![forbid(unsafe_code)]` holds in `af-composition`; no `unsafe` was added.

## 2. P0 correctness audit (objective §二)

1. **Loop-local `tide|alpha` then `tide|alpha|beta`.** Three distinct
   mechanisms are separated and the carry is not implicit state:
   - ordinary value slots are occurrence-scoped immutable bindings
     (dominance-checked by the compiler, resolved through the parent chain);
   - the loop carry is an explicit `local` port plus the reducer's
     `LoopCarryBinding`, re-evaluated per materialized iteration
     (`op…/iter.0`, `op…/iter.1` occurrence keys in
     `cases/loop-local-success.txt`);
   - the simulator has no mutable state (`struct Simulator { components: &… }`,
     a pure function of `InvocationRequest`), so the carried value cannot be
     handler memory. Local escape is rejected before admission
     (`loop_local_escape`).
2. **Isolation across loops, runs, branches, occurrences.** Iteration values
   are keyed by distinct occurrence paths; two runs of one workflow with
   different inputs get distinct stores and distinct live projections
   (`tests/run_repository.rs::multiple_runs_of_one_workflow_are_isolated`,
   `representative_workflows.rs::workflow_f_…`); unselected SELECT cases are
   never called; nested SELECT/RETRY/HANDLE is covered by
   `nested-select-retry-handle` and `tests/nested_file.rs`.
3. **Reducer revision binding.** The reducer content changed
   (`9b084db1` → `64c7251e`) as the documented internal correctness fix
   (`docs/implementation/reducer-closure/REDUCER-REVISION-EXTENSION-PROPOSAL.md`).
   Keeping `reference-reducer-closure@1` is valid because new runs bind the
   revision explicitly at admission and store creation, recovery fails closed
   on an unbound historical journal (`HISTORICAL_REDUCER_REVISION_UNBOUND`),
   and no historical event is rewritten. Every `RunReport` and run-record now
   carries the bound `reducer_revision`.
4. **Dependency audit (closed).** `git diff Cargo.lock` adds exactly ten
   packages, all internal `af-*` path crates v0.1.0
   (`af-audit-runtime`, `af-audit-runtime-testkit`, `af-compiler`,
   `af-composition`, `af-coordination-runtime`, `af-durability`,
   `af-effect-runtime`, `af-interaction-runtime`, `af-reference-interpreter`,
   `af-worker-protocol`). No registry source line was added and no external
   package was added, removed, or version-bumped. The lock-diff gate
   (`verify_lock_diff`, python extension check) still passes.
5. **Compiled execution binding.** Sealed `ExecutionAdmission` binds PlanCore,
   IR, LockGraph, component-contract pins, resolver snapshot, semantics
   version and reducer revision before any handler call. Six tests in
   `tests/execution_binding.rs` prove: bound-to-compiled-plan execution,
   substituted graph rejected, replaced component pin rejected,
   wrong/missing/`latest` version rejected, mistyped/undeclared inputs
   rejected, and an uncompiled graph never reaches the handler.
6. **Dynamic SELECT/FOREACH and failure edges.** Upstream int64 selector,
   non-integer and string-to-selector rejection, runtime list cardinality,
   fail-fast on item failure, empty/constant-source/item-escape rejection are
   covered by `tests/dynamic_select.rs` (3) and `tests/dynamic_foreach.rs` (3),
   with on-disk cases `dynamic-foreach-{empty,one,fail,success}`. Cancel,
   retry exhaustion, HANDLE recovery, missing output, and value-join blocking
   remain covered by the existing counterexample and composition tests.

## 3. The nine requested verdicts

| # | Capability | Status | Evidence / boundary |
|---|---|---|---|
| 1 | `RUN_MANAGEMENT` | **TESTED** | `src/runrepo.rs` `RunRepository`: prepare/admit → start lifecycle, minted or explicit run ids, duplicate/empty id rejection, run list/history, terminal query, resource `shutdown`. 11 tests in `tests/run_repository.rs`. |
| 2 | `SESSION_ISOLATION` | **TESTED** | Each run owns a separate `DurabilityStore` under a distinct `RunIdentity`; all queries are run-scoped and an unknown id returns `unknown_run`. Multi-run and F-workflow tests show disjoint projections and outputs. Cross-process isolation is not claimed. |
| 3 | `HARNESS_COMPOSITION` | **TESTED** | `src/harness.rs` `HARNESS_CATALOG` maps all ten objective components to existing kinds/opcodes (no fourteenth opcode); deterministic simulator only. Five tests in `tests/harness_catalog.rs`. |
| 4 | `AGENT_LOOP` | **TESTED** | Bounded FOREACH (`iterate`) with reducer `SelectCaseChosen`, structured int64 parse, decision, tool, context assembly and a second model per turn in `examples/agent-loop-bounded.workflow.json`; an out-of-range selector fails closed (`selector_value_outside_declared_case_set`). No unbounded `while`. |
| 5 | `CONTEXT_BINDING` | **PARTIAL** | Context is an immutable value port and the loop carry is scope-checked (`loop_local_escape`/`loop_item_escape`). Bounded `ExperimentalProcessMemory` is an explicitly non-durable, non-journal scratchpad (`src/memory.rs`). Long-term/durable memory stays **BLOCKED**; `RuntimeLimits.memory_store` stays false. |
| 6 | `VISUAL_AUTHORING` | **PARTIAL** | Static zero-dependency editor in `editor/` (palette, canvas drag/connect/delete, typed ports with the same diagnostic codes, control nesting, inspector, exact v1 import/export, run-record viewer). `headless-check.mjs` proves editor→CLI validate/inspect/run→record import end-to-end. Real-time run control is **BLOCKED** (no authorized local service); the editor never executes. |
| 7 | `EXECUTION_BINDING` | **TESTED** | Sealed admission plus six negative/positive binding tests; `binding_verified=true` on every run; PlanCore digest mismatch on recorded replay is rejected. |
| 8 | `REPLAY` | **TESTED (in-process)** | `RunRepository::replay_recorded` re-interprets the committed journal through `full_replay` with **no handler** (`replay_handler_calls=0`), re-admitting the document and requiring the same PlanCore digest first; projections match. Cross-process checkpoint restore stays **BLOCKED**; exported records carry `cross_process_restore=false`. |
| 9 | `EVIDENCE_COMPATIBILITY` | **TESTED** | New `eev-gen-workspace0009` binds the live tree; oracle 272/272, historical validator self-check (15 negatives), current validator, extension self-check and 288/288 probes all pass; historical generations are byte-preserved. |

Status tokens follow the objective's `IMPLEMENTED / TESTED / PARTIAL / BLOCKED`
vocabulary: a capability is marked **TESTED** only when exercised by an
automated assertion on the real compiler/reducer path, **PARTIAL** when a named
frozen gap remains, and **BLOCKED** where the contract does not exist.

## 4. New components and surfaces

- `src/runrepo.rs` — in-process `RunRepository`, view structs, cursor journal
  pagination, instance/attempt/error/cancel queries, handler-free recorded
  replay, and the `agentflow.run-record.experimental` read-only export.
- `src/harness.rs` — ten-component `HARNESS_CATALOG`, `HarnessBudget`
  (model/tool/loop/retry counts with structural `violations`), CLI `harness`
  command and budget lines on `runs`.
- `src/memory.rs` — bounded (256 entries / 4 KiB each) experimental scratchpad
  that fails closed and is never journaled.
- `src/bin/af-compose.rs` — adds `runs`, `record`, `harness`, `--id`,
  `--export`; `replay` now uses the recorded journal with zero handler calls.
- New examples: `agent-loop-bounded`, `planner-executor-reviewer`,
  `foreach-agent-isolation`, `parallel-agents` (the existing
  `research-tool-writer` is workflow A).
- `editor/` — `index.html`, `styles.css`, `app.js`, `headless-check.mjs`,
  `README.md`.
- Evidence: five run-records under
  `docs/implementation/user-workflow/harness-cases/`.

## 5. Acceptance evidence (final worktree, this round)

| Check | Result | Record |
|---|---|---|
| `cargo fmt --all -- --check` | exit 0 | `logs/fmt-check-after-runrepo-record.txt` |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | exit 0, 0 errors/warnings | `logs/clippy-after-runrepo-record.txt` |
| workspace tests | **3012 passed, 0 failed, 4 ignored** (25 new vs 2987), 345 result groups | `logs/workspace-test-after-runrepo-rerun-record.txt` |
| release build `af-audit-runtime` + `af-composition` | exit 0 | `logs/release-build-after-runrepo-record.txt` |
| spec-check gate sweep | PASS, 1 aggregate + 40 specialized, 0 fail | `logs/spec-check-after-runrepo-record.txt` |
| evidence oracle | 272/272, release blocked | `logs/oracle-after-runrepo-record.txt` |
| historical validator self-check | 15 negative modes rejected | `logs/validator-historical-after-runrepo-record.txt` |
| current validator (`workspace0009`) | exit 0, launch_count 0, blocked | `logs/validator-current-after-runrepo-record.txt` |
| workspace extension admission + self-check | verified, negatives rejected | command exit 0 |
| independent probes | 288/288 verified, 0 failed | `logs/probes-after-runrepo-record.txt` + `.json` |
| CLI end-to-end | 9 expected exits 0, 2 expected rejections; editor `EDITOR_HEADLESS_OK` | `logs/cli-e2e-after-runrepo-record.txt` |

## 6. Representative workflows A–F

- **A** `research-tool-writer` — 2 model + 1 tool call, recorded replay matches.
- **B** `agent-loop-bounded` — two bounded iterations, one `SelectCaseChosen`
  per iteration, 4 model / 6 tool calls; stop branch reduces calls; route `9`
  fails closed.
- **C** `planner-executor-reviewer` — reviewer fails, one retry occurrence,
  HANDLE recovery closes the run successfully; failure pin preserved.
- **D** `foreach-agent-isolation` — three iterations, each worker output
  contains only its own item (`handled:alpha|alpha`, …), proving iteration
  locals do not leak.
- **E** `parallel-agents` — three branches keep three independent outputs; no
  value join is fabricated and no output node merges them.
- **F** two runs of one workflow with different inputs — separate run ids,
  disjoint projections, per-run journal history, `unknown_run` on cross-run
  access (`tests/representative_workflows.rs`, 7 tests including JSON
  round-trip).

## 7. Standing non-claims

- In-process store model only; stores are released at process exit.
- Cross-process checkpoint restore and cross-process memory are blocked; the
  run-record export is read-only evidence, not a restorable checkpoint.
- Parallel value join is not applied; only control join is supported.
- Simulated local components only — not a production agent platform and no
  model provider is reachable.
- `PlanCore::publishable` stays closed and release readiness stays
  `RELEASE_BLOCKED`.
