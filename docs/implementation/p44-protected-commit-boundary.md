# P44 Protected Commit Boundary

Charter: AF-PHASE-P44-EXECUTION@1 §7.2 / §9

## Sole accepting entry

`LocalDurableTransactionStore::commit_with_local_store_authority` requires a
sealed `VerifiedLocalStoreAuthority` minted only by
`resolve_local_store_authority` over a verified genesis lineage. Every
commit revalidates proof integrity, lock dev/inode continuity and the
current disk head inside the exclusive boundary.

## Retired and closed entries

- `commit_idempotent_with_kernel_guard` → GAV-001, zero I/O (nameable for
  source compatibility, FE-10).
- `commit_with_kernel_guard` (V0) → GAV-002, zero I/O.
- private locked algorithm `commit_idempotent_locked` → E0624 externally
  (FE-09, probe 234).
- snapshot/pointer direct publication → compile-closed (probes 243/244,
  MSV-009..016).

## P44 evidence

- positive authority commit still succeeds (gate-36 R-02, WA suites).
- stale disk head rejected (MU-15, R-06 in gate 35, DTI/GAV codes).
- lock object replacement caught by inode identity (MU-14, KL-07/08).
- foreign store identity and fixture stores cannot resolve an authority
  (MU-13, PV-05/06/14).
- every rejection leaves pointer, generation set, index, permit history and
  receipts unchanged (INV-P44-08, asserted per case).

Gate projection: `protected-commit-authority.draft.json`.
