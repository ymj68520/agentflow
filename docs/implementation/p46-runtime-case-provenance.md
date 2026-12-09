# P46-02 Runtime Case Provenance

Charter: AF-PHASE-P46-EXECUTION@1 §4 (EV-01..EV-12).

Every non-process oracle claim binds to either a real Rust test function or
a machine validator, never to an enum variant alone.

## Binding channels

| Channel | Cases | Evidence |
|---|---:|---|
| `rust-integration-test` | 107 P45 RUNTIME cases | test fn prefix-matched under `crates/af-audit-runtime/tests/` (EV-10) |
| `gate-37-validator` | 85 P45 cases | source/artifact predicates with explicit assertion ids |
| New P46 runtime tests | 73 integration tests | NV/CL/MR/EV suites, each with deterministic inputs |
| New P46 unit tests | 5 | CMV registry (3) and F56/T32 matrix (2) |

## Rule enforcement

`tools/p45-oracle-provenance-addendum.py validate()` enforces EV-01..EV-12:
non-empty actuals, unique case ids, existing test references, recomputable
artifact digests, disclosed shared execution, stale-log rejection and the
no-label-upgrade rule. `--self-check` proves seven tamper modes are rejected.
The gate-38 model validator repeats the binding checks against the current
tree, so deleting a referenced test fails the gate.
