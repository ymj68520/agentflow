# P45 Store Provenance Classification (Topic 7)

Charter: AF-PHASE-P45-EXECUTION@1 §5, CPV-009..024.

## Nine classes

`durable::provenance::StoreProvenance`:

| Class | Cleanup authorized | Key evidence |
|---|---|---|
| `VerifiedGenesisV1Store` | yes | full V1 decode + pointer identity match |
| `VerifiedLegacyV0Store` | yes | full V0 decode under the P33 contract |
| `VerifiedLegacyV1WithoutGenesis` | no | verifiable V1 head, gen-1 absent |
| `UnprovisionedOwnedSandbox` | yes (tmp only) | marker, no committed material |
| `PartialGenesisStore` | no | `tmp/gen-1.tmp`, pointerless proof or dangling head |
| `CorruptedProtectedStore` | no | truncation, magic-only, bad digest or unknown magic |
| `ConflictingStoreIdentity` | no | frame identity vs pointer identity mismatch |
| `ForeignStore` | no | missing/foreign owner marker on a populated root |
| `UnknownProvenance` | no | unexplained files or otherwise unclassifiable layout |

## Report fields (charter §5.4)

Every report carries `evidence_source`, `identity_verified`,
`integrity_verified`, `cleanup_authorized`, `allowed_file_classes`,
`blocked_file_classes`, `reason`, the CPV `diagnostic` and the parsed pointer
generation/identity.

## Decisive rules

- Magic bytes alone never classify (CPV-013): a 12-byte magic-only frame is
  `CorruptedProtectedStore` (CPV-019).
- Format recognition failure is never legacy: unknown/altered magic maps to
  CPV-020, digest/truncation failures to CPV-018.
- A pointer is necessary but not sufficient: unparseable or identity-less
  pointers produce `UnknownProvenance`/`PartialGenesisStore`.
- Unexplained entries in the generations directory force
  `UnknownProvenance` (CPV-040).

Executable evidence: `p45_cleanup_provenance` PC-01..PC-20 and the gate-37
R-01..R-07 embedded oracle verdicts.
