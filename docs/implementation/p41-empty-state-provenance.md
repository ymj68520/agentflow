# P41-02 Empty-State Provenance

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/admission.rs` (`inspect_materials`,
`GenesisMaterialObservation::is_genuinely_fresh`, `classify_conflict`).

## Previous gap
An empty directory, a missing pointer or a matching owner marker could be
mistaken for proof that a store was never initialized (the forbidden
`NO_POINTER => NEVER_INITIALIZED` and `OWNER_MARKER_EXISTS => AUTHORITY_VALID`
inferences).

## Implementation
Provenance is established positively: a namespace is genuinely fresh only
when it has no committed pointer, no generation file, no candidate, no lock,
no unknown root entry and no foreign owner marker. Every other combination is
an explicit non-fresh phase (`GenesisPhase`) routed to recovery or conflict.
The seven forbidden inferences are pinned to GNV-026..031/043 by
`recovery::forbidden_inference_codes`.

## Actual test
`p41_legacy_compat::forbidden_inferences_are_all_rejected`,
`p41_genesis_entry::gap03_partial_store_is_not_rebuilt_as_fresh`,
`p41_sandbox_capacity::sc06_prepared_candidate_blocks_initialization`.

## Evidence level
`IN_MEMORY_RUNTIME_VERIFIED`.

## Residual blocker
A genuinely empty namespace still requires the explicit admission gate; the
observation itself never confers authority (INV-P41-01).
