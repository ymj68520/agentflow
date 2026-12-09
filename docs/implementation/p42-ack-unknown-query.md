# P42 ACK-unknown query and safe resolution

## ACK loss is not data loss

The P41 publication returns `GENESIS_ACK_RETURNED` only after the final root
directory sync. A caller that loses the response (crash, timeout) cannot infer
that the genesis was not applied: every durable state change was already synced
before the ACK. P42 makes that query explicit and idempotent.

## Resolution path

`forward_resume(root, request)` first runs `classify_partial_resolution`. When
the namespace is fully durable (committed pointer plus a generation-1 proof
that verifies against the request) it is classified
`GENESIS_FORWARD_RESUME_ELIGIBLE`; the safe resume action is then
`replay_genesis_lineage`, which reads the retained proof and returns
`GENESIS_REPLAY_CONFIRMED` with a recovered `LocalGenesisReceipt`. No byte is
written, no permit consumed, no protected business fact appended, and no second
genesis is created (GHV-044).

Incomplete states never reach that path:

| Observed state | Verdict | Diagnostic |
| --- | --- | --- |
| lock only | `GENESIS_PREPARED_RECOVERY_REQUIRED` | GHV-034 |
| prepared candidate, no pointer | `GENESIS_PREPARED_RECOVERY_REQUIRED` | GHV-038 |
| orphan generation, no pointer | `GENESIS_HISTORY_UNKNOWN` | GHV-039 |
| foreign owner | `GENESIS_CONFLICT` | GHV-035 |
| different request | `GENESIS_CONFLICT` | GHV-036 |
| replaced/missing lock | `GENESIS_CONFLICT` | GHV-037 |
| corrupted proof | `GENESIS_CORRUPTED` | GHV-040 |
| empty namespace | `GENESIS_HISTORY_UNKNOWN` | GHV-033 |

## Evidence

`pg09_ack_lost_after_full_sync_resolves_by_replay`,
`pg10_identical_request_retry_confirms_same_genesis`,
`rc06_ack_unknown_resolves_without_duplicate_genesis`, and the ACK separation
assertions in `p42_receipts.rs`. The gate field
`ack_unknown_inferred_not_applied = false` records that a missing ACK is never
treated as "not applied".
