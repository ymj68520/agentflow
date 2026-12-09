# P45-CLEANUP-PROVENANCE-DECISION

Charter: AF-PHASE-P45-EXECUTION@1 §6.3 (explicit before/after compatibility
decision).

## Decision

P45 tightens `safe_cleanup` so corrupted, partial, conflicting or unknown
stores fail closed instead of being broad-cleaned through the legacy V0
branch. The approved P33 owned-cleanup semantics for **integrity-valid
legacy V0 frames** are retained unchanged.

## Before (P44 behavior)

- `safe_cleanup` inferred "V1 lineage" from the generation-1 magic alone;
  any other state, including truncated frames, bad digests, magic-only
  headers or unparseable pointers, fell through to the broad V0 cleanup
  branch and removed regular generation files.
- Two P33 tests (`local_durable_prototype` dl04/dl05) encoded this
  fail-open behavior by asserting cleanup succeeded on corrupted material.

## After (P45 behavior)

- Cleanup first runs `classify_store_provenance`, which performs full V0/V1
  frame decode (magic, version, store identity, payload digest) and
  combines pointer, owner-marker, candidate-file and strict naming
  evidence into one of nine explicit classes.
- Only `VerifiedGenesisV1Store`, `VerifiedLegacyV0Store` and
  `UnprovisionedOwnedSandbox` authorize cleanup; every other class returns
  `DLV::CleanupProvenanceEntry(CPV-*)` with zero removals.
- dl04 now asserts CPV-018 (corrupted genesis never classified legacy) and
  dl05 asserts CPV-010 (unparseable pointer cannot establish provenance),
  with the corrupted evidence preserved on disk.
- Repeated cleanup of an already-empty owned store remains an idempotent
  success (no removable candidate).

## Scope and compatibility

- No frozen oracle corpus is modified; the 31 historical `*-oracle.json`
  files remain byte-identical.
- The valid-frame P33 path is exercised unchanged by DL-08, PC-02 and
  PC-19.
- The change is a deliberate boundary tightening mandated by INV-P45-02; it
  is recorded here rather than silently changing the old assertions.
