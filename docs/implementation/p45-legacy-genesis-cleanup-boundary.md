# P45 Legacy / Genesis Cleanup Boundary (Topic 8)

Charter: AF-PHASE-P45-EXECUTION@1 §6.2/§6.3.

## ACTIVE_STORE_CLEANUP vs OWNED_SANDBOX_TEARDOWN

| Operation | Scope | Preconditions |
|---|---|---|
| Active store cleanup (`safe_cleanup` on a verified store) | owned orphan material only | affirmative provenance class, identity revalidation |
| Owned sandbox teardown (`safe_cleanup` on V0/unprovisioned) | legacy generations or tmp | P33 contract for valid V0 frames; tmp-only for unprovisioned |
| Maintenance (`LocalHistoryMaintenance`) | plan-eligible previous generations | kernel guard, quiescence, plan-time identities |
| Recovery cleanup (`crash_safe_cleanup`) | registered run-owned orphans | P34 marker, writer inactive, recovery known |

## Retention differences

- **Verified V1 genesis**: gen-1 proof and the pointer head are permanent at
  this entry; orphan business generations and owned tmp candidates are the
  only removable material. Hardlink aliases to protected inodes are refused
  (CPV-032).
- **Verified legacy V0**: the approved P33 broad owned cleanup is retained
  byte-for-byte for integrity-valid frames (DL-08, PC-02/19).
- **Partial/corrupt/conflicting/unknown/foreign/legacy-V1-without-genesis**:
  `cleanup_authorized=false`; the entry performs zero removals and returns
  the CPV code through `DLV::CleanupProvenanceEntry`.

## Explicit compatibility decision

Two P33 tests previously expected owned cleanup to succeed on corrupted
material (`local_durable_prototype` dl04/dl05). P45 tightens them to
fail-closed assertions (CPV-018/CPV-010) under
`P45-CLEANUP-PROVENANCE-DECISION`. The valid-frame P33 cleanup path is
unchanged, so this is a deliberate boundary tightening, not a silent change
to a frozen contract.
