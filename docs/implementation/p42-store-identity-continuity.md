# P42 store identity continuity

## Invariant (INV-P42-03)

The handoff must preserve the store identity rather than regenerate it. The
`store_identity` bound at genesis is the same string observed by every later
process, transaction and reclamation run.

## How it is enforced

- `verify_genesis_lineage` decodes the generation-1 proof and requires its
  store identity to equal the `GenesisRequest.store_identity`; the current head
  snapshot must decode for the same identity (`GHV-010` on mismatch).
- `verify_genesis_handoff` cross-checks the protected-bootstrap observation and
  the independent lineage observation: same store identity, same head
  generation (`GHV-014`), same lock inode (`GHV-011`).
- `commit_first_ordinary_transaction` re-runs lineage verification after the
  business commit and fails if the store identity changed; the business receipt
  and the retained genesis receipt carry the same store identity.
- No code path rebuilds the `LocalDurableTransactionStore` with a new identity:
  the live handle returned by the bootstrap is reused for every ordinary
  commit. Attempting to regenerate the identity is named `GHV-021`.

## Evidence

- `ho06_store_and_lock_identities_preserved_across_handoff` — handoff identity
  equals the genesis receipt identity and lock inode.
- `gl12_store_identity_unchanged_across_gc` — identical store, genesis and lock
  identity before and after guarded reclamation.
- `ho08_handoff_survives_reopen_after_head_advanced` — a fresh process-equivalent
  reopen at head 3 still reports the genesis store identity.
- cross-process `xp_process_a_b_c_d_preserve_one_genesis` — one store identity
  across four independent processes.

The initial protected history (the empty genesis state) is preserved: ordinary
commits extend the cumulative index but never overwrite or reinitialize the
store, and the gate field `genesis_identity_preserved = true` is derived from
the executed `D-01` verdict.
