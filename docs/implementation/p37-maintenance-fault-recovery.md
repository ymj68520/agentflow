# P37 Maintenance Fault Recovery

Twenty deterministic `MaintenanceFaultPoint` stages model plan, pointer,
removal, sync and ACK failures without damaging the filesystem. Partial
removal returns `MAINTENANCE_PARTIAL` with the removed/failed lists; the
head pointer and head snapshot stay valid and a repeated run converges
idempotently, skipping already-absent paths (GC-03/GC-04/GC-07). Directory
sync faults fail closed (HRV-052); ACK loss reports a completed, rerunnable
state with `MAINTENANCE_ACK_LOST` (GC-06). Maintenance never creates a
business commit fact (UGC-04, HRV-040). Evidence: MF-01..MF-20, gate R-12.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
