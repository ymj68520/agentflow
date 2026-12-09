# P44 Maintenance and Cleanup Boundary

Charter: AF-PHASE-P44-EXECUTION@1 §7.3 / §7.4 / §10 (DL-01..DL-08)

## Three deletion paths, each authority-classified

1. **Maintenance engine** (`LocalHistoryMaintenance::plan/execute`,
   `AUTHORIZED_MAINTENANCE`): kernel guard, quiescence, reader pins, stale-plan
   HRV-011, engine-internal gen-1 refusal (GAV-025/026). Pins and the current
   head are honored.
2. **Owned cleanup** (`safe_cleanup`, `AUTHORIZED_OWNED_CLEANUP`): owner-marker
   equality, strong traversal/symlink containment.
3. **Crash cleanup** (`crash_safe_cleanup`, `AUTHORIZED_OWNED_CLEANUP`):
   explicit registration allowlist, pointer-orphan rule and the P44 symlink
   fail-closed check.

## P44 hardening

`safe_cleanup` previously removed every file in `generations/` for any
store. It now distinguishes layouts by the generation-1 frame magic:

- V1 genesis-lineage stores (`AFP36LS1` gen-1): the generation-1 proof and
  the current pointer-referenced head are never removed; superseded
  generations remain owned-cleanup material (DL-01/DL-02, gate-36 R-05).
- Legacy V0 fixture stores (`AFP33LS0` gen-1): original P33 semantics
  retained, because their generation 1 is ordinary legacy data, not a
  genesis proof (DL-08, gate-36 R-06).

The crash cleanup containment helper now rejects symlink components
(DL-07, MSV-037), matching the strong store-level helper. Unknown-ownership
and foreign-run files remain preserved (DL-05/DL-06, MSV-035/036); repeated
cleanup never widens the removable set (DL-08, MSV-038).

The pointer, owner marker and lock object are outside the cleaned
directories in every layout, so cleanup can never replace commit or
maintenance authority (MSV-020).

Gate projection: `maintenance-cleanup-boundary.draft.json`.
