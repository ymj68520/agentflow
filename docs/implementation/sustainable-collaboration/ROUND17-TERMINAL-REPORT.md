# Round17 Terminal Report — Extensible Model / Provider / Tool Component Ecosystem

HEAD at start of work and at packaging: `af141eaa3b3c45cb7aad2b683792efc5c79cc327`.
Generation: workspace0019, publication `PENDING_FULL_REGRESSION`, reducer revision
`reference-reducer-closure@4`. No opcode, journal event, runtime command,
internal decision, HashV1 domain, formal ABI, AFIDL or golden was changed.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`. `RELEASE_READINESS=RELEASE_BLOCKED`.
`P49-B=NOT_AUTHORIZED`. No git commit/push/merge was performed. No new
dependency, no `unsafe`, no network, no real provider, no API key.

## 1. What was delivered

### P0-3 Unified model and tool extension contract (`crates/af-composition/src/extension.rs`, new)

* Explicit separation of Provider Definition, Model Definition, Tool
  Definition, Implementation, Profile, Component Instance, Invocation and
  Attempt. The reducer-owned facts are never fabricated.
* `ProviderDefinition` / `ModelDefinition` / `ProviderRegistry`: one provider
  offers several model contracts; every contract binds a live implementation
  by id/version/pin/digest, verified against the [`AdapterRegistry`] at
  registration. Only the `local-deterministic` provider kind is admitted; any
  other kind is refused with `provider_kind_rejected` (no networked kind
  exists even as a token).
* `ToolDefinition`: stable id/version, implementation pin+digest, typed
  parameter schema (`string` / `bool` / `int64` / `list` — the existing legal
  value kinds; no record type added), return schema with byte cap, capability
  tokens, side-effect classification (`pure` / `observable` / `exclusive`),
  request byte cap, and a canonical definition digest.
* `ModelTransport` + `DeterministicLocalTransport`: a real request/response
  adapter boundary (encode with input caps → policy → decode with output caps
  and error mapping). It is a test transport; the report never claims a real
  provider. `TransportModelAdapter` is a plain `ModelAdapter`, so a new model
  enters the runtime through registration only — case A proves no core
  handler dispatch, compiler or reducer change is involved.
* Illegal inputs are classified: unknown/duplicate/missing parameters, illegal
  value kinds, malformed segments, request and response limit violations.

### P0-3/P0-5/P0-6/P0-7 Handler contract rework (`crates/af-composition/src/adapter.rs`)

* **Invocation identity**: new length-prefixed `invocation_key` encoding
  replaces the unescaped `node#attempt` / `a|b|c` joins; ids containing `#`,
  `|` or `=` can no longer alias another attempt. The full completion
  fingerprint is attempt-key + request digest.
* **Attempt conflicts**: the same occurrence/node/attempt delivered with
  different resolved input content is now refused with the new pinned failure
  `agentflow.test.semantic@1/AdapterAttemptConflict`; exact re-delivery keeps
  the existing duplicate pin. A changed fingerprint can no longer slip a
  second invocation past the guard.
* **Full call correlation**: `AdapterCall` now carries run id, occurrence,
  composite invocation id, component, adapter id, implementation digest,
  kind, attempt, request digest, profile digest and the classified outcome.
  The agent runtime shares the call log with handlers (`attach_evidence`),
  so the rows stay readable after the handler is boxed into a driver;
  `agent.run.calls` exposes them per run.
* **Tool dispatch contracts**: direct tool nodes (plain argument string) and
  model-action-triggered tool nodes (`action=tool&...`) are distinguished.
  An empty tool name in an action envelope and an action envelope of the
  wrong kind are refused explicitly — neither silently falls back to the
  bound adapter. A tool node sealed with its own tool profile executes only
  its own bound implementation. Unknown tools outside a sealed catalog are
  refused (`adapter_capability_refused`).
* **Per-tool validation**: parameters are validated against the actual
  tool's definition *before* dispatch (refusals never reach the
  implementation and never consume budget); results are validated against
  the actual tool's definition or the node's own sealed tool profile. The
  previous "first model profile decides the return type" behavior is
  removed.
* **Result over-limit**: new classified fault `AdapterFault::OutputLimit`
  (`.../AdapterOutputLimit`). An over-limit result is rejected *after* the
  real execution; the executed call stays in the evidence log and in budget
  accounting.
* **Budget scope**: the handler-level `profile_tool_calls` counter is
  replaced by per-profile-digest scopes: actual model invocations and actual
  tool executions are keyed by the sealed profile digest. Several components
  referencing one profile share that scope explicitly; different profiles
  never share it. The model decision limit now sees actual executions, not
  proposed actions (proposals remain decision-log evidence). The profile's
  `model_budget` is enforced before invocation.

### P0-7 Profile sealing (`crates/af-composition/src/adapter_profile.rs`)

* `ProfileAdmission.tool_owner` maps each tool to its owning **profile
  digest** (the budget scope). Two *different* profiles claiming the same
  tool are refused at seal time (`profile_tool_catalog_conflict`) — catalogs
  can no longer silently cross-contaminate. The same profile referenced by
  several components is one explicit shared scope and stays legal.

### P0-8 Failure lifecycle

* Classified faults: Timeout, Cancelled, IllegalResponse, BadParameters,
  Unknown, Capability, AttemptConflict, OutputLimit — every variant maps to a
  stable pinned failure identity (unit-tested for the full table).
* Verified through the real runtime: model fault fail-closed termination,
  tool fault with retry driving genuinely new occurrences (distinct identity
  per retry), duplicate/conflict refusal, budget refusal terminating the run
  with full correlation, result rejection after real execution.
* Boundary (honest): `AdapterFault::Timeout`/`Cancelled` are deterministic
  configured semantics, not real async timeouts or mid-run cancellation; the
  InvocationHandler stays synchronous. HANDLE recovery for adapter fault pins
  is unavailable because the frozen fixture schema universe defines no
  `AdapterTimeout` schema — recovery through HANDLE stays claimed only for
  simulator pins (existing coverage).

### P1-9 Studio assembly

* New Session ops: `extension.model.register` (registers a deterministic
  local model through the transport path and offers it under a provider),
  `extension.provider.register/list`, `extension.tool.define/list`,
  `agent.run.calls`.
* New Studio panel "Adapter 生态 · Provider / Model / Tool / Profile"
  (`editor/index.html` + `editor/adapter_ecosystem.js`, added to the
  `af-bridge` asset allowlist): register model, define tool schema, create
  profile, copy profile to a new version, seal profile onto an instance,
  provider/tool/profile catalogs, and real call-fact observation. Only wired
  providers/models are displayed; no API key is ever requested.
* `create-agent` now binds every agent-role harness component to the
  registered implementation identity (`global.__studioModelAdapter`) instead
  of hard-coding `react-model`, and binds tool-role components to the
  `search` adapter.
* New dedicated browser scenario `headless-studio-round17-ecosystem.mjs`
  (19/19 checks, real Chrome pointer path): connect → register local model →
  define tool schema → create/copy profile → catalogs → canvas harness
  (dragged) → compile (definition digest) → seal profile → run a real
  collaboration (succeeded, `obs=search:found:tides`) → observe real adapter
  call facts (run id, occurrence, attempt, request digest, profile digest) →
  save → reopen.

### P1-10 Memory transaction closure

* `MemoryProposalBook::preview_accepted_snapshot` (pure) in
  `context_compose.rs`; `memory_proposal_resolve` now pre-validates the asset
  handle conflict against the exact would-be snapshot **before** the book
  mutates. A refused acceptance leaves no resolution record and no new
  snapshot version; retry acceptance onto a clean handle still works as a
  first acceptance; reject/duplicate idempotency is preserved. Proven by
  `memory_asset_conflict_leaves_no_partial_commit_and_retry_accepts` (old
  code would have burned the proposal into a `Duplicate`).
* Provider extension cannot bypass context sources/snapshot permissions: the
  extension layer only produces action envelopes on the frozen string ports;
  memory reads/proposals still flow through the trusted context contracts.

## 2. Verdicts

| Gate | Verdict | Basis |
| --- | --- | --- |
| EXTENSIBLE_ADAPTER_CONTRACT | TESTED | `extension.rs` contracts + case A: a new model (transport path) and a new test-local tool enter the real runtime via public registration only; registry immutability and pin/digest binding verified |
| PROVIDER_MODEL_CONFIGURATION | TESTED | Provider/model definitions with verified implementation bindings, budgets, byte limits, response/failure policy sealed into admissions; deterministic local provider + injectable test transport; no real provider claimed |
| TOOL_SCHEMA_AND_DISPATCH | TESTED | Typed tool definitions; per-tool param validation before dispatch and result validation after execution; direct vs dynamic contracts; empty tool / illegal action / unknown tool / duplicate / missing / illegal-type refusals all classified |
| INVOCATION_IDENTITY | TESTED | Length-prefixed composite keys; conflict + duplicate refusal; full correlation rows (run, occurrence, attempt, component, adapter, profile, request digest) observed across loops and retries |
| PROFILE_BUDGET_ISOLATION | TESTED | Per-profile-digest actual-call and actual-execution scopes; disjoint catalogs enforced at seal; shared-profile scope legal; model-budget refusal terminates with honest counting; proposed ≠ executed |
| ADAPTER_FAILURE_LIFECYCLE | PARTIAL | Classified faults, fail-closed termination, retry-as-new-occurrence, duplicate/conflict, over-limit, budget refusal verified; real async timeout/cancel and adapter-pin HANDLE recovery remain unavailable (no contract; fixture universe lacks the schema) — not claimed |
| VISUAL_ADAPTER_ASSEMBLY | TESTED | 19/19 new-scenario Chrome checks over the same-origin Studio with real backend records |
| MEMORY_TRANSACTION_INTEGRITY | TESTED | Asset-handle conflict leaves no partial commit; retry acceptance works; existing Round16 isolation filter re-verified green |
| END_TO_END_EXTENSION | TESTED | Rust cases A–G in `round17_extension.rs` (11/11) plus browser case H (19/19); all business execution through the existing Compiler, Admission, AgentRuntime, RunDriver and Reducer |
| TARGETED_ACCEPTANCE | TESTED | 30 targeted Rust commands + scoped fmt/clippy; every old target ran with an exact test-name filter |
| FULL_WORKSPACE_REGRESSION | NOT_RUN_BY_POLICY | per Round17 discipline |
| CROSS_PROCESS_SEMANTIC_REPLAY | BLOCKED | unchanged (in-process replay projections only) |
| RELEASE_READINESS | RELEASE_BLOCKED | unchanged |
| P49-B | NOT_AUTHORIZED | unchanged |

## 3. Execution evidence (`round17-logs/`)

* `round17-execution.json` — full command ledger: 32 passing commands,
  2 documented failing commands (initial clippy with 9 Round17 findings, all
  fixed and re-run clean; `round17-palette-profile-regression`, a pre-existing
  baseline failure verified by a hidden-panel experiment), plus superseded and
  supplementary entries with honest notes.
* New-target whole runs: `round17-extension` (11 tests), `round17-lib-unit`
  (62 lib tests including the new adapter/extension unit modules).
* 27 old-target commands with exact `--exact --test-threads=1` filters across
  `round14_profile_loop`, `round14_profile_module`, `round14_harness_cases`,
  `round14_loops`, `round14_while_chain`, `react_loop`, `round16_memory_isolation`,
  `round16_context_memory`, `studio_round12`, `round16_workbench_session` —
  all green, zero behavioral regressions from the contract rework.
* Browser: `round17-browser-scenario` (19/19 new checks) and
  `round17-palette-profile-regression` (affected old scenario; failures are
  pre-existing, see failing_notes).
* `round17-clippy-lib` / `round17-clippy-final`: `clippy --no-deps -D warnings`
  exit 0 for the lib and the new test target. A pre-existing lint in the
  untouched `round14_foreach_bounds.rs` was not edited or claimed clean.
  `round17-fmt`: `cargo fmt --all -- --check` exit 0.

Distinct Rust test results this round: **100** (62 lib unit + 11 new-target +
27 old-target filtered), all green on their first post-fix execution; first
executions of every new run are preserved verbatim including one initial
failure each for the extension tests, three Round17 case iterations and the
clippy pass (kept as honest failure evidence, not counted as passes).

## 4. Boundaries honored

* No workspace-wide or batched test sweep; no full spec-check sweep, Oracle
  re-run or 288-probe run; no workspace clippy beyond the scoped passes.
* No new dependency, no `unsafe`, no dynamic loading, no shell plug-ins, no
  external process, no network, no real provider, no API key, no fabricated
  token metering. The test transport is documented as a test transport.
* Studio stays 127.0.0.1 same-origin with token/Origin/path/size/timeout
  constraints; the new panel only posts existing session ops.
* workspace0019 artifacts preserved; no PUBLISHED deletion; no historical pin
  changed; reducer untouched (no revision change); formal contracts unchanged.
* No git commit/push/merge; no fwq access; no sudo/VM/MAC.
