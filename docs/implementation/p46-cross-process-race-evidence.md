# P46-10 Cross-Process Race Evidence

Charter: AF-PHASE-P46-EXECUTION@1 §8/§11.

## Supervised race child

`p46-mutation-race-child` is an independent process exposing three fixed
roles and no generic executor (CMV-048, XP46-07):

- `writer-hold` — kernel guard over `writer.lock`, phase file, barrier wait;
- `cleanup-hold` — cleanup exclusion guard, phase file, barrier wait;
- `cleanup-once` — one linearized cleanup with the full outcome line.

Determinism comes from phase/barrier files with bounded polling; no
wall-clock value is printed and every `P46_*` line is flushed before the
child blocks.

## Phase coverage

The deterministic phase set (§8.1) is covered across the CL/NV/XP46 suites:
lock acquisition (`AFTER_COMMIT_LOCK`), temp write, sync, rename and pointer
publish phases are represented by the writer-hold scenarios; cleanup phases
(`BEFORE_CLEANUP_PLAN/LOCK/UNLINK`, `AFTER_CLEANUP_RETURN`) by cleanup-hold
and cleanup-once. Controlled termination stays gated: SIGKILL is NOT_RUN
without `AF_P34_ENABLE_CRASH_EXPERIMENT` (XP46-18, CMV-046).

## Ledger discipline (v2 split tables, R1 repair)

The v2 ledger (`p46-process-observation-ledger-v2`) records 25 real
launches across 25 scenarios and 25 input digests as separate
`launches[]` (20 fields) and `assertions[]` (10 fields, 26 rows) tables;
every launch stores the captured raw stdout/stderr bytes with recomputed
SHA-256 digests (`RAW_VERIFIED`) and before/after file state. The v1
ledger's 26th "launch" was XP46-17's single spawn recorded under two
`run_id`s; its artifact is archived append-only under
`p46-repair-logs/archive-pre-repair/`. Multiple assertions on one launch
reference the same stable `launch_id` through `shared_execution_group`
(10 references, 9 distinct groups); the gate and the independent validator
reject cloned launches, orphan assertions, blank actuals, short or
non-recomputing digests and summary/table disagreements. All observations
come from `wait_with_output` on real child processes, never from
in-process labels.
