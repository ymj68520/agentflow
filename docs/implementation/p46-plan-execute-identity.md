# P46-08 Plan/Execute Identity Continuity

Charter: AF-PHASE-P46-EXECUTION@1 §10.

## Identity facts captured across the cleanup boundary

| Fact | Plan time | Execute time | Drift diagnostic |
|---|---|---|---|
| Store identity | provenance frame/pointer decode | unchanged under held domain | CMV-025 |
| Lock identity | `CleanupExclusionGuard` held fd inode | `revalidate_identity()` vs path | CMV-026 |
| Target file identity | `PlannedIdentity::capture` lstat | `revalidate_candidate` before unlink | CMV-027 / CPV-027 |
| Parent directory identity | per-directory baseline inode | compared per candidate | CMV-028 / CPV-028 |
| Disk head | pointer generation read under the domain | protected-head set | CMV-029 |
| Retention root | genesis/head/reader-pin rules | same rules gate every unlink | GAV-026/CPV-033/034 |

## Evidence

- Lock inode replacement after acquisition fails `revalidate_identity` with
  CMV-026 (CL-10, gate R-05).
- File and parent inode swaps retain the P45 fail-closed behavior inside the
  held domain (CL-11/CL-12, UB-01..UB-12 regression suite green).
- The authoritative disk head is read only after the domain is entered
  (CMV-031); the source-order test MR-09/MR-14 proves no unlink precedes the
  exclusion acquisition.
- Hardlink aliases to protected inodes are refused under the domain as well
  (CPV-032, CL gate R-08).
- Residual: cooperative advisory locks cannot stop a hostile same-UID
  process from replacing path names; the held flock protects the inode, and
  revalidation closes the detectable window. OS mandatory access control is
  out of scope (CMV-054).
