# P37 Transaction History Preservation

The head V1 snapshot embeds the cumulative durable transaction index, so
removing physical generations cannot forget a logical transaction. A
historical generation is eligible only when the head index already contains
every one of its entries with identical receipt identity, material digest,
record, permit and operation identities. After GC, same-id/same-material
replay returns the existing receipt with no new generation (RP-01),
different material still conflicts DTI-010 (RP-02), cross-transaction permit
reuse stays DTI-012 (RP-03) and every receipt remains queryable (RP-04).
Pruning has no API entry point (HRV-017..023 stay structural/unreachable).
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
