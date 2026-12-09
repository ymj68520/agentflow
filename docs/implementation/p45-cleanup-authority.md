# P45 Cleanup Authority Separation (Topic 12)

Charter: AF-PHASE-P45-EXECUTION@1 §9, CPV-001..008, the CA-01..CA-08 matrix.

Capabilities are distinct; holding one never authorizes mutation outside
its contract:

| CA | Capability attempted | Result |
|---|---|---|
| CA-01 | writer guard alone deletes current head | head retained (CPV-003) |
| CA-02 | store authority deletes genesis proof | gen-1 retained (CPV-004) |
| CA-03 | cleanup owner rewrites commit pointer | pointer bytes unchanged (CPV-005) |
| CA-04 | maintenance executes another store's plan | HRV-011 stale rejection (CPV-006) |
| CA-05 | recovery cleanup deletes a published generation | allowlist preserves it (CPV-007) |
| CA-06 | testkit overwrites a protected store | DLV-036 refusal (CPV-008) |
| CA-07 | legal maintenance reclaims old business generations | succeeds, genesis/head retained |
| CA-08 | teardown crosses experiment roots | sibling root untouched |

The cleanup entry reads the owner marker but can never modify it, the
pointer or the lock; those live outside the cleaned directories. The
testkit builder remains the only fixture writer and its
`ensure_unprovisioned` guard (DLV-036) blocks every overwrite of a
provisioned layout. Authority separation is machine-checked by the CPV
matrix rows and the gate-37 `cleanup-authority` projection, which pins
unauthorized deletions and stale-plan successes to zero.
