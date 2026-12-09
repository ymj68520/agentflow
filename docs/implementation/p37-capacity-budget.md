# P37 Capacity Budget

The P33..P36 limits are unchanged: 64 MiB sandbox, 4 MiB snapshot,
128 files, 1000 transactions per run. `observe_counters` walks the real
sandbox; `evaluate_commit_capacity` is the pure fail-closed precheck mapping
breaches to HRV-025..028. Rejection happens before any pointer, fact or
permit change; deleting protected history under quota pressure is the
forbidden HRV-030 path, and with no reclaimable candidate the engine returns
HRV-032. The 64 MiB and 1000-tx limits are additionally enforced in the
evaluator because the 128-file budget binds first in a physical run.
Evidence: CP-01..CP-08, gate R-14/R-15.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
