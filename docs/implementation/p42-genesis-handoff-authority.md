# P42 genesis handoff authority

## The sealed capability

`VerifiedGenesisHandoff` is the only authority that connects a verified genesis
to a live `LocalDurableTransactionStore`. It has no public constructor and no
conversion from an observational verdict; only `verify_genesis_handoff` can mint
one (provenance `TEST_ONLY_VERIFIED_GENESIS_HANDOFF`, release probes 217/219).

## Verification sequence (INV-P42-01/02)

1. reopen the store through the P39 protected bootstrap under a real shared
   reader guard (`bootstrap_v1`), so the current head is observed lock-first;
2. independently run `verify_genesis_lineage`: generation-1 proof decodes as V1
   with `generation == 1`, `previous_generation == None`, an empty business
   index and a `transaction_identity` equal to the presented genesis request
   identity; the stable `writer.lock` record names the same store; the current
   head decodes for that store at generation ≥ 1;
3. cross-check the bootstrap and lineage planes (same store identity, same head
   generation, same lock inode) before minting the handoff;
4. release the shared reader guard before any writer guard is acquired (§6.3),
   carrying only owned decoded values into the sealed token.

## First ordinary transaction

`commit_first_ordinary_transaction` reuses the unchanged P36 commit sequence on
the single live handle — there is no second transaction index, commit pointer,
hash chain, permit ledger or append state. Around that commit it:

- re-verifies lineage before and after the write (GHV-022 if the genesis is
  lost);
- acquires a fresh `LocalKernelWriterGuard` on the same lock and re-validates
  the inode (GHV-011 on drift);
- confirms the generation-1 proof file and digest are unchanged (GHV-019);
- rejects any business transaction that reuses the genesis request identity
  slot (GHV-020, no second genesis);
- returns a `GenesisHandoffReceipt` pairing the ordinary `DurableTransactionReceipt`
  with the unchanged lineage, making the two receipt domains explicit.

## Evidence

HO-01..HO-16 (`p42_handoff.rs`), gate field `genesis_handoff_verified = true`,
embedded oracle cases `C-01..C-03`, `D-01`, and the independent process chain
`H-01`. A wrong-material request is rejected (`GHV-015`, HO-15) and a legacy
store cannot obtain a handoff (`ho_legacy_v1_store_cannot_obtain_genesis_handoff`).
