# P41-10 Concurrent Initialization

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/{lock,admission}.rs`, GNV-037/014, child `hold-lock`.

## Previous gap
Two initializers could each appear to succeed, establishing two lock objects
or racing the check-then-create window (GAP-P41-02).

## Implementation
`O_EXCL` first creation ensures only one creator; the loser receives
`AlreadyExists` and may only reuse a same-namespace object. The exclusive
non-blocking `flock` then excludes any second holder while the first is
active (GNV-037). The admission gate re-inspects materials under the held
lock, so material appearing between inspection and lock establishment forces
a closed failure instead of a double init.

## Actual test
`p41_genesis_entry::gap02_concurrent_initializers_cannot_split_lock_domain`,
`p41_lock_object::{lk02_two_initializers_only_one_creates,lk14_one_namespace_one_domain_under_contention}`,
`p41_genesis_identity::gi05_concurrent_initializers_excluded`.

## Evidence level
`LOCAL_CONCURRENT_INITIALIZER_EXCLUSION_VERIFIED`.

## Residual blocker
Cooperating same-UID processes only; a hostile process with write access is
outside the advisory threat model (GNV-056).
