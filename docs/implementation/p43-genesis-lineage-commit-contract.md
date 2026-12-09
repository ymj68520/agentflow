# P43 Genesis Lineage Commit Contract

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Contract

Every protected commit on a genesis-verified store must satisfy, inside one
sealed `VerifiedLocalStoreAuthority`:

1. canonical sandbox root containment;
2. store identity continuity;
3. stable lock object identity (device/inode);
4. current disk head (authoritative pointer);
5. gen-1 genesis proof digest and GenesisRequest identity;
6. head snapshot decode and lineage continuity.

## Failure semantics

Any failed check returns a `GenesisError`/`GAV` diagnostic before publication.
The commit algorithm is never reached, so no partial state is observable.
Stale handles are rejected with GAV-020 before the P36 CAS (DTI-017) runs.

## Tests

- `p36_disk_head_cas::dh01..dh12` and `p39_counterexamples::gap05` cover stale
  heads, foreign guards and replaced lock objects through the authority entry.
- `p43_write_authority::wa07..wa13` cover corrupted/missing proof, identity
  mismatch, drift and token sealing.
