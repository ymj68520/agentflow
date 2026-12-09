# P44 V1 Fixture Isolation

Charter: AF-PHASE-P44-EXECUTION@1 §6 / §10 (MU-02/04/06/08)

## Boundary

- The P43 `LocalDurableTransactionStore::publish_historical_v1_fixture`
  inherent method was deleted from the release library.
- Historical V1 frames (empty transaction index, generation 1) are encoded
  purely by `durable::legacy_format::encode_historical_v1_frame`.
- The only file-writing recipe is
  `af_audit_runtime_testkit::publish_historical_v1_fixture`, in the
  unpublishable testkit crate.

## Evidence

| Case | Result |
|---|---|
| external name/call (FE-02/FE-04) | E0599 own span in debug, all-features, release |
| test-private construction (MU-08) | decodable `DURABLE_COMMITTED_V1` static observation |
| overwrite of provisioned store (MU-10) | DLV-036 mapped through the durable transaction error |
| protected commit on V1 fixture (PV-06, LC-03) | GAV-001 / admit fail-closed, no pointer advance |
| authority from V1 fixture (PV-04/14, LC-05/06) | GHV fail-closed |
| provenance classification (PV-13) | `ExistingValidLegacyV1Store`, never `NewlyVerifiedGenesisStore` |
| independent process promotion (XP-04/P-02) | child handoff rejected with GHV |

The V1 authority plane (`commit_with_local_store_authority`) is unchanged
and remains the sole path that persists business facts.
