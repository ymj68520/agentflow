# P44 Global Release Mutation Entry Inventory

Charter: AF-PHASE-P44-EXECUTION@1 §5.2 / §18
Method: full-source sweep of every `OpenOptions`/`File::create`/`fs::write`/
`create_dir*`/`rename`/`copy`/`hard_link`/`symlink`/`remove_file`/
`remove_dir*`/`set_len`/`set_permissions` call in
`crates/af-audit-runtime/src` (65 production call sites) plus the testkit and
verification crates.

## Authority classes (INV-P44-03)

- `AUTHORIZED_GENESIS` — first publication under the genesis lock/request contract.
- `AUTHORIZED_PROTECTED_COMMIT` — the sole sealed-authority business write.
- `AUTHORIZED_MAINTENANCE` — plan-gated, quiescent history reclamation.
- `AUTHORIZED_OWNED_CLEANUP` — ownership-checked temp/orphan removal.
- `NON_MUTATING_OBSERVATION` — pure encoders, classifiers, lock-create side effects that write no store content.
- `TEST_ONLY_NON_RELEASE` — the unpublishable testkit crate only.

## Part 1 — Write / create / replace entries (19 fields)

### W-01 — Genesis publication

| Field | Value |
|---|---|
| entry_symbol | `initialize_store_genesis` / `GenesisAdmission::publish` (`durable/genesis/publication.rs`) |
| module | `durable::genesis` (public module, contract-gated function) |
| visibility | `pub` |
| release_reachable | yes |
| file_operation | temp write+sync, rename to `generations/gen-1.snap`, dir sync, pointer rename |
| target_file_class | genesis proof + commit pointer |
| authority_class | `AUTHORIZED_GENESIS` |
| store_identity_required | yes (`GenesisRequest.store_identity`) |
| lock_identity_required | yes (`GenesisLockGuard`, O_EXCL create + exclusive flock, dev/inode) |
| genesis_identity_required | yes (request identity material) |
| owner_marker_required | yes (`p33.owner`) |
| disk_head_required | n/a (first publication; second genesis rejected GNV/GHV) |
| can_replace_existing_file | no (O_EXCL + under-lock reinspection) |
| can_create_new_file | yes, once |
| can_delete_file | no |
| side_effect_boundary | sandbox root; `ensure_within` containment |
| test | `p41_*`, `p42_*`, gate-36 R-02/P-01 |
| disposition | retained, authority-gated |
| evidence_level | RUNTIME + RUNTIME_PROCESS |
| remaining_blocker | none within local cooperative scope |

### W-02 — Sealed-authority protected commit

| Field | Value |
|---|---|
| entry_symbol | `LocalDurableTransactionStore::commit_with_local_store_authority` (`durable/tx_store.rs`) |
| module | `durable` (re-exported) |
| visibility | `pub` |
| release_reachable | yes |
| file_operation | temp+sync+rename generation, two-phase pointer CAS rename, dir sync |
| target_file_class | business snapshot generations + pointer |
| authority_class | `AUTHORIZED_PROTECTED_COMMIT` |
| store_identity_required | yes (authority binding) |
| lock_identity_required | yes (`revalidate_for_commit` → dev/inode continuity) |
| genesis_identity_required | yes (proof digest + request binding) |
| owner_marker_required | yes |
| disk_head_required | yes (stale head → GAV-020/DTI) |
| can_replace_existing_file | no (temp/rename only; overwrite rejected) |
| can_create_new_file | yes, per committed generation |
| can_delete_file | no |
| side_effect_boundary | zero protected side effects on rejection |
| test | `p43_write_authority` WA-01..16, `p44_mutation_surface` MU, gate-35/36 |
| disposition | sole authority-accepting writer |
| evidence_level | RUNTIME + RUNTIME_PROCESS |
| remaining_blocker | none within local cooperative scope |

### W-03 — Historical frame encoders (pure, non-mutating)

| Field | Value |
|---|---|
| entry_symbol | `encode_historical_v0_frame` / `encode_historical_v1_frame`, types `LegacyV0Frame`/`LegacyV1Frame` (`durable/legacy_format.rs`) |
| module | `durable::legacy_format` |
| visibility | `pub` |
| release_reachable | yes (bytes only) |
| file_operation | none — no `std::fs` token exists in the module |
| target_file_class | in-memory `Vec<u8>` |
| authority_class | `NON_MUTATING_OBSERVATION` |
| store/lock/genesis/owner/head requirements | n/a |
| can_replace_existing_file | no |
| can_create_new_file | no |
| can_delete_file | no |
| side_effect_boundary | none |
| test | gate-36 model validation (forbidden-token scan), `p44_mutation_surface` MU-16 |
| disposition | retained as pure constructor |
| evidence_level | STRUCTURAL |
| remaining_blocker | valid bytes are not authority (MSV-023) |

### W-04 — P33/P34 guarded prototype writes

| Field | Value |
|---|---|
| entry_symbol | `LocalFileTransactionStore::commit*`, `BarrierControlledTransactionStore::commit_barriered` (`durable/store.rs`, `durable/crash/store.rs`) |
| module | `durable`, `durable::crash` |
| visibility | `pub` |
| release_reachable | yes |
| file_operation | temp/rename generation + pointer inside admitted sandboxes |
| target_file_class | prototype snapshots |
| authority_class | `AUTHORIZED_PROTECTED_COMMIT` (cooperative experiment surface, same guard rules) |
| identity requirements | owner marker, sandbox containment, writer guard, fault barrier |
| can_replace_existing_file | no |
| can_create_new_file | yes under the experiment contract |
| can_delete_file | only via owned cleanup entries |
| side_effect_boundary | deterministic fault points, sandbox budget |
| test | P33/P34 suites, crash matrix |
| disposition | retained inside the TEST_ONLY/LOCAL_PROTOTYPE plane |
| evidence_level | RUNTIME |
| remaining_blocker | no production durability claim |

### W-05 — Lock object creation (side-effect only)

| Field | Value |
|---|---|
| entry_symbol | `open_lock_file` paths in `kernel_writer`, `kernel_reader`, `durable/crash/writer.rs`, `genesis/lock.rs` |
| module | `kernel_writer`, `kernel_reader`, `durable::crash::writer`, `durable::genesis` |
| visibility | module-private constructors behind `pub` guard entries |
| release_reachable | yes as a lock side effect, never as store content |
| file_operation | `OpenOptions::create(true)` on `writer.lock`; genesis uses O_EXCL |
| target_file_class | stable lock object |
| authority_class | `NON_MUTATING_OBSERVATION` (creation) / guarded by the enclosing authority entry |
| identity requirements | dev/inode validated post-lock; symlink rejected |
| can_replace_existing_file | no (O_EXCL for genesis; cooperative truncate under flock elsewhere) |
| can_create_new_file | yes |
| can_delete_file | only supervised takeover (`LocalSingleWriterGuard::supervised_takeover`) |
| side_effect_boundary | lock directory only |
| test | KL/BOV suites, MU-14 |
| disposition | retained |
| evidence_level | RUNTIME |
| remaining_blocker | cooperative flock is not hostile-UID proof (MSV-054) |

### W-06 — Test-only fixture writers

| Field | Value |
|---|---|
| entry_symbol | `af_audit_runtime_testkit::publish_historical_v0_fixture` / `..._v1_fixture` |
| module | separate `af-audit-runtime-testkit` crate |
| visibility | `pub` inside an unpublishable crate (`publish = false`) |
| release_reachable | **no** — not a registry dependency, not re-exported, runtime references it only as a dev-dependency |
| file_operation | direct `fs::write` of gen-1 frame + pointer inside a caller-owned sandbox |
| target_file_class | legacy fixture generation + pointer |
| authority_class | `TEST_ONLY_NON_RELEASE` |
| identity requirements | sandbox containment + symlink/traversal checks; DLV-036 refusal over provisioned stores |
| can_replace_existing_file | no (`ensure_unprovisioned`) |
| can_create_new_file | yes, test sandboxes only |
| can_delete_file | no |
| side_effect_boundary | test sandbox |
| test | FE-01..FE-12 external harness, MU-07..MU-10, migrated P33..P43 suites |
| disposition | isolated |
| evidence_level | EXTERNAL_COMPILE_ISOLATION + LOCAL_FIXTURE_REPRODUCIBILITY |
| remaining_blocker | none (test-only by construction) |

## Part 2 — Reclamation / deletion entries (7 fields)

### D-01 — Maintenance engine

| Field | Value |
|---|---|
| entry_symbol | `LocalHistoryMaintenance::plan` / `::execute` (`durable/reclamation.rs`) |
| visibility / reachable | `pub` / yes |
| file_operation | `remove_file` of plan-eligible generation paths |
| authority_class | `AUTHORIZED_MAINTENANCE` |
| identity/ownership checks | kernel guard, quiescence, reader pins, stale-plan HRV-011, gen-1 GAV-025/026 engine guard |
| side_effect_boundary | `eligible_paths` only; gen-1 never unlinked; current head protected |
| test / disposition | GA-01..12, GL tests, DL-03/DL-04 / retained |

### D-02 — Owned V0/V1 cleanup

| Field | Value |
|---|---|
| entry_symbol | `safe_cleanup` (`durable/store.rs`) |
| visibility / reachable | `pub` / yes |
| file_operation | `remove_file` inside `generations/` and `tmp/` |
| authority_class | `AUTHORIZED_OWNED_CLEANUP` |
| identity/ownership checks | `p33.owner` marker equality (DLV owner mismatch), traversal + symlink rejection; on V1 lineage stores gen-1 and pointer head are skipped (MSV-033/034); legacy V0 stores retain P33 full-cleanup semantics |
| side_effect_boundary | pointer, owner marker and lock object never touched |
| test / disposition | DL-01/02/05/07/08, CU suite / hardened in P44 |

### D-03 — Crash cleanup

| Field | Value |
|---|---|
| entry_symbol | `crash_safe_cleanup` (`durable/crash/cleanup.rs`) |
| visibility / reachable | `pub` / yes |
| file_operation | `remove_file` of registered, pointer-orphan generations and temp material |
| authority_class | `AUTHORIZED_OWNED_CLEANUP` |
| identity/ownership checks | `p34.owner`, explicit registration allowlist, pointer-orphan rule, P44 symlink fail-closed (MSV-037) |
| side_effect_boundary | unknown/foreign files preserved (MSV-035/036); repeated runs do not widen scope (MSV-038) |
| test / disposition | CU suite, DL-05/DL-07 / hardened in P44 |

### D-04 — Supervised lock takeover

| Field | Value |
|---|---|
| entry_symbol | `LocalSingleWriterGuard::supervised_takeover` / `remove_owned_lock` (`durable/crash/writer.rs`) |
| visibility / reachable | `pub` through the crash supervisor / yes |
| file_operation | unlink + recreate the stable lock object under evidence |
| authority_class | `AUTHORIZED_OWNED_CLEANUP` |
| identity/ownership checks | supervisor evidence + inode replacement detection (KLV) |
| side_effect_boundary | lock object only; no generation or pointer removal |
| test / disposition | P34/P35 KL suites / retained |

## Closure statement

`unclassified_release_mutation_entries = 0`: every release-reachable
persistent mutation maps to one of the six authority classes above, and the
only fixture writers live behind the testkit compile boundary
(`EXTERNAL_COMPILE_ISOLATION_VERIFIED`). No `hard_link`, `symlink` creation or
`set_permissions` call exists in production durable code; directory removal
is absent (only contained file unlinks).
