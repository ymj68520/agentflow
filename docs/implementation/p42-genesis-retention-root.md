# P42 genesis retention root

## Invariant (INV-P42-05)

The generation-1 snapshot is the unique genesis proof and must never be
reclaimed while the store exists.

## The gap closed

P37 `build_retention_root_set` retains a historical generation only when it is
reader-pinned; `evaluate_eligibility` then passes an un-pinned generation whose
facts the head index inherits. The genesis generation carries an empty index,
which the head inherits trivially, so a raw maintenance plan names
`generations/gen-1.snap` for removal. GL-04 asserts this raw exposure, proving
the gap is real before the guard is applied.

## Double-check guard (§8.3)

P42 adds two checks without constructing a second GC or changing the P37
predicates for legacy stores:

1. **plan time** — `guard_plan_for_genesis` clones the verified plan and strips
   the generation-1 path from `eligible_paths`; `verify_plan_preserves_genesis`
   returns `GHV-018` if a plan still proposes it;
2. **unlink time** — `assert_genesis_unlink_safe("generations/gen-1.snap")`
   returns `GHV-029`, so even a stale or forced plan cannot remove the unique
   proof through this boundary. The executor also rebuilds the live root set
   and skips any retained path.

Ordinary business generations remain fully reclaimable: the guarded plan still
removes every inherited historical generation other than generation 1 (GL-05),
and the head self-contained cumulative index keeps all business facts
queryable (GL-09).

## Capacity

The retained root is a single snapshot bounded by the 64 MiB / 128-file /
1000-transaction contract. Under budget pressure the runtime continues to
reclaim business history and rejects new writes rather than deleting the proof
(GHV-052, GL-13).

## Evidence

GL-01..GL-16, gate fields `genesis_only_root_reclaimable = false` and
`genesis_proof_survives_permitted_gc = true`, embedded verdict `E-01`, and the
`gc-retention-roots.draft.json` projection.
