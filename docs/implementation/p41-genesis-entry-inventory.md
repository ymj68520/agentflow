# P41-01 Genesis Entry Inventory

> source → previous gap → implementation → actual test → evidence level → residual blocker
> INTERNAL DRAFT / NON_NORMATIVE / RELEASE_BLOCKED

## Source
`durable/genesis/{identity,admission,lock,publication,recovery,replay}.rs`,
`gnv.rs`, `p41_matrix.rs`, and the audited legacy entries in
`durable/{tx_store,store,bootstrap,static_classification}.rs`.

## Previous gap
P40 retired guardless *recovery* but left first creation unguarded: the
lock-free `classify_*` / empty-`open` surface could report an empty or
prepared namespace without any entry proving the caller was allowed to
initialize it (GAP-P41-01).

## Implementation
Every release-reachable entry is classified by authority source
(`P41-STORE-GENESIS-ENTRY-INVENTORY`). Observational entries return
`ObservedStoreHint` / `GenesisMaterialObservation`, whose
`grants_genesis_authority()` is always `false`. Only
`admit_fresh_genesis` mints the sealed `VerifiedFreshNamespace` /
`GenesisAdmission` (crate-private constructors, provenance token
`TEST_ONLY_VERIFIED_FRESH_NAMESPACE`). Unexplained root material returns
GNV-007 before any conflict classification.

## Actual test
`p41_genesis_entry::gap01_empty_observation_is_not_genesis_authority`,
`p41_sandbox_capacity::sc02_unknown_file_blocks_fresh_claim`; release probes
205–216 prove external crates cannot construct the sealed types.

## Evidence level
`IN_MEMORY_RUNTIME_VERIFIED` (structural non-authority) and
`LOCAL_GENESIS_ADMISSION_VERIFIED` (gate path).

## Residual blocker
None inside the local cooperative scope; hostile same-UID forgery remains
blocked by the OS-MAC gap (GNV-056).
