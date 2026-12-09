# P45 Process Evidence Provenance (Topic 4)

Charter: AF-PHASE-P45-EXECUTION@1 §3.5/§11, CPV-051.

## The P44 limitation

All 68 gate-36 `RUNTIME_PROCESS` cases referenced one binary
(`p42-handoff-child`) with no run-level fields, so process starts, unique
scenarios and unique inputs could not be distinguished from shared-binary
counting.

## The P45 ledger

The new independent `p45-cleanup-child` process is driven by
`tests/p45_cross_process_cleanup.rs`. Each spawn emits a 17-field
observation (`case_id, scenario_id, run_id, child_identity, operation,
input_digest, store_identity, lock_identity, target_file_identity,
parent_directory_identity, pointer_before, pointer_after, expected, actual,
exit_status, evidence_level, cleanup_status`) into

```text
docs/implementation/evidence/p45-logs/process-observation-ledger.json
```

The ledger test (`xp45_ledger_carries_distinct_run_observations`) asserts
six independent process starts, six unique scenarios and six unique input
digests, with distinct child PIDs. Gate-37's
`validate_process_ledger` structurally rejects missing fields, duplicate
`run_id`s and any run/scenario/input count mismatch, so one binary-name
reference can never again overcount independent executions.

## Honest scope

The ledger proves real supervised processes at the recorded sandbox paths.
It does not prove hostile-process resistance: the child cooperates with the
same lock and ownership protocol (CPV-054 remains a non-claim). SIGKILL
scenarios stay behind `AF_P34_ENABLE_CRASH_EXPERIMENT` and are reported
NOT_RUN without the gate (XP45-07).
