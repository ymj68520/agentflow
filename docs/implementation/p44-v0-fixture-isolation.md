# P44 V0 Fixture Isolation

Charter: AF-PHASE-P44-EXECUTION@1 §6 / §10 (MU-01/03/05/07)

## Boundary

- The P43 `LocalFileTransactionStorePrototype::publish_historical_v0_fixture`
  inherent method was deleted from the release library.
- Historical V0 frames are encoded purely by
  `durable::legacy_format::encode_historical_v0_frame` (owned bytes, no
  filesystem token).
- The only file-writing recipe is
  `af_audit_runtime_testkit::publish_historical_v0_fixture`, in the
  unpublishable testkit crate.

## Evidence

| Case | Result |
|---|---|
| external name/call (FE-01/FE-03) | E0599 own span in debug, all-features, release |
| test-private construction (MU-07) | decodable `LOCAL_RECOVERY_*` static observation, gen 1 |
| overwrite of provisioned store (MU-09) | `DLV-036 WouldOverwriteUnknownFile`, pointer unchanged |
| legacy V0 cleanup contract (DL-08) | V0 gen-1 stays removable as owned legacy data |
| protected commit on V0 fixture (PV-05, LC-02) | GAV-002, no pointer advance |
| authority from V0 fixture (PV-03/14) | GHV/GNV fail-closed |

No release dependent can construct or persist a V0 fixture; the legacy V0
read-only plane (`classify_v0_static`) is unchanged.
