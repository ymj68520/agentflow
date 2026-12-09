# P48 Governance Reconciliation — Terminal Report

Authorization: `AF-PHASE-P48-GOVERNANCE-RECONCILIATION — EXECUTION
AUTHORIZATION @1`, status
**APPROVED_FOR_NON_PRIVILEGED_EVIDENCE_RECONCILIATION** (2026-11-19).
Entry state: `P48_ISOLATION_BLOCKED_WITH_EVIDENCE` + `RELEASE_BLOCKED`.
Terminal state: **P48_EVIDENCE_RECONCILED_WITH_SCOPE_EXCEPTION**, release
stays **RELEASE_BLOCKED**; CMV-054 / CMV-055 / CMV-056 stay **BLOCKED**.

## 1. Final ER judgments

### ER-01 snapshot generation lineage — reconciled, losses recorded honestly

* Four inventory generations are now versioned in
  `p48-evidence-lineage.v2.json`: **G1-507** (prose-only, abbreviated
  hashes), **G2-590** and **G3-594** (session work-notes only), and
  **G4-599** (surviving terminal generation). G1–G3 are
  `MISSING_OR_OVERWRITTEN`: fixed output paths were regenerated in place;
  a 4,881-path worktree/archive walk plus `/tmp` and trash searches found
  no recoverable bytes, and no reverse synthesis was attempted. Only G4's
  full hashes ever existed, so G1 could not be prefix-verified even if a
  candidate later appears.
* G4-599 is independently recomputed: 599/599 manifest rows rehash with
  zero drift, aggregate `bcd51f05…861f9` recomputes, tar extraction
  reconstructs all 599 entries with zero failures.
* The same audit established that the **frozen P47/P46 terminal ledgers
  and sidecars no longer exist as bytes in the worktree** — only their
  pinned hashes survive, while two live regenerations (12:45 rerun, 14:21
  embedded driver) remain, each internally self-consistent. This was
  previously disclosed only indirectly and is now an explicit
  MISSING_OR_OVERWRITTEN lineage row.
* New defect **F-01**: the v1 manifest's §3 pin for
  `cross-uid-isolation-summary.draft.json` is a 63-hex-character truncated
  string; the correct 64-char hash is
  `d28465161d650065aa9e1de20de93d12e158ac14bf6ad160104a566f5a4e062`.
  Draft bytes are intact; the other five pins match. The v1 file is
  untouched; the validator fails closed if the defect record is
  suppressed.

### ER-02 rc marker counts — reconciled to disk truth

* 35 original markers, each with a paired log, canonical `0\n` content,
  recomputed log hash, mtime, generation and freshness basis in
  `rc-marker-reconciliation.v1.json`. Groups: exploratory 18, acceptance
  driver 13, terminal recertification 2, post-snapshot certification 2.
* The 31 / 33 / 35 wordings are three time-window counts: stale header,
  pre-certification truth, and terminal truth respectively. Identical
  deterministic logs across reruns are grouped by content hash with
  distinct marker names and mtimes — reuse is ruled out. Historical
  p39–p47 marker directories are enumerated but never counted.

### ER-03 permission-gate ordering — scope exception retained, not closed

* The first real C0 execution (12:56:42) precedes the gate-record file
  (13:04:04) by 7m22s; the read-only freeze precedes both; the formal
  driver C0 rerun (13:15) follows the record. mtime-based ordering is
  corroborated by marker numbering and log content.
* The strict-literal and scoped readings of charter §0.2 are both
  recorded; the executor does not adjudicate the charter ambiguity. The
  owner's full-charter attempt covered unprivileged actions only and
  could not supply the eight packet elements; C1/C2 stayed five
  mock-free gap rows.
* Disposition **POST_GATE_C0_SCOPE_REVIEW_REQUIRED**: no retroactive
  authorization, C0 never counted as cross-UID evidence, all 16/21 C0
  data preserved and independently re-verified (raw digests, compact
  binding `dcb84038…`, cross-run id-set equality, run-local PID
  differences).

## 2. Validator, negatives and regression

* New independent validator `tools/p48-governance-reconciliation-validator.py`
  (stdlib, `python3 -I`): positive mode re-derives the 599-file aggregate
  and every per-file hash, the tar hash, all 35 rc/log pairings and
  hashes, the timeline/scope structure, the pin defect, the 16 raw
  digests, the sidecar compact binding, gap rows, non-claims and
  `RELEASE_BLOCKED`; it also scans JSON deliverables for forbidden
  maturity claims.
* Six negative modes — snapshot misbinding, rc miscount, missing
  permission STOP, C0 maturity upgrade, frozen-bytes false recovery,
  pin-defect suppression — all rejected in `/tmp` shadow trees; the
  before/after hash guard over ten governed artifacts reports zero
  write-through.
* Fresh `er-01`…`er-11` markers (no historical marker reused): Gate 40
  check 6/6 byte match with a draft-write guard proving read-only
  behavior; P48 validator positive plus its 15 negatives; governance
  validator positive plus its 6 negatives (repeated for terminal and
  final certification); 14-check frozen-anchor recomputation — all rc=0,
  with the ten-artifact hash guard unchanged throughout.
* Frozen surface: staged changes 0; HEAD `af141eaa…` unchanged;
  Cargo.lock MD5 `8034d85e…4d74` and SHA-256 `5568b37d…2b09` unchanged;
  the three primary P48 artifacts still match their terminal-manifest
  pins; no Git commit/push/merge, no privilege, no production action.

## 3. Remaining limitations (why not fully RECONCILED)

1. The §0.2 charter-text scope ambiguity is an owner-level adjudication,
   retained as POST_GATE_C0_SCOPE_REVIEW_REQUIRED.
2. G1–G3 snapshot bytes and frozen P47/P46 ledger bytes are unrecoverable
   in the worktree; only hash-pinned lineage survives.
3. The 12:43 baseline froze a porcelain count (557) without a name list;
   the identities of two baseline untracked entries behind the net +7
   drift cannot be reconstructed.

## 4. Artifacts introduced (all new paths; frozen evidence untouched)

* `docs/implementation/P48-EVIDENCE-AND-SCOPE-ERRATA.md`
* `docs/implementation/evidence/p48-logs/p48-evidence-lineage.v2.json`
* `docs/implementation/evidence/p48-logs/rc-marker-reconciliation.v1.json`
* `tools/p48-governance-reconciliation-validator.py`
* `docs/implementation/evidence/p48-logs/er-01`…`er-11` `.rc`/`.log`
  pairs (six acceptance markers recorded in lineage v2; five terminal/
  final certification markers, all enumerated in
  `p48-reconciliation-manifest.txt`)
* `docs/implementation/evidence/p48-reconciliation-manifest.txt` (hash
  listing; self-excluded like the v1 manifest pattern)
