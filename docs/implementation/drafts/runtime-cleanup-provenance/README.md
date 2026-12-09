# runtime-cleanup-provenance gate-37 drafts

Byte-stable projections for the P45 `cleanup-provenance-closure` gate
(AF-PHASE-P45-EXECUTION@1 §14). Regenerate with:

```bash
cargo run --locked --offline -j1 -p af-spec --bin spec-check -- \
  cleanup-provenance-closure export <kind>
```

Every decisive field is derived from a source scan, the CPV registry or the
run-level process observation ledger — no hardcoded closure disposition.
The gate byte-compares all eight drafts and fails on any drift. Markers:

```text
INTERNAL_DRAFT / NOT_NORMATIVE / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN
```

The sibling `process-observation-ledger.json` is emitted by the p45
cross-process suite under `P45_LEDGER_OUT` and validated structurally by
the gate (distinct run/scenario/input tuples, full §11.3 field set).
