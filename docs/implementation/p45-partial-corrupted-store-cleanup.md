# P45 Partial / Corrupted Store Cleanup (Topic 9)

Charter: AF-PHASE-P45-EXECUTION@1 §6.1, the PC-01..PC-20 matrix.

Every non-verifiable state fails closed with zero filesystem removals. The
executable mapping:

| PC | Scenario | Class | CPV |
|---|---|---|---|
| PC-01 | legal V1 genesis | VerifiedGenesisV1Store | CPV-022 |
| PC-02 | legal legacy V0 | VerifiedLegacyV0Store | CPV-023 |
| PC-03 | gen-1 missing, head verifies | LegacyV1WithoutGenesis | CPV-024 |
| PC-04 | truncated gen-1 | CorruptedProtectedStore | CPV-018 |
| PC-05 | magic-only gen-1 | CorruptedProtectedStore | CPV-019 |
| PC-06 | altered magic | CorruptedProtectedStore | CPV-020 |
| PC-07 | digest corruption | CorruptedProtectedStore | CPV-018 |
| PC-08/10 | identity conflict | ConflictingStoreIdentity | CPV-016 |
| PC-09 | dangling pointer head | PartialGenesisStore | CPV-017 |
| PC-11 | `tmp/gen-1.tmp` candidate | PartialGenesisStore | CPV-021 |
| PC-12 | proof without pointer | PartialGenesisStore | CPV-021 |
| PC-13/14 | missing/foreign owner marker | ForeignStore | DLV-004 |
| PC-16/17 | unknown/foreign file in generations | UnknownProvenance | CPV-040 |
| PC-18 | V1 with business generations | verified, scoped removal | CPV-022 |
| PC-19 | authorized V0 teardown | VerifiedLegacyV0Store | CPV-023 |
| PC-20 | garbage frame + pointer | CorruptedProtectedStore | CPV-020 |

Each fail-closed test snapshots the generations directory before and after
the rejected cleanup and asserts the entry sets are identical, proving the
"reject rather than default to legacy" requirement (INV-P45-02).
