# P41-09 Genesis Replay and Conflict

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/{identity,replay}.rs`, GNV-033..040.

## Previous gap
A retried or competing request could create a second logical store or
overwrite an existing genesis (INV-P41-06).

## Implementation
`replay_genesis` reads the committed generation-1 snapshot and compares its
bound genesis request identity with the presented request. The identical
request returns the identical genesis (idempotent, no new generation,
GNV-039 fact); a different request identity on the same store conflicts
(GNV-036). `detect_binding_conflict` rejects the same request slot bound to
different canonical material (GNV-034). Corrupt generation-1 fails closed
(GNV-048) and a missing lock is GNV-015.

## Actual test
`p41_genesis_identity::gi02_15_same_request_same_material_is_idempotent`,
`gi03_16_same_slot_different_material_conflicts`,
`gi11_corrupted_generation_fails_closed`,
`p41_partial_genesis::cg10_11_second_process_replay_is_idempotent`.

## Evidence level
`LOCAL_GENESIS_REPLAY_VERIFIED`.

## Residual blocker
Replay proves local content identity, not multi-process linearization under
a hostile actor.
