# P43 Writer Guard / Store Authority Separation

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## The separation principle

A kernel writer guard proves cooperative process exclusivity over the stable
lock object. It never proves store authority. P43 codifies this as
INV-P43-02: `LocalKernelWriterGuard` alone cannot authorize a protected fact.

## Enforcement

The retired guard-only V1 entry returns GAV-001 with zero file I/O. The V0
guarded entry returns GAV-002. Both symbols remain compilable for source
compatibility but publish nothing: no generation, no pointer move, no index
entry, no permit consumption, no receipt.

## Tests

- `p43_write_authority::wa05` — a held guard still hits the retired entry.
- `p35_commit_reachability::cl10` and `p35_commit_linearization::cl01` retain
  the KLV fence/foreign-identity evidence through the new authority entry.
- Release probes 229..232 prove the sealed authority and its locked algorithm
  are unreachable by an external release dependent.
