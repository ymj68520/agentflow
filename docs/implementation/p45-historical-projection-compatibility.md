# P45 Historical Projection Compatibility (Topic 3)

Charter: AF-PHASE-P45-EXECUTION@1 §3.4, CPV-052.

## Gate-35 legacy-commit-closure projection

The P44 release moved two fixture constructor symbol paths inside
`legacy-commit-closure.draft.json`. P45 recovered the pre-change generation
from `p43-global-store-authority-deliverables.tar.gz` and preserves it:

```text
docs/implementation/evidence/p45-projection-history/runtime-global-store-authority/
  legacy-commit-closure.p43-generation.json
    MD5    026487dc2a9761d8f07c4634f5bdadfe
    SHA256 (recorded in the reconciliation doc)
```

Exactly one field changed (`historical_fixture_constructors`, two strings);
the schema `p43-legacy-commit-closure-v1`, status markers and GAV entries
are unchanged, and a recursive directory diff confirms every other gate-35
file is byte-identical. The artifact is INTERNAL_DRAFT / NOT_GOLDEN_FROZEN,
so the evolution is an approved versioned replacement, not a frozen-corpus
mutation. All 31 frozen `*-oracle.json` corpora remain byte-identical
(acceptance MD5 gate).

## Gate-36 inventory generation

The contradictory v1 inventory draft was archived before regeneration:

```text
.../runtime-release-mutation-surface/release-entry-inventory.p44-v1-generation.json
  MD5 b7407dcf2805febbe8a0e65fd634f4b8
```

Its v2 replacement is fully derived (see
`p45-mutation-inventory-consistency.md`). Honest aggregate wording from P45
onward is "31 oracle corpora identical plus 1 evolved gate-35 draft plus 1
versioned gate-36 inventory", never "all historical projections
byte-identical".
