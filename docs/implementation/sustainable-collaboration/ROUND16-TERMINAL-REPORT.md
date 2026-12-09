# Round 16 terminal report

Development tree only. `workspace0019` and all historical artifacts are retained. The development tree remains `PENDING_FULL_REGRESSION`; no formal generation is published.

- HEAD baseline: `af141eaa3b3c45cb7aad2b683792efc5c79cc327`
- Reducer: `reference-reducer-closure@4` (unchanged)
- `FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
- `RELEASE_READINESS=RELEASE_BLOCKED`
- `P49-B=NOT_AUTHORIZED`
- Cross-process semantic replay: `BLOCKED`
- No commit, push, merge, new dependency, `unsafe`, external provider, external network, VM, sudo, or fwq access.

## Verdicts

| Gate | Status | Scope / evidence |
|---|---|---|
| CONTEXT_PROVENANCE | TESTED | Execution-owned Session admission, exact delegation target, factual per-message source/role/session#seq, run/occurrence/output traces, included and omitted source identities. Declared labels are not ownership proof. |
| COLLABORATION_CONTEXT_ISOLATION | TESTED | One Agent Instance participates in two collaborations; each reads only its own owned Conversation/task results. Old unowned Session and foreign references are refused or omitted. |
| CONTEXT_ENCODING_INTEGRITY | TESTED | AFCTX1 canonical JSON round-trip, plain `src=` data, Unicode/newline/delimiter/percent text, duplicate/unknown/noncanonical/oversize refusal, strict config/pair handling, independent body/encoded/request byte observations. |
| MEMORY_SNAPSHOT_IDENTITY | TESTED | AFMEM1 binds stable snapshot id, source, version, scope, capacity, encoding, content digest and full identity digest. Metadata/content replacement, duplicate headers, wrong scope and same-id/version conflict are refused. |
| MEMORY_PROPOSAL_LIFECYCLE | TESTED | AFPROP1 actual Run/occurrence binding, explicit accept/reject, stale/conflicting/duplicate resolution behavior, new immutable version, later re-admitted Run, old Run/Replay unchanged. |
| TYPED_WHILE_GUARD | TESTED | Existing `StateExpr` lowers only to existing canonical Constant/ValueSlot/Equals/Not/And/Or. String/bool/int64 Carry, initial false, pure bool update, real Observation termination, type errors, cap, cancel, nested loops. |
| NESTED_ITERATION_ACCOUNTING | TESTED | New `entered_loop_iterations` uses full Loop Occurrence + index from committed Reducer facts. `POST_HOC_OBSERVATION`; legacy `loop_iterations` is unchanged and no pre-dispatch gate is claimed. |
| INTERACTION_COMPOSITION | TESTED | AFINT1 pending requests, actual Session/Run/occurrence binding, typed answers, explicit approve/reject, cancellation and one-shot Followup into a new immutable-input Run. Same-run input remains blocked. |
| VISUAL_CONTEXT_MEMORY | TESTED | Same-origin workbench plus one real Chrome scene: mouse drag/connect, keyboard edit, run, Proposal view/accept, new Snapshot, new collaboration/Run and changed Model input. |
| CONTEXT_REPLAY_BINDING | TESTED | In-process `in_process_store_model` live/replay equality, old binding retention and prepared-input immutability. This does not unblock cross-process replay. |
| TARGETED_ACCEPTANCE | TESTED | 35 distinct Rust tests and 27 real Chrome assertions. Only new targets and exact affected old filters. No workspace/spec/oracle/probe sweep. |

## 1. Trusted provenance and isolation

`OrchestrationInstance::project_visible_handoff` no longer scans every Session belonging to a bound Agent Instance. Candidates must satisfy the execution's existing `owns_session` relation. The current target is excluded by Session id, not by excluding a whole Agent Instance.

Delegation now has an internal exact-target-session submission path. It verifies target instance ownership and `SessionState::Open`, then uses the normal task admission path. The existing public delegation API and record schema remain intact.

When `context_visibility` is declared, missing agent roles and missing role coverage fail closed during document validation and remain guarded at runtime. Explicit handoff text is `RunInput` only. It is not simultaneously labelled `ToolObservation`. Conversation candidates are individual messages with their real role and stable `session#seq` references.

The derived `child_submitted` observation stores `included_sources` and `omitted_sources`. Omitted bodies are not copied into the event and no Journal event is added.

Evidence: `round16_provenance` first run, 5/5 passed, exit 0, 20.163 seconds wall time as recorded in `provenance.meta` (20,163 ms). Two directly affected Round15 isolation filters also passed after strengthening their expectations: unowned private Sessions are excluded even for supervisors.

## 2. AFCTX1 encoding and limits

AFCTX1 is an internal, versioned, canonical JSON envelope. It is not a formal Value or wire ABI. Only the exact AFCTX1 marker enters envelope parsing; ordinary text containing `src=` remains one segment of the declared default source. Legacy percent/tag text is not silently reinterpreted. Percent signs and Unicode after `%` are data, so the old UTF-8 byte-slicing panic path is gone.

The parser enforces exact fields, source vocabulary, nonempty typed references, canonical re-encoding, byte and segment bounds. Duplicate/unknown/noncanonical JSON is rejected. Behavior configuration rejects duplicates, empty keys/fragments and unknown fields. `k=v` pairs reject empty/duplicate keys and excessive counts.

`ContextBinding` retains both included and omitted source identities. It reports:

- `body_bytes`: retained payload bytes;
- `encoded_bytes`: final AFCTX1 UTF-8 bytes;
- `budget_scope=BODY_AND_AFCTX1_BYTES_NOT_FULL_MODEL_REQUEST`.

`ModelRequestBytes` separately measures actual internal request fields. The existing `context_bytes` pre-dispatch budget means visible input-port bytes, not body bytes and not a full ModelRequest cap. Body and encoded trimming obey the declared DropOldest/Fail policy.

`context_window` understands AFCTX1 without splitting its JSON at `|`; legacy plain-text window behavior remains.

## 3. AFMEM1 full Snapshot identity

The content digest is a length-prefixed digest of sorted key/value entries. The full identity additionally binds:

- stable `snapshot_id` for one source/scope asset family;
- source, exact version and authorized scope;
- capacity and `AFMEM1` encoding version;
- content digest and the resulting full `identity_digest`.

Keys and values containing newline, `=`, `:`, delimiters, percent text and Unicode round-trip through JSON without forging additional entries. Legacy unversioned snapshots receive `memory_snapshot_encoding_rejected`.

Trusted `memory_read` and `memory_propose` require both authorized scope and the full identity digest sealed into component configuration. Omitting scope no longer admits arbitrary scopes. Run preparation and component admission retain their private copies; changing authoring assets later cannot change an admitted Run.

`MemoryProposalBook::register_snapshot` rejects same snapshot id/version with a different full identity. Accepted versions remain explicit authoring assets; there is no persistent runtime Memory Store.

## 4. Proposal user lifecycle

AFPROP1 output is always unaccepted. Parsing rejects `accepted=true`. A trusted proposal is bound from an actual reducer `BoundOutput` or explicitly read-only `InvocationObservation`, including Run id and occurrence.

`MemoryProposalBook` implements:

- explicit user `Accept` or `Reject`;
- exact old target identity and scope checks;
- an exact distinct `next_version`;
- accepted immutable Snapshot creation;
- stale target and same-id/version content conflict refusal;
- idempotent duplicate decisions without another version transition;
- rejection without Memory change and no rejected-to-accepted transition.

The complete Rust case runs alpha-first, emits and binds a real Proposal, accepts version 2 beta-first, explicitly recompiles/re-admits a later Run and observes a different Model decision. The old Run and Replay retain alpha-first. Another case prepares a Run, changes assets, then verifies the prepared Run still reads alpha-first.

Output ownership was not weakened. A root single-leaf Proposal uses the existing legal `WorkflowOutputDecl`, with equal live/Replay values (`root-proposal-output.stdout`). A Proposal nested in a Sequence still uses the explicitly read-only output/invocation binding; the previous `outside_owner_boundary` behavior remains.

## 5. Typed native While and exact iteration observation

The optional experimental Guard reuses the existing closed `StateExpr`; no new formal expression type or Reducer evaluator was added. It supports only operations already present in Canonical IR. Field/index, list Guard literals, mixed-type equality, non-bool combinators and non-bool root Guards are refused.

`carry_type` explicitly declares `string`, `bool`, or `int64`. Initial values are parsed only according to that declaration. Existing `continue_token` and `stop_token` lowering remains for legacy string Carry. `state_not` and `condition_bool` are deterministic INVOKE behaviors, not hidden loop engines.

Evidence covers initial false zero calls, bool true followed by a pure false update, two Observation rounds followed by a false Guard, mixed-type refusal, cap exhaustion, cancellation and nested loops. No Reducer source or revision changed.

The new iteration projection reads existing `IterateState` facts:

- WHILE: true Guard history entries;
- FOREACH: materialized next indices;
- identity: full owning Loop Occurrence plus iteration index;
- separate Guard evaluations, terminal leaf occurrences and successful body retirements.

Sibling and nested loops do not collapse equal `iter.N` strings. Cancellation recorded two entered iterations but one handler completion: the second terminal-cancelled INVOKE occurrence had no business call. A failed iteration counts as entered with zero successful retirements. The legacy distinct-segment metric and its pre-dispatch contract were not edited.

## 6. Interaction composition

AFINT1 supports User Input, Request Clarification, Approval Request and Human Decision as INVOKE outputs. Followup and Final Output use existing input/follow-up/output paths. Model output can only be pending and unbound; it cannot mark itself accepted or consumed.

`InteractionManager` verifies Session ownership, source Run terminal success, request id and occurrence, required input type and lifecycle. Explicit rejection is `Rejected` with `approved=false`; bool/string appearance is not converted into a decision. Pending/accepted cancellation, closed Sessions, wrong request/Session, duplicate answers and duplicate consumption all fail closed.

Only an Accepted request can call the existing `AgentRuntime::submit_followup_task`. The response is AFINTRESP1 in the new Run's immutable `TaskInputSnapshot`; prior Run, transcript window and digest remain explicit. The original Run is not resumed or rewritten. Same-run new input remains `BLOCKED_USE_FOLLOWUP_RUN`.

The Session-envelope test also exercises the exact operations used by the Studio buttons. `agent.run.report` now exposes read-only `invocation_rows` so a user can obtain actual request occurrences; the old invocation count field remains.

## 7. Studio and real Chrome case H

The same-origin workbench adds Context source/visibility authoring, AFMEM1 seal/get and canvas binding, Proposal bind/accept/reject, Interaction register/approve/reject/cancel/follow-up, typed Carry/Guard editing and real observation projections. Backend Session code performs all identity and authorization checks.

Passing scene:

`node crates/af-composition/editor/headless-studio-round16-context-memory.mjs`

Raw log `context-memory-chrome-10.stdout`, empty stderr, exit 0, elapsed 43.827 seconds. Marker: `ROUND16_CONTEXT_MEMORY_CHROME_OK`.

The user dragged nodes and ports with real CDP mouse events and edited fields with real keyboard events. No HTTP API precreated the Harness, Agent or Snapshot. The scene observed:

1. AFMEM1 v1 and sealed component identity binding;
2. first AgentRuntime collaboration, Model `in=alpha-first`, AFCTX1 Context and unaccepted AFPROP1;
3. actual Proposal binding id from reducer output;
4. user acceptance, AFMEM1 v2 beta-first and Proposal `next_version=3`;
5. new Harness/Agent/Collaboration identity and new Run `run-round16-memory-v2-0002`;
6. second Model `in=beta-first`, v2 Snapshot identity and equal live/Replay projections;
7. project save of the v2 canvas.

`context-memory-chrome.json` stores actual traces, identities, inputs, budgets and projections; `context-memory-chrome.png` is the final screenshot.

Earlier Chrome logs 1–9 are failures, not passes. They include a test origin slicing bug, a missing `withToken=true` on orchestration project save, stale Harness reuse, a test wait that accepted historical success text, and an orchestration asset/document id mismatch. Temporary authentication diagnostics were removed; token contents were never logged.

## 8. Targeted acceptance ledger

Distinct Rust tests passed:

- Round16 typed While: 8.
- Round16 Context/Memory: 8.
- Round16 provenance: 5.
- Round16 Interaction: 4.
- Round16 workbench Session: 1.
- Round16 shared-instance Memory isolation and failure recovery: 2.
- Directly affected Round15 exact filters: 7.

Total: **35 distinct Rust tests**, plus **27 Chrome assertions**. Twenty-three Rust commands exited 0; two initially passing tests inside the mixed typed-while command are counted only as individual test results, not as a passing command.

Primary raw logs are listed in `round16-logs/round16-execution.json`. All commands used `cargo test --locked --offline -j 1 -p af-composition --test TARGET FILTER -- --exact --test-threads=1`, except the first whole runs of newly created small targets. No old target was run without an exact filter.

Notable failures retained and not counted:

- typed-while first run: exit 101, two passes/four failures; only failed filters were rerun.
- Interaction first two runs: compile failures, zero tests executed; `interaction-3` passed 4/4. Two affected filters were rerun after the lint refactor.
- workbench-session first run: invocation occurrence projection was missing; `invocation_rows` was added and `workbench-session-2` passed.
- Chrome scenes 1–9: failures; scene 10 is the only Chrome pass.
- First Clippy command surfaced three path-dependency style findings outside this task. They were not edited or claimed clean. `--no-deps` scoped later lint to af-composition while retaining `-D warnings`.

Final checks:

- `cargo clippy --locked --offline -j 1 -p af-composition --no-deps --lib --bins -- -D warnings`: exit 0 (`clippy-final`).
- `cargo build --locked --offline -j 1 -p af-composition --bin af-bridge`: exit 0 (`bridge-final-build`).
- JavaScript syntax checks passed for the changed editor and new scene files.

## 9. Governance and non-claims

The formal 13 Opcode / 22 Journal Event / 11 Runtime Command / 5 Internal Decision / 14 Hash domain surface, formal ABI, AFIDL and Golden assets were not changed. New Session operations are experimental loopback APIs, not new formal Runtime Commands. Digests above are internal SHA-256 bindings, not new HashV1 domains.

No full workspace tests, full package/library test sweep, crate-by-crate batch sweep, spec-check sweep, Oracle/288 Probe run, release build, full workspace Clippy or old browser suite was run. No test was deleted and lint was not weakened with allow flags.

The deterministic simulator and Policy adapter are not production providers. Proposal acceptance and Interaction resolution are experimental authoring-asset operations, not formal Journal commits. Iteration accounting is post-hoc observation. Cross-process semantic Replay remains blocked. Release remains blocked.

## 10. Completion-verifier gap closure

The first final package did not contain explicit shared-instance Memory isolation, failed-recovery isolation, or a real empty control-body execution. Those gaps are closed by three additional distinct tests; the earlier package remains historical.

### Shared Agent Instance Memory Snapshot / Proposal isolation

`round16_memory_isolation` runs one `shared-memory-reviewer` Agent Instance in two actual OrchestrationInstances. Separate alpha/beta workers own different AFMEM1 scopes and identities and emit real AFPROP1 outputs. Both initial worker Runs read only their own Memory secret. The shared reviewer's owned Session inputs contain its own collaboration's secret and never the other collaboration's secret or task result.

Proposal resolution is guarded by the existing trusted `OrchestrationInstance::owns_run` relation before the asset book is called. `beta_owns_alpha_work=false` and `alpha_owns_beta_work=false`. Alpha-into-beta and beta-into-alpha acceptance both return `memory_proposal_conflict`, without adding the other next Snapshot to either book. Cross Snapshot identity reads both return `memory_snapshot_replaced`; wrong-scope admission returns `memory_scope_rejected`.

Passing raw log: `memory-isolation-4.stdout`, exit 0, elapsed 1,192 ms in `memory-isolation-4.meta`. Structured identities, ownership booleans and projections are in `memory-collaboration-isolation.json`.

| Run | Live = Replay projection |
|---|---|
| `run-alpha-memory-0001` | `61c75620108eaf804dc2d01f30a6101e2d7f44b4d3e28b5ed3c7554d289453b3` |
| alpha shared-reviewer `run-shared-echo-0002` | `9938c878c25a97deaca363d5c17eec3177bf39bd079719995975becff06f33fa` |
| `run-beta-memory-0003` | `b128da5a5e9fb5256ab7c1057acb1fbe8bb338c20ef73ce7629173aad7aecc97` |
| beta shared-reviewer `run-shared-echo-0004` | `6b079461233d304d92e3fbcffd46e429c0e92141df7fc86db0f5431ed679d58e` |

The first Memory run passed every behavioral assertion but failed writing its JSON through a relative package-directory path; `memory-isolation.stdout` is therefore a mixed failed command, not a Memory pass. The path was corrected and only the Memory filter was rerun. A later test-helper compile failure (`memory-isolation-3`) executed zero tests and is also not a pass.

### Failed-task Followup recovery isolation

The same shared Instance runs two echo collaborations. An alpha owned task is refused by `tool_calls=0` and reaches failed terminal. A beta-Session Followup referencing that failed alpha Run is rejected as `agent_task_unknown`. The alpha owned Followup creates `alpha-owned-recovery-run`, its immutable transcript/bound input contains no beta text, and the beta Run projection remains unchanged.

The recovery test passed in `memory-isolation.stdout`; its printed live/replay projections are:

- failed alpha Run: `bd9fc32e95c0af4bbc19a5e67de73ea76b14954cf690a4e15a8a95bb566bf649`;
- recovered alpha Run: `63f4d8afc6e6d4531d65747a9089698f2cbb166aa5b50ffbe85413bcd2115c26`;
- unchanged beta Run: `50ac0062920d6491325112f785739c9a93b94cc1e0ac5802c64e164608b6f299`.

### Real empty control body

`real_empty_control_body_enters_once_with_zero_leaf_invocations` executes an outer WHILE whose body is an inner WHILE with an initially false Guard. The inner final Carry is an implicit parent `LoopCarryBinding` input, so lowering now allocates the existing Iterate output for a parent WHILE body even without a user data edge. No Reducer opcode or revision changed.

The real trace has outer Guards `0:true,1:false`, inner Guard `0:false`, no INVOKE instance, `entered=1`, `guard_evaluations=3`, `terminal_leaf_invocations=0`, and `successful_retirements=1`. Live and Replay both equal `c10da40a6dae247b1681651e70b93783e3057b58d6b25528a01ff2c693da3d91` (`empty-control-body-3.stdout`).

The first two attempts exposed a same-turn deterministic EventKey defect: `af-durability` counted only committed Journal decisions, omitting earlier decisions staged in the same proposal. Multiple pure Guard decisions for one occurrence could therefore receive the same key. `proposal.rs` now counts staged same-prefix decisions when assigning the ordinal. This restores the existing uniqueness rule; it adds no Journal event and leaves `reference-reducer-closure@4` unchanged. Earlier failures are retained in `empty-control-body.stdout` and `empty-control-body-2.stderr` and are not passes.

Final scoped lint after these changes: af-durability `--no-deps --lib -D warnings` and af-composition `--no-deps --lib --bins -D warnings`, both exit 0. No old test target or browser scene was rerun.

