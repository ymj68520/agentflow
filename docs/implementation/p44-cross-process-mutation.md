# P44 Cross-Process Mutation Evidence

Charter: AF-PHASE-P44-EXECUTION@1 §11 / §19.3

## Harness

Independent processes are driven through the existing `p42-handoff-child`
supervisor binary; the test process only spawns and observes. Seven cases
(`p44_cross_process.rs`, XP-01..XP-07) record the §11.3 evidence fields.

## Positive chain (XP-01, gate-36 P-01)

`genesis → handoff → authority commit → gc → reopen → replay` across
independent processes: one lineage survives, business head offsets hold
(genesis gen 1, first business gen 2), and GC retains the generation-1
proof (`gen1_retained=true`).

## Negative chain

| Case | Independent-process observation |
|---|---|
| XP-02 legacy V1 guard commit | exit 1, `GAV-001`, no pointer |
| XP-03 wrong handoff material | successful negative result with GHV code |
| XP-04 fixture promotion | handoff/replay-genesis rejected (GHV/GNV), pointer stays at gen 1 |
| XP-05 process GC | gen-1 retained across three business commits |
| XP-06 second genesis | exit 1, GNV/GHV |
| XP-07 controlled termination | cooperative EOF only; SIGKILL reported `NOT_RUN` without `AF_P34_ENABLE_CRASH_EXPERIMENT` |

Every case records case id, run id, process role, file class, entry symbol,
store/lock/genesis identity, before/after pointer and generation, expected
diagnostic, actual stdout and cleanup status in the test source. The
controlled-termination gate is never bypassed.

Gate projection: `cross-process-mutation.draft.json`.
