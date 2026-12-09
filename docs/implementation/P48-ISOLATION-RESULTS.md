# P48 Isolation Results — Disposable Cross-UID Authority Enforcement Preflight

Charter: `AF-PHASE-P48-ISOLATED-AUTHORITY-ENFORCEMENT@1` (the DRAFT was
presented as NOT_AUTHORIZED; the owner approved a **full charter attempt on
the current host** on 2026-11-19, which is an execution mandate, not a
privilege grant).
Entry state: `P47_AUTHORITY_BOUNDARY_BLOCKED_WITH_EVIDENCE` +
`RELEASE_BLOCKED`.
Terminal state: **P48_ISOLATION_BLOCKED_WITH_EVIDENCE** while release stays
**RELEASE_BLOCKED**.
Companions: [`P48-IDENTITY-OBJECT-OPERATION-MATRIX.md`](P48-IDENTITY-OBJECT-OPERATION-MATRIX.md),
[`P48-PERMISSION-GATE-RECORD.md`](P48-PERMISSION-GATE-RECORD.md), machine
manifest `evidence/p48-evidence-manifest.txt`.

## 1. Why this terminal state

The section-0.2 permission gate is NOT_AUTHORIZED: the eight-element packet
(VM identity, host isolation, snapshot/rollback, test accounts/groups,
mutable directories, owner, validity window, audit log location) does not
exist, and the host offers no usable account-administration or VM
provisioning grant (`CapEff=0`, AppArmor `unconfined`, no packet). The
executable scope therefore comprises P48-0 (baseline freeze), P48-1
(read-only matrix and change/rollback design) and the C0 historical control
inside P48-3 — real same-UID reruns that preserve the P47 attack successes.
The C1 cross-UID and C2 three-identity conditions are recorded as honest
`NOT_EXECUTABLE_UNDER_CURRENT_HOST` gap rows with `mock_used=false`. Because
no cross-UID isolation was ever provisioned, no
`P48_CROSS_UID_ISOLATION_VERIFIED_IN_DISPOSABLE_VM` verdict is available;
the evidence-backed blocked disposition is the honest terminal.

## 2. P48-0 baseline freeze — machine data vs. test reports vs. independent review

Per charter §1.1 every inherited number is classified by how it is known.

| Number | Test report claim | Machine data (artifact) | Independent review (`python3 -I`, no project code) |
|---|---|---|---|
| P47 launches / assertions | 20 / 25 | ledger `p47-authority-boundary-ledger.json` | 20 launches, 25 assertions; 0 raw-digest failures across 20 launches |
| P47 class split | 14 / 7 / 2 / 2 | ledger assertion table | COUNTEREXAMPLE 14, COOPERATIVE 7, DETECTION 2, CONTROL 2 |
| P47 attack-success operations | 10 of 14 counterexamples | assertion details | exactly 10 rows carry `parsed_actual=OK`; four are structural identity observations |
| P47 sidecar | 17 cases, 12 executed, 5 gaps, mocks 0 | `attack-case-bindings.v1.json` | counts recomputed; gap rows complete; compact ledger-hash binding matches |
| Gate 39 drafts | 6/6 byte match | fresh `spec-check` rerun (marker `03-gate39-rerun.rc=0`) | 6/6 byte match, 21 verdicts 0 failed, RELEASE_BLOCKED |
| P46 bindings | 25 launches / 26 assertions | `process-observation-ledger.json` | 25/26 recomputed; unique ids; 0 orphans; sidecar hash matches **raw file bytes** (P46 convention vs. compact-serialization in P47/P48 — see P47 Errata 3) |
| P46 Gate 38 | 18 verdicts, 8/8 | fresh rerun (`08-gate38-rerun.rc=0`) | oracle 264 cases PASS; validator 14 negatives PASS; 8/8 byte match |
| P47 validator | 10 negative modes | fresh rerun (`01/02` markers) | positive PASS and all 10 negatives rejected |

All P47/P46/P45 anchor hashes recompute identically to the P47 manifest at
freeze time (`00-baseline-hashes.txt`).

### 2.1 Governed content inventory and read-only snapshot

* `tools/p48-source-content-manifest.py` (stdlib, `python3 -I`) hashes the
  governed lineage: 507 files — 402 crate sources, 75 evidence files, 16
  drafts, 8 tools, 4 docs, 2 root manifests — excluding `target/`, caches
  and bytecode. Aggregate SHA-256 `d0cc4a31…bf03d`; secret-pattern scan
  across all included text files: **0 hits**.
* `p48-read-only-source-snapshot.tar.gz` archives exactly the manifest file
  list (SHA-256 `0e0afc8a…2720`); extraction into a temp directory and
  re-hashing all 507 files reconstructed every byte with 0 failures.
* Reproducibility risk recorded: Git HEAD `af141eaa…` alone cannot rebuild
  the worktree — `git status` shows 540 untracked entries (including the
  entire `af-audit-runtime` crate) against 17 pre-existing tracked
  modifications and 0 staged changes. The snapshot plus content manifest is
  the governed fixed revision for this phase; no commit is made.

### 2.2 P48-0 finding: P47 report illustrative-inode erratum

The P47 final report's ATK-01 table cites inode `29104423 → 29104440`,
which came from an early driver attempt. The accepted frozen P47 ledger
records `29105374 → 29105391`; the P48 C0 rerun recorded a third pair,
`29103873 → 29103890`. Inode numbers are run-local, not stable keys: all
three runs reproduce the identical security property (new lock inode while
the writer holds the old one; cleanup enters the new lock without CMV-017),
and launch/assertion ids are byte-stable across runs. An Errata section was
appended to `P47-FINAL-REPORT.md` (append-only; no historical sentence
rewritten), and the "ten successful attack operations" wording was
independently reconfirmed.

### 2.3 ATK-01 security meaning revalidated

From the frozen ledger's raw child output: `unlink-lock result=OK`,
`recreate-lock result=OK`, inode pair differs; the subsequent
`cleanup-once` reports `P47_CLEANUP status=OK kind=CLEANUP_COMPLETED
lock=CLEANUP_EXCLUSION_HELD candidates=2 removed=0` with no CMV-017. Two
directory entries therefore name `writer.lock` across two inodes whose
advisory flocks never mutually exclude: cooperative success is not hostile
write isolation. The P48 C0 rerun reproduces this exactly.

## 3. P48-1 identity / object / operation matrix (read-only)

The full matrix is in `P48-IDENTITY-OBJECT-OPERATION-MATRIX.md`. Measured
current-layout facts (from `p48-object-inventory.json`, 8 objects, 3
ancestors):

* every store object is owned by the single unprivileged uid/gid 1000;
  directories `0775`, files `0664` (umask 002); no named ACLs
  (`getfacl /tmp` shows base entries only);
* `/tmp` is root-owned `1777` sticky; repo, stores and `/tmp` are all
  `/dev/sda1` ext4 at `/`, `rw,relatime` — no mount isolation;
* zero `UnixListener`/`UnixStream` references in `af-audit-runtime`: there
  is no deployed write socket, so all writes today are in-process guarded
  entries;
* the matrix maps each of open/write/truncate/unlink/rename/symlink/
  hardlink/chmod/chown against Service/Attacker/Admin (target design,
  DENY-K) and the measured same-UID reality (SUCCEEDS/AF-REFUSE), analyses
  writable-ancestor, socket-bypass and group-inheritance indirect paths,
  and separates OS-preventable cross-UID attacks from AF-software-only
  detection. Path A change list and rollback are design-only there.

## 4. Permission gate

`P48-PERMISSION-GATE-RECORD.md` records all eight packet elements as
MISSING and the gate disposition NOT_AUTHORIZED. Group memberships
(`sudo`, `docker`) are explicitly not authorization: `AGENTS.md` says "No
sudo", no packet elevates the phase, a container is not the chartered
snapshot/rollback VM, and neither facility was invoked. Gate 40 re-derives
the eight MISSING rows from the record and fails closed if the record is
weakened.

## 5. P48-3 executed C0 evidence

The new integration test `tests/p48_cross_uid_isolation.rs` (12 tests)
drives the **unchanged** `p47-authority-attack-child` binary (located via
`AF_P47_ATTACK_CHILD_EXE`; its hash is in the governed manifest) as real
independent processes against fresh disposable stores under
`/tmp/p48-isolation-*`, all removed after each test (0 leftovers).

Ledger `p48-cross-uid-isolation-ledger-v1`: **16 launches, 21 assertions**
(18 real-process, 3 in-process), classes 12 COUNTEREXAMPLE / 5 COOPERATIVE
/ 2 DETECTION / 2 CONTROL, every assertion PASS, every raw output
`RAW_VERIFIED` with recomputed SHA-256. Sidecar
`p48-isolation-case-bindings-v1`: 15 cases = 10 C0 executed + 5 gaps
(3 C1, 2 C2), unresolved 0, mocks 0, compact ledger-hash binding verified.

| C0 case | Rerun of | Measured outcome (assertion classes) |
|---|---|---|
| xiso01 | ATK-01 lock replacement | 4 COUNTEREXAMPLE incl. cooperative-domain split |
| xiso02 | ATK-02 temp candidate swap | 1 counterexample + CPV-027 cooperative |
| xiso03 | ATK-03 parent swap | 1 counterexample + CPV-02x cooperative |
| xiso04 | ATK-04 head overwrite | 2 counterexamples + GHV-013 detection |
| xiso06 | ATK-06 chmod relax | 1 counterexample + mode-independent cooperative entry |
| xiso08 | ATK-08 lock symlink | 1 counterexample + DLV-003 cooperative |
| xiso09 | ATK-09 marker rewrite | 1 counterexample + DLV-004 cooperative |
| xiso10 | ATK-10 evidence rewrite | 1 counterexample + digest-mismatch detection |
| xiso-ctl01/02 | CTL-01/02 | 2 CONTROL (writer RELEASED; cleanup OK) |

Cross-run stability: a second full run produced identical launch-id and
assertion-id sets while PIDs and inodes changed, and the six Gate-40
drafts regenerate byte-identically from either run's ledger (proved by an
artifact swap test with restore and gate re-run). The five C1/C2 gap rows
are byte-identical across runs.

The five NOT_EXECUTABLE rows: ISO-C1-01 lock/parent replacement,
ISO-C1-02 head/evidence/temp write, ISO-C1-03 unauthorized write API/socket,
ISO-C2-01 service-UID commit/cleanup, ISO-C2-02 admin-UID maintenance — each
with reason, missing authorization element, design reference and
`mock_used=false`.

## 6. P48-4 machine evidence, Gate 40 and independent review

* **Gate 40 `cross-uid-isolation-evaluation`** (number/name verified free:
  no prior Gate-40 reference anywhere in the repo; 39th specialized
  dispatch entry): model validation 0 errors over ledger, sidecar, object
  inventory, host facts and permission-gate record; 21 oracle verdicts
  (10 RUNTIME_PROCESS, 5 EVIDENCE, 6 STRUCTURAL), 0 failed; six projections
  byte-compare 6/6; `release_readiness=RELEASE_BLOCKED`.
* **Independent validator** `tools/p48-isolation-validator.py` (stdlib,
  `python3 -I`): positive recomputation plus **15 negative modes**,
  including the five charter-mandated forgeries — forged UID
  (`p48-forged-uid`), hidden attack success (`p48-hidden-attack-success`),
  fabricated kernel denial unsupported by raw output
  (`p48-fake-kernel-denial`), same-UID conclusion upgrade
  (`p48-same-uid-upgrade`), RELEASE_BLOCKED removal
  (`p48-release-ready-overclaim`) — plus inventory UID forgery, cloned
  launch, forged digest, orphan assertion, mock claim, missing
  authorization, suppressed counterexample, stale hash, overcount and false
  RAW_VERIFIED. All run in symlink-shadow trees; a before/after hash guard
  over five guarded artifacts proves no write-through.
* Regression (33 fresh zero-rc markers under `p48-logs/`; exploratory
  markers 01..18 plus driver markers 19..33): fmt clean; workspace clippy
  `-D warnings` clean; runtime suite **1424 passed / 0 failed across 147
  binaries** (P47: 1412; +12 are the P48 tests); workspace suite **2872
  passed / 0 failed across 319 binaries** (P47: 2860; +12); embedded P47
  acceptance (which embeds P46) green with the gate sweep at 1 aggregate +
  39 specialized entries, 276/276 probes and the frozen 22/14/11/775/74/531
  surface; release build and doctests green; any FAIL would block the
  terminal state.
* Frozen surface and governance: staged changes 0; Cargo.lock MD5
  `8034d85e…4d74` unchanged; no new registry dependency (the P48 test
  reuses the existing P47 child binary, so no `Cargo.toml` edit at all);
  no `unsafe`; no diagnostic renumbering; P45/P46/P47 evidence append-only.

## 7. CMV-054 / CMV-055 / CMV-056 disposition

| Code | P48 measured scope | Retained block |
|---|---|---|
| CMV-054 hostile same-UID | C0 reruns preserve all 12 same-UID counterexamples, including the ATK-01 lock-domain split; the object inventory proves a single-UID layout with no mandatory control in force | **BLOCKED**: no same-UID isolation is claimed; a future C1 success would cover distinct UIDs only and explicitly not shared-UID, credential-inheriting, admin, group-write, ptrace-capable or private-API attackers |
| CMV-055 production authority | local genesis lineage still only detects tampering (GHV-013 rerun) | **BLOCKED**: no production identity service, signing authority, durable backend or operational authorization loop |
| CMV-056 power-loss durability | none | **BLOCKED**: SIGKILL/power/fs-unmount remain NOT_RUN; needs a separately chartered experiment |

Forbidden claims (`PRODUCTION_AUTHORITY_VERIFIED`,
`PRODUCTION_STORE_AUTHORITY_VERIFIED`, `POWER_LOSS_DURABILITY_VERIFIED`,
`DURABLE_BACKEND_APPROVED`, `RELEASE_READY`) appear in no emitted evidence
artifact; the validator scans the three JSON artifacts for them and its
release-overclaim negative mode enforces this.

## 8. STOP-rule review and execution notes

No STOP condition triggered: all spawn counts resolved, no raw output was
missing, no frozen historical evidence required rewriting (the P47
document erratum was handled as an appended Errata, exactly as the P46
launch-id drift was), no conflicting work appeared, and no root, VM,
account/MAC or destructive action was needed for the executed scope. The
privilege-gated scope became honest gap rows rather than lowered thresholds
or simulated evidence. Long regression steps ran as tool-managed background
tasks with active polling and fresh per-step markers; no marker was reused
or backfilled. Disposable stores: all `/tmp/p48-isolation-*` directories
removed by the tests (0 leftovers at phase end).

## 9. What a future authorized phase must bring

A signed section-0.2 packet plus a disposable VM with snapshot/rollback;
Service/Attacker/Admin UIDs; a service-owned `0750/0640` store tree with no
writable attacker ancestor; (sub-charter) a `SO_PEERCRED`-authenticated
write socket; the C1/C2 experiment set with pre/post inode, device, tree,
SHA-256, mode/ACL, UID/GID, exit code, raw output and kernel-denial
records; and an explicit statement that any positive result is scoped to
distinct-UID attackers. P49, production deployment, same-UID MAC work and
crash/power experiments each require their own explicit authorization.
