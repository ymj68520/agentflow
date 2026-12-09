# P37 Replay-preserving Compaction Contract

Physical compaction (delete proven historical files) and logical compaction
(rewrite encoded history) are explicitly separated. Only deterministic
re-encoding of the full cumulative index is admitted as logical compaction;
a proposal that drops a fact is HRV-021, a probabilistic identity authority
is HRV-022 and counter-only history is HRV-023. The current V1 framing
needs no logical rewrite — capacity pressure fails closed instead. The
1 MiB index frame sub-limit binds before the nominal 4 MiB snapshot cap, so
the physically reachable snapshot ceiling is approximately 3 MiB (CP-03).
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
