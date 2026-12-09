# runtime-store-genesis-admission (P41 Gate 33 draft projections)

> INTERNAL DRAFT / EXPERIMENTAL_BYTES / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN /
> freeze_eligibility=BLOCKED / ratified=false / RELEASE_BLOCKED

This directory holds the eight byte-compared draft projections and the
independent 224-case oracle corpus for P41 store genesis admission
(AF-PHASE-P41-EXECUTION@1 §16, §17). Every `*.draft.json` is generated
exclusively through:

```bash
cargo run --locked --offline -j1 -p af-spec --bin spec-check -- \
  store-genesis-admission export <kind> > <name>.draft.json
```

Hand-editing any projection makes the gate's phase-3 byte comparison fail.
The gate never writes these files itself; regeneration is an explicit,
auditable step.

## Projections (eight, matching the gate dispatch)

| Draft file | Export kind | Content |
| --- | --- | --- |
| `genesis-entry-inventory.draft.json` | `genesis-entry-inventory` | release-reachable entries and their authority source |
| `fresh-namespace-admission.draft.json` | `fresh-namespace-admission` | sealed fresh-namespace freshness conditions |
| `lock-and-owner-identity.draft.json` | `lock-and-owner-identity` | O_EXCL + held-flock lock domain and owner binding |
| `publication-and-ack.draft.json` | `publication-and-ack` | coherent generation-1 publication and ACK ordering |
| `partial-genesis-recovery.draft.json` | `partial-genesis-recovery` | forbidden inferences and controlled-child recovery |
| `replay-conflict.draft.json` | `replay-conflict` | idempotent replay and same/different-material conflicts |
| `legacy-and-evidence.draft.json` | `legacy-and-evidence` | V0/V1 provenance boundary and no-fabrication rule |
| `sandbox-and-surface.draft.json` | `sandbox-and-surface` | resource budgets, release probes and governance non-claims |

Additional exports not part of the byte-compared eight: `gnv-registry`
(the 56 GNV codes) and `oracle-actual` (the embedded gate oracle verdicts).

## Independent oracle corpus

`store-genesis-admission-oracle.json` is produced by the stdlib-only
independent oracle and is never hand-written:

```bash
python3 -I tools/store-genesis-admission-oracle.py
```

It contains 224 cases across ten groups (A..J) over four mutually exclusive
channels — RUNTIME (140), RUNTIME_PROCESS (56), STRUCTURAL (12) and EVIDENCE
(16) — plus 18 tamper self-check scenarios. A tampered corpus must fail the
strict validator. The embedded gate oracle is a separate, smaller executed
suite; the independent oracle is the 224-case authority referenced by the
machine-field contract.

## Scope and non-claims

A local genesis identity, an `O_EXCL` creation and a cooperative advisory
`flock` are not hostile same-UID isolation, production trust, an external
identity or power-loss durability. Release readiness stays
`RELEASE_BLOCKED` while those limits stand (GNV-054..056).
