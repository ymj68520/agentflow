# P41-11 Legacy V0 / V1 Compatibility

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/recovery.rs` (`StoreProvenance`, `classify_store_provenance`),
`replay.rs`, GNV-041..048.

## Previous gap
Historical recovery could be misused to manufacture genesis evidence for a
legacy V0/V1 store or to reinitialize it on a missing index (GAP-P41-08).

## Implementation
Provenance is reported relative to the presented request:
`NEWLY_VERIFIED_GENESIS_STORE` only when generation-1 binds that request
identity; otherwise an existing V1 store is `EXISTING_VALID_LEGACY_STORE`, a
non-V1 head is `LEGACY_V0_READ_ONLY`, and unreadable material is `CORRUPTED`.
No V0 byte is migrated, no empty index is fabricated (GNV-044), and replay
against a legacy head refuses with GNV-041 rather than inventing a genesis.

## Actual test
`p41_legacy_compat::{provenance_distinguishes_genesis_from_legacy_v1,legacy_v0_is_read_only_and_not_reinitialized,legacy_v1_replay_does_not_fabricate_genesis}`,
`p41_genesis_identity::gi14_legacy_v0_not_misjudged_fresh`.

## Evidence level
`LEGACY_HISTORY_BOUNDARY_VERIFIED`.

## Residual blocker
The V0/V1 codecs stay frozen; genesis uses an internal V1 frame and never
modifies historical bytes.
