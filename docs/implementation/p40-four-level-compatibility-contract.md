# P40 Four-Level Compatibility Contract

> INTERNAL DRAFT / RELEASE_BLOCKED. Establishes that no normative frozen
> contract required the retired lock-free success behavior.

## The four levels (AF-P40 §4.2)

1. **FROZEN_MACHINE_ARTIFACT** — historical JSON oracle corpora, draft
   projections, the canonical journal and hash domain tables. These are
   byte-identical after P40 (gate S-03; historical md5 re-recorded in
   `09-historical-corpus-md5.txt`). P40 never edits a frozen artifact to hide
   the legacy gap.
2. **HISTORICAL_TEST_EXPECTATION** — Rust test assertions from earlier phases.
   These are unfrozen; each migrated call site carries a before/after semantic
   record (corruption → static classification; state recovery → protected
   session; empty observation → retained).
3. **UNFROZEN_RUST_API** — the two `open` symbols. No normative public contract
   mandated guardless success, so retiring the success behavior while keeping
   the symbol is in-bounds.
4. **NORMATIVE_PUBLIC_CONTRACT** — wire/IDL/specification contracts. Audit
   finds **zero** contracts requiring unguarded legacy recovery
   (`normative_legacy_success_contract_conflicts = 0`).

## Frozen-conflict decision

No FROZEN_CONTRACT_CONFLICT exists. The only behavior change is on an
UNFROZEN_RUST_API, so the change proceeds without a normative exception. The
frozen P39/P38 projection string literals that still *name* the legacy symbols
(`...::open`) are inventory records, not call sites, and are intentionally left
unchanged to preserve their frozen bytes.

## Evidence

- Gate 32 `compatibility-contracts` projection; `four-level-contract-audit`;
  gate S-03 frozen-surface check; `p40_matrix` F48 rows `EBV-041..045`.
- Evidence level: `STRUCTURAL_VERIFIED`; no local-scope blocker.
