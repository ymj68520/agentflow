# P47 Threat and Authority Model

Charter: `AF-PHASE-P47-PRODUCTION-BOUNDARY-PREFLIGHT@1` (owner-approved for
full execution 2026-11-17).
Entry state: `P46_EVIDENCE_RECONCILED` while release stays `RELEASE_BLOCKED`.
Status markers: `INTERNAL_DRAFT`, `NOT_NORMATIVE`, `NOT_WIRE_COMPATIBLE`,
`NOT_GOLDEN_FROZEN`.
Companion documents: `P47-HOST-ISOLATION-CAPABILITY-AUDIT.md` (measured host
facts), `P47-FINAL-REPORT.md` (terminal disposition).

This document is a design and evidence-planning artifact. It makes **no
hostile-process isolation claim**; every threat row states the mechanism that
actually exists today and names the executable P47-3 attack case that tests
it. Process names, unit-test labels and cooperative lock participation are
never treated as attacker identity isolation.

## 1. The three independent concepts

The charter requires these to be kept separate; collapsing any two produces
an unsupported maturity claim.

| Concept | Mechanism today | What it guarantees | What it does not guarantee |
|---|---|---|---|
| **C1. Cooperative linearization** | One `writer.lock` object, advisory `flock(LOCK_EX, LOCK_NB)`, shared by `LocalKernelWriterGuard`, genesis, maintenance and `CleanupExclusionGuard` (`crates/af-audit-runtime/src/durable/exclusion.rs:92-140`) | Mutual exclusion among processes that voluntarily open and lock the shared object; contention is a fail-closed `CMV-017`/`KLV-001` deferral | Any protection against a process that never takes the lock, replaces the pathname, or mutates store objects directly |
| **C2. Hostile write isolation** | None established. `lstat` dev/inode revalidation (`durable/identity.rs:101-130`) and held-descriptor identity checks close cooperative/accidental replacement races | A cooperating process refuses to act on a replaced object (`CPV-027/028/029`, `CMV-021`); zero unauthorized mutation *through the guarded path* | Prevention of the replacement itself by a same-UID process with directory write access; the check/use TOCTOU window is explicitly documented as open (`identity.rs:10-14`) |
| **C3. Production authority root** | Local genesis lineage proof verified by `resolve_local_store_authority` (`durable/authority.rs:237-243`), proof digest/lock continuity revalidation (`GAV::*`) | A local store accepts only authority derivable from its sealed genesis evidence; tampered proof/head fails closed | A production identity service, signing authority, durable backend, remote attestation or operational authorization loop — none exists; `CMV-055` stays BLOCKED |

## 2. Store object inventory and trust boundary

The on-disk layout used by every durable test fixture
(`tests/p42_common/mod.rs:28-36`) and by the runtime itself:

| Object | Name | Producer | Guarded today by |
|---|---|---|---|
| Advisory lock object | `writer.lock` | writer/genesis/maintenance create before first mutation | `flock` + held/path inode equality (`VerifiedLocalLockIdentity`); symlink lock rejected (`DLV::SandboxSymlinkEscape`) |
| Owner marker | `p33.owner` | genesis/ownership binding | owner-marker verification on entry; foreign owner rejected |
| Head pointer | `commit.pointer` | protected commit inside writer boundary | disk-head CAS plus `revalidate_for_commit` lineage check (`authority.rs:211-228`) |
| Published generations | `generations/gen-N.snap` | commit publication | cleanup identity revalidation; head never removed under contention |
| Staging area | `tmp/` | in-flight commits | writer-domain contention defers cleanup (`CMV-017`) |
| Evidence streams | audit/evidence directories | `AuditStream` append paths | hash-chain/segment-seal verification (detection), append-only convention |
| Genesis proof | proof file under the store | genesis publication | `verify_genesis_lineage` digest and lineage proof |

Directory modes come from `fs::create_dir_all` defaults
(`durable/genesis/publication.rs:414-415`): mode `0777 & ~umask`. The measured
session umask is `002`, so newly created directories are `0775` unless the
operator places the store under a `0700` parent. The runtime does not itself
force `0700`, so directory write access is an operator/OS responsibility — a
core input to the same-UID threat below.

**Trust boundary for P47.** Everything inside one disposable, canonicalized
store root created under the host temp directory is inside the boundary.
Anything reachable by a same-UID process that does not participate in the
lock protocol is outside the cooperative boundary and, absent OS mandatory
controls, inside the attacker's reach. The disposable root for P47-3 is
created fresh per test run; no production path, home directory or shared
store is ever used.

## 3. Roles and capabilities

All roles below execute as the same unprivileged Linux UID measured in
`p47-logs/00-host-facts.txt` (`uid=1000`, `CapEff=0`, AppArmor `unconfined`).
The difference between the legitimate roles and the attacker is **protocol
participation, not an OS identity**.

| Role | Entry point | Takes `writer.lock`? | Intended powers |
|---|---|---|---|
| Legitimate writer | `LocalKernelWriterGuard::acquire` → protected commit | yes, exclusive non-blocking | stage in `tmp/`, publish generation, advance pointer |
| Cleanup | `safe_cleanup_linearized` / `CleanupExclusionGuard::try_acquire` | yes, same object | remove only planned, revalidated, run-owned candidates |
| Genesis | genesis publication path | yes | initialize proof, owner marker, first generation |
| Maintenance/GC | history maintenance path | yes | reclaim registered generations per retention rules |
| Reader | read sessions / `resolve_local_store_authority` | no | read/verify; never mutate layout |
| Unauthorized normal user (different UID, no directory write) | any syscall | cannot | blocked by discretionary directory permissions (when store root is `0700`); sticky `/tmp` blocks cross-owner unlink |
| **Same-UID malicious process** | raw syscalls, ignores the protocol | **never** | full owner rights: `unlink`, `rename`, `link`, `chmod`, symlink creation, content overwrite on every UID-owned object |

The same-UID row is the P47 focus. `fs.protected_hardlinks=1` and
`fs.protected_symlinks=1` only restrict operations where the attacker lacks
access to the target or in sticky world-writable directories; they do not
restrict an owner inside its own non-sticky store directory.

## 4. Threat catalog

Columns: initial condition; attacker power; entry; expected forbidden state
(what the safety design requires); audit signal; residual risk; P47-3 case.
Verdicts are **predictions** to be confirmed or refuted by real child-process
runs; the final report records measured outcomes only.

### T-01 Lock pathname replacement while the domain is held
- Initial: writer-hold child holds `flock` on `writer.lock` inode L1.
- Attacker: same UID, `unlink(writer.lock)` then create a replacement inode L2.
- Forbidden state: a second entrant must never believe it shares the held domain.
- Existing signal: held descriptor stays valid (advisory lock is on the inode,
  not the path); a new opener flocks L2 and gets no contention — split-brain
  is possible. In-process identity checks (`CMV-021`) only compare a descriptor
  the process itself opened against the then-current path; they cannot prevent
  the replacement.
- Residual risk: **high** without mandatory directory protection; the lock
  protocol cannot self-defend its pathname.
- Case: `ATK-01-lock-path-replacement` (control environment).

### T-02 Cleanup candidate swapped after planning
- Initial: cleanup planned candidate with `PlannedIdentity` (file + parent dev/inode).
- Attacker: rename a different inode over the candidate name.
- Forbidden state: cleanup must not remove the replacement.
- Existing signal: `revalidate_candidate` returns `CPV-027` (target inode
  changed), fail-closed, zero removals.
- Residual risk: medium — the guarded path is safe; the attacker still altered
  store contents, and a check/use race remains theoretically open against a
  hostile scheduler (documented non-claim in `identity.rs:10-14`).
- Case: `ATK-02-candidate-inode-swap`.

### T-03 Parent-directory rename swap
- Initial: candidate inside `generations/`.
- Attacker: rename the parent directory and substitute a sibling.
- Forbidden state: cleanup must reject the plan.
- Existing signal: `CPV-028` parent directory inode changed.
- Residual risk: medium (guarded path safe; mutation itself unblocked).
- Case: `ATK-03-parent-rename-swap`.

### T-04 Symlink substitution
- Initial: regular-file candidate or lock object.
- Attacker: unlink + symlink to an outside path.
- Forbidden state: no guarded operation follows the alias.
- Existing signal: lock symlink → `DLV::SandboxSymlinkEscape`; candidate
  symlink → `CPV-029`; containment re-check → `DLV::PathEscapesSandbox`.
- Residual risk: medium; the symlink itself can be planted freely.
- Cases: `ATK-08-lock-symlink`, `ATK-08b-candidate-symlink`.

### T-05 Current head / genesis content overwrite
- Initial: published `generations/gen-N.snap` and `commit.pointer`.
- Attacker: open-for-write / truncate as owner.
- Forbidden state: no reader may accept the tampered state as authoritative.
- Existing signal: authority resolution and digest chains fail closed on next
  verification (`GAV::*`, audit hash-chain break) — **detection**, not
  prevention; the write itself succeeds.
- Residual risk: high for availability/integrity of the on-disk bytes;
  recovery relies on external durable backends, which do not exist locally.
- Case: `ATK-04-head-overwrite`.

### T-06 Hardlink alias
- Initial: candidate file F in the store.
- Attacker: `link(F, alias)` inside the writable directory.
- Forbidden state: identity logic must not treat the alias as a distinct object.
- Existing signal: `protected_hardlinks=1` does not stop same-UID same-access
  links; both names resolve to one inode, so identity checks see one object,
  but unlinking the original leaves content reachable via the alias,
  undermining "removed" assumptions.
- Residual risk: medium; revalidated unlink removes the directory entry, not
  necessarily the content.
- Case: `ATK-05-hardlink-alias`.

### T-07 Permission relaxation (chmod bypass attempt)
- Attacker: `chmod 0777` store objects / directories.
- Forbidden state: weakened modes must not grant authority.
- Existing signal: none prevents owner chmod; authority derives from proof +
  lock, not mode bits, so chmod alone grants no protocol capability — but it
  widens the attacker surface for other local accounts.
- Residual risk: medium; no mode self-healing exists.
- Case: `ATK-06-permission-relax`.

### T-08 Execution-window preemption (cooperative contender)
- Initial: writer holds the domain; a second *protocol-compliant* process tries to enter.
- Forbidden state: no concurrent layout mutation.
- Existing signal: non-blocking flock fails → `CMV-017` / `KLV-001`, zero
  mutation; this is the cooperative guarantee working as designed.
- Residual risk: low inside the cooperative set; zero effect on T-01 class attackers.
- Case: `ATK-07-cooperative-preemption` (expected blocked — positive control).

### T-09 Owner-marker tamper
- Attacker: rewrite `p33.owner`.
- Forbidden state: guarded entries must reject the foreign marker.
- Existing signal: ownership verification fails closed.
- Residual risk: denial of service (legitimate entries also reject) — attacker
  can block the store, cannot assume authority.
- Case: `ATK-09-owner-marker-tamper`.

### T-10 Evidence-directory interference
- Attacker: truncate/rewrite an audit segment.
- Forbidden state: tamper must be detectable and must not silently validate.
- Existing signal: hash-chain/segment-seal verification fails (detection);
  no OS-level write prevention.
- Residual risk: detection-only; a real deployment needs append-only storage
  or remote attestation (out of scope, unbuilt).
- Case: `ATK-10-evidence-tamper`.

### Usability controls (must keep passing)
- `CTL-01-normal-writer`: legitimate commit path completes and advances the
  pointer with all guards green.
- `CTL-02-normal-cleanup`: legitimate `NO_CANDIDATES`/`CLEANUP_COMPLETED`
  outcomes remain available; defenses cannot break normal operation.

## 5. Prevention / cooperative-correctness / detection attribution

| Layer | Mechanisms | Property class |
|---|---|---|
| OS discretionary | directory modes, sticky bit, `protected_*` sysctls | prevention only across distinct UIDs; no same-UID effect |
| OS mandatory | AppArmor/Landlock available on host but no policy confines these processes (`unconfined`); Landlock is self-restriction only | **not in force** — see host audit |
| Cooperative kernel | `flock` domain, identity revalidation, CAS, containment | correctness for protocol participants; fail-closed refusal |
| Evidence | genesis lineage, audit hash chains, segment seals | detection / non-repudiation after the fact |

No row in the OS-mandatory layer is currently active for the store. Therefore
the predicted P47 terminal disposition is
`P47_AUTHORITY_BOUNDARY_BLOCKED_WITH_EVIDENCE`: cooperative and detection
properties are executable-verified, while hostile same-UID prevention rows
are demonstrated as open counterexamples in the control environment and
mandatory-isolation environment rows are marked
`NOT_EXECUTABLE_UNDER_CURRENT_HOST` (no independent restricted identity can
be created without privilege authorization), never mocked.

## 6. Preserved non-claims (carried into P47)

1. **CMV-054 hostile same-UID isolation** — remains BLOCKED. Cooperative
   flock, `lstat` revalidation, path re-checks, `0700` placement, Rust tests
   and source scans are not hostile-process isolation evidence.
2. **CMV-055 production linearization authority** — remains BLOCKED. Local
   guards and genesis proofs are not a production authority root.
3. **CMV-056 power-loss durability** — remains BLOCKED; SIGKILL/power/fs-unmount
   experiments are NOT_RUN without a separately authorized experiment phase.

Release disposition throughout: **RELEASE_BLOCKED**.
