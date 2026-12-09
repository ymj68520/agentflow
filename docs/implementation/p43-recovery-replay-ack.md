# P43 Recovery, Replay and ACK Semantics

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Recovery

Recovery of a genesis-verified store goes through the protected bootstrap and
the sealed authority. A store without genesis fails closed: no authority, no
protected commit, with an explicit GHV/GNV diagnostic rather than a silent
fresh start.

## Replay

`replay_genesis_lineage` reads the retained gen-1 proof; business replay uses
the cumulative durable index. ACK UNKNOWN stays an explicit `HistoryUnknown`
and is never inferred as NOT_APPLIED (GAV-036).

## ACK vocabulary

The local `LOCAL_COMMIT_ACK_*` vocabulary is retained. ACK-lost facts remain
queryable; production ACK/durability claims remain blocked (GAV-054/055).
