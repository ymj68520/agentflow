# P44 Release Mutation Entry Inventory (Summary)

Charter: AF-PHASE-P44-EXECUTION@1 §5.2
Full 19-field write inventory and 7-field reclamation inventory:
[`p44-global-release-mutation-entry-inventory.md`](p44-global-release-mutation-entry-inventory.md).

## Machine counts

| Metric | Value |
|---|---|
| production fs-mutation call sites audited (`af-audit-runtime/src`) | 65 |
| release-reachable V0 fixture mutators | 0 |
| release-reachable V1 fixture mutators | 0 |
| unclassified release mutation entries | 0 |
| deletion entry families | 3 (maintenance engine, owned cleanup, crash cleanup) |
| `hard_link` / `symlink` creation in production durable code | 0 / 0 |
| `set_permissions` / directory removal in production durable code | 0 / 0 |
| authority classes | 6 (genesis, protected commit, maintenance, owned cleanup, non-mutating observation, test-only) |

## Closure gates

- `unclassified_release_mutation_entries = 0` is asserted structurally by
  `p44_mutation_surface::mu16_zero_unclassified_persistent_mutation_entries`
  and by gate-36 model validation.
- The inventory is regenerated from the F56 fault matrix
  (`p44_fault_matrix`, 56 rows, each carrying an `authority_class` and at
  least one evidence channel).
