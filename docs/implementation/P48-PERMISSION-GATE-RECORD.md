# P48 Permission Gate Record — §0.2 Authorization Packet Check

Charter: `AF-PHASE-P48-ISOLATED-AUTHORITY-ENFORCEMENT@1`
Entry state: `P47_AUTHORITY_BOUNDARY_BLOCKED_WITH_EVIDENCE` + `RELEASE_BLOCKED`.
Recorded (UTC): 2026-11-19.
Gate disposition: **NOT_AUTHORIZED** for P48-2 disposable-VM deployment and
every P48-3 executable cross-UID experiment. Only the read-only P48-0/P48-1
scope executed; no account, directory, ACL, MAC, VM or production object was
created or modified.

## 1. Why the gate closes

Charter §0.2 requires a signed authorization packet naming eight concrete
elements before any VM provisioning or identity work begins. No such packet
exists for this phase: the owner approved *attempting the full charter on
the current host*, which is an execution mandate, not a privilege grant.
Every element below is therefore recorded MISSING, and per §0.2 the phase
stops at the read-only design review.

| # | Packet element (record label) | Status | Evidence / note |
|---|---|---|---|
| 1 | VM identity | MISSING | no disposable VM identifier, image reference or hypervisor allocation exists |
| 2 | Host isolation | MISSING | no host isolation contract between the VM and the development host was issued |
| 3 | Snapshot/rollback | MISSING | no snapshot point or tested rollback procedure is authorized or recorded |
| 4 | Test accounts and groups | MISSING | no Service UID / Attacker UID / Admin UID names, GIDs or group memberships approved |
| 5 | Mutable directories/permissions | MISSING | no allow-list of directories and modes that may change was approved |
| 6 | Responsible owner | MISSING | no named responsible owner for the provisioning window was designated in a packet |
| 7 | Validity window | MISSING | no start/end time bounds for the elevated privileges were granted |
| 8 | Audit log location | MISSING | no designated audit-log destination for VM/account operations was assigned |

The same elements, using the charter's own lowercase wording, are all
unresolved: VM identity — host isolation — snapshot/rollback — test accounts
— mutable directories — owner — validity window — audit log location.

## 2. Measured host capability (read-only, from `p48-logs/00-host-facts.txt`)

| Fact | Measurement | Consequence |
|---|---|---|
| Effective UID | 1000, single unprivileged identity | no Service/Attacker/Admin identity triple can be created |
| `CapEff` | `0000000000000000` | no capability-bearing process is available |
| AppArmor self profile | `unconfined` | no MAC domain separation in force |
| LSM stack | `lockdown,capability,landlock,yama,apparmor,ima,evm` | Landlock is self-restriction only; unprivileged AppArmor profile load is denied (needs CAP_MAC_ADMIN) |
| SELinux | `selinuxfs absent` | unavailable path |
| `sudo` group | member, but `AGENTS.md` policy says "No sudo" and no packet elevates this phase | group membership is not authorization; sudo was never invoked |
| `docker` group | member, not authorized for VM provisioning | a container is not the chartered disposable VM with snapshot/rollback; unused |
| `useradd`/`systemd-run` | present, require privilege | cannot create the test accounts without an administrative grant |

## 3. Consequences for the fixed execution order

1. P48-0 baseline freeze and P48-1 read-only identity/object/operation matrix
   proceed: they need no privilege and change nothing outside the working
   tree's evidence directories.
2. P48-2 (VM deployment, three-identity provisioning, interface
   authorization) is **NOT_EXECUTABLE_UNDER_CURRENT_HOST**; every C1/C2 row
   in `p48-isolation-case-bindings.v1.json` carries the exact missing
   authorization and `mock_used=false`.
3. P48-3 cross-UID controlled experiments cannot run; their design, the
   pre/post evidence fields (inode, device, tree, SHA-256, mode/ACL,
   UID/GID, exit code, raw output, kernel denial records) and rollback
   expectations are preserved in the matrix document for a later
   specifically authorized phase.
4. No SIGKILL, power loss, forced unmount, real storage destruction,
   production migration, global MAC change or release action is taken;
   CMV-056 remains unaddressed and needs its own experiment charter.

## 4. Scope limitation that survives any future authorization

Even a future successful C1 result would only cover *distinct-UID* attackers
against a service-owned directory and the specified write interface.
Processes sharing the Service UID, inheriting its credentials, holding
administrative rights, possessing group-write access, able to ptrace-inject
the service, or able to reach its private API remain separate threat models
and are not isolated by a C1 result. The C0 reruns in this phase preserve the
same-UID counterexamples (including the ATK-01 cooperative-domain split), so
CMV-054 stays BLOCKED regardless of the gate outcome.

## 5. Release disposition

`RELEASE_BLOCKED` is unchanged. The forbidden claims
`PRODUCTION_AUTHORITY_VERIFIED`, `PRODUCTION_STORE_AUTHORITY_VERIFIED`,
`POWER_LOSS_DURABILITY_VERIFIED`, `DURABLE_BACKEND_APPROVED` and
`RELEASE_READY` appear nowhere in the P48 evidence, and Gate 40 plus the
independent validator fail closed if any is introduced.
