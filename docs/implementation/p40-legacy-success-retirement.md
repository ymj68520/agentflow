# P40 Legacy Open Success Retirement

> INTERNAL DRAFT / RELEASE_BLOCKED.

## Retirement rule

For both `open` symbols:

```
committed pointer present -> EBV-001 (V1) / EBV-002 (V0), no generation opened
no pointer               -> observational empty/prepared verdict (no handle/state)
```

The V1 path returns `DurableTransactionError::Entry(EBV)`; the V0 path returns
`DLV::LegacyBootstrapEntry(EBV)` whose `code()` emits the EBV string, keeping
the DLV-001/DLV-048 string pins intact.

## What is deliberately retained

- The symbols remain public and nameable (no source-compat break).
- Empty-store and prepared-candidate observations remain available lock-free
  because they expose no current-head fact and no handle.
- The exact corruption vocabulary (DTI/DLV) is preserved through the static
  classifier rather than the retired success path.

## Tests / evidence / blocker

- `le01..le08`, `er01`, gate Q-01/Q-02/Q-09; child `legacy-open` now exits
  non-zero with `EBV-001` on a committed head.
- Evidence: `LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED`; matrix F01/F02.
- Blocker: production authority backends remain out of scope; the rejection is
  a local cooperative-protocol guarantee only.
