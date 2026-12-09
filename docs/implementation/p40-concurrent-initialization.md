# P40 Concurrent Initialization

> INTERNAL DRAFT / RELEASE_BLOCKED.

## Problem and guarantee

Two initializers racing on a fresh/partial store could each create a stable
lock object or assume initialization authority. P40 keeps initialization behind
the single writer-lock identity:

- `LocalKernelWriterGuard::try_acquire` reports `Contended`/`Rejected` rather
  than creating a second exclusive lock (CI-01),
- a committed store classifies `ReadyForProtectedBootstrap`, never re-initialized
  to empty (CI-02),
- a committed store whose `writer.lock` is absent classifies
  `LockObjectMissing` and never self-creates the lock (CI-03),
- a protected session defers to an active initializer and recovers once it
  releases (CI-04).

## Evidence / blocker

`CONCURRENT_INITIALIZATION_LOCK_GUARD_VERIFIED` (EBV-024). Blocker: the guarantee
is over cooperating processes that respect the single writer lock; a hostile
actor that ignores it is out of local scope.
