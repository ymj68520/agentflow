# P40 Runtime Negative Harness (LE-01..LE-16)

> INTERNAL DRAFT / RELEASE_BLOCKED. Compile probes cannot prove runtime
> closure, so every retired entry is exercised at runtime.

## Coverage

- LE-01/02: V1/V0 legacy `open` fail closed on a committed head (EBV-001/002).
- LE-03/04: no handle/state reaches the caller lock-free.
- LE-05: both entries fail under an active writer; no unlocked fallback.
- LE-06: rejection mutates neither pointer nor index.
- LE-07: missing lock object is not self-created.
- LE-08: rejection confers no writer capability.
- LE-09/10: protected V1 succeeds; protected V0 stays read-only.
- LE-11/12: rejection is not an empty store; pointer-less open is observational.
- LE-13/14: foreign identity and V0 boundary enforced.
- LE-15: reader/writer coordination through the single protected entry.
- LE-16: no unguarded success bypass remains on the release surface.

Cross-process negative evidence is added via the `p39-bootstrap-child`
`legacy-open` subcommand (gate Q-17, GAP-01/BR-06 now assert EBV-001).

## Evidence / blocker

`LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED`; 16 tests plus the controlled child
process. Blocker: this proves cooperative-protocol rejection, not hostile
same-UID isolation.
