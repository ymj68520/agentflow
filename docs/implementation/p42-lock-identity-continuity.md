# P42 lock identity continuity

## One stable lock object per namespace

P41 established one O_EXCL `writer.lock` per namespace and retained the file on
normal release. P42 requires that the ordinary transaction runtime and the
maintenance engine reuse that exact object rather than create a second domain.

## Mechanism

- the genesis publication leaves `writer.lock` in place (never unlinked,
  GNV-016);
- `LocalKernelWriterGuard::acquire` opens the existing path with
  `create(true).truncate(false)`, takes `LOCK_EX | LOCK_NB`, and validates the
  held descriptor `(dev,inode)` against the path inode. On the genesis-retained
  object this reopens the same inode;
- `verify_genesis_lineage::verify_lock` requires the lock to exist, to be a
  non-symlink, and to contain a `WriterLockRecord` naming the same store; it
  records the `(dev,inode)` in the lineage token;
- the handoff asserts the bootstrap lock inode equals the lineage lock inode
  (`GHV-011` on a domain split), and every ordinary commit re-validates the same
  inode before and after the write;
- reclamation uses the same guard boundary and the stale-plan check
  (`HRV-011`, surfaced as `GHV-028`) so a plan cannot execute against a replaced
  lock or an advanced head.

## GAP-P42-03 boundary

A kernel guard can still create a lock on an identity-incomplete legacy sandbox
because it uses `create(true)`. That is a documented structural gap, but the
created lock never becomes genesis authority: a namespace holding only a lock
fails handoff for lack of a generation-1 proof.

## Evidence

`ho06` (handoff lock inode equals genesis receipt inode), `gl12` (lock inode
unchanged across GC), `gap03` (guard creates a lock for an incomplete store but
no handoff results), and the cross-process chain where every process observes
one continuous lock domain. Gate field `lock_identity_preserved = true`.
