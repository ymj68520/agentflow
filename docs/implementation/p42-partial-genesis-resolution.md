# P42 partial genesis resolution

## Two capabilities kept separate

P41 already supplied fail-closed *classification* of an interrupted
initialization. P42 adds a bounded *forward resolution* vocabulary
(`GenesisResolutionVerdict`) and an explicit rule: the only safe forward resume
is idempotent confirmation of a genesis that is already fully durable.

## The eight verdicts

`GENESIS_ALREADY_COMPLETE`, `GENESIS_REPLAY_CONFIRMED`,
`GENESIS_PREPARED_RECOVERY_REQUIRED`, `GENESIS_FORWARD_RESUME_ELIGIBLE`,
`GENESIS_FORWARD_RESUME_COMPLETED`, `GENESIS_CONFLICT`,
`GENESIS_HISTORY_UNKNOWN`, `GENESIS_CORRUPTED`. Only the durable-complete family
reports `permits_forward_resume = true`.

## Evidence-driven classification

`classify_partial_resolution` uses `inspect_materials` and
`verify_genesis_lineage`; it never mutates the namespace:

- foreign owner → `GENESIS_CONFLICT` (GHV-035);
- unexplained root material → `GENESIS_HISTORY_UNKNOWN` (GHV-039);
- committed pointer + valid lineage → `GENESIS_FORWARD_RESUME_ELIGIBLE`;
- committed pointer + request mismatch → conflict (GHV-036); replaced/missing
  lock → conflict (GHV-037); damaged proof → `GENESIS_CORRUPTED` (GHV-040);
- orphan generation without pointer → history unknown (GHV-039);
- candidate tmp or lock-only state → prepared-recovery-required
  (GHV-038/GHV-034);
- genuinely empty namespace → history unknown with `GHV-033`, never "fresh".

`forward_resume` returns the stored GHV diagnostic when resume is not provably
safe; when safe it calls `replay_genesis_lineage`, a pure read that consumes no
permit and appends no fact. It never deletes a lock or generation, resets an
owner marker, clears an index or creates a new genesis identity to manufacture
an apparently clean store.

## Evidence

PG-01..PG-16 (`p42_partial_resolution.rs`) cover every verdict, including the
ACK-lost-but-durable case (`pg09`, `rc06`) resolving by replay and the
wrong-owner / different-request / replaced-lock / corrupted-material rejections.
Gate field `partial_genesis_inferred_fresh = false`.
