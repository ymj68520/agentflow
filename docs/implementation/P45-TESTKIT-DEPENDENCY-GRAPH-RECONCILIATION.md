# P45 Testkit Dependency Graph Reconciliation (EA-04)

Charter: AF-PHASE-P45-EXECUTION@1 §3.6 / §10, INV-P45-07.
Method: `cargo metadata --locked --offline --format-version 1` plus direct
manifest inspection. No network, no lockfile regeneration.

## 1. The question

`publish = false` alone does not prove that the testkit stays out of the
release runtime's normal build graph: a source-available path dependency
can still name it. The release-isolation claim must be established from
actual edge kinds, not the publish flag.

## 2. Measured edges (cargo metadata, P45 baseline)

### 2.1 `af-audit-runtime` (the release runtime library)

| Dependency | Kind | Notes |
|---|---|---|
| `af-core` | normal | frozen surface |
| `hex` | normal | registry, pre-existing |
| `sha2` | registry, pre-existing |
| `af-audit-runtime-testkit` | **dev** | test-only, line 79 under `[dev-dependencies]` |
| `af-coordination-runtime` / `af-durability` / `af-effect-runtime` | dev | test support |
| `serde_json` | dev | test support; runtime stays serde-free |

No normal or build dependency on the testkit.

### 2.2 `af-audit-runtime-testkit`

- `publish = []` in metadata, i.e. `publish = false` in the manifest —
  unresolvable from any registry.
- Exactly one dependency: `af-audit-runtime`, kind **normal**, path only.
  The dependency direction is strictly testkit → runtime; the reverse
  edge exists only as a dev-dependency.

### 2.3 `af-spec` (verification harness)

- Holds a **normal** path dependency on the testkit, used by ten oracle
  modules to construct legacy fixtures inside gate validation.
- Produces only the internal `spec-check` gate binary
  (`crates/af-spec/src/bin/spec-check.rs`); it is not a runtime library
  and is never a dependency of `af-audit-runtime` (the edge direction
  spec → runtime/testkit never points back into the runtime's graph).
- `af-spec` itself does not declare `publish = false`; no workspace crate
  other than the testkit does. P45 does not change that manifest: the
  release boundary is about what the *runtime library* pulls into its
  normal/build graph, and gate 37 machine-validates the edge set instead
  of relying on publish flags.

### 2.4 Complete consumer set

A workspace-wide metadata sweep shows exactly two packages depend on the
testkit:

```text
af-audit-runtime   kind=dev    (test-only)
af-spec            kind=normal (internal verification harness only)
```

No binary, no other runtime crate and no normal/build edge of the runtime
references it.

## 3. Six-way distinction required by the charter

| Concept | Finding |
|---|---|
| Normal dependency into runtime | absent |
| Build dependency into runtime | absent |
| Dev dependency | present, `af-audit-runtime` only |
| Workspace membership | testkit is a workspace member (intentional) |
| Package publishability | `publish = false`; not registry-resolvable |
| Release API reachability | zero fixture-writer symbols on the runtime; own-span E0599/E0624/E0433 evidence in `tools/p44-fixture-reachability` |

## 4. Scope limitation (INV-P45-07)

This contract covers the Cargo build graph and the release API surface
only. It does not, and cannot, prevent an OS process with source access
from writing files through its own filesystem APIs, and P45 documentation
must not expand the claim in that direction. The testkit remains
buildable inside the workspace by design; the honest claim is "ordinary
release runtime library exposes no fixture writer and the release
dependency graph never introduces the testkit", not "no process can
construct a fixture".

## 5. Gate-37 machine validation

Gate 37 derives `testkit_normal_release_dependency` and
`fixture_release_api_escape` by:

1. parsing `crates/af-audit-runtime/Cargo.toml` and failing if the
   testkit token appears outside `[dev-dependencies]`;
2. parsing the testkit manifest for `publish = false` and its single
   runtime-directed edge;
3. enumerating every testkit consumer and requiring normal consumers to
   be the allowlisted verification crate `af-spec`;
4. re-running the structural source seal (no fixture writer, no testkit
   token anywhere under `af-audit-runtime/src/durable`).

## 6. Verdict

The P44 build-graph isolation is real and machine-supported: the testkit
is unpublishable, one-directional, dev-only relative to the runtime, and
normally referenced solely by the internal verification harness. No
manifest change is required; the EA-04 gap was evidence granularity
(metadata-level proof was not recorded in P44), which this document and
the gate-37 validator now close.
