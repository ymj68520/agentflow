# P40 EBV Diagnostic Family (EBV-001..EBV-048)

> INTERNAL DRAFT / RELEASE_BLOCKED.

## Registry

A full-repository prefix audit found no conflicting `EBV-` code among the 23
existing three-letter families, so no prefix substitution was needed. EBV-001..048
are contiguous, unique and unit-tested for ordering/uniqueness, grouped as:

- 001..008 legacy entry retirement,
- 009..016 bootstrap authority / lock,
- 017..024 classifier TOCTOU and concurrent initialization,
- 025..032 recovery error / fallback,
- 033..040 release reachability / compatibility,
- 041..045 evidence / historical contract,
- 046..048 static-classification non-authority and governance non-claims.

## Wiring

`DurableTransactionError::Entry(EBV)` carries the V1 rejection; the V0 rejection
rides `DLV::LegacyBootstrapEntry(EBV)` whose `code()` returns the EBV string,
preserving the DLV-001/DLV-048 pins. The F48 fault matrix maps 1:1 to the 48
codes; the T28 threat matrix covers every §12.2 named threat.

## Evidence / blocker

`ebv.rs` unit tests, `p40_matrix` unit tests, gate S-01/S-02. Blocker: the
family names local cooperative conditions; hostile/production/power-loss
conditions stay non-claims.
