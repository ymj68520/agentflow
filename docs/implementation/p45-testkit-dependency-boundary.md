# P45 Testkit Dependency Boundary (Topic 5)

Charter: AF-PHASE-P45-EXECUTION@1 §3.6/§10, INV-P45-07, CPV-053.

`publish = false` alone cannot prove build-graph isolation, because a
source-available path dependency could still name the testkit. The P45
evidence therefore comes from `cargo metadata --locked --offline` edge kinds:

| Package | Edge to testkit | Kind |
|---|---|---|
| `af-audit-runtime` | present | **dev-dependency only** |
| `af-audit-runtime-testkit` | — | `publish = false`, sole edge is testkit → runtime |
| `af-spec` | present | normal, internal verification harness (`spec-check` only) |

No normal or build edge of the release runtime references the testkit, no
binary or other runtime crate references it, and the dependency direction is
strictly testkit → runtime. Gate-37 parses both manifests, enumerates every
consumer, fails on a non-allowlisted normal consumer, and re-runs the
structural source seal (no fixture writer and no testkit token anywhere
under `af-audit-runtime/src/durable`).

The honest claim is limited to the Cargo build graph and release API
reachability (own-span E0599/E0624/E0433 evidence in
`tools/p44-fixture-reachability` and the 264 independent release probes).
It is not, and is not documented as, protection against an OS process that
writes files through its own filesystem APIs.
