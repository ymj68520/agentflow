# P45-P44-MUTATION-INVENTORY-RECONCILIATION (EA-01)

Charter: AF-PHASE-P45-EXECUTION@1 §3.3
Artifact:
`docs/implementation/drafts/runtime-release-mutation-surface/release-entry-inventory.draft.json`
Producer:
`crates/af-spec/src/runtime_release_mutation_surface/projection.rs::release_entry_inventory_json`

## 1. The observed machine contradiction

The P44 gate-36 draft carries all three of these fields simultaneously:

```json
"all_entries_classified": false,
"unclassified_mutation_entries": 0,
"disposition": "CLOSED",
"entry_count": 56
```

A CLOSED disposition with zero unclassified entries cannot coexist with
`all_entries_classified=false`. Gate 36 byte-compares the projection but
never cross-validates these fields against each other, so the contradiction
shipped green.

## 2. Producer forensics (each field traced to source)

| Field | P44 producer expression | Nature |
|---|---|---|
| `entry_count` | `p44_fault_matrix().len()` = 56 | F56 **diagnostic matrix rows**, not filesystem call sites |
| `all_entries_classified` | `classes_covered.iter().all(\|c\| authority_classes.contains(c))` | computed |
| `unclassified_mutation_entries` | literal `0` | hardcoded |
| `disposition` | literal `"CLOSED"` | hardcoded |

### 2.1 Why the computed predicate is false

The F56 metadata function in `crates/af-audit-runtime/src/p44_matrix.rs`
assigns three evidence-governance rows (MSV-051 `RuntimeRejectionNeedsExecutionEvidence`,
MSV-052 `CompileRejectionNeedsOwnSpan`, MSV-053 `ProcessCaseNeedsChildEvidence`)
the class string `"evidence governance"`, which is not one of the six
canonical authority classes
(`AUTHORIZED_GENESIS / AUTHORIZED_PROTECTED_COMMIT / AUTHORIZED_MAINTENANCE /
AUTHORIZED_OWNED_CLEANUP / NON_MUTATING_OBSERVATION / TEST_ONLY_NON_RELEASE`).
The predicate therefore correctly evaluates to `false`.

### 2.2 What `entry_count=56` actually measures

It is the F56 fault-matrix row count. The human P44 audit
(`p44-global-release-mutation-entry-inventory.md`) separately reports 65
production fs-mutation call sites from a wider token sweep
(`OpenOptions`/`File::create`/`fs::write`/`create_dir*`/`rename`/`copy`/
`hard_link`/`symlink`/`remove_*`/`set_len`/`set_permissions`). The matrix
row count and the real call-site count are different metrics and were
placed behind one field name. A raw token sweep today returns 120 hits,
which includes string literals inside matrix modules, doc comments and
`#[cfg(test)]` modules — confirming that a text count alone cannot drive a
closure verdict.

### 2.3 Gate-36 validator gap

`validate_release_mutation_surface` only checks that every F56 row has a
non-empty `authority_class` string and an evidence channel. It never checks
canonical-class membership, never compares the projection fields against
each other, and never scans source for mutation tokens missing from the
inventory.

## 3. Findings against the six charter questions

1. **Is 56 the real mutation-entry count?** No — it is the F56 matrix row
   count. The real production call-site population is the audited set
   documented in the P44 global inventory (65 sites under the wide sweep
   definition) and must be re-derived by a machine scanner in P45.
2. **Semantics of `all_entries_classified`?** In P44 it means "every class
   used by an F56 row is canonical". The name implies a stronger claim
   (every real mutation entry is classified) that the producer does not
   substantiate.
3. **Unrecorded real file operations?** No evidence of an unrecorded
   *release-reachable persistent writer* (the P44 fixture closure holds),
   but the machine projection cannot prove it because no source scan is
   wired to the field.
4. **How is `unclassified_mutation_entries` computed?** It is not computed;
   it is a hardcoded zero.
5. **Is `CLOSED` derived or fixed?** Fixed string literal.
6. **Does gate 36 validate consistency?** No.

## 4. Correction contract (implemented under gate 37, not a literal flip)

The charter forbids changing `false` to `true` without completing the real
entry/source/check work. P45 therefore:

1. Reclassifies the MSV-051/052/053 matrix rows to the canonical
   `NON_MUTATING_OBSERVATION` class (they are evidence predicates that
   perform no filesystem mutation), with a test pinning every F56 row to a
   canonical class.
2. Builds a real production mutation-entry registry (the
   P45-CLEANUP-MUTATION-ENTRY-INVENTORY, 19 fields per entry) covering both
   layers — public operation entries and the final filesystem mutation
   points — and a source scanner in gate 37 that fails if any production
   mutation token is not covered by a registered entry.
3. Reworks the gate-36 projection producer to schema `v2` with explicit,
   fully-derived fields:
   - `fault_matrix_rows` (56, explicit),
   - `actual_fs_mutation_call_sites` (scanner-derived),
   - `all_entries_classified` (derived: registry complete AND every entry
     canonical AND scanner coverage exhaustive),
   - `unclassified_mutation_entries` (derived count, never a literal),
   - `inventory_consistency_verified` (cross-field predicate),
   - `disposition` (derived; `CLOSED` only when the predicates pass).
4. Gate 37 enforces the decisive rule from charter §14.2: when
   `all_entries_classified=false`, a `CLOSED`/full-PASS combination is a
   hard validation error.
5. The corrected gate-36 draft is regenerated by its producer (byte
   comparison stays 8/8) and the v1→v2 generation, hashes and field diff
   are recorded in the P44 final evidence addendum alongside the EA-02
   projection history.

## 5. Disposition

The P44 contradiction is real but its substantive safety claim (no
release-reachable unclassified persistent writer) remains supported by the
P44 compile/reachability harness. The defect is evidence-contract
integrity: matrix rows were presented as an entry inventory and two
closure fields were hardcoded. It is closed only by the machine-derived
registry and cross-field validation specified above; until then the P44
draft must be quoted as internally inconsistent, not as closure proof.
