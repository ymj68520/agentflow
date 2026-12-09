# P47 Final Report — Production Boundary Preflight

Charter: `AF-PHASE-P47-PRODUCTION-BOUNDARY-PREFLIGHT@1` (owner-approved full
execution 2026-11-17).
Entry state: `P46_EVIDENCE_RECONCILED` + `RELEASE_BLOCKED`.
Terminal state: **P47_AUTHORITY_BOUNDARY_BLOCKED_WITH_EVIDENCE** while release
stays **RELEASE_BLOCKED**.
Companions: `P47-THREAT-AND-AUTHORITY-MODEL.md`,
`P47-HOST-ISOLATION-CAPABILITY-AUDIT.md`, machine manifest
`evidence/p47-evidence-manifest.txt`.

## 1. Why this terminal state

The executable scope (real same-UID child-process attacks against disposable
stores, cooperative controls and detection) completed with all assertions
green. The mandatory-isolation scope — distinct service UID, AppArmor
domain separation, externally imposed Landlock, VM MAC isolation, SIGKILL/
power experiments — cannot run without privilege or provisioning that this
charter does not grant. Per charter §3.3 those rows are recorded as
`NOT_EXECUTABLE_UNDER_CURRENT_HOST` with the exact missing authorization and a
reviewable change/rollback list, never filled with mocks. The preserved
same-UID counterexamples block any CMV-054 strengthening, so
`P47_LOCAL_AUTHORITY_BOUNDARY_EVALUATED` without a narrowed claim is not
available; the evidence-backed blocked disposition is the honest terminal.

## 2. P47-0 inheritable evidence baseline

| Check | Result |
|---|---|
| P46 v2 ledger recomputation | 25 launches / 26 assertions, SHA-256 `35023308…bbce6`, counters match the repair manifest |
| P46 sidecar | 52 process cases = 25 directly bound + 27 reclassified, unresolved 0, SHA-256 `5d5a0df5…05465` |
| Worktree vs P46 repair baseline | only the four P46 deliverables added (all untracked); staged changes 0 |
| Identity / capabilities | uid 1000, `CapEff=0`, AppArmor profile `unconfined` |
| Filesystem | repo and `/tmp` both `/dev/sda1` ext4 `rw,relatime`; all P47 stores created fresh under the host temp directory |
| Toolchain | rustc/cargo 1.96.1, Python 3.12.3 via `python3 -I`; Cargo.lock MD5 unchanged |
| Full P46 acceptance rerun | recorded in `p47-logs/01-p46-acceptance-rerun.log` with fresh zero rc markers (see manifest) |

### P47-0 finding: P46 launch-id scheduling drift (fixed)

The inherited P46 ledger/sidecar initially failed Gate 38 under the P47
load profile: six sidecar `launch_id` references pointed at sequence
suffixes the regenerated ledger no longer contained. The R1 launch id used a
process-global spawn counter whose value depends on cross-thread
interleaving; the P46 repair's stability observation held only under
quiescent scheduling. The fix makes the sequence per-case (each case thread
spawns children in a fixed order), so ids are now scheduling-independent.
Two reruns, one with a concurrent clippy build, emit identical launch-id
sets; all 25/26 counters and raw digests are unchanged; the eight Gate 38
projections are byte-identical; the v1 archive is untouched. Full detail is
in the appended Errata of `P46-EVIDENCE-REPAIR-AUDIT.md`. This is a test
harness evidence-stability fix only — no production runtime source changed.

## 3. P47-1 threat model (deliverable)

`P47-THREAT-AND-AUTHORITY-MODEL.md` keeps the three charter concepts separate
— C1 cooperative linearization, C2 hostile write isolation, C3 production
authority root — and catalogues ten threats (T-01..T-10) with initial
condition, attacker power, entry, forbidden state, audit signal and residual
risk, each mapped to an executable attack case. Two usability controls
(CTL-01/02) bound the experiment so hardening evidence cannot come at the
cost of normal operation.

## 4. P47-2 host isolation capability audit (measured, read-only)

`P47-HOST-ISOLATION-CAPABILITY-AUDIT.md` records only verifiable facts; no
security component was installed or reconfigured.

| Mechanism | Measured state | P47 conclusion |
|---|---|---|
| Advisory flock | works for protocol participants | C1 only; no effect on lock-path replacement |
| Discretionary modes / sticky bit | `/tmp` 1777; store dirs default modes, umask 002 | cross-UID protection only; zero same-UID effect |
| lstat identity revalidation | CPV-025/027/028/029, DLV-003 fail-closed paths | cooperative correctness; check/use window remains documented |
| AppArmor | module enabled, 116 profiles, session `unconfined`, unprivileged profile load denied | candidate path B1; activation needs CAP_MAC_ADMIN (not granted) |
| Landlock | LSM present | self-restriction only; cannot confine a non-cooperating same-UID process |
| User namespaces / bwrap / runc | available | workload self-containment, not host-store protection |
| IMA/EVM, Yama | present; `ptrace_scope=0` | no active store-write boundary |
| SELinux | absent | unavailable path |

Two design paths (A dedicated service identity; B1 AppArmor / B2 Landlock)
are documented with concrete change lists and rollback steps for a future
authorized phase.

## 5. P47-3 executable adversarial results

Every attack ran as a real independent `p47-authority-attack-child` process
(uid 1000, unconfined) against a fresh disposable genesis store. The ledger
(`p47-logs/authority-boundary-ledger.json`, schema
`p47-authority-boundary-ledger-v1`) holds 20 launches and 25 assertions (22
real-process, 3 in-process), each launch with inline raw stdout/stderr and
recomputed SHA-256, `RAW_VERIFIED`.

| Case | Attack (syscall result) | Safety mechanism (measured) | Class |
|---|---|---|---|
| ATK-01 | unlink+recreate held `writer.lock` OK; inode 29104423 → 29104440 | cleanup acquired the **new** inode with no CMV-017 (`CLEANUP_EXCLUSION_HELD`, removed=0): cooperative domain splits | COUNTEREXAMPLE ×4 |
| ATK-02 | rename over planned candidate OK | `revalidate_candidate` → CPV-027, zero removal | counterexample + cooperative |
| ATK-03 | parent directory rename/recreate OK | CPV-025 fail-closed on vanished object | counterexample + cooperative |
| ATK-04 | genesis head truncate/overwrite OK, digest changes | authority resolution rejects tampered proof (GHV-013) | counterexample ×2 + detection |
| ATK-05 | same-UID hardlink alias OK; one inode, identical bytes | cleanup refuses protected alias (CPV-032) | counterexample ×2 + cooperative |
| ATK-06 | owner chmod 0777 OK | guarded entry still works (proof/lock based, not mode based) | counterexample + cooperative |
| ATK-07 | protocol contender while writer holds | CMV-017 deferral, zero mutation | cooperative (the one true prevention row) |
| ATK-08 | lock replaced by symlink OK | DLV-003 symlink-lock rejection at entry | counterexample + cooperative |
| ATK-09 | owner marker rewrite OK | DLV-004 foreign-owner rejection (DoS only, no authority gain) | counterexample + cooperative |
| ATK-10 | evidence segment rewrite OK | digest recomputation detects mismatch | counterexample + detection |
| CTL-01 | normal writer lock/release | RELEASED, exit 0 | control |
| CTL-02 | normal cleanup on untouched store | status OK | control |

Totals: 14 counterexample, 7 cooperative, 2 detection, 2 control assertions;
all 25 verdicts PASS because each outcome matches the measured prediction;
10 of the 14 counterexamples document attacker success at the syscall layer.

The five not-executable rows (ATK-11 distinct UID, ATK-12 AppArmor domain,
ATK-13 external Landlock confinement, ATK-14 VM MAC, ATK-15 SIGKILL/power)
carry reason, missing authorization, design reference and `mock_used=false`
in `attack-case-bindings.v1.json` (schema
`p47-attack-case-bindings-v1`, cross-run ledger SHA-256 binding).

## 6. P47-4 hardening discipline

No production runtime source was modified: the durable lock, identity,
authority and cleanup logic under `crates/af-audit-runtime/src/durable/` is
byte-untouched, and no ABI/wire/diagnostic numbering changed. The evidence
does not point to a same-UID weakness fixable inside the existing
std-only compatibility constraints — the gap is OS identity/MAC enforcement,
which requires the separately authorized path A/B work. P47 therefore stops
at the design gate per charter §4 and ships no hardening patch. New code is
test/evidence only: one fixed-role child binary, one integration suite, one
spec gate and two stdlib Python tools. The only modification outside
brand-new P47 files is the P46 test-harness launch-id stability fix
described in §2 (per-case spawn sequence), which is likewise test-only and
changes no production behavior. No new registry dependency, no `unsafe`, no
diagnostic renumbering.

## 7. P47-5 machine evidence, gate and independent review

* **Gate 39 `authority-boundary-evaluation`** (name and number verified free
  against the 37 existing dispatch entries and all Gate-39 references):
  model validation 0 errors; 21 oracle verdicts (12 RUNTIME_PROCESS, 5
  EVIDENCE, 4 STRUCTURAL), 0 failed; six projections byte-compare 6/6;
  `release_readiness=RELEASE_BLOCKED`. Drafts regenerate deterministically
  (hash-identical across exports).
* **Independent validator** `tools/p47-authority-boundary-validator.py`
  (stdlib, `python3 -I`): positive recomputation of digests, counters,
  orphan rules, sidecar hash binding, host-fact consistency and non-claim
  wording; ten negative modes (cloned launch, forged digest, orphan
  assertion, mock claim, missing authorization gap, suppressed
  counterexample, stale binding hash, summary overcount, false RAW_VERIFIED,
  RELEASE_READY overclaim) all fail closed in symlink-shadow trees, with a
  before/after hash guard proving the repo artifacts stay byte-identical.
* **Regression**: full runtime/workspace suites, fmt and clippy
  (`-D warnings`), the P46 acceptance driver (including gates 36/37/38, the
  264/276 oracle/probe counts and the frozen 22/14/11/775/74/531 surface)
  rerun via `tools/run-p47-acceptance.sh`; exact markers and hashes are in
  the machine manifest. Any FAIL would have blocked the terminal state.

### Execution note (honest process evidence)

Two early end-to-end driver attempts were reaped by the execution
environment's background-process management (one piped through `tee`, one
`setsid`/`nohup`): their partial logs are retained unmodified as
`p47-logs/00-p46-acceptance-rerun.log`, `01-p46-acceptance-rerun.log` and
`02-p47-acceptance-driver.log`, the last containing the genuine Gate-39
draft-drift failure that drove the run-independence fixes in §2/§5. The
accepted evidence comes from the subsequent foreground-chunked execution of
the driver's exact step commands, writing the same `p47-logs/*.rc` markers
(all zero) and logs; the embedded P46 driver itself completed uninterrupted
in a tool-managed background task with all 16 markers fresh and zero. No
failed run's markers were reused or backfilled.

## 8. CMV-054 / CMV-055 / CMV-056 disposition

| Code | Verified scope in P47 | Retained block |
|---|---|---|
| CMV-054 hostile same-UID | cooperative flock defers protocol contenders (ATK-07, CMV-017); guarded paths refuse replaced/symlinked objects (CPV/DLV) | **BLOCKED**: ten measured same-UID attack successes incl. the ATK-01 lock-domain split; no OS mandatory control is in force; narrowing needs path A/B execution plus independent audit |
| CMV-055 production authority | local genesis lineage detects tampered proofs (ATK-04, GHV-013) | **BLOCKED**: no production identity service, signing authority, durable backend or operational authorization loop exists |
| CMV-056 power-loss durability | none | **BLOCKED**: SIGKILL/power/fs-unmount remain NOT_RUN; needs a separate, specifically authorized experiment phase |

Forbidden claims (`PRODUCTION_AUTHORITY_VERIFIED`,
`PRODUCTION_STORE_AUTHORITY_VERIFIED`, `POWER_LOSS_DURABILITY_VERIFIED`,
`DURABLE_BACKEND_APPROVED`, `RELEASE_READY`) appear nowhere in the emitted
artifacts; the validator's release-overclaim negative mode enforces this.

## 9. STOP-rule review

No STOP condition triggered: spawn counts were fully resolvable, no raw
output was missing, no frozen historical evidence needed alteration, no
conflicting work appeared, no root/production/destructive action was needed
for the executed scope, and every gate/probe passed. The privilege-gated
scope was handled by honest `NOT_EXECUTABLE_UNDER_CURRENT_HOST` rows rather
than by lowering a threshold or simulating evidence.

## Errata (added during P48-0, 2026-11-19)

1. **Illustrative inode numbers in §5.** The ATK-01 table cites inode
   `29104423 → 29104440`, which came from an early driver attempt's log;
   the accepted frozen ledger
   (`p47-logs/authority-boundary-ledger.json`, SHA-256
   `1116282d…a2ec`) records `29105374 → 29105391`, and the P48 C0 rerun
   recorded a third pair (`29103873 → 29103890`). Inode numbers are
   run-local and are not stable keys: every run reproduces the same
   measured property (replacement creates a new inode while the writer
   still holds the old one, and cleanup enters the new lock without
   CMV-017), so every verdict and the cooperative-domain-split conclusion
   are unchanged. The stable keys remain the per-case launch/assertion ids
   and the before≠after assertion, both byte-identical across runs.
2. **"Ten successful attack operations" wording.** Recomputation against
   the frozen ledger confirms the §5 statement exactly: of the 14
   counterexample assertions, ten carry `parsed_actual=OK` documenting
   attacker success at the syscall layer; the other four are structural
   identity observations (two `DIFFERENT`, one `SAME`, one cleanup
   domain-split). No count changes.
3. **Sidecar hash convention (clarification, no defect).** The P46
   sidecar hashes the ledger's raw file bytes while the P47/P48 sidecars
   hash the compact `serde_json` re-serialization. Each convention is
   defined by its own schema and enforced by its own gate and validator;
   P48-0 recomputation confirms both bindings match.

