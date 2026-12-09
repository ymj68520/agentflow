# P48 Identity / Object / Operation Matrix (read-only design review)

Charter: `AF-PHASE-P48-ISOLATED-AUTHORITY-ENFORCEMENT@1`, step P48-1.
Gate disposition: **NOT_AUTHORIZED** (see
[`P48-PERMISSION-GATE-RECORD.md`](P48-PERMISSION-GATE-RECORD.md)). This
document creates and changes nothing: every target-state row is a design
proposal for a future specifically authorized disposable-VM phase, never a
claim about the current host.

Evidence anchors:

* observed store objects — `evidence/p48-logs/p48-object-inventory.json`
  (schema `p48-object-inventory-v1`);
* measured host — `evidence/p48-logs/00-host-facts.txt`;
* C0 measured behavior — `evidence/p48-logs/cross-uid-isolation-ledger.json`
  (schema `p48-cross-uid-isolation-ledger-v1`);
* preserved same-UID counterexamples — P47 ledger and the P48 C0 reruns.

## 1. Identity triple (design; NOT PROVISIONED)

| Role | Proposed identity (design) | Current host reality |
|---|---|---|
| Service process | dedicated Service UID `af-writer` (proposed), private GID, no supplementary groups, `CapEff=0`, confined AppArmor domain (path B1, separate authorization) | only uid 1000 exists for all build, test and child processes; profile `unconfined` |
| Cross-UID attacker | dedicated Attacker UID `af-attacker` (proposed), member of no store-related group, no sudo/docker membership inside the VM | no second UID created; the P47/P48 "attacker" is the same uid 1000 as the writer |
| Maintainer/auditor | dedicated Admin UID `af-admin` (proposed), scoped to read plus an explicitly authorized maintenance entry | not created; today any same-UID process reaches every guarded in-process entry |
| Host owner (out of scope) | root inside the disposable VM only; never used to run the service or tests | host `sudo`/`docker` group membership exists but is not an authorization and was never exercised |

No user, group, ACL or MAC object is created by this phase. The proposed
names and ID ranges are inputs for the section-0.2 packet, not reservations.

## 2. Object inventory and current measured protection

All measured values come from the inventory artifact; modes use
`umask 002`, so files land at `0664` and directories at `0775`. The repo
tree, the disposable stores and `/tmp` all resolve to the same ext4
filesystem (`/dev/sda1`, mounted `/`, `rw,relatime`): there is no
mount-point isolation today.

| Object (relative to store root unless noted) | Type | Measured owner/mode | Current protection | Target design (path A) |
|---|---|---|---|---|
| code repository tree | dirs/files | 1000:1000, dirs 0775 | discretionary only; same-UID writable | owned by a deployment identity; service UID read-only, no write |
| built child binary `target/debug/p47-authority-attack-child` | file | 1000:1000, 0775 | executable by owner; no signature verification | service binary owned by root/deployer, `0755`, service UID cannot replace |
| runtime configuration | in-process only | n/a on disk in the test layout | no separate config object exists | owned by service UID, mode `0640`, attacker unreadable where it carries secrets |
| keys / signing material | absent | local genesis lineage proof only; no production key | no production key exists (CMV-055 BLOCKED) | service-private directory `0700`; Attacker/Admin have no path; key handling needs its own charter |
| store root (under `/tmp/p48-isolation-*` in tests) | dir | 1000:1000, `0775` | owner-writable; sticky bit absent on the store itself | Service UID owns it, `0750`, group `af-store` with no attacker membership |
| ancestor `/tmp` | dir | root:root, `1777` sticky | sticky bit blocks cross-UID rename/unlink of others' entries; no same-UID effect | inside the VM the store moves under a service-owned parent (e.g. `/var/lib/af-writer/store`, `0750`), removing the world-writable ancestor entirely |
| `writer.lock` | file | 1000:1000, `0664` | advisory flock only; pathname replacement proven possible (ATK-01) | Service-UID-owned inside the protected parent; cross-UID `unlink`/`rename`/recreate denied by kernel DAC; flock remains the cooperative protocol on top |
| `commit.pointer` (current head) | file | 1000:1000, `0664` | digest/authority checks detect tamper after the fact (ATK-04, GHV-013) | cross-UID open-for-write/truncate denied; detection logic retained as defense in depth |
| `p33.owner` owner marker | file | 1000:1000, `0664` | foreign owner rejected at entry (DLV-004); same-UID rewrite succeeds (ATK-09, DoS only) | cross-UID write denied; the marker becomes redundant for cross-UID threats but stays for software-level fail-closed checks |
| `generations/gen-N.snap` (genesis + generations) | files/dir | 1000:1000, dir `0775`, files `0664` | hardlink alias refused by cleanup (CPV-032); overwrite succeeds same-UID (ATK-04/05) | directory `0750` service-owned; cross-UID create/hardlink/chmod all denied; retention logic unchanged |
| `tmp/` prepared candidates | dir | 1000:1000, `0775` | `revalidate_candidate` fails closed on swapped inode/parent (CPV-027, CPV-02x) | cross-UID rename/overwrite denied by DAC; revalidation retained against same-UID and backup-operator threats |
| evidence segments (e.g. `p47-evidence.segment`) | file | 1000:1000, `0664` | digest recomputation detects rewrite (ATK-10); detection only | service-private or append-only directory; cross-UID write denied, digest checks retained |
| sockets / write API | none deployed | zero `UnixListener`/`UnixStream` references in `af-audit-runtime` | all writes are in-process guarded entries today | proposed AF_UNIX socket under a service-private directory (`0700`), peer-credential (`SO_PEERCRED`) authorization, no world/group access; needs explicit interface design review |
| POSIX ACLs | none beyond base entries | `getfacl /tmp` shows only user/group/other base entries, no named ACLs | no ACL layer in force | packet must name every ACL entry; default design uses owner/group modes only, no named-user ACLs |

## 3. Role × operation matrix

`DENY-K` means the kernel credential/DAC check refuses the syscall (the
target claim of a future C1 experiment); `AF-REFUSE` means AF software
detects and rejects after the syscall succeeds; `SUCCEEDS` is measured
same-UID behavior; `N/A` means no object/interface exists yet.

| Operation | Attacker UID (target C1, design) | Service UID (target C2, design) | Admin UID (target C2, design) | Same UID 1000 (measured C0) |
|---|---|---|---|---|
| open/write/truncate store objects | DENY-K (no write bit, no group) | allow within guarded entries | deny except explicitly authorized maintenance path | SUCCEEDS (ATK-04/09/10) |
| unlink `writer.lock` or store entries | DENY-K (parent not owner-writable) | allow via guarded cleanup only | deny | SUCCEEDS (ATK-01) |
| rename/recreate parent or candidate | DENY-K on service-owned ancestors | allow via publication protocol | deny | SUCCEEDS (ATK-02/03) |
| symlink substitution | DENY-K at parent; software DLV-003 retained | guarded entry refuses following anyway | deny | SUCCEEDS at syscall, AF-REFUSE at entry (ATK-08) |
| hardlink into store | DENY-K (no parent write; `fs.protected_hardlinks` also applies cross-UID) | internal only | deny | SUCCEEDS same-UID, AF-REFUSE CPV-032 (ATK-05) |
| chmod/chown store objects | DENY-K (not owner; chown always needs privilege) | chmod own service files within policy; chown denied (no CAP_CHOWN) | deny | chmod SUCCEEDS (ATK-06); chown not tested but same-UID owner cannot chown away without privilege |
| connect to write socket/API | DENY-K on socket path + `SO_PEERCRED` reject | allow, authenticated | allow only read/maintenance verbs | N/A today (no socket) |
| read store / evidence | allow read only where packet grants it; default deny for secrets | full read | read for audit | SUCCEEDS (owner) |
| ptrace/service memory injection | out of scope: separate threat model, needs Yama/ptrace policy charter (`ptrace_scope=0` measured) | — | explicitly denied | possible today against same-UID descendants; not isolated by path A |

## 4. Indirect-write paths analyzed (read-only)

1. **Writable ancestor replacement.** Today `/tmp` is world-writable but
   sticky, so a different UID cannot rename another user's store directory;
   the same-UID attacker can (ATK-03). Path A removes the condition by
   placing the store under a service-owned, `0750` ancestor with no
   attacker-writable directory in the chain. Residual risk: any directory
   in the ancestor chain left group/world-writable reopens the path, so the
   packet's mutable-directory element must enumerate the full chain.
2. **UNIX socket / API bypass.** No socket exists yet. The design puts the
   socket inside a `0700` service directory and requires peer-credential
   checks; a world-reachable socket would replicate the same-UID problem
   across UIDs and is explicitly forbidden.
3. **Test-account inheritance and shared groups.** The Attacker UID must
   not be a member of `af-store` or any service supplementary group;
   group-write bits (`0775` today under umask 002) would otherwise grant
   indirect writes. Target modes are `0750/0640` with an empty group-write
   surface, and the section-0.2 packet must list every group membership.
4. **Hardlink/symlink aliases.** Cross-UID hardlink creation into a
   non-writable parent is kernel-denied; symlinks planted elsewhere cannot
   redirect a service that opens fixed paths inside its own directory.
   Existing AF software checks (DLV-003, CPV-032, lstat revalidation) stay
   in force as the same-UID/backup-operator layer.
5. **Capability/LSM escalation.** Confined runs must keep `CapEff=0`; an
   AppArmor/Landlock policy (path B1/B2) is a separate research direction
   and is only designed and reviewed here, never activated.

## 5. What OS policy can prevent vs. what AF software only detects

| Attack family | Cross-UID OS enforcement (target path A) | AF software layer (exists today) |
|---|---|---|
| lock pathname replacement (ATK-01) | prevents across UIDs via parent ownership | detects nothing automatically; cooperative flock only |
| candidate/parent substitution (ATK-02/03) | prevents across UIDs | CPV-027/CPV-02x fail-closed revalidation |
| head/evidence overwrite (ATK-04/10) | prevents across UIDs | GHV-013 authority rejection; digest mismatch detection |
| hardlink alias (ATK-05) | prevents across UIDs | CPV-032 protected-alias refusal |
| mode relaxation (ATK-06) | irrelevant cross-UID (attacker is not owner) | proof/lock-based authority ignores modes |
| symlink lock (ATK-08) | prevents across UIDs | DLV-003 symlink-lock rejection |
| owner-marker rewrite (ATK-09) | prevents across UIDs | DLV-004 foreign-owner rejection |
| cooperative contender (ATK-07) | n/a (legitimate participant) | CMV-017 deferral — the one true prevention row |
| same-UID hostile process | **not prevented by path A**; needs MAC direction with separate authorization | detection/cooperation only; CMV-054 stays BLOCKED |

## 6. Path A change list and rollback (for a future authorized VM phase)

Provisioning changes, all inside the disposable VM and all requiring the
eight section-0.2 packet elements before execution:

1. create Service/Attacker/Admin UIDs and a single private `af-store` GID
   (Service only); record exact IDs in the packet;
2. create `/var/lib/af-writer/store` (and runtime/evidence siblings),
   owned by Service UID, modes `0750`/`0640`, no named ACLs;
3. deploy the service binary owned by the deployment identity, `0755`,
   immutable for the Service UID; run it with `CapEff=0`, no supplementary
   groups, umask `0077`;
4. (separate sub-charter) add the `AF_UNIX` write endpoint under a `0700`
   directory with `SO_PEERCRED` peer authorization;
5. point the test harness at the new store; run the C1/C2 experiment set
   with pre/post inode, device, tree, SHA-256, mode/ACL, UID/GID, exit
   code, raw output and (when available) kernel-denial records.

Rollback: VM snapshot taken before step 1 is the primary rollback; the
change set creates only new accounts/directories, so rollback is also
expressible as: stop service → remove store directory → remove the three
accounts and the one GID → verify no process/object references remain →
restore snapshot hash. No change touches the repository, production hosts,
real DNS/VDNS/TTACA nodes or existing user/group/ACL state.

## 7. Condition-to-evidence mapping

| Condition | Executed here? | Evidence / disposition |
|---|---|---|
| C0 same-UID writable baseline | yes, real processes | 16 launches / 21 assertions; 12 counterexamples preserved incl. ATK-01 split |
| C1 distinct-UID + protected directory + interface auth | no | 3 sidecar gap rows, NOT_EXECUTABLE_UNDER_CURRENT_HOST, mock_used=false |
| C2 authorized service + maintainer | no | 2 sidecar gap rows, same disposition; current-layout usability covered by CTL-01/02 under C0 only |

## 8. Preserved non-claims

CMV-054 (hostile same-UID), CMV-055 (production authority) and CMV-056
(power-loss durability) remain **BLOCKED**. A successful future C1 result
would verify only the distinct-UID, protected-directory, specified-attack
configuration; it must never be reported as same-UID isolation, production
authority verification or release readiness.
