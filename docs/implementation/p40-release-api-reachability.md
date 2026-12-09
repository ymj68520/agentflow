# P40 Release API Reachability

> INTERNAL DRAFT / RELEASE_BLOCKED.

## Feature / shim / wrapper audit

- The workspace declares no Cargo `[features]`; `--all-features` cannot reopen
  an unguarded path (RC-03/RC-04).
- Test-only helpers are `cfg(test)`/crate-private and never appear on the
  release surface (RC-02; release probes 194, 199).
- No compatibility shim, alternate trait/wrapper or unguarded re-export
  reaches a protected head (RC-01/RC-05/RC-06).
- The two retained `open` symbols fail closed; the only success path is the
  guarded session and the only lock-free path is the authority-free static
  classifier (whose result type carries no handle/state).

## Independent probes

Probe count grows 192 -> 204 (probes 193..204). The independent verifier
compiles each probe in isolation: **204/204 INDEPENDENTLY_VERIFIED**, zero
environmental failures. A compile probe alone is not accepted as runtime proof
(EBV-036); the LE harness supplies the executed rejection.

## Evidence / blocker

`STRUCTURAL_VERIFIED` + `LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED`. Blocker:
external visibility is enforced within this crate set; downstream consumers
still depend on the public guard contract rather than a kernel-enforced one.
