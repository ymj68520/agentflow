# runtime-release-mutation-surface drafts (gate 36)

Internal, non-wire, non-golden draft artifacts for the P44 release mutation
surface closure (`spec-check release-mutation-surface-closure`). Every
`.draft.json` is regenerated from a deterministic projection producer in
`crates/af-spec/src/runtime_release_mutation_surface/projection.rs`; the gate
byte-compares the generated output against the checked-in file, so a manual
edit fails the gate until the producer and the draft are changed together.

## Status markers (all drafts)

- classification: `INTERNAL_DRAFT`
- wire compatibility: `NOT_WIRE_COMPATIBLE`
- golden frozen: `NOT_GOLDEN_FROZEN`
- freeze eligibility: `BLOCKED`
- approval / release: `RELEASE_BLOCKED`

## Byte-compared projections (8)

1. `release-entry-inventory.draft.json` — every release-reachable persistent
   mutation entry with its authority class; zero unclassified writers, zero
   release-reachable fixture mutators.
2. `fixture-compilation-boundary.draft.json` — the removed fixture methods,
   own-span E0599 external rejection and the unpublishable testkit boundary.
3. `genesis-publication-authority.draft.json` — the O_EXCL + flock genesis
   publication contract and fixture-promotion rejection.
4. `protected-commit-authority.draft.json` — the sealed authority commit path
   and the retired GAV-001/GAV-002 entries.
5. `maintenance-cleanup-boundary.draft.json` — engine maintenance, owned
   cleanup V1 retention (gen-1 proof + current head) and crash cleanup.
6. `store-provenance.draft.json` — the five provenance classes and the rule
   that valid bytes/digests are never source authentication.
7. `cross-process-mutation.draft.json` — independent process positive and
   negative mutation chains and the SIGKILL experiment gate.
8. `release-readiness.draft.json` — the MSV-001..056 registry summary, F56/T32
   matrix sizes and the governance non-claims keeping release blocked.

## Oracle corpus

`release-mutation-surface-oracle.json` is the pretty-printed output of the
embedded oracle (`oracle-actual` export): 17 verdicts across RUNTIME,
RUNTIME_PROCESS, STRUCTURAL and EVIDENCE channels, each backed by a real
sandbox execution, an independent child process or a source-level structural
check. No verdict is satisfied by an enum existing alone.

The companion independent oracle is
`tools/release-mutation-surface-oracle.py` (248 cases, stdlib only) with its
own `--self-check` tamper mode.
