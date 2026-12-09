# P49-0 Read-Only Intake Report — Cross-UID Experiment Admission Review

Charter under review:
`AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@DRAFT-1` (DRAFT /
NOT_AUTHORIZED). Review authorization:
**APPROVED_FOR_READ_ONLY_INTAKE_AFTER_P48** (reconciliation authorization
@1, part two), executed after the P48 governance reconciliation terminal
`P48_EVIDENCE_RECONCILED_WITH_SCOPE_EXCEPTION`. This report is read-only:
no VM was created, no account/group/ACL/MAC object changed, no cross-UID
process ran, no kernel-denial record was generated, and nothing here
constitutes P49 experiment authorization.

## 1. Gate P49-0 — eight-element packet

| # | Required element | Current existence | Verdict |
|---|---|---|---|
| 1 | One-shot VM identity, image, purpose | no VM identifier, image reference or hypervisor allocation exists | MISSING |
| 2 | Host isolation, network egress scope, forbidden production targets | no isolation contract; current host is the unprivileged development host (uid 1000, `CapEff=0`, AppArmor `unconfined`) | MISSING |
| 3 | Initial snapshot id, rollback command, recovery acceptance owner | no snapshot point or tested rollback procedure | MISSING |
| 4 | Service/Attacker/Admin UID, GID, supplementary groups | none provisioned; only uid/gid 1000 exists for this work; group memberships `sudo`/`docker` are unused and are not authorization | MISSING |
| 5 | Mutable VM directories, mounts, modes, ACLs, write upper bound | no allow-list issued; `/tmp` measured `1777` root-owned sticky and cannot host a service-protected tree | MISSING |
| 6 | Owner empowered to approve/stop | no named owner in any packet | MISSING |
| 7 | UTC validity window | no start/end bounds | MISSING |
| 8 | Audit-log VM path and read-only preservation location | none designated | MISSING |

A repository-wide search for any P49 packet artifact returns nothing.
Per Gate P49-0 ("lack any one element → NOT_AUTHORIZED, output the gap
report and stop"), the fixed admission disposition is
**P49_NOT_AUTHORIZED**.

## 2. Environment and identity readiness (measured, read-only)

* Process identity: `uid=1000 gid=1000`, `CapEff=0000000000000000`,
  AppArmor `unconfined`; LSM stack
  `lockdown,capability,landlock,yama,apparmor,ima,evm` — mechanisms are
  present but no privileged profile activation is available or attempted.
* No Service/Attacker/Admin identity triple exists; account
  administration requires root, which no packet grants.
* No disposable VM, snapshot/rollback facility or isolated network scope
  is attached to this host. A container runtime is not the chartered VM
  and was not invoked.

## 3. Source, binary and experiment-design readiness

* Reusable design assets exist and are part of the reconciled evidence
  lineage: `P48-IDENTITY-OBJECT-OPERATION-MATRIX.md` (path-A change list,
  role×operation DENY-K matrix, rollback), `P48-PERMISSION-GATE-RECORD.md`
  (eight MISSING rows), and the unchanged `p47-authority-attack-child`
  binary (debug build present; source hash pinned in the P48-0 baseline).
* **Write interface: API_NOT_IMPLEMENTED.** A fresh grep over
  `crates/af-audit-runtime/src/` and every runtime crate finds zero
  `UnixListener`, `UnixStream` or `SO_PEERCRED` references. There is no
  authenticated write socket, so charter condition C1's "unauthorized
  write API" cannot be exercised. Per P49 §1 a separate minimal-interface
  sub-charter (peer authentication, permission table, code patch with its
  own approval) is a precondition; file-write behavior must not be
  substituted for interface-authorization evidence.
* The seven comparable P47 attack scenarios (ATK-01/03/04/06/08/09/10)
  remain executable only as same-UID C0 replays on this host; distinct-UID
  C1 execution and three-identity C2 maintenance are not executable
  without elements 1–5.

## 4. P48 reconciliation as the P49 input baseline

The P48 evidence package is now governed by `p48-evidence-lineage.v2.json`
and `rc-marker-reconciliation.v1.json`, validated by the new governance
validator (positive clean; six tamper negatives rejected; fresh `er-01`…
`er-06` markers all rc=0). Two properties must travel into any future P49
charter:

1. **POST_GATE_C0_SCOPE_REVIEW_REQUIRED** stays open: the same-UID C0
   ledger (16 launches / 21 assertions) is preserved evidence but is not
   cross-UID isolation data and must never be cited as C1 credit.
2. The surviving snapshot generation is G4-599 only; G1–G3 and the frozen
   P47/P46 ledger bytes are MISSING_OR_OVERWRITTEN with hash-pinned
   lineage. P49 must build on G4 plus the lineage file, not on the stale
   507-file prose.

## 5. What a valid admission must bring (preparation conditions)

A signed packet filling all eight elements; a disposable VM with verified
snapshot/rollback and an explicit network/forbidden-target boundary; three
provisioned UIDs with printed uid/gid/supplementary-group/CapEff/LSM/
namespace evidence; a service-owned directory chain (target 0750/0640,
secret dirs 0700) with every ancestor proven non-replaceable by the
Attacker UID; synthetic data only, with pre/post inode/device/mode/ACL/
UID/GID/SHA-256 records; the separately approved `SO_PEERCRED` write
interface or an explicit API_NOT_IMPLEMENTED exclusion; independent
validator coverage including forged-identity, missing-authorization,
hidden-attack, fabricated-EACCES and socket-auth-bypass negatives; and an
explicit distinct-UID-only scope statement.

## 6. Non-actions and standing dispositions

No P49-1+ step was started; no host, account, directory, ACL, MAC policy,
socket, production asset, key or DNS object was touched; no SIGKILL,
power, forced-unmount or fault-injection action occurred; Git
commit/push/merge count remains zero. Standing dispositions unchanged:
**P49_NOT_AUTHORIZED**, `release_readiness=RELEASE_BLOCKED`,
CMV-054 / CMV-055 / CMV-056 all **BLOCKED**.

## Appendix — read-only input hashes (recomputed during this intake)

| Input | SHA-256 |
|---|---|
| `p48-evidence-lineage.v2.json` | `4879c4f0cdc3d185b2b4831e99dd526e32de479b396accffac888b0056bbbf9c` |
| `rc-marker-reconciliation.v1.json` | `1dc05a1ba06131be9b9664632efc8a3cf66338f4a5087785a67746e910d83766` |
| `P48-EVIDENCE-AND-SCOPE-ERRATA.md` | `e1ae9a2e3f9916d71205c0293d23e731141e364c67ca8500444182c28b3c7de6` |
| `P48-PERMISSION-GATE-RECORD.md` | see live recomputation; eight MISSING rows unchanged |
| primary C0 ledger | `13fc56ed11e60f8c8670acbf5e9d8ee2032a5ae7e4d029b154604066c6fcc4a0` |
| primary sidecar | `a5d4acb573d408ef4350e309f6bebfaedfa3409d98497d4a4cce0e468e4b940e` |
