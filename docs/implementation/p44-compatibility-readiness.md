# P44 Compatibility and Release Readiness

Charter: AF-PHASE-P44-EXECUTION@1 §9 / §14 / §20

## Build matrix

| Surface | Result |
|---|---|
| `cargo check --lib` | clean |
| `cargo check --tests` (workspace) | clean, zero warnings |
| `--all-features --all-targets` clippy `-D warnings` | clean |
| `cargo fmt --all --check` | clean |
| external crate debug / `--all-features` / release | fixture methods E0599; positive APIs compile |
| MSRV | 1.89 declared and unchanged |
| new third-party dependencies | none; the only new package is the internal, `publish = false` testkit |
| Cargo.lock change | one internal package added; no registry crate/version change |

## Historical compatibility

- V0/V1 legacy frames remain fully reproducible inside the isolated test
  boundary (MU-07/08; migrated P33..P43 suites).
- Read-only static classifiers and recovery paths are byte-identical in
  behavior (PV-01/02/16).
- Retired guard-only commit entries remain nameable but runtime-closed
  (GAV-001/002), preserving source compatibility for existing references.
- Frozen historical oracle corpora (P18..P43) are byte-identical; one
  gate-35 *producer-owned* projection draft was regenerated because its
  symbol reference moved with the fixture constructors (documented in the
  P44 final evidence addendum).

## Release readiness

`release_readiness = RELEASE_BLOCKED` (gate-36 machine field). Non-claims
retained: hostile same-UID isolation (MSV-054), production durable authority
(MSV-055), power-loss/host-crash durability (MSV-056). The 252 independent
compile probes verify 252/252 with zero environmental failures; the 248-case
independent oracle passes with 24/24 tamper categories flipping cases.
