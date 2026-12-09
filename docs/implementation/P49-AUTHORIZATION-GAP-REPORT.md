# P49 Authorization Gap Report — eight-element packet admission

Charter: `AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1`, step P49-A/A1.
Disposition: **P49_NOT_AUTHORIZED**. This report inventories exactly what
the responsible owner must supply before Gate P49-B0 can pass; it creates
and changes nothing outside the P49 evidence paths. Every gap is backed by
a read-only measurement in `p49-input-freeze.v1.json` or the P49-0 intake
report; no gap is inferred from the absence of paperwork alone where a host
fact decides it.

## 1. Element-level gaps and required deliverables

| # | Element | Current evidence (read-only) | What the owner must provide for PASS |
|---|---|---|---|
| 1 | VM identity | no VM identifier, image reference or hypervisor allocation exists on the host; `docker` group membership is unused and a container is not the chartered snapshot/rollback VM | disposable VM ID; image name plus image SHA-256; stated purpose; management platform and operator; all verifiable against the platform |
| 2 | Host/network isolation | single unprivileged host, `CapEff=0`, AppArmor `unconfined`; no egress contract | host↔VM isolation measures; VM network egress allowlist; explicit forbidden production IP/domain/resource list (real VDNS/TTACA/DNS assets named as no-contact) |
| 3 | Snapshot/rollback | no snapshot point or tested rollback procedure | initial snapshot ID and snapshot digest; exact rollback procedure; recovery acceptance criteria; named rollback acceptance owner |
| 4 | Test identities | only uid/gid 1000 exists; `useradd`/`systemd-run` present but require privilege; no second UID anywhere | Service/Attacker/Admin UID+GID values, every supplementary group, account-creation authority; printed uid/euid/gid/egid/groups/CapEff collection plan |
| 5 | Mutable scope | no allow-list; `/tmp` is root-owned `1777` on the same ext4 fs as the repo and cannot host a protected service tree | absolute VM-internal writable paths; mount points; mode/ACL table (design target dirs `0750`, files `0640`, secret dirs `0700`); change name-list; explicit forbidden paths; full ancestor-chain proof requirement |
| 6 | Responsible owner | no named owner in any packet | person empowered to approve and stop, with a verifiable approval record and contact path |
| 7 | UTC window | no start/end bounds | ISO 8601 UTC start and end covering every experiment, including two independent run windows and rollback time |
| 8 | Audit preservation | no audit directory or off-host read-only location designated | VM-internal audit directory path; read-only off-host preservation location; forensics/preservation owner |

## 2. Independent permission-bit gaps

The four operational bits cannot be inferred from a P49 mandate; each
needs an explicit grant, and all four are currently `NOT_AUTHORIZED`:

1. `vm_provisioning` — needs elements 1–3.
2. `guest_account_changes` — needs element 4 plus an administrative grant
   inside the VM.
3. `guest_dac_acl_changes` — needs element 5; the change name-list is
   bounded to the VM and may never touch host accounts/groups/ACLs.
4. `cross_uid_process_execution` — needs elements 4–8 and a valid UTC
   window; real spawn only, no in-process simulation.

Sub-charter bits default `NOT_AUTHORIZED` and require their own signed
documents: `api_patch` (the codebase currently contains zero
`UnixListener`/`UnixStream`/`SO_PEERCRED` references — see
`P49-CODE-READINESS.md`), `mac_activation` (unprivileged profile load is
kernel-denied without CAP_MAC_ADMIN), `destructive_tests` (SIGKILL/power/
unmount/fault injection; CMV-056 stays BLOCKED). Host/production/DNS
operations and Git commit/push/merge/release remain `FORBIDDEN`.

## 3. Why no partial admission is available

Gate P49-B0 is conjunctive: any `MISSING` or `FAIL` forces
`P49_NOT_AUTHORIZED` and STOP before any configuration write. Today all
eight elements are MISSING, so the B-phase actions (VM provisioning,
account creation, DAC/ACL changes, cross-UID spawn) are not severable into
an authorized subset. The P48 attempt established the same conjunctive
result and its five honest gap rows
(`ISO-C1-01/02/03`, `ISO-C2-01/02`, all `mock_used=false`) remain the
standing design baseline; P49-A re-preregisters them rather than executing
them.

## 4. What a valid admission packet must additionally contain

From charter §1/§2 and the P49-0 intake conditions:

* signed packet whose signature record carries its own SHA-256, with scope
  and change upper-bound matching the eight elements above;
* three provisioned UIDs with evidence fields
  uid/euid/gid/egid/groups/CapEff, namespace mapping and LSM/ACL state;
* a service-owned directory chain with every ancestor proven
  non-replaceable by the Attacker UID (pre/post `dev/inode/uid/gid/mode/
  ACL/SHA-256` records);
* synthetic data only — no real keys, production objects or real DNS/VDNS/
  TTACA contact;
* the separately approved `SO_PEERCRED` interface or an explicit
  `NOT_EXECUTED_API_NOT_IMPLEMENTED` exclusion — file writes may not be
  substituted for interface-authorization evidence;
* two independent run windows with at least two independent real launches
  per security case, full failure retention, and separate
  `launches[]`/`assertions[]` ledgers.

## 5. Standing dispositions

No privilege was requested or used to produce this report.
`P49_NOT_AUTHORIZED`, `release_readiness=RELEASE_BLOCKED`,
CMV-054/055/056 `BLOCKED`. The preparation table
(`P49-VM-AUTHORIZATION-PACKET-PENDING.md`) is not a signed packet and must
not be filed, cited or processed as one.
