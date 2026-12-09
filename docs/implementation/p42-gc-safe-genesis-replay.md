# P42 GC-safe genesis replay

## Problem with the P41 replay

`replay_genesis` reads the generation named by the current pointer head. While
the head is generation 1 it verifies the genesis correctly, but once ordinary
transactions advance the head to generation 2..N, the head holds a business
transaction identity and no longer matches the genesis request. It is bound to
the moving head rather than to the immutable proof (GHV-027).

## P42 proof-bound replay

`replay_genesis_lineage` calls `verify_genesis_lineage` and then reads
**generation 1 directly**:

- the proof must exist, decode as a V1 snapshot with `generation == 1`,
  `previous_generation == None`, an empty business index and the genesis
  request identity in its `transaction_identity` slot;
- the stable lock record and current head store identity are independently
  re-verified, so a replaced lock or foreign store fails closed
  (GHV-011/GHV-015);
- a `LocalGenesisReceipt` is reconstructed from the retained proof via the
  crate-private `recovered` constructor — no new genesis, no pointer write, no
  permit consumption, no protected fact.

Because replay targets the retained generation-1 root, it succeeds after the
business head advanced and after intermediate generations were reclaimed, as
long as the retention root survives. The P41 head-bound `replay_genesis` is
preserved unchanged for the head-at-generation-1 case and its existing tests.

## Evidence

- `gl07_genesis_replay_works_after_gc` — guarded GC removes business history,
  then lineage replay returns the same genesis identity at generation 1;
- `gl08_original_genesis_receipt_still_queryable_after_gc`;
- `rc03_genesis_replay_consumes_no_permit_and_appends_no_fact` — repeated replay
  leaves the business index size unchanged;
- cross-process `xp_process_a_b_c_d_preserve_one_genesis` — process D replays the
  genesis after process C's GC;
- gate field `genesis_receipt_survives_gc = true`, embedded verdict `E-02`.

The chain walk (`existing_chain_reaches_genesis`) follows
`previous_generation` links while the files exist; a gap from permitted GC does
not break verification because the generation-1 proof is always validated
independently.
