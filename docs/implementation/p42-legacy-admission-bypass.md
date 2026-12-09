# P42 legacy admission bypass

## Finding

The two legacy admissions remain reachable for a first protected commit on a
pointer-less sandbox. This is confirmed by execution, not inferred from the
symbol names:

- **GAP-P42-01 (V1)** — `LocalDurableTransactionStore::admit` writes the owner
  marker and returns a generation-0 handle; `LocalKernelWriterGuard::acquire`
  then opens `writer.lock` with `create(true)` and
  `commit_idempotent_with_kernel_guard` publishes `gen-1.snap` with an ordinary
  business identity and no genesis. Test `gap01`, child `legacy-v1`.
- **GAP-P42-02 (V0)** — `LocalFileTransactionStorePrototype::admit` plus
  `commit_with_kernel_guard` publishes a V0 `gen-1.snap`. Test `gap02`.
- **GAP-P42-03** — the kernel guard can establish a lock object for a namespace
  whose identity is incomplete, because it uses `create(true)` rather than the
  genesis O_EXCL (`create_new(true)`) primitive. Test `gap03`.

## Why this is not an authority escape

The bypass is confined to the **legacy plane**. A store produced this way cannot
obtain a sealed handoff:

- its generation-1 `transaction_identity` is an ordinary transaction id that no
  well-formed `GenesisRequest` can derive, so `verify_genesis_handoff` /
  `verify_genesis_lineage` reject it with `GHV-015`;
- a V0 frame additionally fails the V1 proof check (`GHV-013`);
- an observation or an owner marker alone cannot construct a
  `VerifiedGenesisHandoff` (`GHV-008`), whose constructor is `pub(crate)`
  (release probes 217/219).

The decisive gate field
`legacy_admit_to_unverified_first_commit_on_genesis_plane = 0` records that no
genesis-plane first commit occurs through these entries. The historical commit
behavior of the P33/P36 paths is intentionally preserved (no frozen test
changed); P42 adds the authority boundary rather than deleting the legacy API.

## Disposition

Legacy `admit` keeps the Plan-C historical compatibility role: readable,
recoverable through the protected bootstrap, but never relabelled as a verified
genesis and never the source of a `VerifiedGenesisHandoff`.
