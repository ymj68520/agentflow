# P44 Store Provenance Classification

Charter: AF-PHASE-P44-EXECUTION@1 §8 (PV-01..PV-16), INV-P44-04/05

## Provenance states

`StoreProvenance`: `Unprovisioned`, `NewlyVerifiedGenesisStore`,
`ExistingValidLegacyV1Store`, `LegacyV0ReadOnly`, `Corrupted`.

## Core rule: valid bytes are not authority

A digest-correct, fully decodable snapshot is only one fact among several.
Without a verified genesis request binding and the generation-1 lineage,
the same bytes classify as legacy and cannot mint a
`VerifiedGenesisHandoff` or `VerifiedLocalStoreAuthority` (MSV-023/025/026).

## PV evidence summary

| Scenario | Outcome |
|---|---|
| V0/V1 fixture read (PV-01/02) | static classifier observations only |
| authority from fixtures (PV-03/04/14) | GHV/GNV fail-closed |
| protected commit on fixtures (PV-05/06/15) | GAV-001/GAV-002 or admit failure, no pointer move |
| forged request/store/owner identity (PV-07/08) | never `NewlyVerifiedGenesisStore` |
| pointer/generation inconsistency (PV-09) | diagnostic or error, authority fails |
| copied fixture in another namespace (PV-10) | no authority in the new namespace |
| foreign material in a genesis store (PV-11) | real lineage stays authoritative; foreign file not promoted |
| foreign head conflict (PV-12) | lineage verification fails closed |
| complete bytes without continuity (PV-13) | `ExistingValidLegacyV1Store` |
| implicit legacy migration (PV-16, LC-07) | rejected (GNV legacy fabrication, MSV-031) |

SHA-256 remains an integrity digest, never source authentication
(MSV-030); hostile same-UID full-file replacement stays outside the trust
boundary (MSV-054).

Gate projection: `store-provenance.draft.json`.
