# P42 compatibility and release readiness

## Frozen surfaces preserved

P42 is additive. It introduces new files, new exports and one new
`GenesisError::Handoff` variant; it does not modify any frozen codec, opcode,
digest domain, historical diagnostic number or historical JSON artifact:

- V1 snapshot byte encoding (`AFP36LS1`) unchanged; lineage is kept by
  retaining generation 1 rather than extending the snapshot (Plan A);
- journal events 22, frozen opcodes 13, digest domains 14 unchanged;
- all earlier diagnostic families (incl. GNV-001..056, EBV 48, BOV 56) keep
  their numbers; GHV-001..056 is a new family after a clean prefix audit;
- the eight historical oracle corpora plus the P41
  `store-genesis-admission` corpus remain byte-identical (md5 checked in
  acceptance step 09 and asserted present by gate 34);
- `Cargo.lock` md5 is unchanged; no new dependency or `rust-version` change
  (stays `1.89`, no `incompatible_msrv` allow).

## Legacy V0/V1 stores

Legacy `admit` paths keep their historical behavior and are reachable for a
first protected commit on the legacy plane, but they cannot enter the genesis
plane:

- a legacy V1 gen-1 identity matches no `GenesisRequest`, so handoff fails with
  GHV-015; a V0 frame fails the V1 proof check (GHV-013);
- implicit migration to verified genesis is refused (GHV-050/051); the
  `StoreProvenance` classifier continues to distinguish
  `NEWLY_VERIFIED_GENESIS_STORE`, `EXISTING_VALID_LEGACY_STORE`,
  `LEGACY_V0_READ_ONLY`, `STORE_UNPROVISIONED` and `STORE_CORRUPTED`;
- the P41 head-bound `replay_genesis` and its tests are preserved; P42 adds the
  proof-bound `replay_genesis_lineage` alongside it.

## Resource contract

All P42 I/O stays inside `target/p42-genesis-handoff/<run-id>/` (or gate/oracle
sandboxes under `target/`). The 64 MiB byte budget, 128-file budget, 1000-write
budget and 4 MiB snapshot limit are re-asserted; retention adds exactly one
generation-1 snapshot, and capacity pressure rejects writes rather than deleting
the proof (GHV-052). No test deletes outside its sandbox, no foreign store is
reclaimed, and unknown files still block planning.

## Release decision

`release_readiness = RELEASE_BLOCKED`. The closure is verified only for the
local cooperative scope:

| Capability | Status |
| --- | --- |
| hostile same-UID isolation | UNVERIFIED — requires OS mandatory access control |
| production durable commit/authority | BLOCKED — local handoff is not production |
| power-loss / host-crash durability | UNVERIFIED — no block-device experiment authorized |
| external / wire / golden protocol | NOT_WIRE_COMPATIBLE, NOT_GOLDEN_FROZEN |

Evidence: 228/228 independent release probes (12 new, 217..228), gate 34 with
model errors 0 and 8/8 projection byte match, 232-case independent oracle with
0 failures and 20/20 tamper self-checks, and the full P41 baseline re-verified
green before any P42 change.
