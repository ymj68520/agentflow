# P46-01 P45 Evidence Reconciliation

Charter: AF-PHASE-P46-EXECUTION@1 §3/§4.

## Baseline

The P45 acceptance driver was re-executed unchanged before modification:
16/16 rc markers zero, 1321 runtime and 2759 workspace tests passing,
256/256 oracle cases, 264/264 release probes, 36+1 gate sweep, gate 37 at
18 verdicts and 8/8 byte matches. Full table:
`P46-P45-FRESH-BASELINE-VERIFICATION.md`.

## Reconciliation

| Gap | P45 state | P46 closure |
|---|---|---|
| Uniform oracle detail | all 256 cases said `independent predicate satisfied` | per-case 16-field binding in `p46-p45-oracle-execution-provenance-addendum.json` |
| Process overclaim | 64 process labels over 6 real launches | 32 ledger-launch, 24 in-process shared, 8 ledger-artifact; 0 unverifiable |
| XP45-01 empty actual | `actual=""` on a success line | root-caused to missing `code=` token; preserved, normalized in P46 ledger |
| File-level mutation label | three files labelled NON_MUTATING at file scope | per-operation scan with IMPORT/COMMENT/STRING_LITERAL/LOCK_PROBE explanations |

The P45 corpus, the six-record P45 ledger and all frozen projections are
append-only; the addendum embeds the corpus SHA-256 so any replacement
invalidates the bindings (EV-06/EV-11).
