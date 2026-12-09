# P41-07 Genesis ACK Boundary

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/publication.rs` (`GenesisAckStage`,
`GenesisFaultPoint::AfterSyncBeforeGenesisAck`), GNV-030/032.

## Previous gap
A success ACK could be returned before required syncs, or a missing ACK could
be misread as "genesis not applied", inviting duplicate initialization
(GAP-P41-06).

## Implementation
The `GENESIS_ACK_RETURNED` receipt is produced only after the final root
directory sync. The `AfterSyncBeforeGenesisAck` fault models ACK uncertainty:
all durable work completes and the pointer exists, but the ACK is refused
(GNV-032). Recovery then resolves the same genesis idempotently rather than
re-creating it. The `ACK_MISSING => NOT_APPLIED` inference is rejected with
GNV-030.

## Actual test
`p41_genesis_identity::gi08_ack_lost_does_not_duplicate_genesis`,
`p41_fault_injection::fault_after_sync_before_ack_is_recoverable_not_duplicated`,
child `fault AFTER_SYNC_BEFORE_GENESIS_ACK`.

## Evidence level
`LOCAL_GENESIS_ACK_ORDERING_VERIFIED`.

## Residual blocker
ACK delivery across a real process/host crash is not power-loss evidence.
