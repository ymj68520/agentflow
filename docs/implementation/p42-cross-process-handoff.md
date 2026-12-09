# P42 cross-process handoff

## The decisive four-process chain (§11.1)

`p42_cross_process.rs` and the independent `p42-handoff-child` binary execute
the full authority chain as separate OS processes against one sandbox under
`target/p42-genesis-handoff/`:

- **Process A** — `genesis`: P41 admission + publication, then exit;
- **Process B** — `handoff` (protected bootstrap + lineage verification) then
  two ordinary `commit` invocations, advancing the head to generation 3 with
  `second_genesis=false`;
- **Process C** — `reopen`, guarded `gc`, and a business `replay-tx`; the
  guarded plan retains generation 1 (`gen1_retained=true`) while removing
  business history;
- **Process D** — `reopen`, `replay-genesis` (returns the same genesis identity
  at generation 1) and a second business `replay-tx`.

The test asserts one identical genesis identity string across all four
processes and that `generations/gen-1.snap` still exists after every process
exited. The same chain is exercised independently inside gate 34's embedded
oracle (`H-01`, a RUNTIME_PROCESS verdict).

## Negative and termination evidence

- `wrong-handoff` in a fresh process rejects different material with `GHV-015`
  (`xp_wrong_material_handoff_rejected_in_new_process`, gate `H-02`);
- a legacy V1 store produced by `legacy-v1` cannot obtain a handoff across
  processes (`xp_legacy_v1_store_cannot_handoff_across_processes`);
- partial resolution and forward resume run as separate processes and fail
  closed on a lock-only namespace (`xp_partial_resolution_observed_in_separate_process`);
- the SIGKILL scenario (`xp_controlled_sigkill_is_gated_and_classified`) runs
  only under `AF_P34_ENABLE_CRASH_EXPERIMENT=1`, asserts signal 9 and a clean
  reopen; without the gate it performs a normal cooperative `QUIT` exit and
  records the experiment as NOT_RUN, never as observed termination.

Normal exits, deterministic modeled faults, real controlled SIGKILL and
not-run experiments are counted separately (EA-04). The child is a small
line-protocol process reusing the public runtime API; no new general process
framework is introduced. Gate field
`cross_process_genesis_identity_continuous = true`.
