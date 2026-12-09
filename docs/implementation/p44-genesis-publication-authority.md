# P44 Genesis Publication Authority

Charter: AF-PHASE-P44-EXECUTION@1 §7.1 / §9

## Authority contract

Genesis publication stays the single first-write path:
`initialize_store_genesis` / `admit_fresh_genesis(...).publish(...)` under the
`GenesisLockGuard` (O_EXCL lock creation, exclusive flock, under-lock
reinspection, temp+sync+rename publication discipline).

## P44 invariants

1. A second genesis on a provisioned namespace fails closed (GNV/GHV),
   proven in-process (P41 first-creation suite) and cross-process
   (`p44_cross_process::xp06_second_genesis_rejected_in_process`).
2. Fixture bytes cannot replace the generation-1 proof: the testkit refuses
   an overwrite (`DLV-036`, MU-09) and direct pointer/frame publication from
   the release surface is compile-closed (probes 243-245, MSV-009..012).
3. A foreign fixture co-located with a genuine genesis store is not
   promoted: provenance stays `NewlyVerifiedGenesisStore` and authority
   resolution succeeds on the real lineage (PV-11).
4. A foreign head frame breaks lineage verification rather than being
   accepted (PV-12).
5. Reopening and replays require the retained genesis proof (GAV-035 family
   remains in force).

Gate projection: `genesis-publication-authority.draft.json`.
