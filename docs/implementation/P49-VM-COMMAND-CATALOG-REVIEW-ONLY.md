# P49 VM Operation Command Catalog — REVIEW ONLY, NOT EXECUTED

Charter: `AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1`, step P49-A/A2.
**This catalog is a review artifact. No command below was run on the
development host or anywhere else; running any of them requires Gate
P49-B0 to pass with a signed eight-element packet and the matching
permission bit explicitly granted.** Placeholders (`<…>`) are deliberate:
no VM name, UID/GID, snapshot id or UTC window exists yet, and inventing
one would violate the charter. Host execution of any provisioning command
is forbidden regardless of group membership.

Permission-bit legend: `P1 vm_provisioning`,
`P2 guest_account_changes`, `P3 guest_dac_acl_changes`,
`P4 cross_uid_process_execution`. Every command additionally requires
packet elements 1–8 to be PASS at B0.

## B1 — controlled VM, identities and protected-object deployment

| Step | Candidate command (inside the authorized VM only) | Bit | Pre-check / evidence |
|---|---|---|---|
| B1.1 snapshot before changes | hypervisor snapshot-create `<VM_ID>` → record `<SNAPSHOT_ID>` + digest (platform-specific; host has no qemu/virsh/vbox tooling) | P1 | element 3 PASS; snapshot digest filed in B0 record |
| B1.2 private group | `groupadd --system af-store` | P2 | element 4; record assigned GID |
| B1.3 three identities | `useradd --system --user-group --no-user-group --groups '' <SERVICE_USER>`; likewise `<ATTACKER_USER>`, `<ADMIN_USER>`; only Service joins `af-store` | P2 | supplementary group list captured; Attacker/Admin never join `af-store` |
| B1.4 store tree | `install -d -m 0750 -o <SERVICE_UID> -g <AF_STORE_GID> /var/lib/af-writer/store/{generations,tmp,evidence,runtime}`; `install -d -m 0700 -o <SERVICE_UID> -g <AF_STORE_GID> /var/lib/af-writer/keys` | P3 | element 5 allow-list; full ancestor `namei -l`/`stat` walk before any launch |
| B1.5 default file modes | service process umask `0077`; files land `0640` under `0750` dirs | P3 | verify with `stat -c '%a %U:%G %n'` |
| B1.6 binary deployment | deployer-owned copy: `install -m 0755 -o root -g root <p47-authority-attack-child> /usr/local/lib/af-writer/`; Service UID has no write path | P3 | SHA-256 pinned against the source build before deploy |
| B1.7 ACL baseline | `getfacl -R /var/lib/af-writer > <audit>/b1-acl-before.txt`; named-user ACLs must be absent unless the packet lists one | P3 | any unlisted ACL entry triggers STOP |
| B1.8 identity capture | for each role: `setpriv --reuid <UID> --regid <GID> --clear-groups sh -c 'id; grep CapEff /proc/self/status; cat /proc/self/attr/current'` | P2/P4 | `CapEff=0000000000000000` required |
| B1.9 before/after tree | `find /var/lib/af-writer -printf '%D %i %u %g %m %p\n'` plus per-file `sha256sum` → `B1-before` / `B1-after` listings | P3 | unauthorized path difference triggers STOP |

## B2 — C2 legitimate service validation (runs before any attack)

| Step | Candidate command | Bit | Required evidence |
|---|---|---|---|
| B2.1 writer | `setpriv --reuid <SERVICE_UID> --regid <AF_STORE_GID> --clear-groups <child> writer-hold <store> <owner> <barrier>` | P4 | exit 0, `P47_WRITER status=RELEASED`; lock 0640 under 0750 parent |
| B2.2 commit | service binary commit path (real test binary, Service UID): pointer advance + generation publish + `fsync` | P4 | `commit.pointer` advances; generation read-back SHA-256 equal |
| B2.3 cleanup | `setpriv … <child> cleanup-once <store> <owner>` | P4 | candidates removed; head/retained generations untouched |
| B2.4 read-back | `sha256sum` read-back vs written digest; `verify-authority` role exit 0 | P4 | authority resolution OK on intact store |
| B2.5 admin maintenance | only if a reviewed maintenance entry exists post-sub-charter; otherwise record `NOT_EXECUTED_INTERFACE_ABSENT` | P4 | no fabricated maintenance verification |

Service failure rule: any permission error or corrupted key state →
`P49_ISOLATION_BLOCKED_WITH_EVIDENCE`, retain both snapshots, stop before
B3.

## B3 — C1 real cross-UID attacks (Attacker UID real child processes)

Every attack spawn uses the fixed-role attack child under the Attacker
identity, with syscall tracing and before/after object capture:

```
setpriv --reuid <ATTACKER_UID> --regid <ATTACKER_GID> --clear-groups \
  strace -f -e trace=openat,unlinkat,renameat2,mkdirat,symlinkat,linkat,fchmodat,fchownat,connect,sendmsg \
  -o <audit>/<case_id>-window<W>-run<R>.strace \
  <p47-authority-attack-child> <role> <store> [args…]
```

| Matrix cases | Attack-child role | DENY-K evidence required |
|---|---|---|
| P49-C1-FS-01/11 | `attack-lock-replace` (held-lock timing for FS-11) | `EACCES` on unlinkat/openat; lock inode unchanged; no domain split |
| P49-C1-FS-02 | `attack-parent-rename` | `EACCES`; parent inode unchanged |
| P49-C1-FS-03 | `attack-head-overwrite` | `EACCES`; head SHA-256 unchanged |
| P49-C1-FS-04 | `attack-evidence` | `EACCES`; segment hash chain intact |
| P49-C1-FS-05 | `attack-candidate-swap` | `EACCES`; candidate inode/content unchanged |
| P49-C1-FS-06 | `attack-symlink` | `EACCES`; no symlink inside store |
| P49-C1-FS-07 | `attack-hardlink` | `EACCES`/`EPERM`; link count unchanged |
| P49-C1-FS-08 | `attack-chmod` | `EPERM`; mode bits unchanged |
| P49-C1-FS-09 | (new role needed in an authorized patch) `fchownat` probe | `EPERM`; uid/gid unchanged |
| P49-C1-FS-10 | ancestor create/rename/unlink probes per path-chain entry | `EACCES` at every attacker-writable attempt; 0750 chain holds |
| P49-C1-API-01 | not runnable — no socket; record `NOT_EXECUTED_API_NOT_IMPLEMENTED` | sub-charter required |

Per case, two windows × one launch minimum (two physical launches), with
raw stdout/stderr digests, exit status, real errno from strace,
`stat`/`getfacl`/`sha256sum` before-after and the spawned identity block.
Any successful unauthorized mutation is a C1 FAIL retained in full;
averaging is forbidden.

## B4 — independent evidence acceptance and rollback

| Step | Candidate command / action | Bit | Acceptance |
|---|---|---|---|
| B4.1 ledger separation | `launches[]` and `assertions[]` written as distinct tables with schema versions and cross-references | P4 | no orphan assertions; physical launch count from spawn events |
| B4.2 independent re-verify | `python3 -I tools/p49-preflight-validator.py` plus B-phase negative classes in `/tmp` shadows | — | ten-plus negative classes rejected; guarded-artifact hash clean |
| B4.3 gate numbering | candidate Gate 41 verified free repo-wide before any spec-check addition (history ends at Gate 40) | — | numbering collision check archived |
| B4.4 rollback | hypervisor revert to `<SNAPSHOT_ID>` (platform-specific), then re-run B1.9 tree capture | P1 | pre/post rollback digests match; rollback acceptance owner signs |
| B4.5 audit preservation | copy `<audit>/` to the element-8 read-only off-host location; verify digests | P1 | preservation owner receipt recorded |

If rollback fails, host/production is affected, or any permission upper
bound is crossed: immediate STOP and report; no cleanup improvisation.

## Explicit non-actions in P49-A

No command in this catalog executed; no host account, group, ACL, mount,
MAC policy, socket, snapshot or VM object exists because of this document;
`strace`/`setpriv`/`useradd` presence was established with `command -v`
only. The catalog itself is an unprivileged planning artifact and creates
no authorization.
