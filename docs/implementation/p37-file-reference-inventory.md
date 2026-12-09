# P37 File Reference Inventory

Physical reclamation is decided from on-disk evidence, never from a file
name. `inspect_inventory` classifies every sandbox entry into 13 classes
(see `P37-DURABLE-FILE-REFERENCE-INVENTORY.md`). The retention root set
always contains the pointer, the current generation, the lock and owner
metadata, reader-pinned generations, pending temp candidates, unknown
entries and legacy V0 generations. Evidence: RT-01..RT-08, gate R-01..R-03,
independent oracle A01..A18. Unknown ownership is preserved (HRV-001/013);
a foreign store/owner is rejected before planning (HRV-002/003).
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
