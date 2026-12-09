# P43 Raw Reclamation Entry Inventory

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Supported surface

The only supported reclamation surface is `LocalHistoryMaintenance::plan`
followed by `LocalHistoryMaintenance::execute` under a kernel writer guard.
There is no public unlink entry for generation files.

## Entry guarantees

| Guarantee | Implementation |
|---|---|
| gen-1 never eligible | engine plan filter |
| gen-1 execute refusal | GAV-026 boundary check |
| current head never eligible | retention root set |
| unknown file blocks planning | HRV-001 |
| foreign owner blocks planning | HRV-002 |
| stale plan rejection | HRV-011 |
| partial failure converges | idempotent rerun |

All rows are exercised by `p37_maintenance_faults` and `p43_raw_gc`.
