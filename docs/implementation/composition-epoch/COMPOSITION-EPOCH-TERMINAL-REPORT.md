# Composition epoch terminal report

Date: 2026-11-23. HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327`. No commit, push, or merge.

RELEASE_READINESS: RELEASE_BLOCKED. P49-B remains NOT_AUTHORIZED. No C1/C2, cross-UID socket, MAC, power loss, sudo, VM, or production provider was used.

## Verdicts

| Label | Ruling |
| --- | --- |
| COMPOSITION_EXECUTION_VERIFIED | NOT_VERIFIED |
| COMPOSITION_REPLAY_VERIFIED | VERIFIED for full replay of the tested supported workflows |
| EVIDENCE_GENERATION_COMPATIBLE | VERIFIED |
| FROZEN_REDUCER_CHANGE_REQUIRED | YES |
| PARTIAL_BLOCKED | YES |
| RELEASE_READINESS | RELEASE_BLOCKED |

NOT_VERIFIED on execution is deliberate. The supported subset runs on the real path, but SELECT does not latch a parent terminal and RETRY exhaustion is not a reliable failure.

## What executed

Every listed case goes through composition validation, lowering onto the frozen 13 opcodes, `compile_static`, and the existing durability reducer. There is no second runtime.

| Case | Live result | Replay |
| --- | --- | --- |
| Research agent → tool → writer | succeeded; writer output bound from dynamic inputs | full replay matches |
| Tool failure → HANDLE | one failed child, one handler, unselected branch not called | full replay matches; SELECT parent stays non-terminal |
| RETRY then success | two calls, succeeded | full replay matches |
| RETRY exhaustion | exactly 3 handler calls; outcome `failed`; outputs empty; journal has one `RetryDecision` then two further attempt triples | full replay matches; not claimed as a reliable budget |
| SELECT failure | chosen branch called once; other branch not called | full replay matches; parent not terminal |
| FOREACH 0 | rejected at validation (`empty_loop`) before execution | not executed |
| FOREACH 1 / 2 / 3 | one call per item; succeeded | full replay matches |
| FOREACH failure | later item not invoked | full replay matches |
| FOREACH → RETRY success | each item fails once then succeeds; 4 calls; outputs `echo:alpha`, `echo:beta` | full replay matches; live and replay projection digests equal |
| FOREACH → RETRY exhaustion | only `alpha` is called, three times; `beta` is not called; outcome `failed`; no success output; one `RetryDecision` and three `TaskAttemptOutcome` | full replay matches |
| FOREACH retry process reopen | a new process, different pid, starts with no parent store | child before-projection equals child after-projection and the parent live digest |
| FOREACH then parallel | both loop items and both branches invoked | full replay matches |
| Parallel control join | both branches invoked; outputs stay separate | full replay matches |

Parallel value join is not implemented and is not forged. `RuntimeLimits.value_join_applied` is false. `retry_exhaustion_reliable` is false.

## FOREACH replay

The previous failure was `preparation for unknown occurrence op3:branch.0/iter.1`. Iteration 1 is created by `reducer::step(None)` on a committed no-fact turn. `create_child` writes no journal decision. Full replay used to walk only journal facts.

`crates/af-durability/src/recovery.rs` now re-executes that committed scheduling turn with the existing reducer and verifies recorded decisions. It does not dispatch commands, so invoke, permit consumption, and handler side effects are not repeated. The reducer, journal, opcode, HashV1, and ABI were not edited.

Checkpoint-tail replay is unchanged. A checkpoint has no turn cursor; replaying earlier no-fact turns would double-create children already in the snapshot. That limitation is not a silent skip of the composition full-replay tests.

## Evidence epoch

Cargo.lock versus the archived historical lock `5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09` (10548 bytes, md5 `8034d85e7de559397c284e5a11ce4d74`) adds only the `af-composition` path package. No registry package was added, removed, or changed. The live lock is `37ee85aeec53cd7de0e0317237805035112e4dd800409ad4eb131e8f46fcc422`.

Historical generation `eev-gen-final0001` was not overwritten. Its input manifest still hashes to `fda256f179440da73eb2bbee2b79f7f915a34b83a82b41c2f8f3ed3783e6be15`. Historical pins were not rewritten. Admitted paths are read from `docs/implementation/evidence/evidence-epoch-logs/archives/eev-gen-final0001/`. Cargo.lock is still checked; it is not skipped.

Current generation `eev-gen-workspace0002` fingerprints the live inputs, including af-composition, `af-compiler` `plan.rs`, `spec-check.rs`, the gate, the oracle, and `recovery.rs`. Source-tree identity `182f85b9d21bbecf9b259f670736fd5cb76e8913239bec64392050516b3ab485`. It has zero process launches. Those launches were not fabricated. Process evidence remains the historical generation's 32 launches.

Negatives rejected by `tools/workspace-extension-admission.py --self-check`: unauthorized lockfile, old sidecar mix, mixed generation, third-party dependency, manifest tamper, source-tree drift.

## Frozen reducer proposal

`docs/implementation/composition-epoch/FROZEN-REDUCER-CHANGE-PROPOSAL.md`.

1. SELECT never revisits a chosen case, so a finished child does not latch the parent.
2. RETRY checks `decision_made` before the budget, so a second failure starts an extra occurrence.

Neither change was implemented.

## Acceptance

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --locked --offline -j 1 --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace` | exit 0; 2916 passed, 0 failed, 1 ignored worker |
| `cargo build --locked --offline -j 1 --release -p af-audit-runtime` | exit 0 |
| Dynamic spec-check sweep | 40 specialized + aggregate `check`; FAIL=0; SWEEP_EXIT=0 |
| Gate 41 `evidence-epoch-publication-closure` | 0 model errors; 8/8 projection byte match; RELEASE_BLOCKED |
| Evidence oracle | 272/272; RELEASE_BLOCKED |
| Historical validator `--self-check` | 15 negative modes rejected |
| Current generation validator | load accepted; launch_count=0; RELEASE_BLOCKED |
| Extension self-check | 6 negatives rejected |
| Release probes | 288/288 independently verified; 0 environment failures |
| Frozen reducer / replay / opcodes | git diff empty |

Logs: `docs/implementation/composition-epoch/logs/`.

## Stop

No further frozen-contract edit and no P49-B action. RELEASE_BLOCKED stands.
