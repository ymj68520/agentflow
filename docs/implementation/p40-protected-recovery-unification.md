# P40 Protected Recovery Observation Unification

> INTERNAL DRAFT / RELEASE_BLOCKED.

## Single authoritative boundary

Every successful committed-head recovery now flows through
`VerifiedLocalBootstrapSession`:

1. shared advisory flock acquired (`AFTER_BOOTSTRAP_LOCK`),
2. pointer read only after the lock (`BEFORE_POINTER_READ`),
3. generation opened under the lock,
4. snapshot decoded under the lock,
5. guard released only after the immutable observation is built.

The observation is self-contained (owned values + receipt); no raw `File`
escapes and the returned handle carries no lock. The static classifiers are
the only lock-free readers and cannot produce a handle or protected state.

## Decisive fields (gate 32)

`protected_bootstrap_requires_reader_guard = true`;
`pointer_before_guard_successes = 0`;
`generation_open_without_guard_successes = 0`;
`snapshot_decode_after_guard_release_successes = 0`.

## Tests / evidence / blocker

- LE-09/LE-15, CT/CI suites, gate Q-03/Q-04/Q-05/Q-15, `p40_static_classification`.
- Evidence: `PROTECTED_BOOTSTRAP_SHARED_GUARD_VERIFIED`.
- Blocker: advisory flock coordinates protocol followers only; it is not
  hostile-process isolation.
