# P43 Global Protected Write Entry Inventory

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Scope and method

P43 audits every release-reachable protected write entry against the sealed
`VerifiedLocalStoreAuthority` introduced in this phase. The inventory covers
the V1 durable transaction store, the V0 file transaction prototype, the
P37/P38 maintenance engines and the P41/P42 genesis/handoff surface.

## Reachable entries and disposition

| Entry | Surface | P43 disposition | Diagnostic |
|---|---|---|---|
| `LocalDurableTransactionStore::commit_with_local_store_authority` | V1 protected commit | sole authority-accepting entry | requires sealed authority |
| `LocalDurableTransactionStore::commit_idempotent_with_kernel_guard` | legacy guard-only | retired, always fails closed | GAV-001 |
| `LocalFileTransactionStorePrototype::commit_with_kernel_guard` | V0 guarded commit | retired, always fails closed | GAV-002 |
| `LocalFileTransactionStorePrototype::commit` | V0 guardless | already DLV-006, retained | DLV-006 |
| `LocalHistoryMaintenance::plan/execute` | reclamation | engine-protects gen-1 root | GAV-025..032 |
| `resolve_local_store_authority` | authority mint | only succeeds from verified lineage | GHV/GNV on failure |

## Non-authorities

A kernel writer guard, an owner marker, a sandbox admission, a static
classification, an observational verdict or a test-only fixture can never
mint store authority. The only mint path is `resolve_local_store_authority`,
which runs the full P42 lineage verifier (pointer, gen-1 proof, request
identity, empty index, lock object and head decode).

## Executable evidence

- `tests/p43_write_authority.rs` WA-01..WA-16 exercise every negative path.
- `tests/p43_legacy_compatibility.rs` LC-01..LC-12 cover read-only legacy data.
- Gate 35 (`global-store-authority-closure`) re-validates the source contract.
