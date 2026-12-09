# P46-12 Compatibility and Readiness

Charter: AF-PHASE-P46-EXECUTION@1 §17/§21.

## Historical regression (P33..P45)

All prior cleanup-related suites remain green under the unified domain:

| Suite | Result under P46 |
|---|---|
| P45 PC-01..20 provenance | unchanged (1321 runtime baseline retained) |
| P45 UB-01..12 identity | unchanged; now execute while the domain is held |
| P45 CA-02..08 authority | unchanged |
| CA-01 and dl08/dl09/dl12 | explicit before/after contract: cleanup while a guard is held now defers with CMV-017; guard drop re-admits |
| P38/P39 reader/bootstrap | unchanged; shared flocks block exclusive cleanup (CL-13) |
| P34/P37 crash/GC | unchanged; `crash_safe_cleanup` LCR-040 retained |
| P33 V0 owned teardown | preserved (NV-06, R-10, PC-19) |

## Frozen surfaces (measured)

| Surface | Value |
|---|---|
| Journal events | 22 |
| Digest domains | 14 |
| Runtime commands | 11 |
| ABI freeze candidates / SpecificationIds / rules | 775 / 74 / 531 |
| CPV / DLV / earlier families | CPV-001..056 and DLV-001..048 unchanged; CMV added as a new ordered prefix |
| P45 oracle corpus | byte-identical (SHA-256 embedded in the addendum) |
| P45 process ledger | byte-identical; the P46 ledger is a separate v1 schema |
| Testkit | dev-only edge, `publish = false`; no normal runtime dependency |
| Cargo.lock | no new registry dependency; only internal workspace entries |

## Gate and probe readiness

- Gate sweep: 37 specialized + 1 aggregate (the new gate is auto-enumerated).
- Gate 38: 0 model errors, 18/18 oracle verdicts, 8/8 projection byte matches.
- Independent oracle: 264/264 cases, 28/28 tamper categories fail closed.
- Release probes: 276/276 independently verified, zero environmental failures.
- Release readiness: RELEASE_BLOCKED; governance counts all zero.
