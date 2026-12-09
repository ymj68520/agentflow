# P40 Legacy Bootstrap Entry Inventory

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN /
> RELEASE_BLOCKED. Source-of-truth code: `crates/af-audit-runtime/src/durable/`.

## Audited Release-reachable protected-bootstrap entries

| Symbol | visibility | P39 behavior on a committed head | P40 behavior | lock requirement |
| --- | --- | --- | --- | --- |
| `LocalDurableTransactionStore::open` (V1) | pub, retained | lock-free `CommittedV1` + write-capable handle | **EBV-001** fail-closed; only pointer-less empty/prepared observational verdicts remain | shared reader guard required for any head recovery |
| `LocalFileTransactionStorePrototype::open` (V0) | pub, retained | lock-free `Committed` + reconstructed state | **EBV-002** fail-closed; empty/prepared observational verdicts remain | shared reader guard required |
| `VerifiedLocalBootstrapSession::bootstrap_current/v0/v1` | pub | guarded protected recovery | unchanged, the single authoritative boundary | shared flock before pointer |
| `classify_v0_static` / `classify_v1_static` | pub (new) | — | authority-free facts only, no handle/state | no lock; cannot authorize |
| `classify_bootstrap_admission/access` | pub | observational classifiers | unchanged; never an authority verdict | unlocked observation only |

## Gap → implementation

- **Gap (P39)**: the two `open` symbols returned a protected current-head result
  with no reader guard (`GAP-01`, `BR-06`).
- **Implementation**: `tx_store.rs`/`store.rs` now return
  `DurableTransactionError::Entry(EBV-001)` and
  `DLV::LegacyBootstrapEntry(EBV-002)` once a committed pointer exists; they
  never open or decode a generation lock-free. Pointer-less sandboxes still
  return `NotCommittedWithEvidence`/`PreparedOnly` with no handle or state.

## Actual test / evidence / blocker

- Tests: `p40_legacy_entry::le01..le08`, gate Q-01/Q-02, `p39-bootstrap-child legacy-open`.
- Evidence level: `LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED`.
- Remaining blocker: hostile same-UID unlink/recreate still needs OS mandatory
  access control; the advisory flock cannot stop a hostile local actor.
