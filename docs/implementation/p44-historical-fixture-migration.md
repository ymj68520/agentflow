# P44 Historical Fixture Migration

Charter: AF-PHASE-P44-EXECUTION@1 §6.2 / §7
Scope: every P33..P43 call site that reproduced legacy V0/V1 heads.

## Migration shape

27 call sites were mechanically retargeted (identical argument lists and
return types):

- `LocalFileTransactionStorePrototype::publish_historical_v0_fixture(..)`
  → `af_audit_runtime_testkit::publish_historical_v0_fixture(..)`
- `LocalDurableTransactionStore::publish_historical_v1_fixture(..)`
  → `af_audit_runtime_testkit::publish_historical_v1_fixture(..)`

Affected surfaces: 11 integration-test files under
`crates/af-audit-runtime/tests/` (including the shared `p35..p42_common`
modules) and 9 oracle modules in `crates/af-spec/src/`.

## Byte compatibility

The testkit reuses the release library's pure snapshot codecs
(`legacy_format` → the unchanged V0/V1 encoders) and reproduces the P43
fixture layout byte-for-byte: same `p33.owner`, same two-line
`commit.pointer`, same `writer.lock` record fields and same generation-1
frame. Evidence: all migrated read/recovery/classification suites pass
unchanged, and the static classifiers still return `LOCAL_RECOVERY_*` /
`DURABLE_COMMITTED_V1` observations on the planted stores.

## Structural seal (LC-11, strengthened)

The P43 label assertion was replaced by source-level invariants:

1. no `fn publish_historical_*_fixture` anywhere under
   `af-audit-runtime/src/durable`;
2. no release source contains the token `af_audit_runtime_testkit`;
3. the testkit manifest carries `publish = false`;
4. the runtime manifest names the testkit only in `[dev-dependencies]`.

## Reproducibility retained

MU-07/MU-08 plant V0/V1 fixtures through the testkit and decode them through
the public static classifiers. The full historical test corpus runs green
after migration (runtime 1264 tests, zero failures).
