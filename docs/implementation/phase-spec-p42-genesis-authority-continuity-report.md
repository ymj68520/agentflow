# Phase Spec P42 — Genesis Authority Continuity Closure (A–T Report)

Charter: AF-PHASE-P42-EXECUTION@1. Target verdict:
`P42_LOCAL_GENESIS_AUTHORITY_CONTINUITY_VERIFIED`. All work is local, additive and
released only as `RELEASE_BLOCKED`; no frozen V1 codec, opcode, digest domain,
historical diagnostic number or historical corpus is modified.

## A. Environment / P41 re-verification

A clean P41 baseline was re-measured before any P42 source was written:
af-audit-runtime **1104/0**, workspace **2542/0** (289 result lines), doctests
8/0, gate 33 = 26 verdicts / 0 failed / 8-of-8 projection byte match, 224-case
oracle (140 RUNTIME, 56 RUNTIME_PROCESS, 16 EVIDENCE, 12 STRUCTURAL) with 18/18
tamper self-checks, 216/216 probes, gate sweep 1 aggregate + 32 specialized PASS,
all 12 acceptance rc markers 0. HEAD `af141eaa…c79cc327`, `Cargo.lock` md5
`bb48df4897a17487f61f919d730e0d10`. Detail:
`evidence/AF-PHASE-P41-FINAL-EVIDENCE-ADDENDUM@1.md`.

## B. Authorization

The P42 scope reuses the P33 sandbox, the P35 kernel writer guard, the P36
transaction identity/index, the P37 maintenance engine and the P39 protected
bootstrap; it adds the sealed handoff without granting any new ambient
authority. A new store's first protected commit exists only behind
`VerifiedGenesisHandoff` (GHV-003/007). No `cfg(test)`/`--all-features` bypass is
introduced.

## C. Legacy admission audit and GAP counterexamples

The global first-commit inventory (`p42-first-protected-commit-entry-inventory.md`)
audits every release-reachable owner/lock/first-commit symbol. Confirmed
reachable legacy bypasses: GAP-P42-01 (V1 `admit` + guarded commit),
GAP-P42-02 (V0 analog) and GAP-P42-03 (kernel-guard `create(true)` lock on an
identity-incomplete store). Each is executable (`gap01`/`gap02`/`gap03`) and
each fails to obtain a handoff: a legacy gen-1 identity matches no
`GenesisRequest` (GHV-015), a V0 frame fails the V1 proof (GHV-013). GAP-04/05
(handoff/identity preservation), GAP-06 (gen-1 GC protection), GAP-07 (partial
classification) and GAP-08 (receipt mapping) are closed by the new modules.

## D. First ordinary transaction

`commit_first_ordinary_transaction` reuses the P36 commit sequence on the single
reused live handle — no second index, pointer, hash chain, permit ledger or
append state. The first business commit publishes generation 2, returns
`DurableCommitOutcome::Original`, and is rejected if it reuses the genesis
request identity (GHV-020). Tests HO-04/HO-05 and gate verdict `D-01`.

## E. Retention root and GC

Generation 1 is the non-reclaimable genesis root (Plan A,
`p42-genesis-lineage-storage-decision.md`). A raw P37 plan that names gen-1 is
demonstrated (the gap), then `guard_plan_for_genesis` strips it (GHV-018) and
`assert_genesis_unlink_safe` independently refuses the unlink (GHV-029).
Business generations remain reclaimable (GL-05); stale plans are rejected with
HRV-011/GHV-028 (GL-15); corrupted gen-1 is never reclaimed (GL-16).

## F. Partial genesis resolution

`classify_partial_resolution` emits the eight bounded verdicts; only an
already-durable genesis is resumable, and `forward_resume` performs a pure
idempotent replay. Lock-only, candidate, orphan, foreign-owner, wrong-request,
replaced-lock and corrupted states all fail closed (PG-01..PG-16,
GHV-033..040) without deleting, resetting or fabricating state.

## G. Replay, ACK and receipts

`replay_genesis_lineage` reads the retained gen-1 proof rather than the moving
head (GHV-027), survives GC (GL-07), consumes no permit and appends no fact
(RC-03). `LocalGenesisReceipt` (generation 1) and `DurableTransactionReceipt`
(generation 2..N) are distinct domains; the five forbidden ACK implications are
each tested (RC-01..RC-06, GHV-041..044). Business idempotent replay appends no
duplicate fact (HO-09, GL-11, GHV-030).

## H. Cross-process end-to-end

The independent `p42-handoff-child` runs the four-process chain
A-genesis → B-handoff/commit → C-reopen/GC/query → D-reopen/replay with one
identical genesis identity throughout and gen-1 retained after process C
(`xp_process_a_b_c_d_preserve_one_genesis`). The same chain is an embedded
RUNTIME_PROCESS gate verdict (`H-01`). The single SIGKILL scenario is gated on
`AF_P34_ENABLE_CRASH_EXPERIMENT` and honestly recorded NOT_RUN otherwise; normal
exits, deterministic faults, real SIGKILL and not-run cases are counted
separately.

## I. V0/V1 compatibility

Legacy stores keep their historical behavior and read-only compatibility
boundary; implicit migration to verified genesis is refused (GHV-050/051).
`StoreProvenance` still distinguishes the five provenance classes. The P41
head-bound `replay_genesis` is unchanged; the proof-bound replay is added
alongside it. Frozen corpus md5s are re-asserted in acceptance step 09.

## J. Governance non-claims

GHV-053..056 keep the cap closed: a local handoff is not a production durable
commit or authority, local ordering is not power-loss durability, and advisory
flock plus content checks are not hostile same-UID protection (OS MAC required).
`release_readiness = RELEASE_BLOCKED` in every projection and machine field.

## K..N. Diagnostics and matrix

A prefix-free GHV family is registered after a 28-family audit: 56 contiguous
unique codes in the eight §13.1 groups, with `code()`, `kind()`,
`prefix_audit_note()`, stable rejection constructors and unit tests. The F56
fault matrix maps 1:1 to GHV rows (17 §14.1 fields each) and T32 names the §14.2
threats; both carry real test and oracle-group references and non-claim
blockers. Unit tests assert 56 unique fault diagnostics and 32 threat rows.

## O..Q. Gate 34

`spec-check genesis-authority-continuity-closure` runs three phases: model
validation (**0 errors**; GHV registry, F56/T32 dimensions, frozen opcode/domain
and historical-corpus presence, sealed-handoff/no-public-constructor source
contract, MSRV 1.89), an embedded oracle (**20 verdicts, 0 failed**: 14 RUNTIME,
2 RUNTIME_PROCESS, 3 STRUCTURAL, 3 EVIDENCE), and byte comparison of **8/8**
draft projections. The 19-field decisive record reports
`new_store_commit_without_genesis_authority = 0`,
`genesis_only_root_reclaimable = false`,
`cross_process_genesis_identity_continuous = true`, and all hostile/power/
production flags false.

## R. Independent oracle

`tools/genesis-authority-continuity-oracle.py` (stdlib-only, `python3 -I`)
produces **232 cases / 0 failed**: 144 RUNTIME (six real cargo test binaries),
64 RUNTIME_PROCESS (independent `p42-handoff-child` processes on distinct
sandboxes), 12 STRUCTURAL source predicates, 12 EVIDENCE artifacts. Its strict
validator passes and **20/20 tamper scenarios are detected** (tamper
self-check PASS). Each case has a distinct id, input and evidence reference.

## S. Release probes

The denied surface grows from 216 to **228** (probes 217..228): private-field
struct literals for the handoff, lineage, reclamation plan/eligibility and
genesis receipt (E0451), crate-private constructors (E0624), and missing
production/overclaim methods (E0599). `verify-independent.py` reports
**228 independently verified, 0 failed, 0 environmental**; the allowed fixture
still builds and the detector self-check passes.

## T. Regression, frozen surfaces and stop condition

Frozen counts hold (journal events 22, opcodes 13, digest domains 14; GNV 56,
EBV 48, BOV 56), the eight historical corpora plus the P41 genesis corpus are
byte-preserved, and `Cargo.lock` is unchanged. Final acceptance numbers are
recorded in `evidence/p42-logs/` and the terminal manifest; the stop condition
is met only when all twelve rc markers are 0 and gate sweep reports
1 aggregate + 33 specialized PASS. Remaining residual risks are explicitly
out of scope: hostile same-UID isolation (needs OS MAC), production durable
commit/authority, and power-loss/host-crash durability.
