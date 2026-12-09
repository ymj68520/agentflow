# P45 P44 Evidence Reconciliation (Topic 1)

Charter: AF-PHASE-P45-EXECUTION@1 §3.

The four evidence-contract findings raised against the P44 machine record at
P45 entry are recorded in standalone reconciliations and closed by gate-37
machine checks:

| Finding | Reconciliation document | P45 closure |
|---|---|---|
| EA-01 inventory contradiction | [`P45-P44-MUTATION-INVENTORY-RECONCILIATION.md`](P45-P44-MUTATION-INVENTORY-RECONCILIATION.md) | source scanner, derived v2 projection, canonical matrix classes |
| EA-02 projection drift | [`P45-HISTORICAL-PROJECTION-RECONCILIATION.md`](P45-HISTORICAL-PROJECTION-RECONCILIATION.md) | preserved P43 generation, hashes, single-field diff |
| EA-03 process overcount | [`P45-PROCESS-EVIDENCE-RECONCILIATION.md`](P45-PROCESS-EVIDENCE-RECONCILIATION.md) | run-level observation ledger with distinct run/scenario/input keys |
| EA-04 testkit graph | [`P45-TESTKIT-DEPENDENCY-GRAPH-RECONCILIATION.md`](P45-TESTKIT-DEPENDENCY-GRAPH-RECONCILIATION.md) | manifest edge-kind validator, dev-only runtime edge |

The complete entry record, including the fresh P44 acceptance re-run and
residual blockers, is
[`evidence/AF-PHASE-P44-FINAL-EVIDENCE-ADDENDUM@1.md`](evidence/AF-PHASE-P44-FINAL-EVIDENCE-ADDENDUM@1.md).
No P44 substantive verdict was reversed; the corrections upgrade evidence
accounting and make contradictory machine states unrepresentable in the
gate-37 projections.
