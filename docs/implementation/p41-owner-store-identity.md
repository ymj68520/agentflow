# P41-05 Owner / Store Identity Binding

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/{identity,admission,publication}.rs`, `gnv.rs` GNV-029/038.

## Previous gap
The legacy `admit` entries create an owner marker as a side effect without
holding a lock, leaving a window between owner-marker creation and store
identity binding (GAP-P41-04).

## Implementation
`GenesisRequest` binds namespace, store, owner, run, epoch and canonical
material, and derives deterministic `GenesisRequestIdentity` /
`GenesisIdentity` digests (no randomness, wall clock or PID). The owner
marker is written inside `publish_locked`, under the exclusive genesis lock,
as part of the coherent publication. A foreign marker is GNV-038 and a marker
on its own is explicitly not authority (GNV-029).

## Actual test
`p41_genesis_entry::gap04_owner_marker_is_not_initialization_authority`,
`p41_genesis_identity::gi06_foreign_owner_marker_rejected`,
`p41_lock_object::lk05_owner_marker_mismatch_refused`.

## Evidence level
`LOCAL_GENESIS_ADMISSION_VERIFIED`.

## Residual blocker
The binding is local SHA-256 content evidence, not an external identity or
production PKI (GNV-054).
