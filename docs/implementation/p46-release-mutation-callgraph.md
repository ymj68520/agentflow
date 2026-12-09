# P46-05 Release Mutation Callgraph

Charter: AF-PHASE-P46-EXECUTION@1 §6.2. Every real mutation site traces to a
release entry through the chain **entry → authority check → file operation →
postcondition** (MR-12). Machine source: `release-reachability.draft.json`.

| Source file | Release entry symbol | Authority class |
|---|---|---|
| `store.rs` | `safe_cleanup_linearized` | AUTHORIZED_OWNED_CLEANUP |
| `tx_store.rs` | `commit_with_local_store_authority` | AUTHORIZED_PROTECTED_COMMIT |
| `genesis/lock.rs` | `GenesisLockGuard::establish` (`fn establish`) | AUTHORIZED_GENESIS |
| `genesis/publication.rs` | `publish` (`fn publish`) | AUTHORIZED_GENESIS |
| `reclamation.rs` | `LocalHistoryMaintenance::execute` (`fn execute`) | AUTHORIZED_MAINTENANCE |
| `crash/cleanup.rs` | `crash_safe_cleanup` | AUTHORIZED_OWNED_CLEANUP |
| `crash/writer.rs` | `LocalSingleWriterGuard::acquire` (`fn acquire`) | AUTHORIZED_OWNED_CLEANUP |
| `crash/store.rs` | `commit_barriered` | AUTHORIZED_PROTECTED_COMMIT |
| `crash/admission.rs` | `evaluate_crash_admission` | AUTHORIZED_OWNED_CLEANUP |

## Closure metrics

- Release mutation entries registered: 9, each verified present in source by
  the gate scanner (`unclassified_reachable_mutation_entries = 0`).
- Real mutation sites: 42, all inside the nine registered files
  (`unclassified_reachable_mutation_sites = 0`).
- Dynamic dispatch, macro expansion and cross-crate paths: the durable tree
  uses no trait-object dispatch for file operations; each call site is a
  direct path-qualified function call visible to the source scanner. Coverage
  limits and the residual need for OS mandatory access control are recorded
  in `p46-security-threats.md`.
