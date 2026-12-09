# P44–P43 Fixture Reachability Addendum

Charter: AF-PHASE-P44-EXECUTION@1 §3.4 / §4
Phase verdict input: `P44_LOCAL_RELEASE_MUTATION_SURFACE_CLOSURE_VERIFIED`
Date: 2026-11-15 (local Linux host, rustc 1.96.1, cargo `--offline`)

## 1. The conflicting P43 statements

The P43 terminal manifest states the historical fixture constructors were
"TEST_ONLY" and unreachable by an external release dependent, while the P43
source declared them as `pub` inherent methods on release-reachable types:

- `LocalFileTransactionStorePrototype::publish_historical_v0_fixture`
  (`src/durable/store.rs`, P43 lines 594-657)
- `LocalDurableTransactionStore::publish_historical_v1_fixture`
  (`src/durable/tx_store.rs`, P43 lines 422-497)

Both carried only a doc-comment label (`TEST_ONLY historical ... fixture
constructor`). There was no `#[cfg(test)]`, no feature gate and no visibility
restriction. INV-P44-01: naming and documentation are not access control.

## 2. Prefix/source audit (FE-01..FE-12 inputs)

| Check | Result |
|---|---|
| `#[cfg(test)]` on either function | absent |
| Cargo feature gating | absent (the runtime crate defines no optional features) |
| Module visibility | both types publicly re-exported from `af_audit_runtime::durable` |
| Re-export chain through `af-audit-runtime` | present, no testkit boundary |
| Kernel guard / genesis / CAS inside the functions | none — plain direct `fs::write` of `generations/gen-1.snap` and `commit.pointer` |
| `--all-features` difference | none possible (no features); verified empirically |
| Probes 229..240 content | compile-time sealing for *other* symbols; they did not name either fixture writer |

## 3. BEFORE evidence (positive counterexample, MU-01/MU-02)

A detached crate depending on `af-audit-runtime` exactly like a third party
(no `#[path]`, no dev-dependency, no testkit) was built from
`tools/p44-fixture-reachability/before/`:

- debug build: **rc=0** (`04-fe-before-build.log`)
- `--all-features` build: **rc=0** (`04-fe-before-all-features.log`)
- `--release` build: **rc=0** (`04-fe-before-release.log`)
- execution (`04-fe-before-positive-run.log`) created, per sandbox, four
  persistent files with no authority token:
  `commit.pointer`, `generations/gen-1.snap`, `p33.owner`, `writer.lock`.

This disproves the "unreachable" claim under all three build profiles.

## 4. P44 isolation design and AFTER evidence

The writers were removed from the release library. Pure byte construction now
lives in the public but non-mutating `durable::legacy_format` module; the only
file-writing recipe lives in the new, `publish = false`, path-only
`af-audit-runtime-testkit` crate, which `af-audit-runtime` references solely
under `[dev-dependencies]` and never re-exports.

The same BEFORE source now fails compilation
(`05-before-source-now-denied.log`) with an own-span **E0599**. The detached
AFTER harness (`tools/p44-fixture-reachability/after`, driver
`run-reachability.sh`) passes every case:

| Case | Assertion | Evidence |
|---|---|---|
| FE-01..FE-04 | name/call V0/V1 fixture → E0599 own span | `05-{debug,all-features,release}-fe0*.log` |
| FE-05 | `--all-features` stays denied | `05-all-features-*.log` |
| FE-06 | `--release` stays denied | `05-release-*.log` |
| FE-07 | protected bootstrap API still compiles/runs | positive control |
| FE-08 | sealed authority API still compiles/runs | positive control |
| FE-09 | private write primitive → E0624 own span | `05-*-fe09-*.log` |
| FE-10 | retired legacy entries stay nameable (runtime GAV closure) | positive control |
| FE-11 | testkit not re-exported → E0433 own span | `05-*-fe11-*.log` |
| FE-12 | every rejection carries its own target diagnostic | 18 negative logs, all own-span |

18 negative builds (6 bins × 3 profiles) plus 3 positive controls plus the
before-source closure all pass; no environmental resolution error was
accepted.

## 5. Reconciliation

- `release_reachable_v0_fixture_mutators = 0`
- `release_reachable_v1_fixture_mutators = 0`
- historical V0/V1 fixture tests still pass through the isolated testkit
  (MU-07/MU-08 and the migrated P33..P43 suites)
- the testkit additionally refuses to overwrite an already-provisioned
  pointer/gen-1 layout with `DLV-036` (MU-09/MU-10)

The P43 structural test `LC-11` was strengthened from "the doc label exists"
to "the release library contains no fixture writer, no testkit reference, and
the testkit is unpublishable and dev-dependency-only".
