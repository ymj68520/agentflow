# P40 Historical Caller Migration Ledger

> INTERNAL DRAFT / RELEASE_BLOCKED. Records how every legacy `open` caller was
> reclassified. No historical machine artifact was rewritten.

## Caller categories and disposition

| Category | Disposition | Representative sites |
| --- | --- | --- |
| PROTECTED_RUNTIME_CALLER (needs a handle/state on a committed head) | guarded `VerifiedLocalBootstrapSession` | `p36_common/p37_common/p38_common::open_v1`, `p39_common::open_handle`, af-spec transaction/history/bootstrap oracles |
| STRUCTURAL_INSPECTION (verdict/diagnostic/generation only) | `classify_v0_static` / `classify_v1_static` | `dl*`, `dh*`, `rp*`, `ugc*`, `ar08_09`, `ti12/13`, crash-supervision `open_dlv` |
| HISTORICAL_COMPATIBILITY_TEST (empty/prepared store) | legacy `open` retained (observational, no handle) | `ar01/ar02`, `sc08`, kernel R-10, V0 prototype empty cases |
| UNKNOWN_CALLER | none remaining after the sweep | gate `unexplained_bootstrap_success_entries = 0` |

## Migration invariants

- Test-only helpers stay `cfg(test)`/crate-private; none are exposed on the
  release surface (release probes 193..204).
- When a writer guard is held, the protected recovery read is moved after the
  guard drops (scoped blocks), because a shared bootstrap correctly refuses
  under an active exclusive lock (`BOV-014`).
- Each migrated assertion keeps its historical semantic (the precise DTI/DLV
  code is preserved through the static classifier).

## Evidence

- 1037 runtime tests pass (989 baseline + 48 new); six historical gates pass
  unchanged; full gate sweep 1 aggregate + 31 specialized.
