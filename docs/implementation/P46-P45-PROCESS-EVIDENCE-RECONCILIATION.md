# P46-P45-PROCESS-EVIDENCE-RECONCILIATION

Charter: AF-PHASE-P46-EXECUTION@1 §5 (P0-2), repaired by
AF-PHASE-P46-EVIDENCE-REPAIR@1 R3. This document reconciles the P45 logical
process assertions (64 oracle cases over 8 check descriptions) with the six
real independent child launches recorded in
`docs/implementation/evidence/p45-logs/process-observation-ledger.json`.
The original ledger is preserved unchanged.

## 1. Distinct metrics (never collapsed)

| Metric | P45 measured value | Meaning |
|---|---:|---|
| `logical_process_assertions` | 64 | oracle cases labelled RUNTIME_PROCESS |
| `unique_process_launches` | 6 | real `p45-cleanup-child` spawns with distinct PIDs |
| `unique_scenarios` | 6 | v1-cleanup, corrupted-genesis, unknown-provenance, foreign-owner, hardlink-alias, classify-v1 |
| `unique_inputs` | 6 | distinct per-run input digests |
| `unique_actual_observations` | 6 | one parsed actual per launch |
| distinct check descriptions | 8 | the oracle's eight process check texts |

The 64-vs-6 difference is not an error: multiple assertions legitimately
share one execution, but only through an explicit shared execution group
(see the addendum's `shared_execution_group` fields). No case is counted as
an independent launch.

## 2. XP45-01 empty-actual reconciliation (R3 repair)

The historical record in the frozen P45 ledger
(`docs/implementation/evidence/p45-logs/process-observation-ledger.json`,
scenario `v1-cleanup`, run `p45-v1-cleanup-1996643-6`) contains:

```text
case_id        = XP45-01
expected       = OK
cleanup_status = OK
actual         = ""        # original_actual, preserved verbatim
exit_status    = 0
```

Root cause established from source: on success the child prints
`P45_CLEANUP status=OK`, which carries no `code=` token (only rejection
lines print `code=<CPV|DLV>`). The P45 supervisor parser
(`field(line, "code")` in `p45_cross_process_cleanup.rs`) therefore stored an
empty string even though `status=OK` was genuinely parsed from real child
stdout. This is a normalization gap, not a fabricated observation.

The four-field normalization contract (R3) keeps the interpretation
explicitly separated from the observation:

| Field | Value for XP45-01 |
|---|---|
| `original_actual` | `""` (verbatim from the frozen P45 ledger; never rewritten) |
| `normalized_historical_actual` | `NO_CANDIDATES|CLEANUP_COMPLETED via status=OK` |
| `p46_observed_actual` | `NO_CANDIDATES` or `CLEANUP_COMPLETED`, taken from the explicit `kind=` token on real P46 `cleanup-once` lines (e.g. XP46-09/XP46-10) |
| `normalization_method` | P45 success line `P45_CLEANUP status=OK` has no `code=` token; `field(line,"code")` stored an empty string, so the success semantic is derived from `cleanup_status=OK` plus `exit_status=0` |

Scope of the rule (corrected wording):

1. `original_actual=""` is preserved in the P45 ledger and is never
   overwritten (INV-P46-09). The same four fields are emitted per
   ledger-backed case in the v2 P45 provenance addendum
   (`p46-p45-oracle-execution-provenance-addendum.json`, schema
   `...-addendum-v2`); rows whose original code token was parsed carry
   `normalization_method = "identity: code token parsed directly from the
   P45 child line"`.
2. `NO_CANDIDATES|CLEANUP_COMPLETED via status=OK` is a **historical
   interpretation rule for P45 success rows only**. It is *not* emitted by
   P46 ledger records. The P46 child prints an explicit `kind=` token on
   success and `code=` on rejection, so the v2 ledger's `parsed_actual`
   values are the real observed semantics: `NO_CANDIDATES`,
   `CLEANUP_COMPLETED`, `OK`, `RELEASED`, `USAGE`, `KLV-001`, `CMV-017`,
   `CPV-018`, `CPV-020`, `CPV-032`, `DLV-004`.
3. Every claimed normalization is independently re-verifiable: the raw
   child line, exit status and file-state snapshots are preserved in the
   respective ledgers, and the P46 v2 ledger additionally stores the raw
   stdout/stderr bytes alongside recomputed SHA-256 digests
   (`raw_byte_verification = RAW_VERIFIED`).

## 3. P46 enhanced ledger (v2 split tables, R1 repair)

The v1 P46 ledger stored one mixed row per assertion and reported
`independent_process_starts = 26` even though only 25 distinct child PIDs
existed: XP46-17's single `cleanup-once` spawn was recorded twice (two
`run_id`s, identical PID, input and raw digests). The v1 artifact is
preserved append-only under
`docs/implementation/evidence/p46-repair-logs/archive-pre-repair/`.

The repaired ledger (`p46-process-observation-ledger-v2`) separates the two
fact kinds so an assertion can never mint a launch:

* `launches[]` — one row per successful `Command::spawn` (20 fields),
  including the stable `launch_id` (`p46-launch-<case>-<role>-<seq>`,
  reproducible across runs), the captured `raw_stdout`/`raw_stderr` bytes and
  their recomputed SHA-256 digests, argv, exit status and before/after file
  state. The child PID is only a run-local cross-check, never the key.
* `assertions[]` — one row per logical check (10 fields), referencing an
  existing `launch_id`, with `assertion_id`, `case_id`, expected/parsed
  actual, recomputed `verdict` and an optional `shared_execution_group`
  (serialized as JSON `null`, never the string `"none"`).

Measured P46 totals (regenerated by the acceptance driver):

| Metric | Required | Measured |
|---|---:|---:|
| independent process starts (`launches[]`) | ≥ 24 | 25 |
| spawn events | == launches | 25 |
| logical process assertions (`assertions[]`) | disclosed | 26 |
| unique scenarios | ≥ 16 | 25 |
| unique inputs | ≥ 16 | 25 |
| shared-execution references | disclosed | 10 |
| distinct shared-execution groups | disclosed | 9 |
| blank parsed actuals | 0 | 0 |
| SIGKILL without `AF_P34_ENABLE_CRASH_EXPERIMENT` | NOT_RUN | NOT_RUN asserted in XP46-18 |

The three shared-execution metrics are deliberately distinct fields:
`shared_execution_reference_count` (assertion rows naming a group),
`shared_execution_group_count` (distinct group ids) and
`total_assertion_count` (all assertion rows). The v1 projection's
`shared_execution_case_count = 26` collapsed references and total rows into
one ambiguous field and is retired.

## 4. Maturity rule

Only an observed spawn (`process_start_observed=true`, one stable
`launch_id`, captured raw output with recomputed digests) counts as a
process launch. Multiple oracle cases may reference one launch only through
explicit assertion rows bound to the same `launch_id`, and gate 38's
process-launch accounting derives its counts from the `launches[]` and
`assertions[]` tables rather than from oracle labels
(CMV-002/CMV-041/CMV-045). Any orphan assertion, cloned launch, forged
digest or summary/table disagreement fails closed in both the embedded Rust
validator and the independent `tools/p46-evidence-binding-validator.py`.
