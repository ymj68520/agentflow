# P43 Legacy Write Compatibility Decision

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Decision

Historical V0/V1 stores retain restricted read compatibility but lose all
protected write qualification. Two TEST_ONLY fixture constructors
(`publish_historical_v0_fixture`, `publish_historical_v1_fixture`) reproduce
historical heads for read/compatibility tests; they perform no protected
commit and cannot mint authority.

## Rationale

Allowing a guarded legacy commit would re-open the exact bypass P42 documented.
Failing closed (GAV-001/GAV-002) is the only disposition consistent with the
sealed-authority model, while fixture bytes preserve the ability to test
recovery, classification and corruption handling.

## Tests

- `p43_legacy_compatibility` LC-01..LC-12.
- `p41_legacy_compat` and the embedded prototype/kernel gates classify the
  same fixture stores without implicit migration.
