# P45 Mutation Inventory Consistency (Topic 2)

Charter: AF-PHASE-P45-EXECUTION@1 §4/§14, CPV-049/050.

## The P44 defect

The gate-36 `release-entry-inventory.draft.json` simultaneously reported
`all_entries_classified=false`, `unclassified_mutation_entries=0` and
`disposition=CLOSED`. Root causes (EA-01):

1. `entry_count=56` counted F56 matrix rows, not filesystem call sites.
2. Three MSV rows carried the non-canonical class `"evidence governance"`.
3. The zero count and CLOSED disposition were hardcoded literals.
4. The validator never cross-checked the three fields.

## The P45 correction

- A source scanner
  (`af-spec::runtime_cleanup_provenance::production_token_count`) counts
  mutation tokens outside `#[cfg(test)]` modules and reconciles them with an
  explicit 11-file registry of canonical authority classes.
- All P44 matrix rows now carry one of the six canonical classes; gate-36
  validation rejects any non-canonical value.
- The v2 inventory projection reports `fault_matrix_rows`,
  `registered_mutation_files` and `actual_fs_mutation_call_sites` (45) as
  distinct fields, and derives `all_mutation_entries_classified`,
  `unclassified_mutation_entries`, `inventory_consistency_verified` and
  `disposition`. `CLOSED` is emitted only when every predicate holds.
- Gate-37 hard rule: a CLOSED disposition with unclassified entries makes
  the gate fail (`HardcodedClosureDispositionRejected`, CPV-050).

## Measured state

```text
registered mutation files: 11
production mutation token sites: 45
unclassified: 0
disposition: CLOSED (derived)
```

The v1 P44 generation is preserved under
`docs/implementation/evidence/p45-projection-history/runtime-release-mutation-surface/`.
