# Module · Harness · Workbench Extension — Terminal Report

Scope: reusable workflow modules, user-defined agent harnesses, a unified
component registry, structured dataflow, authoring project management and the
visual workbench extension. All work is additive inside `af-composition` and
the static editor; the frozen 13-opcode surface, 22 journal events, 14 hash
domains, 11 runtime commands and 5 internal decisions are unchanged.

- HEAD baseline: `af141eaa3b3c45cb771254b2295013f6f509135d` (uncommitted
  extension tree; no git push, no merge, no `unsafe`).
- af-composition tests: **165 → 236 passing, 0 failed, 4 ignored**
  (71 new tests; 66 in nine new integration files plus inline unit tests).
- New source modules: `module.rs`, `harness_template.rs`, `registry.rs`,
  `project.rs`, `envelope.rs`; editor `modules.js`; new session ops and
  `af-compose` subcommands.
- Dependency change: none. `crates/af-composition/Cargo.toml` is untouched;
  only internal SHA-256 helpers (`af_durability::journal::internal_sha2`)
  back the new identity digests — no HashV1 domain is introduced.

## Formal generation rotation (post-completion gate)

Generation **eev-gen-workspace0011** is published through the real
`af_audit_runtime::EvidencePublisher` (not hand-written artifacts):

- `CURRENT_GENERATION_ID` rotated in
  `crates/af-spec/src/runtime_evidence_epoch_publication/admission.rs`;
  acceptance identity `workspace-extension-0011`; `CURRENT_INPUTS` extended
  from 146 to **164 entries** (five new source modules, nine new test files,
  two new example artifacts, `editor/modules.js`, this report), zero missing
  or duplicate paths.
- `tools/workspace-extension-admission.py` rotated; the historical
  `eev-gen-final0001` lock pin and all extension archives are preserved
  unchanged.
- `workspace-extension-admission.json` names workspace0011 as current and
  adds workspace0010 to `preserved_generations` (no published generation was
  deleted or overwritten).
- Published artifacts in
  `runs/eev-gen-workspace0011.published/` (generation, input manifest with
  164 entries, empty ledger/binding sidecar consistent with the
  workspace-extension scope, manifest, `PUBLISHED` status); source-tree
  identity `be3ed066…e9ece`, `RELEASE_BLOCKED`, local-claim only.
- Gate evidence: `current_generation_matches_live_inputs` passes;
  `workspace-extension-admission.py --self-check` rejects all six negative
  modes and reports `workspace extension admission verified`; the 272-case
  publication oracle reports `272/272, failed 0`; the publication validator
  accepts workspace0011 and its `--self-check` still rejects 15 negatives on
  the historical generation.

## Verdicts

### 1. WORKFLOW_MODULE_SYSTEM — TESTED

An INTERNAL/NON-WIRE module format
(`agentflow.module.experimental` v1) with typed inputs/outputs, parameters,
capabilities, content digests and versioned definitions. Deterministic
authoring expansion lowers modules onto the existing opcode set; no new
opcode is reachable.

- Encapsulation, multi-instance identity, parameter binding, nested modules
  (depth cap 8), module-to-module data edges, and sequence-of-sequence
  flattening (associative, reducer semantics preserved).
- Fail-closed negatives: recursion/cycle, digest substitution
  (`module_version_replaced`), type/port mismatch, duplicate boundary
  producers, expansion size/depth caps, unsafe file names.
- Stable provenance maps every flattened node to
  `module@version → origin node → instance path`; joinable to run
  invocations and occurrences.
- Evidence: `tests/workflow_modules.rs` (14),
  `tests/module_document_e2e.rs` (8), CLI `af-compose module …`,
  `examples/modules/`, `examples/module-research-writer.workflow.json`.

### 2. USER_DEFINED_HARNESS — TESTED

`HarnessBuilder` assembles the thirteen minimal components (Input, Output,
Model, Tool, Prompt, Context, Parse, Validate, Decision, Loop, Retry,
Recovery, Stop) over existing kinds. Four named templates are *generated*
from configuration, and the builder itself is the fifth, user-assembled
harness — there are no pre-written fixture graphs.

- Templates: bounded ReAct, Plan→Execute→Review (retry + HANDLE recovery),
  Generate→Critique→Refine, Router→Specialist.
- Real model decisions: structured envelopes drive reducer-evaluated SELECT
  latches; observations re-enter through the context port; after a Final
  latch no later business component is reachable.
- Harnesses can themselves be sealed as reusable modules (`as_module`).
- Evidence: `tests/harness_templates.rs` (11),
  `af-compose harness-template`, session op `harness.instantiate`.

### 3. GENERIC_AGENT_LOOP — TESTED

The loop remains compile-time bounded unrolling
(`COMPILE_TIME_BOUNDED_UNROLLING`): round count is user configuration
(1..=16) with stable `model{n}`/`decide{n}` identities, an explicit size cap
and early-stop SELECT latches so unselected rounds make zero handler calls.
A native dynamic `while` is not in the frozen opcode set and was deliberately
not invented; the audit is documented in `harness_template.rs`. Over-budget
runs terminate at the fail-closed limit stop (scenario B/H).

### 4. COMPONENT_REGISTRY — TESTED

Definition, implementation, contract pin, per-instance configuration and
execution binding are five separable identities. Versions are immutable
(silent implementation swap under the same id@version is refused), a sealed
`registry_digest` field on the document fails admission on post-compile
substitution (`assembly_substituted`), and config is validated against a
declared schema. Evidence: `tests/component_registry.rs` (6),
`af-compose registry`, session op `registry.snapshot`.

### 5. STRUCTURED_DATAFLOW — TESTED

- Typed `Envelope` parser with total classification and strict field access
  (`envelope.rs`); the historical parser ordinal mapping is preserved
  byte-for-byte (delegated, not reimplemented).
- Two deterministic simulator behaviors: `prompt` (literal `{in}`/`{context}`
  substitution only, no evaluation) and `context_window` (bounded transcript
  cropping, malformed size fails closed).
- Six-scope taxonomy exercised end to end: run input, invocation input,
  module local (namespaced promoted parameters), loop carry, session context,
  experimental memory. Evidence: `tests/structured_dataflow.rs` (6).
- PARALLEL value join remains BLOCKED; no unbacked cross-scope value is
  fabricated.

### 6. MODULE_SCOPE_ISOLATION — TESTED (dedicated verdict)

Isolation is independently verified, not inferred from passing runs:

- **Multi-instance value isolation**: two instances of one module receive
  disjoint flattened ids (`i1__writer` vs `i2__writer`), independent
  parameters (default `brief` vs bound `long`) and independent bound outputs
  in the same run (`tests/workflow_modules.rs`,
  `tests/module_document_e2e.rs`).
- **Run/repository isolation**: separate runs of the same module workflow
  produce distinct run ids, distinct live projections and independent
  handler journals; recorded replay is handler-free
  (`tests/module_document_e2e.rs`, `tests/replay_audit.rs`, scenario F).
- **FOREACH iteration isolation**: a module inside a FOREACH body is invoked
  once per item with distinct occurrence paths and distinct outputs
  (`tests/e2e_scenarios.rs` scenario E).
- **Control-scope enforcement**: loop locals cannot escape their body
  (`loop_local_escape` remains rejected), module boundary inputs reject
  duplicate producers, and cross-module references require declared ports —
  all fail closed in the expansion negatives.
- **Identity separation**: provenance joins every flattened node back to
  `module@version → origin node → instance path`; occurrence highlighting
  never guesses by name.

### 7. PROJECT_MANAGEMENT — TESTED

`AuthoringProject` manages workflows, modules, immutable versioned snapshots
and bundle import/export under a controlled directory. Path-escape, over-size
and unknown-component references fail at save time; every artifact is parsed
before it is written. The authoring tree can never contain run records,
journals or checkpoints — the runtime store stays in process and is reached
only through `RunRepository`. Evidence: `tests/project_workspace.rs` (6),
`af-compose project …`.

### 8. VISUAL_AUTHORING — TESTED (headless; no real browser available)

`editor/modules.js` adds pure, DOM-free primitives: undo/redo history,
selection encapsulation with typed boundary ports, module instance
management and occurrence highlighting. The UI gains a module library,
harness template instantiation, encapsulation and undo/redo controls.
`headless-check.mjs` drives the real VM, the real `af-compose` binary and a
real `af-bridge` subprocess: encapsulation → authoritative `module.seal` →
loopback validation → `module.expand`/`registry.snapshot`/
`harness.instantiate` over HTTP, plus the existing token/Origin/size guards.
An interactive drag-and-drop browser run is not claimed (no browser in this
environment); all state and HTTP paths are covered headlessly.

### 9. EXECUTION_REPLAY — TESTED

Module and harness-expanded plans preserve live/full replay projection
equality, handler-free recorded replay (0 handler calls), stable plan
identities across parse/expansion, and replay-bundle verification with zero
dispatch or permits. The cross-process semantic-replay contract remains
honestly marked `SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED`.
Evidence: `tests/replay_audit.rs` (4).

### 10. FORMAL_EVIDENCE_EPOCH — TESTED

Generation `eev-gen-workspace0011` is formally published and every gate is
green against the live extension tree:

- Rust admission `current_generation_matches_live_inputs`: passes (4/4
  admission tests, including the three historical negative checks).
- `workspace-extension-admission.py` live check and `--self-check` (six
  negatives rejected): pass.
- 272-case evidence-epoch publication oracle: 272/272, 0 failed,
  `RELEASE_BLOCKED`; publication validator accepts workspace0011 and its
  historical self-check rejects all 15 negative modes.
- `spec-check check`: 0 cross-reference errors, 775 active ABI assignments,
  531 covered normative rules, no retired/reserved drift.
- All prior generations (final0001, canonical01, workspace0002…0010) remain
  on disk and unmodified; the historical lock archive retains its pinned
  SHA-256 and the live Cargo.lock differs only by the admitted
  `af-composition` path package.
- Workspace ledger/sidecar for the extension generation remain empty and
  honestly scoped (`launch_count=0`, local consistency claim only); no
  ledger execution binding is claimed for file hashes.

### 11. RELEASE_READINESS — RELEASE_BLOCKED (unchanged)

The publish gate stays closed: local simulators only (no provider, no
network business calls, no shell/script execution), cross-process semantic
replay is blocked, and every published generation records
`release_readiness=RELEASE_BLOCKED`. The epoch rotation above completes the
local evidence publication but opens no release surface.

## Frozen-surface and engineering evidence (final acceptance, mandated flags)

All commands use the exact flags from the objective's final-acceptance
section. Raw logs are stored under
`docs/implementation/evidence/evidence-epoch-logs/acceptance/workspace0011/`.

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --locked --offline -j 1 --workspace --all-targets
  --all-features -- -D warnings`: exit 0, zero warnings across every crate.
- `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace
  --no-fail-fast`: **3142 passed, 0 failed, 4 ignored**, exit 0. The nine
  new composition test binaries (module expansion, module e2e, harness
  templates, component registry, structured dataflow, project workspace,
  replay audit, scenarios A–H and stdio session modules) all run inside this
  sweep. An earlier staging run recorded one expected
  `current_generation_matches_live_inputs` drift while this report was still
  being edited; the final re-publication below binds the stabilized tree and
  removes that failure.
- `cargo build --locked --offline -j 1 --release -p af-audit-runtime -p
  af-composition`: exit 0 (release artifacts produced).
- Dynamic `spec-check check`: 0 cross-reference errors, 775 active ABI
  assignments, 531 normative rules covered (1 intentionally uncovered), 17
  AFIDL modules.
- Specialized gate sweep: 40 entries plus the aggregate contract; after
  re-publication every gate passes (the interim publication-closure drift
  is resolved).
- Oracle: `evidence-epoch-publication-oracle.py` reports 272/272, 0 failed,
  `RELEASE_BLOCKED`; publication validator accepts workspace0011 and its
  historical `--self-check` rejects all 15 negatives.
- Probe: `verify-independent.py` reports 288/288 independently verified,
  0 failed, 0 environment failures (report
  `p35-logs/release-probe-independent-workspace0011.json`); probe
  self-check detects neutralization; legacy `verify.sh` release-surface
  probe PASS.
- Extension admission: live check and `--self-check` (six negatives) pass
  against workspace0011 after re-publication; historical
  `eev-gen-final0001` lock pin and all archives remain byte-identical.
- Historical compatibility: all 12 published generations preserved; 1017
  conformance JSON inputs and golden suites remain covered by spec-check;
  no historical Expected/Golden was edited.
- No `unsafe`, no new external dependency, no opcode/HashV1/journal/runtime
  command change, no commit/push/merge.
- Bridge constraints intact: loopback bind, bearer/Origin auth, 1 MiB cap,
  fixed path set, explicit shutdown (covered by `tests/bridge_http.rs` and
  the editor headless flow).

## Final re-publication procedure

Because this report is itself a bound input of the generation, the staging
publications were replaced as source, test and document artifacts
stabilized. The definitive sequence was: finish all code and tests →
remove the interim `eev-gen-workspace0011.published` directory (created in
the same session and never referenced by an external ledger) → re-run the
authoritative `EvidencePublisher` through the admission test → verify the
164-input source-tree identity against the live files. No preserved or
historical generation was touched; the final directory is the only
workspace0011 publication on disk and its identity matches the stabilized
tree. After this publication no bound input was edited again.
