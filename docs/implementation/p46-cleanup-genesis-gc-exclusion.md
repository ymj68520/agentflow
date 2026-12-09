# P46-07 Cleanup / Genesis / GC Exclusion

Charter: AF-PHASE-P46-EXECUTION@1 §7.3/§8 (permission partition).

## One lock object, four authority classes

Genesis publication, protected commit, history maintenance and cleanup all
flock the same `writer.lock` inode, so exclusion is kernel-enforced rather
than convention-based. The roles remain distinct capabilities:

| Role (charter §7.3) | Runtime realization | Contention outcome |
|---|---|---|
| ACTIVE_STORE_MAINTENANCE | commit/GC holding the exclusive domain | cleanup observes CMV-017/CMV-019 |
| RECOVERY_TEMP_CLEANUP | `crash_safe_cleanup` with `writer_active=false` | registered-generation allowlist, LCR-040 when active |
| OWNED_SANDBOX_TEARDOWN | `safe_cleanup_linearized` | exclusion + P45 provenance/identity contract |
| OBSERVATIONAL_NOOP | `CleanupOutcomeKind::NoCandidates` | no mutation, no certification |

## Evidence

- Genesis-time contention shares the flock proof of CL-01 (matrix rows
  CMV-018, threat P46-T02): `GenesisLockGuard` and `CleanupExclusionGuard`
  resolve the same `WRITER_LOCK_NAME` path and both revalidate held-fd vs
  path inode.
- GC contention: `LocalHistoryMaintenance` requires the kernel guard
  (P38/P37 suites remain green), so a cleanup attempt during maintenance
  reaches CMV-017 (CL-13, CMV-019).
- Crash cleanup keeps its supervisor `writer_active` gate and now benefits
  from the same domain when invoked through the standard entry; LCR-040
  remains the active-writer diagnostic (CL-06).
- No entry mutates outside its role: `exclusion.rs` contains zero write
  calls (MR-11), and cleanup never provisions directories (MR-09).
