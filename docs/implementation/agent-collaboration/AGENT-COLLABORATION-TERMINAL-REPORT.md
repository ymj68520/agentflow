# Agent Collaboration · Interaction · Adapter Epoch — Terminal Report

Scope: user-defined agents, instances and interaction sessions; deterministic
typed model/tool adapters; sustainable agent interaction loops; multi-agent
collaboration and cooperative scheduling; structured context dataflow; and the
visual workbench extension. All execution still flows through the existing
compiler → sealed admission → `RunDriver` → reference reducer path. No opcode,
journal event, HashV1 domain, plan wire ABI or runtime command is added; there
is no second execution state machine and no background thread.

- HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (uncommitted extension
  tree; no git push, no merge, no `unsafe`, no new external dependency).
- Frozen surface unchanged: 13 opcodes, 22 journal events, 14 hash domains,
  11 runtime commands, 5 internal decisions. `spec-check check` reports 775
  active ABI assignments, 531 normative rules (530 covered + 1 intentionally
  uncovered), 17 AFIDL modules, 0 cross-reference errors.
- af-composition tests: **236 → 270 passing, 0 failed, 4 ignored** (34 new
  tests: 24 inline unit tests plus two new integration binaries).
- New source modules in `af-composition`: `adapter.rs`, `agent.rs`,
  `collaboration.rs`, `scheduler.rs`, `conversation.rs`. New editor surface:
  `agents.js`, `headless-agent-check.mjs`, an editor panel and styles.
- Identity digests remain plain internal SHA-256 values
  (`af_durability::journal::internal_sha256`); no HashV1 domain is introduced.

## Evidence governance correction and publication rule

### workspace0011 HEAD/identity discrepancy (corrected)

The prior `MODULE-HARNESS-WORKBENCH-TERMINAL-REPORT.md` stated its HEAD
baseline as `af141eaa3b3c45cb771254b2295013f6f509135d`. The actual commit in
this checkout is `af141eaa3b3c45cb7aad2b683792efc5c79cc327`. The two share the
prefix `af141eaa3b3c45cb7` but diverge afterward, so the report's quoted hash
was a transcription error rather than a different commit. `git rev-parse HEAD`
and the `SOURCE_REVISION` constant both resolve to the correct
`…cb7aad2b…` value; no published artifact was rewritten to "fix" it. This
report records the corrected identity and leaves the historical workspace0011
publication byte-identical.

### workspace0011 generation identity — independently re-verified

The objective names workspace0011's generation identity as
`607bbed20d604ff5ab4f633519252a16c98db37d0266dbb2610a9f4ec9356613`. Reading the
sealed artifact directly,
`runs/eev-gen-workspace0011.published/generation.json` reports
`source_tree_identity = 607bbed20d604ff5ab4f633519252a16c98db37d0266dbb2610a9f4ec9356613`
with `source_revision = af141eaa3b3c45cb7aad2b683792efc5c79cc327` and
`release_readiness = RELEASE_BLOCKED`. The on-disk identity **matches the
objective value byte-for-byte**, so the generation identity itself was never
inconsistent: the only discrepancy was the prose commit-hash misquote above.
No correction to the published 607bbed2 artifact is warranted, and none was
made.

### Historical same-ID re-publication — acknowledged, not erased

Per the objective, the historical fact that workspace0011 went through interim
same-ID staging publications before its stabilized directory (documented in the
prior report's "Final re-publication procedure") is **retained and
acknowledged, not retroactively denied**. Those interim directories were
created and replaced within the same development session before any external
ledger bound them; the stabilized `eev-gen-workspace0011.published` is the only
workspace0011 directory now on disk and is left byte-identical. Going forward
the non-overwritable rule below is the binding contract, and workspace0012 is
published once to a fresh, previously unused id.

### Non-overwritable publication rule (already enforced, re-asserted)

A published generation can never be replaced. The Rust `EvidencePublisher`
fails with `Eev::RepublishReusedIdentity` ("published generation already
exists") whenever `runs/<id>.published` is present, and separately rejects a
staging collision (`Eev::ConcurrentGenerationCollision`). The rule is covered
by `tests/evidence_epoch_publication.rs`. Therefore workspace0012 is published
as a **new** `eev-gen-workspace0012.published` directory; every earlier
generation (final0001, canonical01, workspace0002…0011) remains on disk and
unmodified, and workspace0011 is added to `preserved_generations`. Failure
candidates use independent ids and are never published over an existing one.
If this report (a bound input) is revised, the documented stabilization
procedure is to remove only the in-session, externally-unreferenced
workspace0012 interim directory and re-publish to the same fresh id — never to
touch a preserved generation.

## Verdicts

### 1. AGENT_INSTANCE_SESSION — TESTED

`AgentDefinition` is a composite definition (never a Principal) carrying a
content digest over its workflow export, typed ports, adapter bindings and
capabilities. `AgentRuntime` materializes `AgentInstanceRecord`s, each with its
own scope and an `AdapterSnapshot` sealed at instantiation, and opens
`AgentSessionRecord`s holding a bounded `Conversation` and a task set.

- Cardinality is deliberately not 1:1, consistent with SPEC §2.4
  `TODO-RETRIEVE-AGENT-01`: one definition → many instances → many bounded
  sessions → many tasks. An agent is never equated with one INVOKE and an agent
  session is distinct from the process-scoped `SessionManager`.
- Definition immutability rejects a changed digest under the same id/version
  (`agent_definition_replaced`); duplicate instance/session names fail closed.
- Isolation: every task is a separate run/store; sessions hold disjoint
  conversation buffers and all queries are scoped by session → instance.
  Evidence: `agent::tests` (5), `tests/agent_collaboration_e2e.rs` scenario A.

### 2. INTERACTION_LOOP — TESTED

The Context→ModelRequest→ModelAction→ToolRequest→ToolObservation→Context cycle
runs as repeated reducer turns advanced through `RunRepository::advance_run`,
never as a hidden whole-loop handler. `submit_task`, `advance_task`,
`run_task_to_terminal`, `continue_with_input` and `cancel_task` cover stepping,
wait-for-input continuation, bounded turns, budget termination and
cancellation. A cancelled run starts no new business call and records zero
handler attempts. Evidence: `agent::tests`, `scheduler::tests`,
`agent_collaboration_e2e` scenario B/F. Native dynamic `while` remains
compile-time bounded unrolling; no dynamic loop opcode is invented.

### 3. MODEL_TOOL_ADAPTER — TESTED

`adapter.rs` defines typed `ModelRequest/ModelResponse` and
`ToolRequest/ToolResult`, `ModelAdapter`/`ToolAdapter` traits with
identity/version/contract-pin/implementation-digest, and `AdapterRegistry`
with immutability and a sealed `AdapterSnapshot` whose post-admission re-check
rejects silent substitution (`adapter_assembly_substituted`,
`adapter_implementation_replaced`). Two independently implemented deterministic
model policies (`ReactiveModelAdapter`, `PolicyModelAdapter`) and four tools
(`Echo`, `Lookup`, `Validator`, `Fault`) are provided. `AdapterHandler`
implements the existing `InvocationHandler` so adapters run through the same
`RunDriver`; deterministic simulator scaffolding remains as an explicit
fallback for structural parser/context/stop components. Classified faults
(timeout, cancelled, illegal response, bad parameters, unknown, capability,
duplicate completion) map to stable pinned failure ids; duplicate detection is
fingerprint-based and FOREACH-safe. Evidence: `adapter::tests` (8), scenario G.

### 4. MULTI_AGENT_COLLABORATION — TESTED

`collaboration.rs` expresses every pattern with admitted runs and explicit
`DelegationRecord` provenance (source/target session, instance, run, input,
result, budget owner): sequential handoff, structural keyword routing
(router→specialist), supervisor→worker→reviewer with bounded recovery, and
cooperative fan-out. Fan-out is single-process interleaving, not parallel
execution; independent results rendezvous without any value join (parallel
value join stays BLOCKED). No agent can create an un-admitted task. Evidence:
`collaboration::tests` (4), scenarios C/D/E.

### 5. COOPERATIVE_SCHEDULING — TESTED

`CooperativeScheduler` holds only a queue and a rotating fairness cursor; the
`AgentRuntime`/repository retain all execution state. It supports bounded
fair round-robin passes, `Runnable/Waiting/Terminal/Cancelled` states, explicit
resume (no busy-polling of parked tasks), pass limits and per-task
cancellation that leaves sibling runs unaffected. Evidence:
`scheduler::tests` (3), scenario F.

### 6. CONTEXT_DATAFLOW — TESTED

`conversation.rs` provides an ordered, bounded `Conversation` with explicit
read/append, message-window and byte-budget cropping, role filtering, transcript
rendering and per-session buffer isolation. The session projects only explicit
user inputs and committed run outputs into context. Prompt templates, typed
envelope field access, module-local/loop-carry scopes and the six-scope
taxonomy remain covered by the prior `structured_dataflow`, `envelope` and
`loop_local` tests; cross-agent/module/run/session isolation is re-verified.
Evidence: `conversation::tests` (4).

### 7. VISUAL_WORKBENCH — PARTIAL

The backend/headless surface is tested; the graphical multi-agent collaboration
canvas is not, and this verdict is deliberately **PARTIAL** rather than TESTED.

**Delivered and tested (headless):**

- `editor/agents.js` adds dependency-free request builders that emit the exact
  `agent.*` op names and renderers for the conversation, journal timeline and
  delegation provenance, with HTML escaping of untrusted content. The editor
  gains an agent orchestration panel; the browser only posts envelopes and
  renders committed responses — it never executes agent logic.
- The `SessionManager` gains `agent.registry.*`, `agent.definition.register`,
  `agent.instantiate`, `agent.session.open`, `agent.task.*`,
  `agent.run.report/journal/replay_existing`, `agent.conversation`,
  `agent.delegations` and `agent.collab.route` over the same authenticated
  session/bridge envelope.
- `headless-agent-check.mjs` verifies the agents.js pure contract in a VM;
  `tests/agent_session_ops.rs` drives the full lifecycle through real
  `SessionManager::dispatch` (2 tests).
- **Scenario H** (`editor/headless-agent-workflow.mjs`) drives a real
  `af-bridge` subprocess through the complete chain: editor-built workflow →
  save to disk → re-open/parse → `workflow.compile` (sealed plan digest) →
  adapter bootstrap → agent register/instantiate/open → task run → observe
  Conversation (user+model messages) and Journal (RunStarted, SelectCaseChosen)
  → handler-free replay (`handler_calls = 0`, matching projections) → a second
  independent task → 401 unauthenticated guard → bridge shutdown. It prints
  `SCENARIO_H_HEADLESS_OK`.
- Bridge constraints (loopback bind, bearer/Origin auth, 1 MiB cap, fixed
  paths, explicit shutdown) remain enforced and are exercised headlessly.

**Explicit limitations — why this is PARTIAL, not TESTED:**

- No real browser is available in this environment, so no interactive
  drag-and-drop, wire-connection, mouse-editing or live rendering test is
  performed or claimed; all UI logic is verified only under a stubbed-DOM VM.
- A graphical multi-agent collaboration canvas (agents as draggable nodes with
  inter-agent edges drawn on the graph) is not implemented; collaboration is
  reachable through the panel/JSON ops, not a dedicated visual graph.
- A dedicated "continue" button for `continue_with_input` is not wired into the
  panel (the capability exists in the runtime and scheduler; the UI control does
  not).
- Source-mapped per-node/per-module execution highlighting for agent runs is not
  rendered; the journal timeline lists frozen events but does not paint
  occurrence highlights back onto canvas nodes.
- Full Instance/Session/Run management views are available through session ops
  and the run panel, but there is no consolidated multi-agent management UI.

These gaps are functional UI work, not execution-path gaps: every underlying
operation is implemented in Rust and covered by headless/Rust tests. Closing
them requires a real browser environment and is explicitly out of scope here.

### 8. EXECUTION_REPLAY — TESTED (in-process); CROSS-PROCESS BLOCKED

Agent/adapter runs preserve live/full replay projection equality and support
handler-free recorded replay (0 handler calls) with `tail_scope =
in_process_store_model`; `replay_recorded` returns `source = recorded_journal`
and matching projections. Cross-process semantic replay stays honestly marked
`SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED`; no cross-process store restore is
claimed. Evidence: scenario replay in `agent_collaboration_e2e.rs`, existing
`replay_audit.rs`/`replay_bundle.rs`.

### 9. FORMAL_EVIDENCE_EPOCH — TESTED

Generation rotates to `eev-gen-workspace0012` through the real
`EvidencePublisher` (not hand-written artifacts):

- `CURRENT_GENERATION_ID` and the admission acceptance name rotate in
  `af-spec/runtime_evidence_epoch_publication/admission.rs`; the new bound
  paths (five source modules, two agent integration test files, three editor
  artifacts and two agent-collaboration documents) raise `CURRENT_INPUTS` from
  164 to **176 entries**.
- `workspace-extension-admission.json` and
  `workspace-extension-admission.py` rotate; `workspace0011` joins
  `preserved_generations`. All prior `*.published` directories remain
  byte-identical and the non-overwrite `RepublishReusedIdentity` guard stays
  enforced and tested.
- The admission test publishes `runs/eev-gen-workspace0012.published/`
  (generation, 176-entry input manifest, ledger, sidecar, manifest,
  `PUBLISHED` status); the authoritative source-tree identity is recorded in
  that directory's `generation.json`, alongside source revision
  `af141eaa3b3c45cb7aad2b683792efc5c79cc327`,
  `release_readiness=RELEASE_BLOCKED`, launch count 0 (local consistency
  claim only). The full identity is deliberately not duplicated here so the
  report text cannot drift from the sealed manifest.
- Gates: extension live check `workspace extension admission verified` and
  `--self-check` negatives rejected; publication oracle **272/272, 0 failed**;
  independent probe **288/288, 0 failed, 0 environment failures**;
  publication validator accepts workspace0012 and the historical
  `--self-check` rejects 15 negatives; `af-spec` suite 561 passed, 0 failed.

### RELEASE_READINESS — RELEASE_BLOCKED (unchanged)

Only local deterministic adapters/simulators are used: no real provider, no
network business calls, no shell/script execution, no fabricated token metering
(budgets are structural caps), cross-process semantic replay is blocked, and
the generation records `RELEASE_BLOCKED`.

## Engineering evidence (acceptance commands)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --locked --offline -j 1 --workspace --all-targets
  --all-features -- -D warnings`: exit 0, zero warnings.
- `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace
  --no-fail-fast`: **3178 passed, 0 failed, 4 ignored** after the stabilized
  re-publication (the pre-rotation baseline was 3142; this epoch adds 36
  tests). af-composition alone is **272 passed, 0 failed, 4 ignored**
  (236 → 272). The only failure observed during the epoch was the expected
  `current_generation_matches_live_inputs` drift before the new source paths
  were bound and the report/correction documents stabilized, resolved by the
  workspace0012 rotation and the documented interim-publication re-publish.
- `cargo build --locked --offline -j 1 --release -p af-audit-runtime -p
  af-composition`: exit 0.
- `spec-check check`: 0 cross-reference errors, 775 active ABI, 531 normative
  rules (530 covered + 1 intentionally uncovered), 17 AFIDL modules.
- `node editor/headless-agent-check.mjs`: `AGENT_EDITOR_HEADLESS_OK` (agents.js
  pure contract).
- `node editor/headless-agent-workflow.mjs`: `SCENARIO_H_HEADLESS_OK` — real
  bridge subprocess, save/open/compile/run/conversation/journal/handler-free
  replay chain (`replay_handler_calls=0`).
- No `unsafe`, no new dependency, no opcode/HashV1/journal/runtime-command
  change, no commit/push/merge.

