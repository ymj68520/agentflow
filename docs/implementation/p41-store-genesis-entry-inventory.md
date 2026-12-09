# P41-STORE-GENESIS-ENTRY-INVENTORY

> INTERNAL DRAFT / NON_NORMATIVE / RELEASE_BLOCKED
> Source-audited inventory of every entry that can observe or authorize first
> store creation (AF-PHASE-P41-EXECUTION@1 §4). Visibility and behavior are
> read from the P41 source tree, not inferred.

## 1. Entry-type classification (§4.2)

| Entry symbol | Entry type | Visibility | Creates directory | Creates lock object | Publishes pointer | Requires writer guard | Authority source | Disposition |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `classify_bootstrap_admission` | SANDBOX_ADMISSION | pub | no | no | no | no | observation only | observational |
| `classify_bootstrap_access` | SANDBOX_ADMISSION | pub | no | no | no | no | observation only | observational |
| `classify_v1_static` / `classify_v0_static` | OBSERVATIONAL_CLASSIFICATION | pub | no | no | no | no | none (facts only) | non-authoritative |
| `inspect_materials` | OBSERVATIONAL_CLASSIFICATION | pub | no | no | no | no | none (facts only) | non-authoritative |
| `classify_genesis_state` | OBSERVATIONAL_CLASSIFICATION | pub | no | no | no | no | none (facts only) | non-authoritative |
| `classify_store_provenance` | OBSERVATIONAL_CLASSIFICATION | pub | no | no | no | no | request-relative provenance | non-authoritative |
| `admit_fresh_genesis` | STORE_NAMESPACE_CREATION (GENESIS_ADMISSION) | pub | no | yes (`O_EXCL`) | no | yes (exclusive flock) | explicit request + sealed admission | sealed authority |
| `GenesisAdmission::publish` | GENESIS_PUBLICATION | pub method | yes (gen/tmp) | no (reuses held lock) | yes | yes (held guard) | sealed genesis admission | coherent publication |
| `replay_genesis` | EXISTING_STORE_RECOVERY | pub | no | no | no | no (lock required to exist) | committed gen-1 identity | idempotent / conflict |
| `GenesisLockGuard::establish` | LOCK_OBJECT_CREATION | pub | no | yes (`O_EXCL`) | no | yes (held flock) | explicit writer record | lock-domain primitive |
| `VerifiedLocalBootstrapSession::open` | EXISTING_STORE_RECOVERY | pub | no | no (fails if missing) | no | shared reader guard | protected read boundary | read-only existing |
| `LocalDurableTransactionStore::admit` | LEGACY_SANDBOX_ADMISSION | pub | yes | no | no | no | owner marker only | not genesis authority |
| `LocalFileTransactionStorePrototype::admit` | LEGACY_SANDBOX_ADMISSION | pub | yes | no | no | no | owner marker only | not genesis authority |
| any other root-level file/dir | UNKNOWN_ENTRY | n/a | n/a | n/a | n/a | n/a | none | blocks fresh claim (GNV-007) |

## 2. Authority boundary

- Observational entries return fact-bearing enums/structs whose types cannot
  represent a handle, protected state, lock identity or admission
  (`ObservedStoreHint::grants_genesis_authority()` is always `false`).
- `VerifiedFreshNamespace` and `GenesisAdmission` have no public constructor;
  the only producer is `admit_fresh_genesis`, after material inspection and
  `O_EXCL` lock establishment.
- The legacy `admit` entries pre-date genesis; they create sandbox directories
  and an owner marker but never a genesis lock, pointer or genesis identity,
  and are explicitly *not* genesis authority (provenance stays
  `EXISTING_VALID_LEGACY_STORE`).

## 3. GAP-P41 executable counterexamples (§4.4)

All eight gaps start SUSPECTED and are closed by source structure plus an
executed runtime test. None is assumed closed.

| Gap | Suspected behavior | Resolution test | Closing diagnostic |
| --- | --- | --- | --- |
| GAP-P41-01 | empty observation used as init permission | `gap01_empty_observation_is_not_genesis_authority` | GNV-001 (structural non-authority) |
| GAP-P41-02 | two initializers create different lock objects | `gap02_concurrent_initializers_cannot_split_lock_domain` | GNV-037 / GNV-014 |
| GAP-P41-03 | interrupted init treated as fresh | `gap03_partial_store_is_not_rebuilt_as_fresh` | GNV-025 |
| GAP-P41-04 | uncontrolled owner-marker/identity window | `gap04_owner_marker_is_not_initialization_authority` | GNV-029 / GNV-038 |
| GAP-P41-05 | protected state without valid genesis evidence | `gap05_no_protected_state_without_completed_genesis` | GNV-022 |
| GAP-P41-06 | ACK loss creates a second genesis | `gap06_ack_or_retry_cannot_create_duplicate_genesis` | GNV-036 / GNV-033 |
| GAP-P41-07 | lock deleted/replaced silently re-authorizes | `gap07_lock_replacement_is_detected_not_recreated` | GNV-011 / GNV-013 |
| GAP-P41-08 | legacy V0/V1 recovery misused for genesis | `gap08_legacy_recovery_cannot_authorize_genesis` | GNV-036 / GNV-041 |

## 4. Evidence

- Executed suites: `p41_genesis_entry` (9), `p41_lock_object` (13),
  `p41_genesis_identity` (15), `p41_fault_injection` (4), `p41_legacy_compat`
  (6), `p41_sandbox_capacity` (9), `p41_partial_genesis` (5).
- The release probe crate proves external crates cannot reach the sealed
  admission, private fields or crate-private lock/publication steps
  (probes 205..216, all independently verified).
