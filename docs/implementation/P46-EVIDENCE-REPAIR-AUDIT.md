# P46-EVIDENCE-REPAIR-AUDIT

Charter: `AF-PHASE-P46-EVIDENCE-REPAIR@1`
Target state: `P46_EVIDENCE_RECONCILED` while release stays `RELEASE_BLOCKED`.
Baseline: `AF-PHASE-P46-EXECUTION@1` deliverables (working tree; no commit,
push, merge or production change at any point).
Machine companion: `docs/implementation/evidence/p46-evidence-repair-manifest.txt`.

## 0. Hard entry constraints (evidence)

| Constraint | Evidence |
|---|---|
| Starting state recorded | `p46-repair-logs/00-baseline-state.txt`, `00-git-status-porcelain.txt` (547 entries); HEAD `af141ea…`, branch `linux/linux-primary-migration` |
| Cargo.lock unchanged | MD5 `8034d85e7de559397c284e5a11ce4d74` before and after; SHA-256 in baseline and governance logs |
| Toolchain | rustc/cargo 1.96.1, Python 3.12.3; all Python via `python3 -I` |
| Pre-repair baseline rerun | `p46-repair-logs/00-acceptance-driver-baseline.log`, EXIT 0, 16/16 zero markers; the 26-records/25-PIDs defect reproduced deterministically |
| Original artifacts archived before any change | `p46-repair-logs/archive-pre-repair/` (32 files + `SHA256SUMS`, `sha256sum -c` rc=0): v1 ledger, gate-38 v1 drafts, v1 addendum, original reconciliation doc, terminal manifest |
| P45 frozen evidence | P45 ledger/corpus never opened for writing (mtimes remain 2026-11-16 13:xx); addendum's embedded corpus SHA-256 recomputes equal; P45 oracle rerun green |
| Lock semantics / numbering | zero changes under `crates/af-audit-runtime/src/`; `writer.lock` flock domain, `safe_cleanup` order, CMV-001..056, CPV-001..056, DLV-001..048 untouched |

## R1 — launch/assertion overcount (highest priority)

**Original problem.** The v1 ledger reported
`independent_process_starts = 26` from 26 mixed `records[]` rows, but only
25 distinct `child_pid` values existed. `scenario_id=shared-execution-noop`
carried two rows (run ids `…-21` / `…-22`) for PID 2145982 with identical
input digest and identical raw stdout/stderr digests; only `run_id` and
`shared_execution_group` differed.

**Root cause.** `record()` in `p46_cross_process_race.rs` was called once
per logical *assertion* and each call minted a new `run_id` and a full
mixed row. XP46-17 invokes it twice against one `ChildResult` (one real
`Command::spawn`), and the summary computed
`independent_process_starts = records.len()`, counting assertion rows as
processes. The single spawn choke point (`spawn_deferred`) had no
launch-level identity of its own.

**Fix locations.**

* `crates/af-audit-runtime/tests/p46_cross_process_race.rs` — split ledger:
  `SPAWNS` events at the only `.spawn()` site; `launches[]` (one row per
  spawn, stable `launch_id = p46-launch-<case>-<role>-<seq>`, raw
  stdout/stderr bytes inline, recomputed SHA-256, `RAW_VERIFIED`) and
  `assertions[]` (one row per logical check, referencing an existing
  `launch_id`, verdict recomputed by an explicit rule). Schema
  `p46-process-observation-ledger-v2`. The PID is kept only as a run-local
  cross-check, never as the key.
* `crates/af-spec/src/runtime_mutation_linearization_evidence/mod.rs` —
  `validate_p46_ledger` rewritten for v2: unique launch ids and run-local
  PIDs, raw-byte digest recomputation, orphan/duplicate rejection, shared
  group consistency (identical group/scenario/expected/input must resolve
  to one launch), full summary/table reconciliation and the legacy v1
  reconciliation block check. New `validate_oracle_bindings` enforces the
  R2 sidecar.
* `projection.rs` — `process-launch-accounting` and `approval-readiness`
  regenerated from the split tables with three distinct shared-execution
  fields and an overcount-guard statement; `case-execution-provenance`
  reports `p46_launches`/`p46_assertions`.
* The v1 projection generation is archived at
  `p46-projection-history/runtime-mutation-linearization-evidence/` with
  `generation-diff.p46-v1-to-v2.json`; new drafts are deterministic
  `spec-check … export` output and byte-match 8/8 in gate 38.

**Machine evidence.** Fresh driver step 03 regenerated the live ledger
through the real test binary (not a hand copy): schema v2,
`independent_process_starts=25`, `spawn_event_count=25`,
`logical_process_assertions=26`, 25 scenarios, 25 inputs,
`shared_execution_reference_count=10`, `shared_execution_group_count=9`,
zero blank actuals, every digest recomputes. Launch/assertion id sets are
byte-stable across reruns while PIDs change, proving the ids are
run-independent keys.

**New counts (before → after).**

| Metric | v1 claim | v2 measured |
|---|---:|---:|
| `independent_process_starts` | 26 (overcount) | **25** |
| real spawn events | not separated | **25** |
| `logical_process_assertions` | 26 (mixed) | **26** (separate table) |
| shared references / groups / total assertions | ambiguous field `shared_execution_case_count` (10 in ledger, 26 in draft) | **10 / 9 / 26**, distinct field names |

**Counterexamples (all fail closed).** Rust: 10 forged-fixture unit tests
in `repair_tests` (cloned launch id, forged PID/digest, orphan assertion,
summary overcount, group split across launches, v1-schema rejection,
sidecar unknown launch, unresolved/upgraded sidecar, false RAW_VERIFIED).
Python: six R1 negative modes in `p46-evidence-binding-validator.py`
(cloned-launch, forged-pid-digest, duplicate-assertion-as-launch,
orphan-assertion, group-split, v1-log-v2-summary).

**Regression.** Step 03 runtime suite 1399 passed / 0 failed (count
unchanged; the rewrite stayed inside the existing 19-test binary); gate
38 model errors 0, 18/18 verdicts, 8/8 projection byte match; gate sweep
1 aggregate + 37 specialized PASS.

## R2 — per-case verifiable references for process oracle cases

**Original problem.** The 264-case oracle labelled all 52 E/H cases
`RUNTIME_PROCESS` while each carried only
`actual_source="repository fact scan"`; no case resolved to a launch, and
several predicates only read source files or aggregate counters.

**Root cause.** Verification labels were assigned by group construction
(`PROCESS_GROUPS = {"E","H"}`) rather than by evidence kind, and no
binding artifact joined oracle cases to ledger rows.

**Fix locations.**

* `tools/mutation-linearization-evidence-oracle.py` (v2 schema): honest
  per-case types and an `evidence_ref` on every one of the 264 cases;
  emits `docs/implementation/evidence/p46-oracle-execution-bindings.v2.json`
  with `case_id → assertion_id → launch_id → role/scenario/input/raw
  digests/parsed actual/verdict` chains, a 27-row reclassification table
  and a 212-row runtime-case evidence index.
* New `tools/p46-evidence-binding-validator.py` independently recomputes
  the full chain (including SHA-256 over inline raw bytes), checks the
  sidecar's `generated_from` ledger hash against the current ledger, and
  verifies every RUST_TEST/SOURCE_SYMBOL/GATE_PREDICATE/ARTIFACT/LEDGER
  reference against sources, the step-03/06 logs and JSON artifacts.
* Gate 38 gains a strict sidecar check (summary must be 52/25/27/0;
  direct rows resolve to real launches; reclass rows carry reason + ref).

**Reclassification (no label kept to pad counts).**

| E/H template | Cases | Old label | New label | Basis |
|---|---:|---|---|---|
| CMV-017 writer-held deferral (E) | 7 | RUNTIME_PROCESS | **RUNTIME_PROCESS (direct)** | five CMV-017 child assertions/launches |
| CMV-020 in-flight protection (E) | 7 | RUNTIME_PROCESS | **RUNTIME_TEST** | material survival asserted in the supervisor test; child only sees CMV-017 |
| CMV-022 shared domain wrapper (E) | 7 | RUNTIME_PROCESS | **MACHINE_EVIDENCE** | source/callgraph scan of `safe_cleanup_linearized` |
| CMV-021 lock identity mismatch (E) | 7 | RUNTIME_PROCESS | **RUNTIME_TEST** | no child role exists; in-process CL suite + gate R-05 |
| CMV-048 role contract (H) | 6 | RUNTIME_PROCESS | **RUNTIME_PROCESS (direct)** | USAGE child launches (XP46-07/08) |
| CMV-047 recorded rejections (H) | 6 | RUNTIME_PROCESS | **RUNTIME_PROCESS (direct)** | CPV-018/DLV-004/CPV-020/CPV-032/USAGE launches |
| CMV-043 raw output digests (H) | 6 | RUNTIME_PROCESS | **EVIDENCE** | ledger-wide digest recomputation over all 25 launches |
| CMV-045 shared groups (H) | 6 | RUNTIME_PROCESS | **RUNTIME_PROCESS (direct)** | ten shared assertions across nine groups |

**New counts (before → after).** process cases total 52 → **52**;
directly bound 0 → **25**; honestly reclassified 0 → **27** (14
RUNTIME_TEST, 7 MACHINE_EVIDENCE, 6 EVIDENCE); unresolved n/a → **0**.
Oracle distribution is now 204 RUNTIME / 14 RUNTIME_TEST / 25
RUNTIME_PROCESS / 7 MACHINE_EVIDENCE / 10 EVIDENCE / 4 STRUCTURAL; all
264 pass and non-process cases (239) remain ≥ 160. The original 28 tamper
categories are retained and each still flips ≥1 case (self-check log,
28/28). Seven new R2 negative modes cover missing launch, cross-run
misbinding (hash), tampered digest, wrong code (verdict recomputation),
evidence upgrade, stale-result reuse and false RAW_VERIFIED; the harness
runs in a symlinked shadow tree and a before/after hash guard proves it
cannot write through into the repository.

**Regression.** Step 09 rc=0 with 28 oracle self-checks + 14 validator
negatives + two positive PASS lines; oracle report and sidecar are
byte-identical on regeneration (idempotence hashes in repair logs).

## R3 — XP45-01 historical normalization wording

**Original problem.** The reconciliation doc stated the normalized string
`NO_CANDIDATES|CLEANUP_COMPLETED via status=OK` was "emitted by every P46
ledger record", which is false: P46 success lines carry an explicit
`kind=` token and the v2 ledger records eleven distinct parsed actuals
(`NO_CANDIDATES`, `CLEANUP_COMPLETED`, `OK`, `RELEASED`, `USAGE`,
`KLV-001`, `CMV-017`, `CPV-018`, `CPV-020`, `CPV-032`, `DLV-004`).

**Root cause.** A P45-specific parser gap (success lines print
`P45_CLEANUP status=OK` with no `code=`, so `field(line,"code")` stored
`""`) was generalized into a universal claim about the P46 ledger.

**Fix locations.** `P46-P45-PROCESS-EVIDENCE-RECONCILIATION.md` §2
rewritten with four explicit fields — `original_actual` (still `""`,
frozen), `normalized_historical_actual`, `p46_observed_actual`,
`normalization_method` — and scope limited to P45 success rows; §3
rewritten for the v2 split tables. `tools/p45-oracle-provenance-addendum.py`
emits the same four fields on every ledger-backed binding (addendum
schema v1 → v2; 256 cases, 0 unverifiable, 0 blank actuals unchanged;
EV self-check 7/7). The P45 ledger itself is untouched; the addendum's
`source_corpus_sha256` still matches the corpus byte-for-byte. A dedicated
`r3-normalization-overclaim` negative mode fails closed if the universal
claim is reintroduced.

## R4 — full acceptance, versioning, governance

* Driver `tools/run-p46-acceptance.sh` rerun end-to-end after repair:
  EXIT 0, all 16 rc markers zero (timestamps 21:19–21:43, fresh run);
  step 09 now invokes `tools/run-p46-evidence-repair-checks.sh` (oracle
  28-tamper self-check + validator 14-mode self-check + positive
  validation) without changing the marker count.
* Runtime 1399/0; workspace **2847/0** across 316 binaries (the +10 over
  the P46 baseline 2837 are the new gate `repair_tests` unit tests);
  clippy `--all-targets --all-features -D warnings` clean; `cargo fmt --check`
  clean; doctests green; release build green.
* Gate sweep PASS (1 aggregate + 37 specialized, gates 36/37/38 all
  green); 276/276 release probes independently verified, 0 environmental
  failures, `p46_probe_count=12`; P44 fixture reachability green.
* Frozen surface unchanged: 22 journal events, 14 digest domains, 11
  runtime commands, 775 ABI candidates, 74 specification ids, 531 rules;
  staged changes 0; Cargo.lock MD5 unchanged; no new registry dependency;
  no `unsafe` in any repair file; MSRV 1.89 declaration retained.
* Projection changes are versioned: v1 generation archived with a field
  diff before regeneration; the v1 ledger and v1 addendum are append-only
  archive evidence and the live tools reject v1 schemas.

## Preserved non-claims (unchanged)

1. **CMV-054 hostile same-UID** — `hostile_same_uid_protection_verified=false`;
   cooperative flock evidence is not hostile-process isolation.
2. **CMV-055 production linearization authority** — no production
   authority claim; local guard tests do not constitute a production root.
3. **CMV-056 power-loss durability** — `power_loss_durability_verified=false`;
   SIGKILL remains NOT_RUN without `AF_P34_ENABLE_CRASH_EXPERIMENT`
   (XP46-18 green); no destructive experiment was executed.

Release disposition: **RELEASE_BLOCKED**. No STOP condition was triggered;
the real spawn count was fully resolvable (25), all raw output was
recoverable, and no frozen historical evidence required modification.
P47 is not started and awaits separate explicit authorization.

## Errata (added during P47-0, 2026-11-18)

The R1 claim that launch ids are "byte-stable across reruns" held under the
quiescent scheduling observed in the P46 repair runs, but was not fully
scheduling-independent: the global monotonic `SPAWN_SEQ` suffix shifted when
the parallel test binary interleaved case threads differently, which
happened deterministically under P47's heavier concurrent build load. Gate
38 then rejected the sidecar because its `launch_id` references no longer
matched the freshly regenerated ledger (six ids with swapped sequence
suffixes). Fix applied in `tests/p46_cross_process_race.rs`: the sequence is
now a per-case counter
(`SPAWN_SEQ: OnceLock<Mutex<BTreeMap<String, u32>>>`), because each case
thread spawns its own children in a fixed order. The 25-launch/26-assertion
counts, raw bytes, digests and every other R1/R2/R3 guarantee are unchanged;
the eight Gate 38 projections regenerated byte-identical and only the
ledger/sidecar launch-id strings changed. Stability was re-proved by two
runs, one under concurrent clippy load, producing identical launch-id sets.
The v1 ledger archive remains untouched, and no historical file was
rewritten.
