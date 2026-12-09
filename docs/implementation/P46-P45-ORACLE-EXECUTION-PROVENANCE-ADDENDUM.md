# P46-P45-ORACLE-EXECUTION-PROVENANCE-ADDENDUM

Charter: AF-PHASE-P46-EXECUTION@1 §4 (P0-1). The P45 corpus
`docs/implementation/drafts/runtime-cleanup-provenance/cleanup-provenance-oracle.json`
is append-only evidence and is **not rewritten**. Every one of its 256 cases
carried the uniform detail `independent predicate satisfied` with no
execution id, assertion id or machine actual. This addendum supplies the
missing per-case binding without changing a single original field.

## 1. Artifact and generator

- Generator (stdlib only, `python3 -I`):
  `tools/p45-oracle-provenance-addendum.py`
- Addendum JSON:
  `docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json`
- The addendum records the SHA-256 of the original corpus and every case
  carries that digest in `artifact_digest`, so a replaced or regenerated
  corpus invalidates the bindings (EV-06/EV-11).

Each of the 256 cases now carries the 16 charter §4.2 fields:
`case_id, invariant_id, expected_code, verification_type, scenario_id,
test_execution_id, assertion_id, input_digest, actual_source, actual_value,
actual_diagnostic, exit_status, artifact_digest, evidence_level,
shared_execution_group, verdict`.

## 2. What the reconciliation found

| Evidence level (256 cases) | Count | Actual source |
|---|---:|---|
| RUNTIME_TEST | 107 | real integration test functions (pc/ub/ca/dl/msv families), verified to exist under `crates/af-audit-runtime/tests/` |
| MACHINE_EVIDENCE | 85 | gate-37 validator predicates over scanned source and emitted artifacts |
| RUNTIME_PROCESS_LEDGER | 32 | the six real `p45-cleanup-child` launches recorded in the P45 run-level ledger |
| RUNTIME_TEST_SHARED_EXECUTION | 24 | in-process UB identity tests; no dedicated child launch existed for these process-labelled cases |
| STRUCTURAL_LEDGER | 8 | the ledger artifact itself (CPV-048 run-level uniqueness) |
| unverifiable | **0** | — |
| blank actual values | **0** | — |

The honest downgrade is deliberate: 24 of the 64 `RUNTIME_PROCESS` cases
(CPV-027/028/029, eight each) were never backed by an independent child
launch. Their predicate was satisfied by the in-process UB suite exercising
the same unlink hook, so they are now labelled
`RUNTIME_TEST_SHARED_EXECUTION` and linked through a shared execution group
rather than counted as process launches. CPV-048 cases (8) are backed by the
ledger artifact as structural evidence. No case is marked PASS without an
actual (EV-08), and the original `verification_type` is preserved on every
case (EV-12: labels cannot be upgraded by renaming).

## 3. EV-01..EV-12 machine enforcement

`validate()` in the generator enforces all twelve rules; `--self-check`
tamper-copies the document and proves each violation is rejected:

| Rule | Enforcement |
|---|---|
| EV-01 runtime actual present | non-empty `actual_source` + `actual_value` on every RUNTIME case |
| EV-02 process binding | ledger-backed cases must start `ledger-run:` with a real run id |
| EV-03 unique case ids | set collision check across all 256 |
| EV-04 assertion matches execution | assertion id embeds the bound test/run token |
| EV-05 input digest match | deterministic per-case SHA-256 over `case_id|code|check` |
| EV-06 artifact recomputable | corpus SHA-256 recomputed and stored on every case |
| EV-07 shared source disclosed | every process case carries a `shared_execution_group` |
| EV-08 no actual ⇒ no PASS | blank execution id or actual fails validation |
| EV-09 actual ≠ expected fails | expected codes stay sourced from the original corpus only |
| EV-10 referenced test exists | cargo-test tokens are prefix-matched against real test fns |
| EV-11 stale log rejected | artifact digest mismatch fails every case |
| EV-12 no label upgrades | addendum `verification_type` must equal the original corpus value |

All seven `--self-check` tamper modes (blank actual, duplicate id, missing run
id, stale digest, hidden group, nonexistent test, relabelled type) are
rejected with the matching rule.
