# P45-CLEANUP-MUTATION-ENTRY-INVENTORY

Charter: AF-PHASE-P45-EXECUTION@1 §4.
Method: source scan of `crates/af-audit-runtime/src/durable`, excluding
`#[cfg(test)]` modules. The machine-enforced twin of this document is the
gate-37 source scanner
(`runtime_cleanup_provenance::scan_mutation_entries`) and the
`mutation-inventory-accounting.draft.json` projection: **45 production
mutation token sites across 11 registered files, zero unclassified**.

## 1. The two layers (charter §4.1)

1. **Public operation entries** — the `pub` functions an external caller can
   name: `safe_cleanup`, `crash_safe_cleanup`,
   `LocalHistoryMaintenance::plan/execute`, genesis publication and the
   protected-commit stores.
2. **Final filesystem mutation points** — the concrete
   `write/create/rename/remove/set_len` calls inside those entries, listed
   per file in §3. A release-reachable entry whose final mutation point was
   absent from this list would fail the gate scanner.

## 2. Authority classes

`AUTHORIZED_GENESIS`, `AUTHORIZED_PROTECTED_COMMIT`,
`AUTHORIZED_MAINTENANCE`, `AUTHORIZED_OWNED_CLEANUP`,
`NON_MUTATING_OBSERVATION`, `TEST_ONLY_NON_RELEASE` (the last applies only to
the separate testkit crate). Every registered row below carries one of
these; the gate rejects any non-canonical class.

## 3. Per-file machine registry (11 files, 45 sites)

| Relative path | Production token sites | Authority class | Role |
|---|---:|---|---|
| `store.rs` | 6 | AUTHORIZED_PROTECTED_COMMIT | V0 commit publish + owned cleanup unlink |
| `tx_store.rs` | 5 | AUTHORIZED_PROTECTED_COMMIT | V1 commit publish |
| `genesis/publication.rs` | 5 | AUTHORIZED_GENESIS | genesis candidate → proof/pointer publication |
| `genesis/lock.rs` | 5 | AUTHORIZED_GENESIS | O_EXCL lock create/truncate |
| `reclamation.rs` | 1 | AUTHORIZED_MAINTENANCE | plan-gated maintenance unlink |
| `crash/cleanup.rs` | 3 | AUTHORIZED_OWNED_CLEANUP | allowlisted recovery cleanup unlink |
| `crash/writer.rs` | 4 | AUTHORIZED_OWNED_CLEANUP | lock takeover/release unlink |
| `crash/store.rs` | 5 | AUTHORIZED_PROTECTED_COMMIT | crash-path commit publish |
| `crash/inventory.rs` | 4 | NON_MUTATING_OBSERVATION | string-described operations, no mutation calls |
| `bootstrap.rs` | 3 | NON_MUTATING_OBSERVATION | read-only `OpenOptions` lock probes |
| `quiescence.rs` | 4 | NON_MUTATING_OBSERVATION | read-only shared/exclusive lock probes |

## 4. Cleanup-specific 19-field entries

### C-01 `safe_cleanup` (owned cleanup entry)

| Field | Value |
|---|---|
| entry_symbol | `durable::safe_cleanup(root, owner)` |
| release_reachable | yes (pub re-export) |
| operation_type | `remove_file` only; never recursive, never `remove_dir` |
| file_class | strict `gen-N.snap` names plus owned `tmp/` candidates |
| store_identity | provenance report derived from pointer/frame identity |
| owner_identity | owner-marker equality checked before any I/O (DLV-004) |
| lock_identity | lock object is outside cleaned directories |
| file_identity | `PlannedIdentity` lstat `(device, inode)` before each unlink |
| directory_identity | parent `(device, inode)` pinned at pass start and per candidate |
| genesis_identity | gen-1 protected on V1 stores; hardlink alias inode check (CPV-032) |
| disk_head_revision | pointer head read from the provenance report |
| retention_dependency | genesis proof, current head, unknown names, pointer/marker/lock |
| authority_class | AUTHORIZED_OWNED_CLEANUP |
| path_validation | `ensure_within`: no traversal, no symlink, sandbox containment |
| symlink_policy | fail closed (`SandboxSymlinkEscape`, CPV-029/030) |
| pre_mutation_revalidation | `revalidate_candidate` immediately before unlink |
| actual_test | `p45_cleanup_provenance PC-01..20`, `p44_cleanup_boundary DL-*` |
| evidence_level | LOCAL_CLEANUP_FAILURE_CLOSED |
| disposition | retained with P45 fail-closed tightening |

### C-02 `LocalHistoryMaintenance::execute` (maintenance entry)

| Field | Value |
|---|---|
| entry_symbol | `durable::LocalHistoryMaintenance::execute` |
| release_reachable | yes |
| operation_type | single plan-gated `remove_file` |
| file_class | eligible previous/historical generations only |
| store_identity | engine-bound store, second disk-head confirmation |
| owner_identity | marker checked at admission (HRV-003) |
| lock_identity | kernel guard revalidated (KLV), quiescence re-proven |
| file_identity | `planned_identities` captured at plan time, compared pre-unlink |
| directory_identity | parent identity part of the stored `PlannedIdentity` |
| genesis_identity | GAV-026 genesis unlink refusal, independent of plan content |
| disk_head_revision | head generation + index digest must equal the plan |
| retention_dependency | reader pins, current head, genesis, pending/unknown evidence |
| authority_class | AUTHORIZED_MAINTENANCE |
| path_validation | containment via the retention root set |
| symlink_policy | identity revalidation rejects symlink swaps (CPV-029) |
| pre_mutation_revalidation | yes; drift maps to `StaleReclamationPlanRejected` (HRV-011/CPV-036) |
| actual_test | `p45_identity_revalidation UB-09..12`, `p45_cleanup_authority CA-04/07` |
| evidence_level | LOCAL_FILE_IDENTITY_REVALIDATION_OBSERVED |
| disposition | retained, hardened with plan-time identity capture |

### C-03 `crash_safe_cleanup` (recovery cleanup entry)

| Field | Value |
|---|---|
| entry_symbol | `durable::crash::cleanup::crash_safe_cleanup` |
| release_reachable | yes |
| operation_type | allowlisted `remove_file` on registered run-owned generations/tmp |
| file_class | pointer orphans and tmp candidates; never the pointer head |
| store_identity | pointer parsed and cross-checked |
| owner_identity | P34 owner marker required |
| lock_identity | writer-active guard refuses cleanup |
| file_identity | lstat containment check per candidate |
| directory_identity | sandbox containment |
| genesis_identity | generation 1 never registered as run-owned crash material |
| disk_head_revision | pointer head excluded from the allowlist |
| retention_dependency | UNKNOWN recovery evidence, pending transaction material |
| authority_class | AUTHORIZED_OWNED_CLEANUP |
| path_validation | traversal + symlink fail-closed (LCR) |
| symlink_policy | `CleanupPathEscapesSandbox` on symlink components |
| pre_mutation_revalidation | containment re-checked at each unlink |
| actual_test | `local_crash_recovery`, `p45_cleanup_authority CA-05`, `DL-05` |
| evidence_level | LOCAL_CLEANUP_FAILURE_CLOSED |
| disposition | retained; recovery `recovery_unknown` still preserves all evidence |

## 5. Closure properties

- `hard_link` / `fs::symlink(` **creation**: zero production sites; the only
  symlinks encountered are rejected, and hardlink aliases to protected
  inodes fail with CPV-032.
- `set_permissions` / `remove_dir`: zero production sites.
- No release-reachable persistent writer exists outside the six canonical
  authority classes; the testkit's writer lives in the separate
  `publish=false` crate and is dev-only relative to the runtime (EA-04).
- Any future production mutation token outside this registry makes
  `unclassified_release_mutation_entries > 0`, flips
  `all_mutation_entries_classified` to false and forces
  `disposition=OPEN`; the gate cannot pass CLOSED in that state.
