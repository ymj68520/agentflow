# P43 Genesis Unlink Boundary

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Permanent retention root

Generation 1 is the unique genesis proof and a permanent retention root. The
P37 maintenance engine now enforces this internally: `LocalHistoryMaintenance::plan`
unconditionally excludes generation 1 from eligible paths, and `execute`
rejects any plan whose removal set names the root (GAV-026).

## Why caller wrappers are unnecessary

P42's `guard_plan_for_genesis`/`assert_genesis_unlink_safe` remain as
defense-in-depth, but no supported maintenance entry can reach gen-1 without
them. The raw ten-predicate eligibility proof may still flag gen-1 in
isolation (it has no genesis knowledge); the engine overrides it.

## Tests

- `tests/p43_raw_gc.rs` GA-01..GA-12.
- `p37_reclamation`, `p37_retention` and `p37_maintenance_faults` assert gen-1
  survival across normal, partial and faulted maintenance cycles.
