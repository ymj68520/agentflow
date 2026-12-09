# P41-08 Partial-Genesis Recovery

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/recovery.rs` (`GenesisPhase`, `classify_genesis_state`,
`forbidden_inference_codes`), `durable/genesis/publication.rs`
(`initialize_store_genesis`), child `p41_genesis_child.rs`.

## Previous gap
After an interrupted initialization a restarted process could rebuild the
namespace as fresh, orphaning durable material (GAP-P41-03).

## Implementation
Lock-free classification maps materials to ten internal phases
(`UNPROVISIONED_NAMESPACE` … `GENESIS_HISTORY_UNKNOWN`); only a genuinely
unprovisioned namespace permits a fresh genesis. Orphan locks, candidates,
generations without a pointer and unknown files all route to recovery or
conflict (GNV-025/048). Twenty deterministic fault barriers bracket the
sequence, each failing closed with a recorded before/after state. The child
exposes `fault`/`inspect` so a second process observes the non-fresh state.

## Actual test
`p41_fault_injection` (FI-01..FI-20), `p41_partial_genesis::cg01_08_interrupted_barriers_are_never_fresh`,
`p41_genesis_identity::gi10_reopen_after_interrupted_init`.

## Evidence level
`LOCAL_GENESIS_RECOVERY_OBSERVED` and
`CONTROLLED_GENESIS_CHILD_RECOVERY_OBSERVED`.

## Residual blocker
The real owned-child `SIGKILL` case runs only under
`AF_P34_ENABLE_CRASH_EXPERIMENT=1`; otherwise it skips honestly.
