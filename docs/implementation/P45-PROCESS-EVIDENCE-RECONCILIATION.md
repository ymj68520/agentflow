# P45-PROCESS-EVIDENCE-RECONCILIATION (EA-03)

Charter: AF-PHASE-P45-EXECUTION@1 §3.5
Artifact:
`docs/implementation/drafts/runtime-release-mutation-surface/release-mutation-surface-oracle.json`
(68 `RUNTIME_PROCESS` cases) and the producer
`tools/release-mutation-surface-oracle.py`.

## 1. The observed defect

All 68 `RUNTIME_PROCESS` cases carry the identical evidence reference:

```text
child-process:p42-handoff-child   (68/68, measured from the corpus)
```

Each corpus case contains only `case_id, group, check, expected_code,
verification_type, experiment, evidence_ref, predicate, passed, detail`.
There is no `scenario_id`, `run_id`, `process_identity`, `input_digest`,
`operation`, `expected/actual` pair, `exit_status`, or
`observation_record`. Sharing one child binary is legitimate, but a binary
name does not evidence 68 independent process starts, and the P44 corpus
contains no machine data distinguishing independent executions from
multiple assertions over one execution.

## 2. The real process surface (measured)

Child binaries built by the runtime crate (`src/bin/`):

| Binary | Phase | Role |
|---|---|---|
| `p34-crash-child` | P34 | controlled crash / SIGKILL experiments (gated) |
| `p35_lock_child` | P35 | kernel writer lock competition |
| `p36_tx_child` | P36 | transaction idempotency |
| `p37_gc_child` | P37 | reclamation lineage |
| `p38_reader_child` | P38 | reader quiescence |
| `p39_bootstrap_child` | P39 | bootstrap read consistency |
| `p41_genesis_child` | P41 | genesis admission |
| `p42_handoff_child` | P42 | authority handoff (the P44 oracle's single reference) |

Real child spawn calls (`std::process::Command::new`) in integration
tests, measured by source sweep: **24 spawn sites across 11 test files**
(`p35_*` 7, `p36_*` 2, `p38_*` 3, `p39_common` 6, `p41_partial_genesis` 2,
`p42_cross_process` 2, `p44_cross_process` 2). The P44 cross-process suite
alone defines seven scenarios XP-01..XP-07; XP-07 is the SIGKILL path and
records `NOT_RUN` unless `AF_P34_ENABLE_CRASH_EXPERIMENT` is set, so even
inside one suite the number of *executed* process experiments is
environment-dependent — another fact invisible in the P44 corpus.

## 3. Honest accounting distinction

P45 separates four quantities that P44 conflated:

1. **Independent process starts** — distinct `Command::spawn/status`
   executions with distinct `run_id`s.
2. **Unique scenarios** — distinct operation/input combinations
   (`scenario_id`), e.g. positive handoff vs wrong-handoff rejection.
3. **Unique inputs** — distinct `input_digest` values.
4. **Assertions** — predicate checks; one execution may legitimately
   support several assertions, but those assertions must reference the
   same `run_id` and must not be counted as additional process starts.

The 68 oracle cases will be re-expressed as assertions mapped to real
scenario/run records, with an explicit `reuses_run_id` marker where one
execution supports multiple cases. The reported independent-start count
will therefore be lower than 68; that is the honest number, and the
charter forbids inflating it back to the case count.

## 4. P45 correction contract

- A new cross-process cleanup suite emits a machine-readable observation
  ledger (path supplied through an explicit environment variable, written
  only under the phase evidence directory). Every record carries the
  charter §11.3 fields: `case_id, scenario_id, run_id, child_identity,
  operation, input_digest, store_identity, lock_identity,
  target_file_identity, parent_directory_identity, pointer_before,
  pointer_after, expected, actual, exit_status, evidence_level,
  cleanup_status`.
- Gate 37 validates the ledger structurally: non-empty `run_id` per
  record, observed exit statuses, distinct identity tuples, and a
  derived count of unique runs/scenarios/inputs. Its
  `process_evidence_unique_scenarios` and
  `process_evidence_claims_supported` fields are computed from the
  ledger, never constants.
- The 256-case independent Python oracle maps every
  `RUNTIME_PROCESS` case to a ledger `scenario_id`/`run_id`; a case whose
  referenced run does not exist fails, and duplicate counting is detected
  by the tamper self-check (tamper category 5, "process evidence
  duplicate counting").
- The P44 248-case corpus is not renumbered or rewritten; its provenance
  gap is closed by this reconciliation and the gate-37
  `evidence-compatibility` projection, which reports the P44 reference as
  a binary-level reference superseded by run-level evidence.

## 5. Disposition

The P44 process evidence is real (the spawn sites and child binaries
exist and run under the test suites) but its oracle granularity is
overstated: 68 cases sharing one binary string cannot claim 68 process
experiments. P45 replaces the binary-name reference with a run-level
observation ledger and counts starts, scenarios, inputs and assertions
separately. No P44 verdict is reversed; the evidence contract behind the
`RUNTIME_PROCESS` channel is upgraded and made machine-checkable.
