# P44 Release API Compilation Report

Charter: AF-PHASE-P44-EXECUTION@1 §4.2 / §9.3
Harness: `tools/p44-fixture-reachability/` (detached crates, no `#[path]`,
no dev-dependency, no testkit dependency)
Driver: `tools/p44-fixture-reachability/run-reachability.sh`
Logs: `docs/implementation/evidence/p44-logs/05-*.log`

## Compilation matrix

| Case | Probe | Debug | `--all-features` | `--release` | Diagnostic |
|---|---|---|---|---|---|
| FE-01 name V0 fixture | `fe01-name-v0-fixture` | FAIL own span | FAIL own span | FAIL own span | E0599 |
| FE-02 name V1 fixture | `fe02-name-v1-fixture` | FAIL own span | FAIL own span | FAIL own span | E0599 |
| FE-03 call V0 fixture | `fe03-call-v0-fixture` | FAIL own span | FAIL own span | FAIL own span | E0599 |
| FE-04 call V1 fixture | `fe04-call-v1-fixture` | FAIL own span | FAIL own span | FAIL own span | E0599 |
| FE-05 all-features repeat | FE-01..04/09/11 under `--all-features` | — | FAIL own span | — | E0599/E0624/E0433 |
| FE-06 release repeat | same set under `--release` | — | — | FAIL own span | E0599/E0624/E0433 |
| FE-07 protected bootstrap compiles | `fe07-protected-bootstrap-compiles` | PASS + runs | PASS | PASS | n/a |
| FE-08 sealed authority compiles | `fe08-sealed-authority-compiles` | PASS + runs | PASS | PASS | n/a |
| FE-09 private write primitive | `fe09-private-write-primitive` | FAIL own span | FAIL own span | FAIL own span | E0624 |
| FE-10 legacy entries nameable | `fe10-legacy-commit-nameable` | PASS + runs (runtime GAV closure) | PASS | PASS | n/a |
| FE-11 no testkit re-export | `fe11-no-testkit-reexport` | FAIL own span | FAIL own span | FAIL own span | E0433 |
| FE-12 per-probe own diagnostic | 18 negative logs, each referencing its own `src/bin/*.rs` | verified | verified | verified | no whole-crate failure |

## Before/after closure proof

The P43-era source in `before/` compiles and mutates sandboxes under all
three profiles (`04-fe-before-*.log`, MU-01/MU-02). After P44 the identical
source fails with own-span E0599
(`05-before-source-now-denied.log`), proving the rejection comes from the
removed methods rather than an environment or dependency failure.

## Environmental safety

Every negative build still resolves and compiles the `af-audit-runtime`
dependency itself (proven by the three positive controls), so no
resolution/toolchain error is counted as isolation evidence. The testkit
crate is intentionally absent from the detached crate's manifest, making
FE-11 an E0433 name-resolution rejection rather than a missing-dependency
environmental failure.

## Contracts established

- `V0_FIXTURE_NOT_EXTERNALLY_CALLABLE`
- `V1_FIXTURE_NOT_EXTERNALLY_CALLABLE`
- positive control: legitimate protected/bootstrap/authority APIs remain
  ordinary compile-and-run surface for a release dependent.
