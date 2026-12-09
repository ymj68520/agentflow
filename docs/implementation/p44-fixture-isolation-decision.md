# P44 Fixture Isolation Decision

Charter: AF-PHASE-P44-EXECUTION@1 §6 / §9.3
Decision: approach A (private test-directory builder) implemented as a
dedicated unpublishable crate, with pure frame encoding left in the release
library.

## Alternatives evaluated

| Option | Verdict | Reason |
|---|---|---|
| Rename/`#[cfg(test)]`/doc label | rejected | naming is not access control (INV-P44-01); the P43 doc label was empirically reachable (`P44-P43-FIXTURE-REACHABILITY-ADDENDUM.md` §3) |
| `#[cfg(feature = "...")]` gate | rejected | a feature can be re-enabled; `--all-features` would reopen the writer (charter §6.3) |
| `#[doc(hidden)]` | rejected | does not change nameability or callability |
| Debug assertion / runtime check | rejected | fails late, after file mutation; no compile boundary |
| Separate `publish = false` testkit crate + pure encoders | **accepted** | compile-time isolation, no feature/profile escape, test reproducibility retained |

## Implemented boundary

- `crates/af-audit-runtime-testkit/` — `publish = false`, path-only, depends
  one-way on `af-audit-runtime`. Owns the only file-writing recipe for
  historical frames, including strong sandbox containment and a DLV-036
  refusal to overwrite a provisioned `commit.pointer`/`gen-1.snap`.
- `af-audit-runtime` references the testkit only under `[dev-dependencies]`;
  no release source names the testkit (enforced by LC-11 and gate-36 model
  validation).
- `durable::legacy_format` exposes pure `encode_historical_*_frame`
  constructors returning owned bytes; a forbidden-token scan proves the
  module contains no filesystem API.
- The two P43 inherent methods were deleted; external name/call attempts now
  fail with own-span E0599 under debug, `--all-features` and release.

## Why no release mutation surface remains

The release library retains the authority-classified mutators only: genesis
publication, the sealed-authority commit, the maintenance engine and owned
cleanup (see `p44-global-release-mutation-entry-inventory.md`). Fixture bytes
are constructible but not publishable through the release dependency graph.
