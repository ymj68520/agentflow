# Evidence epoch publication — A–T report

Charter received as `AF-PHASE-P47-EXECUTION@1` (Evidence Epoch Integrity /
Atomic Evidence Publication / Concurrent Regeneration Closure). The numbering
question was not answered. This session did **not** reuse P47 or Gate 39.

P47 / Gate 39 is already `authority-boundary-evaluation`. P48 / Gate 40 is
already `cross-uid-isolation-evaluation` (the 39th specialized gate). The new
command is `spec-check evidence-epoch-publication-closure` (next specialized
gate, called Gate 41 here). Diagnostic prefix `EEV-` was free. Fault ids are
`EEV-F01`..`EEV-F56`, not `P47-F`. Frozen P45–P49 bytes were not rewritten.

Terminal state of this session:

`EVIDENCE_EPOCH_LOCAL_CHECKS_GREEN / WORKSPACE_TEST_PASS / GATE_SWEEP_PASS / SB-02_NOT_RERUN / RELEASE_BLOCKED`

This is **not** `P47_LOCAL_EVIDENCE_EPOCH_AND_PUBLICATION_CLOSURE_VERIFIED`.
The workspace test and the dynamic gate sweep both exited 0; see section Q.
A stressed rerun of the existing P46 race suite under parallel clippy
(charter SB-02) was not repeated.

## A. Environment / Git

- Host: local Linux. `fwq` was not used. No sudo, no VM.
- `HEAD` `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (40 hex).
- Staged entries: 0. No commit, push, or merge.
- `Cargo.lock` MD5 `8034d85e7de559397c284e5a11ce4d74` (unchanged by this work).
- SHA-256 `5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09`.
- Toolchain used for the emit: rustc 1.96.1. No new dependency. No `unsafe`.

## B. Authorization

The pasted charter is the execution request. Because its phase number and gate
number collide with closed work, the substance was implemented append-only.
`RELEASE_BLOCKED` is constant. P48 was not restarted. P49-B was not started.

## C. P46 repair baseline

The frozen ledger `docs/implementation/evidence/p46-logs/process-observation-ledger.json`
still reports `independent_process_starts=25` and `logical_process_assertions=26`.
Oracle group A expects those constants and passed. This session did not rerun
the historical 1399/2847 suite as a fresh baseline.

## D. P47-0 scheduling errata

`p46_cross_process_race.rs` and `p47_authority_boundary.rs` still allocate
`SPAWN_SEQ` from a per-case `BTreeMap`, not a process-global `AtomicU64`.
Test: `p47_0_spawn_seq_is_per_case_in_existing_harness`. A new interleaving
test, `eev_sequencer_is_stable_under_interleaving`, shows two case-local
sequencers do not steal each other's sequence. SB-02 (the same identity under
a live clippy load of the old harness) was not re-executed here.

## E. Stable launch identity

Formula: `eev-launch:{case_id}:{role}:{case_local_sequence}`. Sequence starts
at 1 and is contiguous per case. PID is stored and is not part of the id.
Test: `logical_ids_ignore_other_cases_and_pids`.

## F. Assertion / launch binding

`record_assertion` returns `EEV-004` if the launch does not already exist.
One launch can carry two assertions only when both disclose the same shared
group (`EEV-051` otherwise). Tables stay split.

## G. Evidence generation

`GenerationSpec` rejects a missing 64-hex source-tree identity and rejects a
revision that is used as that identity (`EEV-013`). Git HEAD alone is not the
source identity. Publication states are `COLLECTING`, `VALIDATING`,
`VALIDATED`, `PUBLISHED`, `REJECTED`, `INCOMPLETE`. `VALIDATED` is not
loadable as published (`EEV-015` / staging `EEV-033`).

## H. Source tree fingerprint

The canonical generation binds these inputs: `eev.rs`, `evidence_epoch.rs`,
`evidence_epoch_matrix.rs`, `eev_observation_child.rs`,
`af-audit-runtime/Cargo.toml`, `Cargo.lock`, the validator, and the oracle.
Last emit source-tree identity:
`ac78d726ba70dc57a2247158c35007582f3254474323603c17f3ced97f3431e3`.
Gate 41 recomputes it from the current bytes of that list.

## I. Artifact manifest

Manifest schema `evidence-epoch-manifest-v1`. Every file except
`manifest.json` is listed with SHA-256 and length. Extra files, missing
files, and digest mismatches fail closed (`EEV-017`..`EEV-019`). Last manifest
SHA-256: `1e52d9b83cfa31fdff81d46487e06337697f4dccbeb24f7bb2daa21da23f7ca6`.
That digest is a local content check, not an external signature (`EEV-054`).

## J. Publication protocol

A run owns `runs/<id>.staging`. `publish` rechecks digests, writes
`PUBLISHED`, syncs the artifact files, then renames the directory to
`runs/<id>.published`. There is no `latest` alias (`EEV-016`) and no
`publish_unchecked`. Directory fsync failure is recorded outside the
published tree and is not treated as a power-loss proof.

## K. Partial failure

Armed `FailurePoint::BeforePublishMarker` (PF-15) leaves no `.published`
directory and `load` fails (`armed_failure_does_not_publish`, `EEV-037`).
The same generation id cannot be opened again after publish (`EEV-039`).

## L. Concurrent regeneration

Emit started two publishers on one root from two threads
(`eev-gen-emitconc1`, `eev-gen-emitconc2`). Both loads succeeded.
`process-summary.json` records `concurrent_generations` from that count.
A second open of an existing published id fails. This does not contend for
Cargo's target directory.

## M. Independent validator

`tools/evidence-epoch-publication-validator.py` (`python3 -I`) recomputes
digests and generation binding without calling the Rust loader. Self-check
rejected 15 negative modes: mixed ledger/sidecar, missing artifact, digest
mismatch, staging-as-published, forged status, missing source identity,
schema downgrade, release overclaim, power-loss overclaim, hostile overclaim,
orphan assertion, duplicate launch, extra file, generation mismatch,
inflated launch count.

## N. Process evidence

`eev-observation-child` is a fixed `observe` role. Unknown roles exit 2.
Canonical generation: 32 real `Command::spawn` launches, 24 scenarios
(`eev-s01`..`eev-s24`), 32 distinct inputs, 32 assertions, 0 unresolved.
Eight cases spawn a second time (sequence 2). Raw stdout begins with
`EEV_CHILD`. PIDs differ across runs and are not the logical key.
Counts come from the published ledger, not from a padded case list.

## O. Fault / threat matrix

`EEV-001`..`EEV-056` are contiguous. Matrix rows: 56 fault, 32 threat.
Governance rows `EEV-054`..`EEV-056` stay non-claims. Test names in the
matrix are tests that exist in this tree.

## P. Oracle / probes

- Oracle: 272/272 (`tools/evidence-epoch-publication-oracle.py`). Expected
  launch formula and invariant constants are not copied from actual strings.
  All 30 tamper modes flipped at least one case.
- Probes: 288/288 independently verified, 0 environment failures.
  New probes 277..288. Report:
  `docs/implementation/evidence/evidence-epoch-logs/release-probe-independent.json`.
  The historical `p35-logs` probe report was not overwritten.

## Q. Gate 41 / quality

`evidence-epoch-publication-closure`: model errors 0, embedded verdicts 3/3,
draft byte match 8/8. Printed `process_launch_count=32`,
`process_assertion_count=32`, `release_readiness=RELEASE_BLOCKED`.
`cargo fmt --all -- --check` passed after the last format.
`cargo clippy --locked --offline -j 1 -p af-audit-runtime -p af-spec
--all-targets --all-features -- -D warnings` passed.
`RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace` exited 0.
The log has 321 `test result` lines, all `ok`: 2893 passed, 0 failed, 0
ignored. Of those, 295 non-doctest suites account for 2881 passes and 26
doctest suites account for 12 passes. The dynamic sweep enumerated 40
specialized commands from the spec-check dispatch, plus the aggregate
`check`. All 41 exited 0, including `evidence-epoch-publication-closure`,
`authority-boundary-evaluation`, `cross-uid-isolation-evaluation`, and
`mutation-linearization-evidence-closure`. `SWEEP_EXIT=0`.

The gate printer emits several `= true` / `= 0` lines only after
`validate_evidence_epoch` returned no errors. Launch and assertion counts are
read from `PublishedGeneration`. Those printed booleans are not a separate
measurement of scheduling independence beyond `load` accepting the ledger.

## R. Historical compatibility

Twenty declared files, including `P47-FINAL-REPORT.md`,
`P48-ISOLATION-RESULTS.md`, `P49-PREFLIGHT-REPORT.md`, and the P46 v2 sidecar,
were hashed at emit and recomputed by the gate. Zero drift in that set.
This is not a hash of every historical byte in the tree.

## S. Residual risks

- Hostile same-UID replacement: UNVERIFIED (`EEV-055`).
- Real power-loss durability: UNVERIFIED (`EEV-056`). Local `sync_all` and
  `rename` are not that proof.
- Local SHA-256 is not an external signature (`EEV-054`).
- The workspace test and the 40+1 gate sweep are recorded passes (section Q).
- SB-02 stressed rerun of the pre-existing P46 harness was not repeated.
- Production durable backend, authority root, and distributed exactly-once
  remain BLOCKED / UNVERIFIED. `RELEASE_BLOCKED`.

## T. Next-phase inputs

Do not start another phase from this report alone. Before any stronger claim:

1. Workspace totals are recorded in section Q. Do not replace them with a
   later hand count.
2. The sweep result is 40 specialized + 1 aggregate, all exit 0. Do not
   treat a later partial rerun as a replacement unless it is also complete.
3. If SB-02 is still required, rerun the existing P46 race tests under a
   live clippy load and compare launch-id sets. Do not treat the source
   assertion as that run.
4. Keep `RELEASE_BLOCKED`. Do not commit unless separately asked.

Acceptance closure after this report is append-only in
`EVIDENCE-EPOCH-G41-ACCEPTANCE-ADDENDUM.md`. The observations above are not
rewritten by that addendum.

The still-open acceptance item is closed there as `SB-02_NOT_RERUN`. That
token is not a pass. `RELEASE_BLOCKED` stays. No commit.
