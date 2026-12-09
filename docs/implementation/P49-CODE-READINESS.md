# P49 Code and Interface Readiness Audit

Charter: `AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1`, step P49-A/A2.
Method: read-only static audit plus hash reconciliation against
`p49-input-freeze.v1.json`. No production runtime source, `Cargo.toml`,
diagnostic numbering or registry dependency was changed by P49-A; no build
was invoked; every code claim below is reproducible with the quoted
read-only commands.

## 1. Reusable assets (pinned, unchanged)

| Asset | Role in a future B-phase | Readiness evidence |
|---|---|---|
| `crates/af-audit-runtime/src/bin/p47_authority_attack_child.rs` | fixed-role independent attack/cooperation process: 9 attack roles (`attack-lock-replace`, `attack-candidate-swap`, `attack-parent-rename`, `attack-head-overwrite`, `attack-hardlink`, `attack-chmod`, `attack-symlink`, `attack-owner-marker`, `attack-evidence`) plus `writer-hold`, `cleanup-once`, `verify-authority`; containment-checked paths, real syscall result/errno and before/after identity/digest lines | source SHA matches the P47 baseline pin (`a8915a99…`, MATCH in freeze JSON); debug binary present under `target/debug/` (measured, not git-governed) |
| `crates/af-audit-runtime/tests/p48_cross_uid_isolation.rs` (12 tests, 1,430 lines) | launch/assertion ledger discipline, spawn accounting, barrier protocol and disposable-store lifecycle | hash recorded as P49-A computed baseline; currently drives uid-1000 C0 only |
| Gate 40 `runtime_cross_uid_isolation_evaluation` (`mod.rs`, `projection.rs`) | six deterministic projections, 21 verdicts, `RELEASE_BLOCKED` constant | files present; frozen pin set admitted in the freeze JSON |
| `tools/p48-isolation-validator.py` (15 negatives), `tools/p48-governance-reconciliation-validator.py` v2 (8 negatives) | inherited read-only evidence gates; both rerun green under P49 markers `p49a-02`/`p49a-03` | hashes MATCH the P48 pins |
| Gate-40 drafts (6) and P47 drafts (6) | deterministic projection baselines | all 12 draft pins MATCH (freeze JSON `inherited_inputs`) |

## 2. Interface gap — C1-API is not implementable on the current tree

A fresh scan over every crate confirms the P49-0 finding independently:

```
grep -rn "UnixListener\|UnixStream\|SO_PEERCRED\|peercred" crates/ --include="*.rs"   # rc=1, zero lines
grep -rln "std::os::unix::net" crates/ --include="*.rs"                                # zero files
grep -rn "seteuid\|setuid\|setgid\|setegid" crates/ --include="*.rs"                   # zero lines
```

There is no authenticated write socket and no in-tree privilege/identity
switching helper. All writes today pass through in-process guarded
entries. Preregistered verdict: `NOT_EXECUTED_API_NOT_IMPLEMENTED`
(matrix case `P49-C1-API-01`). A socket requires its own sub-charter
covering peer authentication (`SO_PEERCRED`), the permission table, the
code patch and its approval; file-write behavior must not be substituted
for interface-authorization evidence.

## 3. Identity and provisioning gap

* Only uid/gid 1000 exists for this work; `CapEff=0`, AppArmor
  `unconfined`. A three-identity Service/Attacker/Admin layout cannot be
  created without an administrative grant that no packet supplies.
* `useradd`/`groupadd`/`runuser`/`setpriv`/`su` are installed but require
  privilege and existing target accounts; their mere presence is not a
  capability. P49-A invokes none of them.
* No VM platform tooling is installed (`qemu-img`, `virsh`, `vboxmanage`
  all absent; `btrfs` absent), so even an unauthorized local VM path does
  not exist on this host.
* Kernel backstops measured read-only: `fs.protected_hardlinks=1`,
  `fs.protected_symlinks=1`; these are recorded as B-phase re-measurement
  items, not as isolation claims.

## 4. C2-ADMIN gap

No role-authorized maintenance entry exists: the guarded cleanup and
authority entries are reachable by same-UID in-process callers, not by a
distinct Admin UID. Preregistered verdict:
`NOT_EXECUTED_INTERFACE_ABSENT` (case `P49-C2-ADM-01`). The
over-scope-write probe `P49-C2-ADM-02` remains executable as a pure
filesystem DENY-K case without any maintenance interface.

## 5. Code P49-A is permitted to add — and what was added

Charter §1/A2 allows only unprivileged planners, static validators, test
data generators and unexecuted test definitions in this phase. Delivered
as new, stdlib-only Python tools (run with `python3 -I`):

| Tool | Function | Privilege |
|---|---|---|
| `tools/p49-input-freeze.py` | derives expected pins from P48 machine/prose authorities, emits the A0 freeze JSON | none; read-only |
| `tools/p49-case-matrix-gen.py` | emits the 28-case pre-registered matrix with all B-phase rows unexecuted | none; writes only P49 evidence paths |
| `tools/p49-preflight-validator.py` | independent static validator with tamper negatives (see preflight report) | none; negatives run in `/tmp` shadows |

Not touched: any `Cargo.toml`/`Cargo.lock` (the pre-existing 17 tracked
modifications predate P49 and are part of the frozen working state), any
Rust source, any P45–P48 artifact. New registry dependencies: 0. New
`unsafe`: 0. Production runtime modifications: 0. Git
commit/push/merge/staged: 0.

## 6. B-phase code requirements (design only, no authorization)

1. an unexecuted distinct-UID spawn definition wrapping the existing
   attack-child roles via `setpriv`/`runuser` inside the VM, with identity
   capture (`/proc/self/status`, `id`, `CapEff`) on every launch;
2. a service-owned store layout harness (0750/0640/0700) plus pre/post
   `stat`/`getfacl`/SHA-256 collectors and full path-chain walks;
3. the `launches[]`/`assertions[]` split ledger with case-local stable
   ids, reusing the P48 ledger schema conventions;
4. (separate sub-charter only) the `AF_UNIX`/`SO_PEERCRED` endpoint and
   any identity-service code.

## 7. Readiness verdicts

| Condition | Verdict at P49-A |
|---|---|
| C1-FS distinct-UID filesystem cases | design-ready (11 registered cases), execution blocked on eight-element packet |
| C1-API socket case | `NOT_EXECUTED_API_NOT_IMPLEMENTED` |
| C2-SERVICE positive cases | design-ready (4 registered cases), execution blocked on packet + identities |
| C2-ADMIN maintenance | `NOT_EXECUTED_INTERFACE_ABSENT` (1 of 2 rows); over-scope probe remains a normal DENY-K case |
| Host/VM provisioning | unavailable without privilege and absent VM tooling |

Standing dispositions unchanged: `P49_NOT_AUTHORIZED`,
`RELEASE_BLOCKED`, CMV-054/055/056 `BLOCKED`.
