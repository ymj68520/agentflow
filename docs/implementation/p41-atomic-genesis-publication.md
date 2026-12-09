# P41-06 Atomic Genesis Publication

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/publication.rs` (`publish_locked`, `LocalGenesisReceipt`,
`GenesisFaultPoint`), reusing `durable/snapshot_v1.rs` and the P33/P36
commit sequence.

## Previous gap
Identity material and authoritative state could in principle land in
separate steps, returning initialization success before the genesis identity
was durable (GAP-P41-05).

## Implementation
Store identity, genesis identity, owner/epoch, the empty protected state, an
empty but valid `DurableTransactionIndex` and the commit pointer are bound
into one generation-1 `LocalDurableSnapshotV1`. Publication reuses the proven
temp-write/sync → generation rename/dir-sync → pointer candidate/sync →
second disk-head read → lock revalidation → pointer rename → root dir-sync
sequence; no second commit algorithm is introduced (GENESIS_FORMAT decision).

## Actual test
`p41_genesis_entry::happy_path_publishes_one_coherent_genesis`,
`p41_fault_injection::every_fault_fails_closed_with_its_injected_diagnostic`,
gate projection `publication-and-ack`.

## Evidence level
`LOCAL_GENESIS_PUBLICATION_OBSERVED`.

## Residual blocker
Local file ordering is not power-loss atomicity; device-cache behavior is
untested (GNV-055).
