# P45 Unlink-time Revalidation (Topic 11)

Charter: AF-PHASE-P45-EXECUTION@1 §7.2, CPV-026/036.

## safe_cleanup

Before every unlink the entry captures a `PlannedIdentity`, checks any
hardlink alias against the protected genesis/head inode set (CPV-032),
compares the parent directory against the pass-start baseline
(CPV-028) and calls `revalidate_candidate` (CPV-027/029). An empty
generations/tmp directory returns as an idempotent no-op, so repeated
cleanup of an already-cleaned owned store stays successful.

## LocalHistoryMaintenance

The engine stores `planned_identities: Vec<(relative path,
PlannedIdentity)>` captured during `plan()`. At `execute()`, immediately
before the single `remove_file`, the current `lstat` evidence is compared
to the stored plan-time identity:

- drift or symlink swap → `HRV::StaleReclamationPlanRejected` (HRV-011),
  cross-referenced to CPV-036;
- containment failure → `HRV::ReclamationPathEscapesSandbox` (HRV-008).

The second disk-head confirmation (head generation and index digest)
remains, so a moved head (UB-10) or a swapped eligible inode (UB-11) both
fail with zero removals. The existing GAV-026 genesis unlink refusal is
unchanged.

## Why two observation points

A back-to-back capture/revalidate inside one call narrows the race window
and detects swaps during iteration; the maintenance engine additionally
compares against plan-time evidence across the plan→execute gap. Both
levels are honest cooperative-process safety, not hostile-process
isolation.
