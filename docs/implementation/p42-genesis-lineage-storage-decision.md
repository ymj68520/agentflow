# P42-GENESIS-LINEAGE-STORAGE-DECISION

## Question

Where does the verifiable genesis identity live after ordinary protected
transactions advance the business head from generation 1 to generation 2..N, and how
does it survive historical reclamation?

## Facts established from source

1. `LocalDurableSnapshotV1` (the frozen V1 codec) carries one
   `transaction_identity` slot per generation. P41 stores the genesis request
   identity in the **generation-1** snapshot's slot; there is no separate lineage
   field.
2. Ordinary commits (`tx_store::commit_idempotent_with_kernel_guard`) write a new
   head snapshot whose `transaction_identity` is the business transaction id and
   whose cumulative `DurableTransactionIndex` contains only business facts. They
   never unlink older generations.
3. P37 `LocalHistoryMaintenance` reclaims a historical generation when the head
   index proves inheritance. The genesis generation has an empty index, so without
   an explicit root it becomes reclaimable; `build_retention_root_set` only retains
   historical generations that are reader-pinned.
4. The P41 `replay_genesis` reads the current pointer head, so it stops matching the
   genesis request once the head advances past generation 1.

## Options

### Plan A — retain an unreclaimable generation-1 genesis root

Keep `generations/gen-1.snap` as the single immutable genesis proof and add a
genesis-aware retention guard plus a proof-bound replay:

- `verify_genesis_lineage` validates generation 1 (V1 magic, `generation == 1`,
  `previous_generation == None`, empty index, `transaction_identity` equal to the
  presented `GenesisRequestIdentity`), the stable `writer.lock` record, and the
  current head's store identity;
- `guard_plan_for_genesis` strips the generation-1 path from any P37 reclamation
  plan and `assert_genesis_unlink_safe` refuses the unlink a second time;
- `replay_genesis_lineage` reads generation 1 directly, so it is independent of the
  moving head and of reclaimed intermediate generations.

Cost: one extra retained snapshot for the lifetime of the store (bounded by the
64 MiB / 128-file / 1000-transaction sandbox contract). No byte-format change, no
new wire or golden artifact, reuse of the unchanged P37 engine.

### Plan B — carry lineage inside every snapshot

Add a persistent genesis-lineage field to each V1 snapshot so any head is
self-proving. This requires changing the frozen V1 byte encoding, which
AF-PHASE-P42-EXECUTION@1 §2.2 explicitly forbids (no new HashV1 domain, no frozen
codec change, no implicit format extension). It would also invalidate every
historical corpus and is outside this phase's authority. Rejected (GHV-023 names the
blocked extension).

## Decision

**Adopt Plan A.** Generation 1 is the required retention root
(`GENESIS_GENERATION = 1`, relative path `generations/gen-1.snap`) for every
genesis-created store. Plan B is recorded as requiring separate, explicit approval.

## Consequences and verification

- Capacity: the retained root is one snapshot; under capacity pressure the runtime
  still rejects writes rather than deleting the proof (GHV-052, GL-13). Reclaiming
  ordinary business generations remains permitted (GL-05).
- GC safety: a raw P37 plan that names generation 1 is demonstrably produced
  (proving the gap), then the guard removes it; after execution generation 1 still
  exists and `replay_genesis_lineage` returns the same genesis identity (GL-04,
  GL-07, gate field `genesis_only_root_reclaimable = false`).
- Replay: `replay_genesis_lineage` is bound to the retained root, never the moving
  head (GHV-027); the P41 head-bound `replay_genesis` is preserved unchanged for the
  head-at-generation-1 case.
- Compatibility: legacy V0/V1 stores have no generation-1 genesis binding and remain
  on the read-only compatibility boundary; they cannot obtain a handoff (GHV-015).
