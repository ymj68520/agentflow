# P42 security threats (T32)

The threat model is unchanged: cooperating same-UID processes on a trusted local
filesystem, advisory `flock`, SHA-256 content checks. Each threat below maps to a
GHV diagnostic, an executing test and the P42 oracle group; the last rows remain
explicit non-claims.

## Authority and bypass

- Legacy V1/V0 `admit` first-commit bypass — GHV-001/002 — `gap01`/`gap02` — A/B.
- Forged first-commit capability or handoff — GHV-003/007 — release probes
  217/219 — C.
- Observation promoted to handoff authority — GHV-008 — `ho_observation` — C.
- Writer guard creating a lock on an incomplete store — GHV-005 — `gap03` — A.

## Identity and lineage

- Genesis/store/lock identity drift at handoff — GHV-009/010/011 — `ho06`,
  `ho15` — C.
- Missing or non-V1 generation-1 proof — GHV-012/013 — `gl16` — D.
- Broken previous-generation chain — GHV-014 — `ho_lineage_chain` — D.
- Wrong genesis request on a committed store — GHV-015 — HO-15, gate `C-03` — C.
- Stale bootstrap handle overwrite — GHV-016 — `ho09` — C.
- Genesis proof absent from retention roots / proposed for reclamation —
  GHV-017/018 — `gl03`/`gl04` — E.
- Ordinary commit dropping lineage or minting a second genesis — GHV-019/020 —
  `ho05` — D.
- Store identity regenerated or genesis lost after transactions — GHV-021/022
  — `gap05`/`ho08` — D.
- Unauthorized frozen V1 format extension — GHV-023 — lineage storage decision — D.

## GC, replay and partial resolution

- Reclaiming the unique proof — GHV-025 — `gap06`/`gl04` — E.
- Replay bound to the moving head / unverifiable after GC — GHV-026/027 —
  `gl07` — G.
- Stale reclamation plan — GHV-028 — `gl15` (HRV-011) — E.
- Unlink double-check failure — GHV-029 — `gl04` — E.
- Duplicate business fact or permit re-consumption on replay — GHV-030/031 —
  `ho09`/`rc03` — G.
- Corrupted genesis history reclaimed — GHV-032 — `gl16` — E.
- Partial treated as fresh, wrong-owner/request/lock resume, candidate conflict,
  unknown/corrupt history — GHV-033..040 — PG-01..PG-16 — F.

## Receipts, cross-process and containment

- Genesis/business receipt forgery and ACK mis-inference — GHV-041..044 —
  `gap08`/`rc01`/`rc06` — G.
- Cross-process identity drift / missing reverification — GHV-045/046 —
  `xp_process_a_b_c_d_preserve_one_genesis` — H.
- Sandbox admission, traversal, symlink and implicit legacy migration —
  GHV-047..051 — compatibility and containment tests — I.
- Budget exhaustion — GHV-052 — capacity tests — I.

## Non-claims (governance)

- GHV-053: a local handoff commit is not a production durable commit.
- GHV-054: local continuity is not production authority.
- GHV-055: local ordering is not power-loss/host-crash durability
  (POWER_LOSS_DURABILITY_UNVERIFIED).
- GHV-056: advisory flock plus content checks are not hostile same-UID
  protection; that requires OS mandatory access control
  (HOSTILE_SAME_UID_PROTECTION_UNVERIFIED). Release readiness stays
  `RELEASE_BLOCKED`.
