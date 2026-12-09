# P45 Cleanup Entry Inventory (Topic 6)

Charter: AF-PHASE-P45-EXECUTION@1 §4.1.

The full dual-layer, 19-field inventory is the machine-backed document
[`p45-cleanup-mutation-entry-inventory.md`](p45-cleanup-mutation-entry-inventory.md).
This topic note records the audit method and closure properties.

## Public operation entries (layer 1)

1. `durable::safe_cleanup(root, owner)` — owned cleanup, now provenance-gated.
2. `durable::crash::cleanup::crash_safe_cleanup(...)` — allowlisted recovery cleanup.
3. `durable::LocalHistoryMaintenance::plan/execute` — plan-gated maintenance.
4. Genesis and protected-commit publication entries — write paths, never
   reachable from the cleanup entries.

## Final mutation points (layer 2)

45 production token sites across 11 files, every one covered by the gate-37
registry with a canonical authority class. The gate scanner fails on both an
unregistered token site (unclassified entry) and a registered file whose
production token count is zero (stale entry).

## Closure properties

- zero `hard_link`/`fs::symlink(` creation in production durable code;
- zero `remove_dir`/`set_permissions` in production durable code;
- every unlink sits behind containment, provenance and identity checks;
- no release-reachable mutation entry exists outside the six canonical
  authority classes;
- the testkit's sole writer lives in the unpublishable, dev-only crate.
