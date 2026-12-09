# P42-FIRST-PROTECTED-COMMIT-ENTRY-INVENTORY

Release-reachable entries that can create an owner marker, a lock object, a first
generation, or a first protected commit on a local store. Every row is a source/
call-graph observation on this checkout; `disposition` states whether the entry
can supply genesis authority for a **new protected store**.

Field legend (AF-PHASE-P42-EXECUTION@1 §4.2): symbol · visibility ·
release_reachable · creates_owner_marker · creates_lock_object ·
creates_first_generation · first_commit_possible · requires_genesis_admission ·
requires_writer_guard · store_identity_source · genesis_identity_source ·
transaction_identity_source · lock_identity_source · first_commit_legacy_bypass ·
disposition · actual_test.

## 1. Legacy admissions (no genesis authority)

### `LocalFileTransactionStorePrototype::admit` (V0)

- visibility `pub`; release_reachable **yes**
- creates_owner_marker **yes**; creates_lock_object **no**;
  creates_first_generation **no** (the later guarded commit does)
- first_commit_possible **yes** via `commit_with_kernel_guard`
- requires_genesis_admission **no**; requires_writer_guard **yes** (at commit)
- store_identity_source: caller argument; genesis_identity_source: **none**;
  transaction_identity_source: caller argument; lock_identity_source: held-fd
  `(dev,inode)` of `writer.lock`
- first_commit_legacy_bypass: **GAP-P42-02-CONFIRMED**
- disposition: legacy-plane-confined — a V0 frame fails the V1 genesis proof
  (GHV-013); actual_test `gap02`

### `LocalDurableTransactionStore::admit` (V1)

- visibility `pub`; release_reachable **yes**
- creates_owner_marker **yes**; creates_lock_object **no**; first generation only
  on the later guarded commit
- first_commit_possible **yes** via `commit_idempotent_with_kernel_guard`
- requires_genesis_admission **no**; requires_writer_guard **yes**
- store_identity_source: caller argument; genesis_identity_source: **none**;
  transaction_identity_source: caller argument; lock_identity_source:
  `writer.lock(dev,inode)`
- first_commit_legacy_bypass: **GAP-P42-01-CONFIRMED**
- disposition: legacy-plane-confined — its ordinary gen-1 identity matches no
  well-formed `GenesisRequest`, so `verify_genesis_handoff` fails (GHV-015);
  actual_test `gap01`, `ho_legacy_v1_store_cannot_obtain_genesis_handoff`

### `LocalKernelWriterGuard::acquire` / `try_acquire`

- visibility `pub`; release_reachable **yes**
- creates_lock_object **yes** through `OpenOptions::create(true)` even when the
  store has no genesis (**GAP-P42-03-CONFIRMED**); never creates a generation
- first_commit_possible **no** by itself; requires_writer_guard **no** (it is the
  guard); identities: store from the lock record, lock from held-fd inode
- disposition: coordinator, never authority — a lock alone fails handoff for lack
  of a gen-1 proof; actual_test `gap03`

## 2. Genesis and handoff authorities (the only new-store first-commit plane)

### `admit_fresh_genesis` → `GenesisAdmission::publish`

- visibility `pub`; release_reachable **yes**
- creates_owner_marker **yes**; creates_lock_object **yes** with
  `create_new(true)` (O_EXCL); publishes the gen-1 pointer/ snapshot
- requires_genesis_admission **yes** (it is the gate); requires_writer_guard
  **yes**
- identities: store/genesis/transaction all derive from the `GenesisRequest`
  (genesis request identity occupies the gen-1 `transaction_identity` slot);
  lock identity from the O_EXCL `writer.lock`
- bypass: n/a; disposition: sealed-genesis-authority; actual_test `ho01`

### `verify_genesis_handoff` → `VerifiedGenesisHandoff`

- visibility `pub`; release_reachable **yes**; constructor visibility
  `pub(crate)` (no public constructor — probes 217/219)
- creates nothing: reopens under the P39 protected bootstrap (shared reader
  guard, lock-before-read) and independently verifies gen-1 proof, lock and head
  lineage before minting the sealed handoff
- requires_genesis_admission **yes** (lineage proof required); writer guard not
  held at reopen (reader guard released before any writer guard, §6.3)
- identities: store/genesis from `generations/gen-1.snap`; lock from the same
  `writer.lock`; disposition: sealed-handoff-capability; actual_test
  `ho01..ho16`, `xp_process_a_b_c_d_preserve_one_genesis`

### `commit_first_ordinary_transaction`

- visibility `pub`; release_reachable **yes**
- creates_first_generation **no** (genesis already created gen-1); publishes the
  first **business** generation (gen-2) through the reused P36 commit sequence
- requires_genesis_admission **yes** (takes `&mut VerifiedGenesisHandoff`);
  requires_writer_guard **yes** (acquires a kernel guard on the same lock)
- identities: store from the handoff lineage; genesis identity retained at
  gen-1; transaction identity is the business id (reusing the genesis request id
  is rejected, GHV-020); lock identity re-validated before and after
- disposition: genesis-plane-first-commit, no second index/pointer/hash chain;
  actual_test `ho04`, `ho05`

## 3. Recovery, GC and observation entries

### `VerifiedLocalBootstrapSession::open` / `bootstrap_v1`

- release_reachable **yes**; creates nothing; shared-reader-guard current-head
  recovery; disposition: read-only-existing, used by the handoff but never an
  admission; actual_test `ho03`

### `LocalHistoryMaintenance::plan` / `execute`

- release_reachable **yes**; requires a kernel guard; never writes the pointer or
  a generation or a business fact. A raw P37 plan can name gen-1 (the documented
  gap), but `guard_plan_for_genesis` strips it and `assert_genesis_unlink_safe`
  refuses the unlink (GHV-018/025/029); actual_test `gl04`, `gl05`

### `replay_genesis_lineage` / `classify_partial_resolution` / `forward_resume`

- release_reachable **yes**; pure read/verification, create nothing; safe forward
  resume is idempotent replay of an already-durable genesis; disposition:
  proof-bound recovery, never a fresh rebuild (GHV-033..040); actual_test
  `gl07`, `pg01..pg16`

### `inspect_materials` / `classify_v1_static` / `classify_bootstrap_admission`

- release_reachable **yes**; observational only; authority_source **none**;
  disposition: non-authoritative (an observation cannot construct a handoff,
  GHV-008); actual_test `ho_observation_alone_cannot_construct_handoff`

## Summary

| Disposition | Entries | Can first-commit a new protected store? |
| --- | --- | --- |
| legacy-plane-confined | V0/V1 `admit` + kernel guard | yes on the legacy plane, never with genesis authority |
| sealed-genesis/handoff | `admit_fresh_genesis`, `verify_genesis_handoff`, `commit_first_ordinary_transaction` | yes, only with a verified genesis |
| recovery / GC / observation | bootstrap, maintenance, replay, classifiers | no (read-only or guarded maintenance) |

Decisive count (gate 34): `new_store_commit_without_genesis_authority = 0` on the
genesis plane; the two legacy bypasses remain reachable only inside the legacy
plane and are structurally unable to obtain a sealed handoff.
