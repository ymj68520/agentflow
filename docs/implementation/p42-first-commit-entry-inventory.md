# P42 first-commit entry inventory (topic)

This is the §20.1 topic index for the global first-protected-commit reachability
audit. The full 15-field per-entry inventory, including the executable
GAP-P42-01..08 disposition, lives in
[`p42-first-protected-commit-entry-inventory.md`](p42-first-protected-commit-entry-inventory.md).

## Audited symbol set

- `LocalFileTransactionStorePrototype::admit` (V0) and
  `LocalDurableTransactionStore::admit` (V1);
- `LocalKernelWriterGuard::acquire` / `try_acquire`;
- `commit_with_kernel_guard`, `commit_idempotent_with_kernel_guard`,
  `commit_barriered`;
- `VerifiedLocalBootstrapSession::open`;
- `admit_fresh_genesis`, `verify_genesis_handoff`,
  `commit_first_ordinary_transaction`;
- `LocalHistoryMaintenance::plan` / `execute`;
- `replay_genesis_lineage`, `classify_partial_resolution`, `forward_resume`;
- the observational classifiers `inspect_materials`, `classify_v1_static`,
  `classify_bootstrap_admission`.

## Headline conclusions

1. The two legacy `admit` entries can reach a first protected commit on a fresh
   sandbox with no genesis (GAP-P42-01/02 confirmed), and the kernel guard can
   create a lock on an identity-incomplete store (GAP-P42-03). These remain
   reachable only on the legacy plane and cannot mint a sealed handoff
   (GHV-015/GHV-013).
2. On the genesis plane a first protected commit exists only through
   `VerifiedGenesisHandoff` and `commit_first_ordinary_transaction`; there is no
   public handoff constructor (release probes 217/219).
3. Observation-only entries carry no authority (GHV-008); the generation-1 proof
   is a non-reclaimable retention root and replay is proof-bound.

The gate-34 decisive count
`new_store_commit_without_genesis_authority = 0` (genesis plane) is derived from
the executed embedded oracle, not from this documentation.
