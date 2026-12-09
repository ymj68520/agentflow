# P44 Test Fixture Exposure Audit

Charter: AF-PHASE-P44-EXECUTION@1 §3.4 / §4

## Audit scope

Source visibility, cfg attributes, cargo features, re-export chains, the
detached external compilation experiment (`tools/p44-fixture-reachability`)
and the 240/252 release-probe corpus.

## Findings (P43 state, before closure)

1. Both fixture constructors were `pub` inherent methods on re-exported
   types with no cfg/feature/visibility restriction.
2. A detached external crate compiled and executed both under debug,
   `--all-features` and release profiles, mutating four persistent files per
   sandbox with no authority (`P44-P43-FIXTURE-REACHABILITY-ADDENDUM.md`).
3. Probes 229..240 sealed other symbols but never named the fixture
   writers, so the exposure was invisible to the P43 probe count.

## Closure (P44 state)

| Invariant | Evidence |
|---|---|
| no fixture writer in release sources | LC-11 source scan, gate-36 model validation |
| no testkit token in release sources | LC-11, MU-16, gate-36 |
| testkit is `publish = false` | `af-audit-runtime-testkit/Cargo.toml` |
| dev-dependency-only reference | LC-11 manifest-section assertions |
| external name/call → E0599 own span | FE-01..FE-04 across 3 profiles |
| no re-export path → E0433 own span | FE-11 across 3 profiles |
| pure encoders carry no fs API | gate-36 forbidden-token scan |
| `--all-features` / release escape | FE-05/FE-06, MSV-041/042 |

The P43 doc-label-only claim is recorded as a historical finding
(MSV-001/MSV-002) and the corrected boundary is the testkit compile
isolation proven above.
