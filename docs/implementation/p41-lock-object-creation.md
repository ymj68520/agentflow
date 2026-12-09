# P41-04 Stable Lock Object Creation

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/lock.rs` (`GenesisLockGuard`, `create_object`,
`acquire_exclusive`, `revalidate_identity`), GNV-009..016.

## Previous gap
The P35 writer guard opens with `create(true)` and cannot distinguish first
creation from opening an existing object, while the P34 O_EXCL guard holds no
descriptor; two initializers could therefore not be proven to share one stable
domain (GAP-P41-02, GAP-P41-07).

## Implementation
`create_object` uses `OpenOptions::create_new(true)` (O_EXCL): the winner
learns it created the domain and a second creator receives `AlreadyExists`,
reusing the object only when its ownership record names the same store
identity (else GNV-011), never overwriting it (GNV-012). `acquire_exclusive`
takes a non-blocking `LOCK_EX` flock and compares the held-descriptor
`(dev,inode)` with the path object (GNV-013/014). On release the flock is
dropped but the file is retained (GNV-016).

## Actual test
`p41_lock_object::lk01..lk14`, including `lk02_two_initializers_only_one_creates`,
`lk10_same_name_different_inode_detected_while_held`,
`lk11_symlink_escape_rejected`.

## Evidence level
`LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED`.

## Residual blocker
Advisory flock + O_EXCL cannot stop a hostile same-UID actor that replaces the
path; held-descriptor revalidation detects drift but OS-MAC is the real
control (GNV-056).
