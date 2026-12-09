# P46-06 Cleanup/Commit Exclusion

Charter: AF-PHASE-P46-EXECUTION@1 §7/§8 (INV-P46-01/02).

## The P45 gap and the P46 closure

P45 `safe_cleanup` proved owner marker, provenance and per-file identity but
acquired no kernel lock, so a cooperating committer could hold
`writer.lock` while cleanup enumerated the same directories. P46 adds
`CleanupExclusionGuard` (`durable/exclusion.rs`), which takes the **same
stable `writer.lock` object** through a non-blocking exclusive `flock`
before any directory is read.

## Shared domain holders

| Holder | Operation | Lock behavior |
|---|---|---|
| `LocalKernelWriterGuard` | protected commit | exclusive flock |
| `GenesisLockGuard` | genesis publication | O_EXCL create + exclusive flock |
| `LocalHistoryMaintenance` | GC/maintenance | kernel guard + quiescence proof |
| `CleanupExclusionGuard` | cleanup | non-blocking exclusive flock |
| reader sessions | protected reads | shared flock (blocks exclusive cleanup) |

## Measured behavior (CL-01..CL-16, XP46-01..)

- Contended domain → `CMV-017` deferral with zero removals (CL-01, XP46-01).
- Reverse contention: a writer guard request fails `KLV-001` while cleanup
  holds the domain (CL-02, XP46-02).
- In-flight `tmp/gen-N.tmp` and unpublished generations survive contended
  cleanup (CL-03/CL-04, XP46-03/04): `inflight_commit_material_unauthorized_deletions = 0`.
- Re-admission after guard release (CL-07, XP46-06); legal commit after
  cleanup (CL-14, XP46-16).
- Reader shared lock forces the same CMV-017 deferral (CL-13, XP46-15).
- Absent lock object → explicit `AbsentNoCooperativeWriter` observation; no
  file is created, preserving legacy/marker-only layouts.
- Scope: advisory flock coordinates cooperating same-UID processes only;
  hostile replacement remains a documented non-claim (CMV-054).
