# P37 Durable File Reference Inventory

Phase: P37 bounded durable history / safe reclamation / replay-preserving
compaction / rollback evidence boundaries (AF-PHASE-P37-EXECUTION@1 §4).
Scope: cooperating same-UID processes, advisory `flock`, sandbox-confined
local files under `target/p37-history`, `target/p37-gate-sandbox` and
`target/p37-oracle-sandbox`. Every row below is produced by
`af_audit_runtime::durable::inspect_inventory` from on-disk evidence; no row
is classified from a file name alone.

## Reference graph

```text
commit.pointer ──names──▶ generations/gen-N.snap (current authoritative head)
                             │
                             ├── embedded V1 index (cumulative transaction facts)
                             ├── embedded payload (records + permit consumptions)
                             └── previous_generation header (informational chain)
writer.lock ◀──holds── kernel flock guard (dev,inode identity)
p33.owner  ──admits──▶ maintenance engine and V1 store handles
tmp/gen-K.tmp ──blocks──▶ every reclamation plan (unknown pending outcome)
reader pins ──protect──▶ explicitly declared generations
```

Recovery opens only `commit.pointer` and the generation it names; a historical
generation is therefore removable only when the head snapshot proves it
already inherits every fact the historical file carried (ten predicates,
`evaluate_eligibility`).

## Inventory rows (13-field spec §4.4)

| relative_path | file_class | owner | store_identity | generation | referenced_by | current_pointer_status | transaction_history_dependency | receipt_dependency | recovery_dependency | safe_to_reclaim | reason | evidence_level | test_reference |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `commit.pointer` | CURRENT_POINTER | run owner | p37-store | head N | recovery-open | AUTHORITATIVE | NAMES_HEAD | NAMES_HEAD | REQUIRED | false | authoritative pointer is never reclaimable (HRV-005) | MACHINE_OBSERVED | rt01, gate R-01 |
| `generations/gen-N.snap` (N=head, V1) | CURRENT_GENERATION | run owner | p37-store | N | commit.pointer | AUTHORITATIVE | CUMULATIVE_V1_INDEX | HEAD_REQUIRED | REQUIRED | false | predicate 5 rejects head reclamation (HRV-009) | LOCAL_FILE_RECLAMATION_OBSERVED | rt01, ugc01 |
| `generations/gen-N.snap` (N=head-1, V1, inherited) | PREVIOUS_GENERATION | run owner | p37-store | N | none after GC | NOT_NAMED | CUMULATIVE_V1_INDEX | SUPERSEDED_IF_INHERITED | NOT_REQUIRED_WHEN_HEAD_SELF_CONTAINED | true only with all 10 predicates | head inheritance proof passed | LOCAL_FILE_RECLAMATION_OBSERVED | rt02, gc01 |
| `generations/gen-K.snap` (K<N-1, V1, inherited) | HISTORICAL_GENERATION | run owner | p37-store | K | none after GC | NOT_NAMED | CUMULATIVE_V1_INDEX | SUPERSEDED_IF_INHERITED | NOT_REQUIRED_WHEN_HEAD_SELF_CONTAINED | true only with all 10 predicates | head inheritance proof passed | LOCAL_FILE_RECLAMATION_OBSERVED | gc02, gc08 |
| `generations/gen-K.snap` (V0 / damaged) | LEGACY_V0_GENERATION / ORPHAN_GENERATION | run owner | p37-store | K | none | NOT_NAMED / UNRESOLVABLE | V0_NO_INDEX_PROOF / UNRESOLVABLE | V0_UNPROVABLE | LEGACY_READ_ONLY / PRESERVED | false | cannot prove V1 inheritance (HRV-004/015) | MACHINE_OBSERVED | rp08, mf19 |
| `generations/<unparsed>` | UNKNOWN_ENTRY | unknown | unknown | — | none | UNKNOWN | UNKNOWN | UNKNOWN | PRESERVED_UNKNOWN_OWNERSHIP | false | unknown entry blocks the whole plan (HRV-001/013) | MACHINE_OBSERVED | rt04, ugc02, mf16 |
| `tmp/gen-K.tmp` | PENDING_TEMP_SNAPSHOT | run owner | p37-store | K | interrupted-commit | NOT_PUBLISHED | UNKNOWN_PENDING | NONE | OUTCOME_UNKNOWN_PRESERVE | false | predicate 9 fails while temp candidates exist (HRV-014) | MACHINE_OBSERVED | rt06 |
| `tmp/commit.pointer` | POINTER_CANDIDATE | run owner | p37-store | — | interrupted-commit | NOT_PUBLISHED | UNKNOWN_PENDING | NONE | OUTCOME_UNKNOWN_PRESERVE | false | pending candidate is preserved | MACHINE_OBSERVED | rt_inventory |
| `writer.lock` | LOCK_OBJECT | run owner | p37-store | — | kernel-writer-guard | NOT_APPLICABLE | NONE | NONE | WRITER_FENCING | false | lock coordinates the single writer | MACHINE_OBSERVED | rt07, gate R-13 |
| `writer.lock/writer-record` | WRITER_METADATA | run owner | p37-store | — | writer.lock | NOT_APPLICABLE | NONE | NONE | EPOCH_FENCING | false | metadata lives inside the lock object | MACHINE_OBSERVED | rt07 |
| `p33.owner` | TEST_OWNER_MARKER | run owner | p37-store | — | admission | NOT_APPLICABLE | NONE | NONE | OWNERSHIP_ADMISSION | false | marker is admission evidence (HRV-003 on mismatch) | MACHINE_OBSERVED | rt05, mf17 |
| `p34.owner` / crash evidence | CRASH_EXPERIMENT_EVIDENCE | run owner | p37-store | — | crash harness | NOT_APPLICABLE | NONE | NONE | EXPERIMENT_EVIDENCE | false | crash-experiment files are never maintenance targets | STRUCTURAL_VERIFIED | crash/cleanup module |
| any foreign-store pointer/marker | (inspection error) | foreign | foreign | — | — | REJECTED | — | — | — | false | foreign identity fails before planning (HRV-002/003) | LOCAL_FILE_RECLAMATION_OBSERVED | rt05, rb08 |

## Ten eligibility predicates (spec §5.3)

1. known store identity (owner marker match)
2. known file ownership (candidate decodes as V1 under the expected store)
3. valid current writer lock (kernel guard identity + epoch)
4. current disk head verified (pointer + V1 head decode + index cross-validation)
5. not the current generation (HRV-009 otherwise)
6. not referenced by an active reader pin (HRV-012 otherwise)
7. not required for recovery — head is self-contained (HRV-015 otherwise)
8. logical transaction history preserved — every historical index entry,
   receipt identity and protected fact is inherited by the head (HRV-018)
9. no unknown pending transaction dependency — no temp candidate (HRV-014)
10. no foreign run ownership (HRV-002)

## Counterexamples (executable)

- `ugc01_deleting_current_generation_breaks_recovery`: naive `unlink` of the
  head makes recovery return `DURABLE_CORRUPTED`, proving name-based deletion
  is unsafe.
- `ugc02_unknown_owner_file_is_preserved`: an unclassified file blocks the
  plan and remains on disk.
- `ugc03_reader_pinned_generation_preserved`: a pinned generation never
  appears in an eligible path.
- `ugc04_maintenance_does_not_touch_business_state`: fact count, generation
  and pointer are identical before and after maintenance.

## Non-claims

Advisory `flock` does not contain a hostile same-UID writer; complete
self-consistent store replacement remains undetectable without an independent
trust root (HRV-045); controlled SIGKILL is process-lifecycle evidence, not
power-loss evidence; the maintenance surface mints no production ACK,
witness or admission.
