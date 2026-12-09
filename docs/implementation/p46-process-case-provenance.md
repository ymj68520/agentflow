# P46-03 Process Case Provenance

Charter: AF-PHASE-P46-EXECUTION@1 §5/§11, repaired by
AF-PHASE-P46-EVIDENCE-REPAIR@1 R1/R2.

## Independent launches versus logical assertions (v2 ledger)

| Metric | Value |
|---|---:|
| Oracle cases in groups E/H | 52 |
| RUNTIME_PROCESS cases directly bound to real launches | 25 |
| Honestly reclassified (14 RUNTIME_TEST, 7 MACHINE_EVIDENCE, 6 EVIDENCE) | 27 |
| Unresolved process cases | 0 |
| Real independent `p46-mutation-race-child` launches (`launches[]`) | 25 |
| Logical assertions (`assertions[]`) | 26 |
| Unique scenarios | 25 |
| Unique input digests | 25 |
| Distinct child PIDs (run-local cross-check) | 25 |
| Shared-execution references / distinct groups | 10 / 9 |
| Blank parsed actuals | 0 |

One launch may support multiple assertions only through an explicit
`shared_execution_group`; no launch is counted twice as an independent
process start. The stable `launch_id` (`p46-launch-<case>-<role>-<seq>`) is
reproducible across runs; the PID is only a cross-check. Every launch
carries the captured raw stdout/stderr bytes with recomputed SHA-256
digests (`RAW_VERIFIED`), argv, phase-barrier evidence and before/after
file-state snapshots (20 JSON fields). The full case → assertion → launch
chain lives in `p46-oracle-execution-bindings.v2.json` and is recomputed by
`tools/p46-evidence-binding-validator.py`.

## Reconciliation with P45

The P45 ledger's six launches are preserved byte-for-byte. Its 64 process
cases are re-attributed in the addendum: 32 to real ledger runs, 24 to
in-process UB tests (no dedicated child launch existed), 8 to the ledger
artifact. The P46 ledger supersedes the granularity without overwriting the
P45 file. SIGKILL remains NOT_RUN without `AF_P34_ENABLE_CRASH_EXPERIMENT`
(XP46-18, CMV-046).
