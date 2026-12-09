# P43 Global Reclamation Entry Inventory

AF-PHASE-P43-EXECUTION@1 §7.1/§19.2. Status: INTERNAL DRAFT, NON-NORMATIVE,
NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Field schema (7 fields per §7.1)

`reclamation_entry | release_surface | genesis_root_guard |
genesis_proof_dependency | reclamation_plan | genesis_root_state |
remaining_blocker`

## Entries

| reclamation entry | release surface | genesis root guard | proof dependency | plan | root state | blocker |
|---|---|---|---|---|---|---|
| LocalHistoryMaintenance::plan | pub | engine-internal gen-1 exclusion (GAV-025) | gen-1 snapshot present and decodable | eligible business gens 2..N | permanent retention root | none |
| LocalHistoryMaintenance::execute | pub | GAV-026 unlink boundary | live head + gen-1 digest | guarded plan only | never removed | none |
| Reader pin (ReaderPins) | pub input to plan | honored for business generations | not needed for gen-1 | narrows eligible set | retained regardless | none |
| assert_genesis_unlink_safe (P42 helper) | pub(crate) | defense-in-depth | gen-1 path match | — | retained | wrapper no longer load-bearing |
| guard_plan_for_genesis (P42 helper) | pub(crate) | defense-in-depth | gen-1 path match | strips gen-1 | retained | wrapper no longer load-bearing |
| safe_cleanup | pub | owner-marker containment | none | file ownership only | never targets gen-1 of another run | none |
| crash_safe_cleanup | pub | unknown-evidence preservation | none | recovery cleanup | preserves unknown evidence | none |
| Direct fs::remove_file on generations | private | GAV-026 if reached via maintenance | — | no supported plan | unsupported outside test fixtures | none (no release entry) |

## Engine rule (reclamation.rs)

`plan()` skips every candidate whose generation equals
`genesis_proof_generation()` (1), and `execute()` rejects any plan that
names `generations/gen-1.snap` before touching the filesystem. The rule is
independent of caller guards, reader pins and plan construction history.

## Executable evidence

- `tests/p43_raw_gc.rs` GA-01..GA-12 including raw eligibility exposure and
  engine closure.
- `p37_reclamation`, `p37_retention`, `p37_maintenance_faults` and the
  `durable-history-retention-closure` gate assert the same boundary across
  normal, partial and faulted maintenance.
