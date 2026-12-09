# P45 Cross-process Cleanup (Topic 13)

Charter: AF-PHASE-P45-EXECUTION@1 §11, CPV-041..048.

## Independent process

`src/bin/p45_cleanup_child.rs` is a small line-oriented independent process
with three subcommands (`classify`, `cleanup`, `identity`). It opens only
the public durable surface over the sandbox path handed to it and emits
deterministic `P45_*` lines; fail-closed rejections print
`P45_CLEANUP status=REJECTED code=<CPV|DLV>` while still exiting 0 so the
supervisor can assert the exact negative result.

## Supervised observations

`tests/p45_cross_process_cleanup.rs` runs XP45-01..07: V1 cleanup
boundary, corrupted genesis rejection (CPV-018), unknown provenance
(CPV-020), foreign owner (DLV-004), hardlink alias (CPV-032), cross-process
classification agreement and the gated SIGKILL NOT_RUN record. The ledger
test performs six independent spawns with distinct PIDs, run ids,
scenarios and input digests, and writes the 17-field ledger under
`P45_LEDGER_OUT`.

## Negative chain coverage

A cooperating process cannot promote corrupted or unknown material, cannot
widen cleanup with a foreign owner or an inode alias, and observes the same
nine-class verdict as the in-process classifier (XP45-06). Controlled
termination stays behind `AF_P34_ENABLE_CRASH_EXPERIMENT`; without it the
suite records NOT_RUN and kills nothing (CPV-047). All evidence is
run-level (CPV-048), replacing the P44 binary-name-only process references
documented in `p45-process-evidence-provenance.md`.
