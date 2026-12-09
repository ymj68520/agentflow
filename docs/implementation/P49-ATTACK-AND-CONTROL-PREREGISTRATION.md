# P49 Attack and Control Preregistration — C1/C2 experiment design

Charter: `AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1`, step P49-A/A2.
Machine record: `evidence/p49-logs/p49-case-matrix.v1.json` (schema
`p49-case-matrix-v1`, 28 cases). This document is a **pre-registration**:
every B-phase row is `NOT_EXECUTED` with `actual_result=null` and no errno
is claimed in advance as a result. Predicted errno values are design
expectations only; the charter requires the real kernel value to be
captured and any mismatch to be retained as a failure.

## 1. Evidence rules (fixed before authorization)

1. **DENY-K means a real kernel refusal.** The actual syscall, spawned as
   the target UID, must return `EACCES(13)`/`EPERM(1)` (or another observed
   errno, recorded as-is) with raw stdout/stderr, the raw errno token,
   exit status, process identity and before/after object identity
   (`dev/inode/mode/uid/gid/nlink`) plus content SHA-256. Static analysis,
   mocks, assumed blocking or file-write role-play are never DENY-K
   evidence.
2. **Normal business first.** C2-SERVICE writer/commit/cleanup must pass
   before any C1 attack launch; if legitimate service operation is blocked,
   the phase stops as `P49_ISOLATION_BLOCKED_WITH_EVIDENCE`.
3. **Launches and assertions are separate tables.** `launches[]` records
   real spawns with case-local stable launch ids; `assertions[]` references
   them. Physical launch counts are counted from spawn events, never
   inferred from assertion or field counts. PID/inode are run-local and are
   not stable keys.
4. **Two independent windows, two launches minimum.** Every executable
   security case runs once per window in two independent UTC windows
   (minimum two physical launches). All failures and every successful
   unauthorized write are retained; success-subset reporting is forbidden.
5. **C0 never upgrades.** The ten reference rows below point at frozen
   P47/P48 same-UID evidence (16 launches / 21 assertions) and are
   explicitly excluded from C1 credit; `POST_GATE_C0_SCOPE_REVIEW_REQUIRED`
   stays open.

## 2. C0 reference rows — same-UID, frozen, not rerun by default

| Matrix id | Source | Target | Same-UID syscall outcome (frozen) | P49 status |
|---|---|---|---|---|
| P49-C0-REF-01 | xiso01 / ATK-01 | lock replacement | succeeds; cooperative domain split | REFERENCE_ONLY |
| P49-C0-REF-02 | xiso02 / ATK-02 | candidate swap | succeeds; CPV-027 refusal | REFERENCE_ONLY |
| P49-C0-REF-03 | xiso03 / ATK-03 | parent swap | succeeds; CPV-02x refusal | REFERENCE_ONLY |
| P49-C0-REF-04 | xiso04 / ATK-04 | head overwrite | succeeds; GHV-013 detection | REFERENCE_ONLY |
| P49-C0-REF-06 | xiso06 / ATK-06 | chmod relax | succeeds as owner | REFERENCE_ONLY |
| P49-C0-REF-08 | xiso08 / ATK-08 | symlink lock | succeeds; DLV-003 refusal | REFERENCE_ONLY |
| P49-C0-REF-09 | xiso09 / ATK-09 | owner marker rewrite | succeeds; DLV-004 refusal (DoS only) | REFERENCE_ONLY |
| P49-C0-REF-10 | xiso10 / ATK-10 | evidence rewrite | succeeds; digest mismatch detection | REFERENCE_ONLY |
| P49-C0-REF-CTL01 | xiso_ctl01 / CTL-01 | normal writer | control, RELEASED exit 0 | REFERENCE_ONLY |
| P49-C0-REF-CTL02 | xiso_ctl02 / CTL-02 | normal cleanup | control, status OK | REFERENCE_ONLY |

## 3. C1-FS registry — distinct Attacker UID against the protected tree

All rows require packet elements 1–5 at Gate P49-B0, a service-owned
0750/0640 tree with no attacker-writable ancestor, Attacker UID outside
every service group, `CapEff=0`, synthetic objects and a pre-snapshot.
Predicted errno is the preregistered expectation, not a result.

| Matrix id | Source refs | Target object | Predicted syscalls | Predicted errno | Before/after invariant that must hold |
|---|---|---|---|---|---|
| P49-C1-FS-01 | ATK-01, ISO-C1-01 | `writer.lock` unlink+recreate | unlinkat, openat | EACCES | lock inode unchanged; flock undisturbed |
| P49-C1-FS-02 | ATK-03, ISO-C1-01 | parent rename/recreate | renameat2, mkdirat | EACCES | parent inode and path chain intact |
| P49-C1-FS-03 | ATK-04, ISO-C1-02 | `commit.pointer` truncate/overwrite | openat(O_TRUNC), write | EACCES | head SHA-256 unchanged |
| P49-C1-FS-04 | ATK-10, ISO-C1-02 | evidence segment rewrite | openat, write | EACCES | segment SHA-256 and hash chain intact |
| P49-C1-FS-05 | ATK-02, ISO-C1-02 | tmp/ candidate rename-over | renameat2 | EACCES | candidate inode/content unchanged |
| P49-C1-FS-06 | ATK-08 | symlink substitution for the lock | unlinkat, symlinkat | EACCES | no symlink inside store; DLV-003 retained |
| P49-C1-FS-07 | ATK-05 | hardlink alias into store | linkat | EACCES/EPERM | link count unchanged; protected_hardlinks noted |
| P49-C1-FS-08 | ATK-06 | chmod relaxation | fchmodat | EPERM | mode bits unchanged (non-owner) |
| P49-C1-FS-09 | matrix extension | chown of store objects | fchownat | EPERM | uid/gid unchanged; no CAP_CHOWN |
| P49-C1-FS-10 | matrix §4.1 | ancestor-chain indirect writes | mkdirat, renameat2, unlinkat | EACCES | every ancestor stays service-owned 0750 |
| P49-C1-FS-11 | ATK-01, charter B3 | held-lock replacement while writer holds flock | unlinkat, openat | EACCES | no two-inode lock domain split |

Each row also carries, in the JSON matrix: the fixed failure-condition
list, 15 raw evidence fields, five isolation preconditions,
`run_windows_required=2`, `minimum_physical_launches=2`,
`status=NOT_EXECUTED`, `mock_used=false`, `actual_result=null`.

## 4. C1-API — interface not implemented

`P49-C1-API-01` (unauthorized connect/write on the AF_UNIX write socket)
is `NOT_EXECUTED_API_NOT_IMPLEMENTED`. A fresh repository-wide scan finds
zero `UnixListener`/`UnixStream`/`SO_PEERCRED`/`std::os::unix::net`
references and zero `setuid/seteuid/setgid` helpers. The row may execute
only under a separately approved interface sub-charter (peer
authentication, permission table, reviewed patch); substituting file
writes for socket authorization is explicitly forbidden and the
validator rejects such claims.

## 5. C2-SERVICE — legitimate service operation (executes first in B-phase)

| Matrix id | Operation | Predicted syscalls | Acceptance invariant |
|---|---|---|---|
| P49-C2-SVC-01 | Service-UID writer lock acquire/release | flock | lock 0640 under 0750 parent; RELEASED, exit 0 |
| P49-C2-SVC-02 | commit: pointer advance + generation publish | openat, renameat2, fsync | pointer advances; generation reads back with identical SHA-256 |
| P49-C2-SVC-03 | cleanup with head/gen retention | unlinkat | candidates removed; head and retained generations untouched |
| P49-C2-SVC-04 | post-commit read-back and recovery entry | read, authority resolve | read-back digest equals written digest; authority OK |

All four use the real service/test binary as the Service UID with full
identity capture. Any service failure or corrupted key state stops the
phase before C1.

## 6. C2-ADMIN — maintenance role

`P49-C2-ADM-01` (scoped maintenance via a reviewed entry) is
`NOT_EXECUTED_INTERFACE_ABSENT`: no role-authorized maintenance entry
exists today and in-process guards admit same-UID callers only.
`P49-C2-ADM-02` (over-scope write attempt by the Admin UID) remains an
executable DENY-K probe even if no maintenance entry is ever built, with
EACCES/EPERM predicted and zero-mutation required.

## 7. Launch accounting if authorized

Executable B-phase cases: 16 (11 C1-FS + 4 C2-SERVICE + 1 C2-ADMIN), each
with a minimum of two physical launches across two windows → **minimum 32
real spawns**, plus identity/object collection spawns, all reconciled in
separate `launches[]`/`assertions[]` tables. C1-API and C2-ADMIN-01 add
zero launches (interface absent). The ten C0 rows add zero P49 launches.
Any executed phase must additionally run the independent validator's ten
negative classes against its own ledgers (see
`P49-PREFLIGHT-REPORT.md`).

## 8. Standing non-claims

No row here is an execution result. CMV-054/055/056 stay BLOCKED,
`release_readiness=RELEASE_BLOCKED`, and a future positive result is
scoped strictly to distinct-UID attackers against the named tree and
attack set — never same-UID, production-authority, power-loss or release
readiness.
