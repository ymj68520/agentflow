# Evidence epoch Gate 41 acceptance addendum

Charter: `AF-EVIDENCE-EPOCH-G41-ACCEPTANCE-CLOSURE@1`.

This file is append-only relative to `EVIDENCE-EPOCH-AT-REPORT.md`. It does
not replace that report's earlier observations.

Terminal state:

`EVIDENCE_EPOCH_G41_LOCAL_ACCEPTANCE_VERIFIED`

`RELEASE_BLOCKED`

No commit, push, or merge. No new phase. P49-B was not started. Frozen
P45–P49 bytes, AFIDL, and the production durable protocol were not modified.

## Workspace test

Rerun status: the run that was already in progress when the prior report was
written. It was not replaced by a historical 2847/0 figure.

- Command: `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace`
- Exit code: 0
- `test result` lines: 321, all `ok`
- passed 2893, failed 0, ignored 0
- `Running` lines: 295
- Log path: `/tmp/zcode-bash-lmo5rF/sess_6caa62d0-f5ed-4903-a49d-42475044ffd0/call-e4d1ff3e-4f66-4fa6-b93b-b39ebedcf1d4-182-stdout.log`
- Copy: `docs/implementation/evidence/evidence-epoch-logs/acceptance/workspace-test.log`
- SHA-256 of both: `3f0c355c6f8b12c7ac931b66b17b6f178bdfa8be86624c5b0e3a36c31f2ccb8c`
- `HEAD`: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (40 hex). This is not the
  worktree content identity.
- `Cargo.lock` MD5: `8034d85e7de559397c284e5a11ce4d74`
- Toolchain: rustc 1.96.1 (31fca3adb 2026-06-26), cargo 1.96.1
- Worktree identity after the acceptance fingerprint widening:
  `df44e1715e6c936b722dc7243715655d90d9f86416f42caeaca8ecbbf76ecb6b`

## Gate sweep

Rerun in this acceptance. Enumerated from the spec-check dispatch, not from a
hardcoded historical count.

- Specialized: 40
- Aggregate `check`: 1
- Exit: `SWEEP_EXIT=0`, 0 FAIL lines
- Sweep log SHA-256: `3ff401a4633dd443a65bddc7bf2bcb27be12a6d5789a6080f73fb6f32cd10f2b`
- Path: `/tmp/zcode-bash-lmo5rF/sess_6caa62d0-f5ed-4903-a49d-42475044ffd0/call-942c72e3-8a7e-4fc0-af3d-95d6f8ff84e6-201-stdout.log`

Focused projection records from that same sweep:

| Gate | Command | Model errors | Verdicts | Projection |
|---|---|---:|---|---|
| 36 | `release-mutation-surface-closure` | 0 | 17 failed 0 | 8/8 |
| 37 | `cleanup-provenance-closure` | 0 | 18 failed 0 | 8/8 |
| 38 | `mutation-linearization-evidence-closure` | 0 | 18 failed 0 | 8/8 |
| 39 | `authority-boundary-evaluation` | 0 | 21 failed 0 | 6/6 |
| 40 | `cross-uid-isolation-evaluation` | 0 | 21 failed 0 | 6/6 |
| 41 | `evidence-epoch-publication-closure` | 0 | 3 failed 0 | 8/8 |

Aggregate `spec-check check` in that sweep printed specifications 74,
normative rules 531, rules missing coverage 0, ABI active 775,
cross-reference errors 0.

## SB-02

Rerun in this acceptance. Not a reuse of the earlier source-only assertion.

- Normal: `P46_LEDGER_OUT=docs/implementation/evidence/evidence-epoch-logs/sb02/normal-ledger.json`, `RUST_TEST_THREADS=2`, `cargo test --locked --offline -j 1 -p af-audit-runtime --test p46_cross_process_race -- --test-threads=2`. Exit 0. 19 passed, 0 failed. Duration 3.06s.
- Loaded: same command, ledger `sb02/loaded-ledger.json`, while `cargo clippy --locked --offline -j 1 -p af-audit-runtime --tests -- -D warnings` ran with `CARGO_TARGET_DIR=/tmp/eev-sb02-clippy-target-b`. The test target directory was not shared with that clippy. Exit 0. 19 passed. Duration 42.81s, overlapping the clippy rebuild.
- Launch ids equal: true, 25.
- Assertion ids equal: true, 26.
- Assertion-to-launch bindings equal: true.
- PID sets equal: false. PID change is allowed.
- Historical repair counts held: 25 launches, 26 assertions, both runs.

## Source-tree fingerprint audit

Git HEAD is not the worktree identity. The published generation binds a
64-hex digest of a declared file list.

Included after this acceptance widening, and re-emitted before the final
Gate 41 rerun:

- `crates/af-audit-runtime/src/eev.rs`
- `crates/af-audit-runtime/src/evidence_epoch.rs` (publisher and Rust loader)
- `crates/af-audit-runtime/src/evidence_epoch_matrix.rs`
- `crates/af-audit-runtime/src/bin/eev_observation_child.rs`
- `crates/af-audit-runtime/Cargo.toml`
- `crates/af-audit-runtime/tests/evidence_epoch_publication.rs`
- `crates/af-spec/src/runtime_evidence_epoch_publication/mod.rs`
- `crates/af-spec/src/runtime_evidence_epoch_publication/projection.rs`
- `crates/af-spec/Cargo.toml`
- `Cargo.lock`
- `tools/evidence-epoch-publication-validator.py`
- `tools/evidence-epoch-publication-oracle.py`

Final source-tree identity:
`df44e1715e6c936b722dc7243715655d90d9f86416f42caeaca8ecbbf76ecb6b`

Disclosed residual, not in the fingerprint:

- `crates/af-spec/src/bin/spec-check.rs` is the shared dispatcher and the
  Gate 41 stdout/draft comparison driver. A change there can change whether
  the command runs, but it is not hashed into this generation. The sweep
  above did execute the command and compared the eight drafts.
- Probe sources and `tools/release-probe/verify-independent.py` affect the
  probe count, not the published ledger actuals.
- The workspace `Cargo.toml` lint table is not in the fingerprint.

## Process publication boundaries

Rerun as separate OS processes of the already-built test binary. No second
Cargo invocation shared the test target directory. Evidence:
`docs/implementation/evidence/evidence-epoch-logs/process-boundaries/boundary-observation.json`.

- Two processes, different generation ids (`eev-gen-proca001`, `eev-gen-procb001`): both publish exit 0. A third process loaded A successfully.
- Two processes, same generation id (`eev-gen-collide01`): one exit 0 and one exit 1. The winner remained loadable.
- One process killed after it had created staging and before publish returned (`eev-gen-crash001`): no `.published` directory, load failed. A peer process then published `eev-gen-surv0001` in the same root and that generation loaded.
- Injected file sync failure before rename: publisher exit 1, no `.published` directory, load failed.
- Injected directory sync failure after rename: the directory was already `.published`. Publisher exit 0. Loader accepted it. A note was written beside the generation: `directory_fsync=failed`, `power_loss_durability_verified=false`.

Logical commit point for local visibility: the rename from `<id>.staging` to
`<id>.published`. That is not a power-loss durability proof. A directory
fsync failure after that rename does not, in this implementation, make
`publish` return an error while the loader rejects the generation. The
observed state is the opposite of a false publisher error: the publisher
returns success, the loader accepts, and the note records that directory
sync failed. File sync failure before rename does fail closed.

## Gate 38 and Gate 41 consumption

Gate 38 reads the P46 mutation-linearization artifacts. Gate 41 reads only
`docs/implementation/evidence/evidence-epoch-logs` and requires an explicit
generation id. Neither gate consumes a shared `latest` directory. The sweep
ran both commands independently; both exited 0 with their own projection
byte matches.

## Fresh quality gates in this closure

Rerun after the fingerprint widening and the sync-injection edit, not reused
from before that edit:

- `spec-check evidence-epoch-publication-closure`: model errors 0, verdicts
  3 failed 0, projection 8/8, `process_launch_count=32`,
  `process_assertion_count=32`, `release_readiness=RELEASE_BLOCKED`.
- Oracle 272/272.
- 30 tamper modes, 30 rejected.
- Validator self-check: 15 negative modes rejected.
- Release probes 288/288 independently verified, 0 environment failures.
  Report rewritten at
  `docs/implementation/evidence/evidence-epoch-logs/release-probe-independent.json`.

The workspace test and the 40+1 sweep were not repeated after the small
publisher injection. Those runs predate that edit. The affected package
tests for the injection were rerun (`eev_process_publication_boundaries`,
exit 0). The full workspace suite was not rerun after that edit; that is a
disclosed limit, not a claim that the earlier 2893/0 figure includes the
injection. Clippy `-D warnings` on `af-audit-runtime` for the harness passed
after the injection.

## Remaining blockers

- `RELEASE_BLOCKED` stays.
- Hostile same-UID protection remains unverified.
- Real power-loss durability remains unverified. The rename commit point
  above is local visibility only.
- `spec-check.rs` is outside the source-tree fingerprint, as disclosed.
- No production durable backend, authority root, or distributed exactly-once
  claim is made.

## Acceptance closure: SB-02 not rerun

This section closes the still-open acceptance item. It does not rewrite the
23 November SB-02 section above, and it does not reuse that comparison as a
pass for the current worktree.

The stressed P46 race under parallel clippy was not rerun for this closure.
Token: `SB-02_NOT_RERUN`. That token is not a pass. It is not
`SB-02_PASS`, and it does not upgrade the terminal state to a stressed-race
verification.

The ledgers `docs/implementation/evidence/evidence-epoch-logs/sb02/normal-ledger.json`
and `loaded-ledger.json` remain the 23 November comparison. Their mtimes are
not evidence that the current worktree was remeasured. Workspace exit 0 and
the 40+1 sweep, already summed, are not substitutes for that race.

Closure verdict, acceptance-only, no commit:

`EVIDENCE_EPOCH_LOCAL_CHECKS_GREEN / WORKSPACE_TEST_PASS / GATE_SWEEP_PASS / SB-02_NOT_RERUN / RELEASE_BLOCKED`

`RELEASE_READINESS` remains `RELEASE_BLOCKED`. P49-B remains `NOT_AUTHORIZED`.
