# P45 File / Directory Identity (Topic 10)

Charter: AF-PHASE-P45-EXECUTION@1 §7, INV-P45-04/05, CPV-025..032.

## Identity model

`durable::identity.rs` expresses identity as the Linux `(device, inode)`
pair from `lstat` (`fs::symlink_metadata` + `MetadataExt`), the same
evidence the kernel writer guard already uses for its lock object. `lstat`
is deliberate: a symlink reports its own inode rather than its target's, so
identity capture never silently follows an alias.

- `FileIdentity { device, inode }` — comparable, private fields.
- `PlannedIdentity { path, file_identity, parent_identity }` — captured at
  planning time.
- `revalidate_candidate(root, planned)` — immediate pre-unlink check:
  vanished object → CPV-025, symlink swap → CPV-029, inode change →
  CPV-027, parent inode change → CPV-028, containment loss → DLV-035.

## Path vs object

A path string, an opened file description and a parent directory are
distinct identities (CPV-025). Aliased paths (`./` components, hardlinks)
resolve to one inode; same-name replacements resolve to a different one.
The kernel guard's `revalidate_identity` covers the lock object separately
(KLV-009/010/011), exercised by UB-07.

## Cooperative scope

These checks close accidental and cooperative replacement bugs. A hostile
same-UID process can still win the race between the check and the unlink
syscall; closing that window requires OS mandatory access control and
remains the documented non-claim CPV-054. No `unsafe` is introduced.

Executable evidence: `p45_identity_revalidation` UB-01..UB-12 and the
in-crate `identity` unit tests.
