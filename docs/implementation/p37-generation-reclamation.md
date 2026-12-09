# P37 Generation Reclamation

Maintenance is a second-class writer under the same kernel boundary as
commits: `LocalHistoryMaintenance::plan` and `execute` require a held
`LocalKernelWriterGuard`. Plan formation is the first disk-head
confirmation; execution re-reads the pointer and the head index digest and
rejects a stale plan with HRV-011 before touching any file. Only proven
historical V1 generations are unlinked; the pointer, head, lock, markers,
temp candidates and unknown files are never removed. Evidence: GC-01..GC-08,
RT-08, gate R-04/R-11/R-13, 40 independent process scenarios.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
