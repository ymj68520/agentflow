# P43 Compatibility Readiness

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## What stays compatible

- V0/V1 frame codecs and the authority-free static classifiers.
- The DLV/DTI/HRV/KLV/RQV/EBV/GNV/GHV diagnostic history (additive GAV only).
- The 64 MiB sandbox, 128-file and 1000-transaction resource limits.
- Historical JSON corpora and draft projections (byte-frozen).

## What changes

- Guard-only protected writes fail closed (GAV-001/GAV-002).
- All protected writes require a sealed authority.
- Gen-1 retention is engine-enforced.
- Business generations offset by one from the genesis root.

The embedded gate sweep (34 specialized entries + aggregate) passes after the
migration, and the release probe surface grows from 228 to 240 independently
verified probes.
