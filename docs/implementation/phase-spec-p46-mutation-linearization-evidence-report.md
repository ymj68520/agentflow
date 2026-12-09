# Phase P46 — Mutation Linearization and Evidence Provenance Report (A–T)

Charter: AF-PHASE-P46-EXECUTION@1. Host: Linux local-only. Toolchain:
rustc/cargo 1.96.1, Python 3.12.3 (`python3 -I`), `--locked --offline`,
`RUST_TEST_THREADS=2`, `-j 1`. No `unsafe`, no new registry dependency, no
Git commit. Release state: **RELEASE_BLOCKED**.

## A. Environment / Git

- Branch `linux/linux-primary-migration`; baseline HEAD
  `af141eaa3b3c45cb7aad2b683792efc5c79cc327` re-attested with zero drift
  (`P46-P45-FRESH-BASELINE-VERIFICATION.md`).
- Cargo.lock MD5 unchanged across the baseline run; only internal workspace
  packages are referenced. Git staged changes: 0 throughout.

## B. Authorization

- Cleanup, commit, genesis and maintenance now share one exclusion domain
  over `writer.lock`. Authority classes remain the canonical six; the new
  `exclusion.rs` module is registered as `NON_MUTATING_OBSERVATION` because
  it only flocks and reads identity.
- The testkit stays an unpublishable dev-only edge; release probes 265..276
  prove the new private surface is unreachable externally.

## C. P45 Evidence Reconciliation (P0-1/P0-2/P0-C)

- 256 P45 oracle cases receive a separate 16-field execution-provenance
  addendum: 107 RUNTIME_TEST, 85 MACHINE_EVIDENCE, 32 RUNTIME_PROCESS_LEDGER,
  24 RUNTIME_TEST_SHARED_EXECUTION, 8 STRUCTURAL_LEDGER; **0 unverifiable,
  0 blank actuals**. The original corpus and six-record P45 ledger are
  byte-identical (corpus SHA-256 embedded in the addendum).
- XP45-01 empty actual root-caused to a success line without a `code=`
  token; the original `""` is preserved and the normalized actual appears
  only in the P46 ledger.
- EV-01..EV-12 enforced by the addendum generator with seven tamper modes.

## D. Mutation Source-Site Inventory

Per-operation scan of production durable code: 63 token sites —
42 REAL_MUTATION, 9 LOCK_PROBE, 5 IMPORT, 3 COMMENT, 4 STRING_LITERAL;
unclassified reachable sites 0, unexplained non-mutating sites 0. The P0-B
files (`bootstrap.rs`, `crash/inventory.rs`, `quiescence.rs`) are explained
site by site; production code contains no hardlink/symlink-create/
remove_dir/set_permissions operation. MR-01..MR-14 enforce the classification.

## E. Mutation Reachability (Callgraph)

Nine release entry symbols are registered with authority classes and
verified present in source (entry → authority → operation → postcondition);
every real mutation site resolves to one of the nine registered files.
`exclusion.rs` is mutation-free (MR-11); cleanup never provisions
directories (MR-09).

## F. Fault / Threat Matrix

`p46_matrix.rs` derives 56 fault rows 1:1 from the contiguous CMV registry
with the 18 charter fields, plus 32 threat rows covering all 22 named
threats. Every row carries an actual test, an oracle case, a process
execution reference and a residual blocker; governance rows remain
non-claims. Matrix unit tests enforce dimensions and diagnostic membership.

## G. Cleanup/Commit Exclusion

`CleanupExclusionGuard` enters the shared `writer.lock` domain before
enumeration. CL-01..CL-16 and XP46-01.. demonstrate: CMV-017 deferral under
a held writer/reader domain, KLV-001 reverse contention, in-flight temp and
unpublished generation protection, CMV-026 lock-inode drift rejection,
re-admission after release, and zero unauthorized deletions of genesis or
the current head. The absent-lock path creates nothing.

## H. Cross-Process Evidence

`p46-mutation-race-child` runs three fixed roles behind file-based phase
barriers. The v2 ledger records **25 real launches across 25 scenarios and
25 input digests** (targets ≥24/≥16/≥16) in a `launches[]` table, plus 26
logical assertions in a separate `assertions[]` table; every launch carries
the captured raw stdout/stderr bytes with recomputed SHA-256 digests,
before/after file state and explicit shared-execution references (R1
repair; the v1 ledger's overcount of 26 is archived append-only). SIGKILL
is NOT_RUN without `AF_P34_ENABLE_CRASH_EXPERIMENT`.

## I. Race Counterexamples

CL-01..CL-16 cover the charter's phase/barrier matrix including writer-first,
cleanup-first, in-flight material, stale lock/file/parent identity, reader
quiescence and post-cleanup commit. All negative cases assert exact
diagnostics plus zero filesystem mutation.

## J. Unified Lock Exclusion

Commit (`LocalKernelWriterGuard`), genesis (`GenesisLockGuard`),
maintenance (kernel guard + quiescence) and cleanup
(`CleanupExclusionGuard`) resolve the same `WRITER_LOCK_NAME`; reader shared
flocks block exclusive cleanup. The cleanup wrapper delegates to the
linearized entry, retiring the lock-free bypass (CMV-052, MR/gate source
checks).

## K. Plan/Execute Identity Continuity

P45 `PlannedIdentity`/`revalidate_candidate` now execute under the held
domain; the guard revalidates lock identity per directory pass. CMV-025..032
cover store/lock/file/parent/head drift; UB-01..UB-12 remain green.

## L. Plan/Execute Identity (no-op)

`CleanupLinearizationOutcome` distinguishes NO_CANDIDATES from
CLEANUP_COMPLETED, MAINTENANCE_DEFERRED (CMV-017) and CLEANUP_REJECTED;
NV-01..NV-12 prove no health/recovery receipt can be minted and history is
unchanged by a no-op.

## M. No-op / Recovery Semantics

The outcome type structurally lacks health/recovery fields; the gate source
scan fails on any `store_healthy`/`recovery_complete` token. Repeated calls
converge to NO_CANDIDATES; the wrapper preserves every error diagnostic.

## N. Cross-Process Race Ledger (v2 split tables)

Run-level uniqueness: 25 stable launch ids for 25 successful spawn events
with 25 distinct run-local PIDs and scenarios, and 26 assertion ids over
them; 10 shared-execution references across 9 groups explicitly disclose
multi-assertion launches (XP46-17 binds two assertions to one launch).
Gate 38 and `p46-evidence-binding-validator.py` reject blank actuals,
non-recomputing digests, orphan assertions, cloned launches and any
summary/table count disagreement.

## O. Fault / Threat Matrix (process binding)

Each fault row names its process execution channel (`xp46-ledger:*`,
in-process suite or structural validator); threat rows reference real
tests, never hypothetical evidence.

## P. Process Ledger and Addendum Artifacts

P45 ledger preserved; P46 ledger is a new v1 schema under
`docs/implementation/evidence/p46-logs/`. The P45 addendum and the P46
oracle corpus are separate, marked INTERNAL_DRAFT / NOT_GOLDEN_FROZEN.

## Q. Independent Oracle / Probe

- Python oracle: 264/264 PASS (204 RUNTIME, 52 RUNTIME_PROCESS, 4 EVIDENCE,
  4 STRUCTURAL); 28/28 tamper categories flip verdicts.
- Release probes: 276/276 independently verified, 0 environmental failures;
  the 12 new probes cover forged guards/outcomes, private modules,
  crate-private constructors, invented diagnostics and private fields.

## R. Historical Compatibility

P33..P45 cleanup suites remain green; four tests changed under an explicit
before/after contract (CA-01, dl08/dl09/dl12) because they previously called
cleanup while holding a guard. Historical corpora stay byte-identical;
changed gate-36/37 drafts are archived as P46 projection generations.

## S. Residual Risks / Non-claims

Hostile same-UID replacement (CMV-054) needs OS mandatory access control;
production linearization authority (CMV-055) and power-loss durability
(CMV-056) remain blocked/unverified. Advisory flock scope is cooperative
only and stated on every governance row.

## T. Next-Phase Inputs

The unified domain, per-operation scanner, run-level ledger and provenance
addendum give a future production backend its required evidence substrate;
the 21 decisive gate-38 fields are the acceptance checklist for any later
hardening, while the release gate remains RELEASE_BLOCKED.
