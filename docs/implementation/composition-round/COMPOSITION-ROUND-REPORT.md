# Composition round: user workflow through the existing compiler and durability path

Terminal labels:

`COMPOSITION_PATH_IMPLEMENTED_WITH_REDUCER_LIMITS`

`RELEASE_BLOCKED`

`P49B_BLOCKED_BY_EXISTING_PREFLIGHT`

`P49_NOT_AUTHORIZED`

No commit, push, or merge. No new spec-check gate. No new registry dependency. No unsafe. No frozen Journal, Reducer, ABI, HashV1, Opcode, or historical Golden edit.

## 1. Source audit

Design documents are not treated as implemented capabilities. The chain that actually exists, before this round, was two consumers of Canonical Semantic IR, not one pipeline.

| Stage | Before this round | Evidence |
|---|---|---|
| User workflow definition | ABSENT | `af-compiler` documents AuthoringIR as absent. `plan_lowering` stays `model_missing`. `af-demo::Workflow` is a separate text interpreter and does not call `compile_static` or the reducer. |
| Canonical IR | IMPLEMENTED | `SemanticIrDocument` and the closed 13-opcode `ComputationBody` in `crates/af-ir`. |
| Static validation | IMPLEMENTED | `SemanticIrDocument::check`, scoped dataflow, leaf resolution. |
| Compilation | PARTIAL | `af_compiler::compile_static` builds `PlanCore`. `publishable()` always returns the three frozen blockers. The payload is not a stepable program. |
| Execution | INTERNAL | `af_durability::build_verified_proposal` calls `af_reference_interpreter::reducer::step`. The production reducer does not exist. The store is in-memory. |
| Named workflow result | ABSENT at the reducer | `workflow_outcome` is a terminal token. `WorkflowOutputDecl` is not evaluated by the reducer. Parallel `output_bindings` are not applied. |

Component status against the frozen opcode set:

| Asked component | Status | What the code actually is |
|---|---|---|
| Agent | PARTIAL | No agent opcode. This round lowers it to `INVOKE` of a component-contract pin. The local handler is a worker adapter, not a provider. |
| Tool | PARTIAL | Same as Agent: `INVOKE`, not a tool opcode and not `FakeProvider` wired as a second runtime. |
| Loop | PARTIAL | `ITERATE`/`foreach` over an admitted string list lowered to a constant. Live execution works. Journal replay of a later iteration does not. |
| Branch | PARTIAL | `SELECT`. The selector is an admitted int64 lowered to a constant, because the reducer does not bind run-parameter slots and does not publish sibling outputs onto ancestors. The existing reducer also does not latch `SELECT` terminal after the chosen child finishes. |
| Retry | IMPLEMENTED for one immediate retry | `RETRY` with one zero delay. A second failure can start an extra occurrence because the existing reducer sets `decision_made` after a zero-delay start. That path was not patched. |
| Parallel | PARTIAL | Control `PARALLEL`/`All` runs. Value join stays empty. |
| Join | BLOCKED | Applying `output_bindings` would change the frozen reducer. The frozen value-join table is an open field. |
| Context | PARTIAL | A string port carried as a value slot. Not a context store. |
| Memory | ABSENT as a store | The catalog exposes context as a value port. `LineageKind::MemoryRead` is not a workflow memory the reducer reads. |

Frozen surfaces left untouched: opcode case numbers, `spec/tables/opcode-normative-sheets.json`, HashV1 domains, ABI number registry, journal event family, the five decision names, the eleven runtime commands, and historical goldens.

## 2. What this round implemented

New workspace member `crates/af-composition`. It is not a second runtime, not a fourteenth opcode, and not a plan wire ABI.

Path:

```text
Composition graph
  → validate ports, control tree, and data edges
  → lower onto the frozen 13 opcodes
  → af_compiler::compile_static
  → DurabilityStore AppendTurn + the existing reference reducer
  → journal events, reducer-bound outputs, full_replay
```

Public API:

- `Composition::validate`
- `catalog::CATALOG` / `describe` / `runtime_limits`
- `LoweredWorkflow::lower`
- `CompileWorld::load` / `compile` / `fixture_user_pin`
- `run_workflow` with `InvocationHandler`

`PlanCore::publishable` is called and left closed. Compiler success is not runtime authorization.

`Cargo.lock` gained the path package only. `serde_json` remains `1.0.151`. No crates.io package was added. The lock digest therefore differs from the historical `8034d85e7de559397c284e5a11ce4d74`. That historical digest is not reused as a fresh result.

## 3. Executed workflows

These runs go through `compile_static` and `DurabilityStore::commit_turn`. They do not call `af_demo::execute`.

| Workflow | Result | Recovery | Limit |
|---|---|---|---|
| Sequence of research agent, lookup tool, writer agent. Topic and brief are run inputs. Writer reads the tool output and the research output as context. | `workflow_outcome=succeeded`. Writer output `summary:notes:field-notes:tide-pools\|sources:notes:field-notes:tide-pools`. | `full_replay` projection matches. | Publish gate closed. |
| `HANDLE` of a failing tool, handler agent recovers. | `workflow_outcome=succeeded`. Recovery output `recovered:storm`. Flaky tool called once. | Replay matches. | Failure identity is read from the invoke child. It does not propagate through `RETRY`, so `HANDLE(RETRY(invoke))` is not used. |
| `RETRY` of a tool that fails once and then succeeds. | `workflow_outcome=succeeded`. Output `stable:storm`. Journal contains `RetryDecision`. | Replay matches. | One zero delay. The existing extra-occurrence path on a second failure was not exercised as a success. |
| `SELECT` ordinal 1 versus ordinal 2. | Chosen child output is bound. The other child is not started. Journal contains `SelectCaseChosen`. | Replay matches. | `workflow_outcome` stays unset. The existing reducer returns after `chosen` is set and never closes the select. |
| `SELECT` ordinal 2 whose child is `HANDLE(failing tool, recovery agent)`. | Recovery output `recovered:storm`. Primary tool is not called. | Replay matches. | Same select non-terminal limit. The observable result is the bound recovery output plus the journal, not `workflow_outcome`. |
| `FOREACH` of two items, then `PARALLEL` of two leaves. | Live `workflow_outcome=succeeded`. Echo outputs `echo-tool:alpha` and `echo-tool:beta`. Both parallel leaves bind outputs. | Replay does **not** match. Error contains `preparation for unknown occurrence op3:branch.0/iter.1`. | The later iteration is created on a no-fact scheduling turn. `full_replay` does not rebuild that turn. Value join is not applied. |

## 4. Status labels

| Item | Label |
|---|---|
| Composition graph, port catalog, validation, lowering | IMPLEMENTED, TESTED |
| `compile_static` on the lowered document, publish gate closed | IMPLEMENTED, TESTED |
| Durability turn execution of sequence, retry, handle | IMPLEMENTED, TESTED |
| Select exclusive execution and journal decision | IMPLEMENTED, TESTED |
| Select terminal `workflow_outcome` | BLOCKED by the existing reducer |
| Sibling-value select / run-parameter binding inside the reducer | BLOCKED; would edit the frozen reducer |
| Parallel control execution | IMPLEMENTED, TESTED live |
| Parallel value join | BLOCKED |
| Foreach live execution | IMPLEMENTED, TESTED |
| Foreach journal replay | PARTIAL; existing `full_replay` misses the no-fact scheduling turn |
| Agent / tool as opcodes | ABSENT; lowered to `INVOKE` |
| Memory store | ABSENT |
| Production reducer, production store, production authority | ABSENT |
| `PlanCore` publication | BLOCKED by the three frozen publish blockers |
| P49-B C1/C2, cross-UID socket, MAC, real power loss | NOT_AUTHORIZED |
| Release readiness | `RELEASE_BLOCKED` |

## 5. Regression

Historical 2895/0 and the 40+1 sweep are not reused as fresh results.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --locked --offline -j 1 --workspace --all-targets --all-features -- -D warnings` | exit 0, finished in 1m 44s. Log `/tmp/composition-acceptance/clippy.log`. |
| `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace` | exit 0. 324 result lines, 2903 passed, 0 failed, 0 ignored. Log `/tmp/composition-acceptance/workspace-test.log`. The +8 over the historical 2895 are this round's composition tests. |
| `cargo build --locked --offline -j 1 --release -p af-audit-runtime` | exit 0. Log `/tmp/composition-acceptance/release-build.log`. |
| Evidence-epoch oracle, no tamper | 272 cases, 2 failed. Both are `Cargo.lock` identity: `EEV-A16` historical digest and `EEV-I12` unchanged-pin. The other 270 passed. The expected digest was not rewritten. |
| Oracle tamper modes | 30/30 rejected. |
| Evidence-epoch validator on `eev-gen-final0001` | exit 0. `RELEASE_BLOCKED`. Hostile same-UID and power-loss remain false. Self-check rejected 15/15 negative modes. |
| Spec-check sweep | exit 1. 40 specialized enumerated. 39 passed. Aggregate `check` passed. `evidence-epoch-publication-closure` failed: source-tree identity mismatch and `historical pin drifted: Cargo.lock`. Expected pin not rewritten. |
| Release probes | exit 0. 288/288 independently verified. 0 failed. 0 environment failures. |

## 6. Acceptance commands

Recorded in `COMPOSITION-ROUND-ACCEPTANCE.md` in this directory when each command finishes.

## 7. Next round, if authorized

1. Do not open the publish gate and do not add an opcode.
2. A reducer change would be required before `SELECT` can latch terminal, before sibling outputs can feed a selector, and before `RETRY` can propagate `failure_type` into `HANDLE`. That change is frozen-surface work and was not done.
3. Foreach replay needs the existing durability replay to re-execute no-fact scheduling turns, or the iteration start must be journaled as a fact. Neither was changed.
4. P49-B remains blocked until the eight-element packet and four permission bits exist.
