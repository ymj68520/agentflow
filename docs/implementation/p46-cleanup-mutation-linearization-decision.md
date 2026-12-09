# P46-CLEANUP-MUTATION-LINEARIZATION-DECISION

Charter: AF-PHASE-P46-EXECUTION@1 §7.4/§22.

## Decision

1. **Unify the exclusion domain.** Cleanup enters the same stable
   `writer.lock` object used by protected commit, genesis publication and
   maintenance, through a non-blocking exclusive flock
   (`CleanupExclusionGuard`). A contended domain defers with CMV-017 and
   performs zero mutation. This retires the P45 lock-free cleanup bypass
   rather than layering a second lock beside the writer lock.

2. **Absent lock is an observation, not an error.** When `writer.lock` does
   not exist, no cooperative writer can be active; cleanup records
   `AbsentNoCooperativeWriter` and creates nothing, preserving the exact
   on-disk layout of legacy V0 and marker-only sandboxes.

3. **Keep every P45 check inside the domain.** Provenance classification,
   the protected inode set, hardlink alias refusal and per-unlink identity
   revalidation run unchanged while the domain is held; no diagnostic is
   renumbered.

4. **Separate outcomes instead of collapsing to OK.** `NO_CANDIDATES`,
   `CLEANUP_COMPLETED`, `MAINTENANCE_DEFERRED` and `CLEANUP_REJECTED` are
   distinct, and the outcome type structurally cannot certify store health
   or recovery (INV-P46-06).

5. **Evidence before projections.** The P45 corpus and ledger are
   append-only; the 256 P45 cases receive a separate provenance addendum
   (zero unverifiable), and every P46 process claim binds to a real launch
   with raw output digests. CLOSED projections are generated only after the
   tests and ledgers exist.

## Before/after compatibility contract

The P45 behavior "cleanup while the same process holds a writer guard
succeeds" was a lock-free bypass, demonstrated by CA-01 and dl08/dl09/dl12.
Under P46 those calls receive CMV-017 until the guard drops; the tests now
assert the deferral and the subsequent re-admission. No historical expected
code or frozen corpus was edited.

## Non-claims

Advisory flock linearization is not hostile same-UID isolation (CMV-054),
not production linearization authority (CMV-055) and not power-loss
durability (CMV-056). Release remains RELEASE_BLOCKED.
