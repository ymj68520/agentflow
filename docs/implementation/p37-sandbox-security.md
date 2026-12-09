# P37 Sandbox Security

All I/O stays inside canonicalized sandboxes; every maintained path passes
`ensure_within`. The maintenance engine admits only when the run owner
marker matches (HRV-003) and mutates only under a kernel guard whose
record store identity matches (KLV-018 otherwise). Unknown files block
plans rather than being swept by regex, temp candidates block eligibility,
and V0/legacy/damaged generations are preserved. Release probes 157..168
prove the retention, reclamation, capacity and rollback modules are
crate-private and their record fields are unreachable externally; no
guardless removal method exists. Evidence: RT-04..RT-07, UGC-01..UGC-04,
168/168 independent probes.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
