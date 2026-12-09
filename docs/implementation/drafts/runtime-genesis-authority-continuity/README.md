# runtime-genesis-authority-continuity drafts (gate 34)

Internal, non-wire, non-golden draft artifacts for the P42 genesis authority
continuity closure (`spec-check genesis-authority-continuity-closure`). Every
`.draft.json` is regenerated from a deterministic projection producer in
`crates/af-spec/src/runtime_genesis_authority_continuity/projection.rs`; the gate
byte-compares the generated output against the checked-in file, so a manual edit
fails the gate until the producer and the draft are changed together.

## Status markers (all drafts)

- classification: `INTERNAL_DRAFT`
- wire compatibility: `NOT_WIRE_COMPATIBLE`
- golden frozen: `NOT_GOLDEN_FROZEN`
- freeze eligibility: `BLOCKED`
- approval / release: `RELEASE_BLOCKED`

## Byte-compared projections (8)

1. `first-commit-entry-inventory.draft.json` — release-reachable first-commit
   entry inventory with the 15-field per-entry authority audit.
2. `genesis-handoff.draft.json` — the sealed `VerifiedGenesisHandoff` and the
   store/lock/genesis identity continuity contract.
3. `genesis-lineage.draft.json` — the generation-1 proof and the Plan A storage
   decision (no frozen V1 format extension).
4. `gc-retention-roots.draft.json` — the plan-time and unlink-time genesis
   retention guards over the reused P37 maintenance engine.
5. `partial-genesis-resolution.draft.json` — the eight bounded resolution
   verdicts and the fail-closed forward-resume rule.
6. `replay-ack-receipt.draft.json` — genesis vs business receipt identity-domain
   separation and the forbidden ACK inferences.
7. `cross-process-continuity.draft.json` — the four-process
   genesis → commit → GC → replay chain and gated SIGKILL classification.
8. `continuity-sandbox-surface.draft.json` — GHV/F56/T32 counts, sandbox budget,
   legacy compatibility and the blocked governance overclaims.

## Supporting artifacts

- `ghv-registry.json` — the full 56-code GHV diagnostic registry (export-only,
  not one of the eight byte-compared projections).
- `genesis-authority-continuity-oracle.json` — the 232-case independent Python
  oracle corpus (144 RUNTIME, 64 RUNTIME_PROCESS, 12 EVIDENCE, 12 STRUCTURAL) with
  the 20-scenario tamper self-check; produced by
  `tools/genesis-authority-continuity-oracle.py`.

The P41 `runtime-store-genesis-admission` corpus is preserved unchanged and is
re-asserted as a frozen surface by this gate.
