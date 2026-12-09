# P48 Evidence and Scope Errata — Governance Reconciliation

Charter: `AF-PHASE-P48-EVIDENCE-GOVERNANCE-RECONCILIATION@DRAFT-1`, executed
under authorization **APPROVED_FOR_NON_PRIVILEGED_EVIDENCE_RECONCILIATION @1**
(2026-11-19). Entry terminal:
`P48_ISOLATION_BLOCKED_WITH_EVIDENCE` + `RELEASE_BLOCKED`.

This document is **append-only governance work**. No P45–P48 frozen artifact
(ledger, sidecar, snapshot, log, `*.rc`, v1 manifest, historical report) was
modified; every stale or defective statement below is preserved in its
original file and corrected only here and in the sibling machine files
`p48-evidence-lineage.v2.json` and `rc-marker-reconciliation.v1.json`. No
historical bytes were reverse-synthesized. Git commit/push/merge count stays
zero; no sudo, Docker privilege, account/ACL/MAC change, SIGKILL, power,
unmount or production action occurred.

## 1. ER-01 — snapshot generation lineage (fixed-path overwrites)

### 1.1 Generations of the governed source inventory

All generations were written to the **same fixed output paths**
(`p48-source-content-manifest.v1.json`, `p48-snapshot-filelist.txt`,
`p48-read-only-source-snapshot.tar.gz`, `.sha256`), so each regeneration
replaced the previous bytes in place.

| Generation | File count (section split) | Aggregate / tar reference | Byte availability at reconciliation | Evidence strength |
|---|---|---|---|---|
| G1-507 (initial P48-0 inventory) | 507 (402 crates / 75 evidence / 16 drafts / 8 tools / 4 docs / 2 root) | aggregate prefix `d0cc4a31…bf03d`; tar prefix `0e0afc8a…2720` | **MISSING_OR_OVERWRITTEN** | prose only: `P48-ISOLATION-RESULTS.md` §2.1 lines 52–58; only abbreviated hashes were ever recorded, so a full-hash match is impossible even if candidate bytes later appear |
| G2-590 | 590 (section split not recorded in any repo artifact) | not recorded | **MISSING_OR_OVERWRITTEN** | session work-note only; no repository trace under any docs/tools path |
| G3-594 | 594 (section split not recorded in any repo artifact) | not recorded | **MISSING_OR_OVERWRITTEN** | session work-note only; no repository trace under any docs/tools path |
| G4-599 (terminal generation, 14:32 local) | 599 (405 / 152 / 22 / 11 / 7 / 2) | aggregate `bcd51f058811b37fc3b2126e886af51936aa0aefb988f261a99662994fb861f9`; tar `d64fadbd57b112e64bd29ed034b059ec1dd70375e7af3c2fe133a9a559857c02` | **AVAILABLE_RECOMPUTED** | bytes on disk; full independent recomputation, see 1.2 |

Search basis for the MISSING classifications: a worktree-wide hash walk over
4,881 paths including expanded `.tar.gz`/`.tgz`/`.tar` members (excluding
`.git` and `target/`), plus `/tmp` and `~/.local/share/Trash`. Neither the
G1 prefixes (`d0cc4a31`, `0e0afc8a`) nor any G2/G3 manifest artifact exists.
Per charter, missing generations are recorded `MISSING_OR_OVERWRITTEN` and
were not reconstructed. The stale §2.1 prose in `P48-ISOLATION-RESULTS.md`
remains byte-untouched as required; this errata supersedes its numbers.

### 1.2 G4-599 independent recomputation (all read-only)

* All 599 manifest rows rehashed from the working tree: **0 drift, 0
  missing**; `aggregate_sha256` recomputes to `bcd51f05…861f9` (MATCH);
  `file_count` and section-count sums agree (599 = 405+152+22+11+7+2).
* Snapshot extracted into a throw-away `/tmp` tree: 599 tar entries, set
  equality with the manifest file list, **0 reconstruction failures**.
* Tar sidecar file (`p48-read-only-source-snapshot.sha256`,
  `19f11f149bea2650971b1e0b8876743993a2b2c6361414b43ff1edf23c08b8c3`)
  correctly names the tar hash above.
* Secret-pattern scan field in the manifest remains 0 hits; the manifest
  tool's scanner-self exclusion is unchanged.

### 1.3 Frozen P47/P46 ledger generations — frozen bytes no longer in worktree

The P48 charter mandated full P47/P46 acceptance reruns, which regenerated
their ledgers **in place** at the historical paths. The frozen terminal
bytes therefore no longer exist anywhere under `docs/` (1,078 evidence/draft
files) or in the full 4,881-path worktree/archive walk; only their pinned
hashes survive (in `p48-logs/00-baseline-hashes.txt` and both manifests).
This extends the ER-01 MISSING_OR_OVERWRITTEN classification; no reverse
synthesis was attempted.

| Artifact | Frozen terminal hash (pinned, bytes absent) | P48 12:45 rerun generation (in `p48-logs/rerun/`) | Live path after 14:21 embedded driver |
|---|---|---|---|
| P47 ledger | `1116282d41e13555dedcf90e87809b75dda2140d37e9fb1961ea96875048a2ec` | `40cbfec7b763d3bf0b74e6ebec78f035e0890bbfcdfa7282cbdfbb53d0d7a5a5` | `50d1b8d419426176fa6965935e32eba27299510450dec48bac7015208ca1c69a` |
| P47 sidecar | `1da991ab8fc6f7257b329668b7a8be1fe0dc040c6c9ca58946ca120ca47ca8cc` | `45a97d344372065cd9f760577db4eef20a252d1aa93e43a3d1df1f11d73a8dc5` | `1d5185eb32ff61b31e870562bb79e9d3a1afb47915571a466f4dc4000ff6627a` |
| P46 ledger | `b5df9a75f3c71fd39d6832843187accb4a9344c5bea9c4bcdbc721e69d3c8836` | not separately copied (live path only) | `58aa858c53de5097b709c22e88734cbbdcb56db4af93d8bb9f419fc8efc5d5b9` |
| P46 sidecar | `6f8df9cc98a927cfc29b58006787ae0cb6c8241f17b9eaa21a07e9ff13feb89e` | not separately copied (live path only) | `3fddb2a6d0df62dc3c7371e51736b745085585339e6b77b690ba41f0775f9b64` |

Each surviving P47 generation is internally self-consistent: the compact
`serde_json` ledger hash recomputes to the value its sidecar declares
(rerun `71f6d6de…1df6`; live `cf55842…0aab`). Counters, ids and drafts are
run-independent; PIDs/inodes and raw bytes are run-local, exactly as
documented in the P47 Errata.

### 1.4 F-01 — truncated hash pin in the v1 evidence manifest (new defect)

`p48-evidence-manifest.txt` §3 records the
`cross-uid-isolation-summary.draft.json` pin as a **63-hex-character**
string (`d2846516…e062` with one internal nibble dropped), which cannot
name any SHA-256 digest. The correct full hash of the untouched draft file
is `d28465161d650065aa9e1de20de93d12e158ac14bf6ad160104a566f5a4e062`
(64 chars; the draft bytes themselves are intact and match the Gate-40
byte comparison). The other five §3 pins recompute MATCH at full length.
The v1 manifest is left byte-untouched; the defect is recorded here and in
`p48-evidence-lineage.v2.json` as `DEFECT_RECORDED_APPEND_ONLY`, and the
reconciliation validator fails closed if the record is suppressed.

## 2. ER-02 — rc marker count reconciliation

Disk truth (from `rc-marker-reconciliation.v1.json`, generated by reading
the directory, never from prose):

* **35 `*.rc` markers, each paired 1:1 with a `*.log`; every rc file is
  canonically `0\n`; zero failure tokens in any log.** The only zero-byte
  log is `19-fmt.log`, which is the expected output of a clean
  `cargo fmt --check`.
* Generation groups by mtime and producing command:

| Group | Markers | Count | Freshness basis |
|---|---|---|---|
| exploratory-01-18 | `01`–`18` (12:44–13:10) | 18 | manual P48-0/P48-3/P48-4 exploration; each log content matches its marker name |
| acceptance-driver-19-31 | `19`–`31` (13:14–14:22) | 13 | `run-p48-acceptance.sh` steps 01–09 for 19–30; `31` is the post-regression Gate-40 rerun |
| terminal-recertification-32-33 | `32`–`33` (14:29) | 2 | terminal validator/Gate-40 reruns |
| post-snapshot-certification-34-35 | `34`–`35` (14:33) | 2 | certification after the final G4 snapshot |

* Deterministic commands produced byte-identical logs across reruns (seven
  Gate-40 logs share one content hash; five validator-positive logs share
  one; two validator-self-check logs share one). Distinct marker filenames
  and distinct mtimes prove no marker was reused or backfilled; identical
  stdout is the determinism property under test.
* Historical nested marker directories (`p39-logs` … `p47-logs`,
  13/12/12/12/14/17/16/16/12 rc files respectively, plus zero-rc legacy
  dirs p30–p38 and p46-repair-logs) belong to earlier drivers and are
  enumerated but never counted as P48 markers.
* The three reported numbers are different-time-window counts, not errors:
  **31** is a never-backfilled stale header in manifest §1 (its body already
  lists 01–35); **33** was the true on-disk count when
  `P48-ISOLATION-RESULTS.md` §6 was finalized at 14:32 (markers 34/35 were
  created at 14:33); **35** is the terminal and current truth.

## 3. ER-03 — permission-gate ordering and the post-gate C0 scope exception

### 3.1 Candidate timeline (file mtime, corroborated by marker sequence and log content)

| Local time (UTC+8) | Event | Evidence |
|---|---|---|
| 12:42–12:43 | read-only host facts and P48-0 baseline freeze (porcelain 557 = 540 untracked + 17 modified) | `00-host-facts.txt`, `00-baseline-hashes.txt` |
| 12:44–12:45 | exploratory P47/P46 validator/Gate reruns | markers `01`–`08` |
| **12:56:42** | **first real C0 execution**: 12-test P48 harness, real uid-1000 child processes, disposable `/tmp/p48-isolation-*` stores | `09-p48-harness.log/.rc` |
| 12:57 | second C0 run (cross-run id-set proof) | `10` |
| **13:04:04** | **permission-gate record file formed**, disposition NOT_AUTHORIZED scoped to "P48-2 disposable-VM deployment", eight elements MISSING | `P48-PERMISSION-GATE-RECORD.md` mtime and content |
| 13:04–13:10 | Gate-40/validator iterations, swap-and-restore proof, final harness | `11`–`18` |
| 13:15 | formal acceptance-driver C0 rerun (16 launches / 21 assertions primary ledger) | `21-p48-harness` |
| 14:21–14:22 | embedded P47 driver, release build, doctests, governance | `27`–`30` |
| 14:29 / 14:33 | terminal and post-snapshot certification | `32`–`35` |

Evidence strength: mtimes establish a *candidate* ordering (mtime is not a
tamper-evident clock), but the ordering is independently corroborated by
the monotonic marker numbering, the logs' own content, and the gate record's
text; no artifact contradicts it. No marker name was ever rewritten, so
mtime ordering across the 35 marker files is internally consistent.

### 3.2 The four required answers

1. **Ordering.** The first C0 real-process execution (12:56:42) precedes the
   permission-gate record file (13:04:04) by 7 minutes 22 seconds. The
   read-only P48-0 freeze precedes both; the formal acceptance-driver C0
   rerun (13:15) follows the gate record.
2. **Does charter §0.2's stop clause cover the unprivileged C0 replay?**
   Under a strict literal reading, yes: "missing any one element →
   NOT_AUTHORIZED, stop at read-only design review" admits no carve-out, and
   the C0 harness is not read-only. Under a scoped reading, §0.1's forbidden
   object set is entirely privileged/production (real nodes, existing
   accounts/groups/ACLs, DNS zones, keys, logs, global MAC), and the C0 work
   touched only synthetic disposable stores as the same unprivileged uid
   1000 used throughout the owner-approved P47 execution — no §0.1 object was
   touched and no privilege was used. Both readings are recorded; the
   ambiguity is not resolvable in favor of either side from the charter text
   alone.
3. **Scope of the owner's existing permit.** The owner's "attempt the full
   charter on the current host" answer is on record as an execution mandate,
   not a privilege grant. It authorized every unprivileged action the host
   actually permits; it cannot supply any of the eight packet elements, and
   C1/C2 were correctly retained as five `NOT_EXECUTABLE_UNDER_CURRENT_HOST`
   gap rows with `mock_used=false`.
4. **Retained exception.** The honest disposition is
   **POST_GATE_C0_SCOPE_REVIEW_REQUIRED**. The real C0 data are preserved
   untouched; there is no retroactive authorization (the @1 reconciliation
   authorization explicitly governs governance work only and does not
   back-authorize P48 execution); the C0 results are same-UID evidence and
   are nowhere counted as cross-UID isolation verification.

### 3.3 Input freeze drift (reconciliation intake)

At reconciliation intake the porcelain count is 564 (547 untracked + 17
modified, staged 0) versus the frozen baseline's 557 (540 + 17). Nine
untracked direct-entries post-date the 12:43 freeze (the P48 gate record,
matrix, results, two P48 tools, the Gate-40 module dir, the P47 report, the
manifest tool, and the `evidence/` tree entry); the net +7 means two
baseline untracked entries are no longer present, but the baseline recorded
only a count, not a name list, so their identity is **not reconstructable**
— stated as a limitation, not guessed. HEAD `af141eaa…` and the Cargo.lock
hashes (MD5 `8034d85e…4d74`; SHA-256
`5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09`) are
unchanged.

## 4. Independent read-only re-verification of the primary C0 evidence

* Ledger `p48-cross-uid-isolation-ledger-v1`: 16 launches / 21 assertions
  (18 real-process, 3 in-process), 12 counterexample / 5 cooperative /
  2 detection / 2 control; all 16 inline `raw_stdout`/`raw_stderr` digests
  recompute with **0 failures** and every launch is `RAW_VERIFIED`.
* Sidecar compact-hash binding recomputes to
  `dcb84038113e0c64870bc93ff5b131e8ad990265d4eba3f33c219f82dee15953`
  (MATCH, P47/P48 compact convention). The rerun sidecar self-binds to its
  own rerun ledger (`bf197d53…`, MATCH).
* Cross-run: primary and rerun ledgers have identical 16 launch-id and
  21 assertion-id sets and identical all counters; PID sets differ as
  expected for run-local data; both object inventories hold 8 objects.
* Five C1/C2 gap rows remain complete (reason, missing authorization,
  design ref, `mock_used=false`); `mocks_used=0`, `unresolved=0`.
* Non-claims intact: CMV-054 / CMV-055 / CMV-056 all `BLOCKED`;
  `release_readiness=RELEASE_BLOCKED`. No forbidden maturity claim appears
  in any P48 JSON artifact; the new governance validator re-scans the
  reconciliation deliverables.

## 5. Reconciliation regression (fresh `er-*` markers; no historical marker reused)

| Marker | Command (unprivileged) | Result |
|---|---|---|
| `er-01-gate40-check` | `spec-check cross-uid-isolation-evaluation` | rc=0; model errors 0; 21 verdicts 0 failed; 6/6 projection byte match; draft hash guard proves the check mode writes nothing |
| `er-02-p48-validator-positive` | `p48-isolation-validator.py` | rc=0; PASS launches=16 assertions=21 counterexamples=12 controls=2 executed_c0_cases=10 not_executable=5 unresolved=0 |
| `er-03-p48-validator-selfcheck` | `p48-isolation-validator.py --self-check` | rc=0; all 15 historical negative modes rejected |
| `er-04-gov-validator-positive` | `p48-governance-reconciliation-validator.py` | rc=0 (this document and both v2/v1 machine files validate) |
| `er-05-gov-validator-selfcheck` | `p48-governance-reconciliation-validator.py --self-check` | rc=0; six reconciliation negative modes rejected in `/tmp` shadows; guarded-artifact hash guard unchanged |
| `er-06-frozen-anchor-recompute` | independent stdlib recomputation | rc=0; 599/599 manifest rows, aggregate, tar reconstruction, P45/P46/P47 anchor pins and C0 digest/binding checks |

Terminal certification over the final byte set (same pattern as the P48
34/35 markers): `er-07-gate40-terminal` rc=0 (Gate 40, 6/6 byte match),
`er-08-gov-validator-terminal` rc=0 (positive governance validation),
`er-09-gov-selfcheck-terminal` rc=0 (six negatives rejected, ten-artifact
hash guard unchanged). The lineage v2 file records the six acceptance
markers `er-01`…`er-06`; the certification markers are enumerated in
`p48-reconciliation-manifest.txt`.

## 6. Disposition

The three evidence-record problems are resolved with machine-checkable
lineage and an independent fail-closed validator; the one item that cannot be
closed — the charter-text scope ambiguity in ER-03 — is retained explicitly
as `POST_GATE_C0_SCOPE_REVIEW_REQUIRED` with no retroactive authorization and
no cross-UID upgrading of same-UID data. Terminal:
**P48_EVIDENCE_RECONCILED_WITH_SCOPE_EXCEPTION**, with
`RELEASE_BLOCKED` unchanged and CMV-054/055/056 still BLOCKED. Anything
stronger would require the original charter text's ambiguity to be adjudicated
by the owner, not inferred by the executor.
