# P46-09 No-op / Recovery Semantics

Charter: AF-PHASE-P46-EXECUTION@1 §9 (INV-P46-06). Machine source:
`file-identity-and-noop.draft.json`, tests `p46_noop_semantics.rs` NV-01..12.

## Distinct outcomes (never folded to one OK)

| Outcome | Trigger | Certification |
|---|---|---|
| `NO_CANDIDATES` | zero directory entries | none — `provenance_classification = None` |
| `CLEANUP_COMPLETED` | candidates authorized and processed | provenance class recorded; may still have zero removals when everything is protected |
| `MAINTENANCE_DEFERRED` | domain held by a peer (CMV-017) | zero mutation, retryable |
| `CLEANUP_REJECTED` | provenance/identity/owner failure | diagnostic code, zero removals |
| `RECOVERY_REQUIRED` | recovery verdict surface | distinct from OK (CMV-039) |

## Structural proof that a no-op certifies nothing

`CleanupLinearizationOutcome` exposes only `kind`, `lock_observation`,
`candidate_count`, `removed`, `provenance_classification` and
`mutation_performed`. There is no health, recovery or history-verification
accessor; the gate source scan fails if `store_healthy` or
`recovery_complete` ever appears (MR/gate check, CMV-033/034). NV-12 proves a
no-op carries no provenance while a populated store does.

## Stability

Repeated calls converge: a completed V0 teardown followed by a second call
returns `NO_CANDIDATES` (NV-09). A no-op changes neither the pointer nor any
generation inode (NV-10). The compatibility wrapper maps only the two
success outcomes to `()` and preserves every `Err` diagnostic (CMV-052).
