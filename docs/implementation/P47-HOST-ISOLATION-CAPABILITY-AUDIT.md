# P47 Host Isolation Capability Audit

Charter: `AF-PHASE-P47-PRODUCTION-BOUNDARY-PREFLIGHT@1`, step P47-2.
Method: read-only inspection of the execution host and the repository. No
security component was installed, enabled or reconfigured. Raw measurements:
`docs/implementation/evidence/p47-logs/00-host-facts.txt`.
Status markers: `INTERNAL_DRAFT`, `NOT_NORMATIVE`, `NOT_GOLDEN_FROZEN`.

## 1. Measured facts

| Fact | Measured value | P47 relevance |
|---|---|---|
| Kernel | Linux `7.0.0-31-generic` x86_64, Ubuntu 24.04 family | modern LSM stack available |
| LSM order | `lockdown,capability,landlock,yama,apparmor,ima,evm` | AppArmor and Landlock both compiled in |
| AppArmor module | enabled (`/sys/module/apparmor/parameters/enabled = Y`), 116 profiles under `/etc/apparmor.d/` | host-wide policy facility exists |
| Current process profile | `unconfined` (`/proc/self/attr/current`) | no mandatory policy confines build/test/child processes |
| `aa-status` | "You do not have enough privilege to read the profile set" | unprivileged user cannot inspect or load policy |
| SELinux | selinuxfs absent | not an available path on this host |
| Landlock | `/sys/kernel/security/landlock` present | unprivileged self-restriction API available |
| Effective capabilities | `CapEff=0000000000000000`; bounding set full | no `CAP_MAC_ADMIN`, `CAP_CHOWN`, `CAP_DAC_OVERRIDE` in the session |
| Identity | `uid=1000(ymj68520)`, groups include `sudo`, `docker` | no privilege is exercised; docker group is noted as a separate root-equivalent surface, never used by P47 |
| `kernel.yama.ptrace_scope` | `0` | no ptrace restriction between same-UID processes |
| unprivileged user namespaces | enabled (`kernel.unprivileged_userns_clone=1`, max 235611) | bwrap/userns sandboxes are runnable unprivileged |
| `fs.protected_hardlinks` | `1` | blocks hardlinks only where attacker lacks target access |
| `fs.protected_symlinks` | `1` | sticky-world-writable symlink following only |
| `fs.protected_regular` | `2` | O_CREAT race protection in sticky world-writable dirs |
| Store/test filesystem | `/dev/sda1` ext4 mounted `/` `rw,relatime`; `/tmp` and repo share device `2049` | no special mount protection; `/tmp` is not a separate tmpfs |
| `/tmp` mode | `1777 root:root` (sticky) | cross-owner unlink blocked; same-owner operations unaffected |
| Session umask | `002` | default new store directories land at `0775` |
| Tooling | `aa-status getfacl setfacl capsh runc systemd-run bwrap` present; `machinectl` absent | design paths A/B are buildable, but activation needs privilege not granted to P47 |

## 2. Mechanism-by-mechanism verdict

### 2.1 Advisory `flock` on `writer.lock` — cooperative only
`flock(LOCK_EX, LOCK_NB)` is an advisory lock on an open file description.
The kernel enforces exclusion only against other lockers of the same inode.
A same-UID process that does not open the lock object, or that replaces the
pathname (T-01), is outside the mechanism entirely. The code documents this
explicitly (`durable/exclusion.rs:14-16`). Verdict: **C1 satisfied, C2 not
provided**.

### 2.2 Discretionary permissions and sticky bits
With the store under a `0700` parent owned by the service UID, a *different*
UID cannot enter the directory. Against a **same-UID** attacker, discretionary
modes grant identical rights: unlink, rename, link, chmod, open-for-write.
The sticky bit on `/tmp` only stops deletion of another user's entries.
Runtime-created directories use default modes (`publication.rs:414-415`), so
the protection depends entirely on operator placement. Verdict: **cross-UID
prevention possible, zero same-UID prevention**.

### 2.3 `lstat` identity revalidation — cooperative fail-closed, TOCTOU retained
`PlannedIdentity` + `revalidate_candidate` and held-descriptor/path inode
equality force guarded paths to refuse replaced objects (`CPV-027/028/029`,
`CMV-021`, `SandboxSymlinkEscape`). The module header states the honest limit:
a hostile same-UID process can win the interval between the revalidation
syscall and the mutation syscall (`identity.rs:10-14`). Verdict: **strong
cooperative correctness; not hostile isolation**.

### 2.4 AppArmor — available but not enforceable under current authorization
AppArmor is enabled, but the test session is `unconfined`, and loading or
modifying a profile requires `CAP_MAC_ADMIN` (root via a controlled,
separately approved change). An unprivileged process cannot confine another
process, and profile loading is outside the P47 grant. Verdict: **candidate
for path B; activation NOT_AUTHORIZED, therefore no executable confinement
evidence in this phase**.

### 2.5 Landlock — unprivileged self-restriction only
Landlock rulesets are created and applied with
`landlock_create_ruleset(2)` + `landlock_restrict_self(2)` by the process that
wishes to restrict itself, typically after `PR_SET_NO_NEW_PRIVS`. There is no
API to impose a Landlock domain on an already-running non-cooperating process.
Consequences:
- a hardened writer/cleanup service could voluntarily enter a minimal Landlock
  domain (defense in depth for the trusted role);
- a same-UID attacker that never calls `restrict_self` retains full owner
  rights on the store directory.
The af-audit-runtime crate is deliberately std-only (`sha2`, `hex`, `af-core`;
no `libc`), and P47 adds no registry dependency, so no Landlock FFI is
introduced in this phase. Verdict: **design-level mitigation for trusted
roles; cannot close CMV-054**.

### 2.6 User namespaces / bwrap / runc — workload self-containment
Unprivileged user namespaces are enabled and `bwrap`/`runc` exist. A namespace
sandbox can confine a process the *launcher* starts, with an isolated mount
view. It cannot protect a store on the shared host filesystem from a same-UID
process outside the sandbox, and no P47 test may claim otherwise. The `docker`
group membership is root-equivalent on this host and is deliberately not used;
it is recorded as an operational residual risk for the production authority
design (C3). Verdict: **usable for test harness containment; not store
isolation against host-local same-UID attackers**.

### 2.7 IMA/EVM, Yama
IMA/EVM LSMs are present; policy and key status cannot be fully audited
unprivileged and are not configured for the store. `ptrace_scope=0` means
same-UID process inspection/tampering via ptrace is additionally unmitigated.
Neither mechanism provides an active store-write boundary today.

## 3. Path A — dedicated trusted service identity (design only)

A dedicated unprivileged service account (e.g. `af-writer`) owns the store
with a `0700` root; writer/cleanup/genesis/maintenance operations are exposed
only through an authorized local interface (RPC/socket with peer-credential
checks) performed by that account. All other UIDs — including human developer
accounts — lose directory entry rights, so same-UID attack requires first
compromising the service account.

Reviewable change list (for a future authorized phase; nothing executed now):
1. `useradd --system --home /var/lib/agentflow --shell /usr/sbin/nologin af-writer` (root; idempotent).
2. Store provisioning: `install -d -m 0700 -o af-writer -g af-writer /var/lib/agentflow/store`.
3. Service unit `User=af-writer`, socket activation with `SO_PEERCRED` verification.
4. Runtime: optional directory-mode assertion at open (refuse stores group/other-writable under a strict profile).
5. Logging/audit: service emits the existing evidence ledger formats under its own UID.

Rollback: stop/disable unit, `userdel`, remove directory; no schema/wire
change. Authorization required: root/sudo approval and a host change ticket.
P47 holds at the design gate because this needs privileged account creation.

## 4. Path B — mandatory policy isolation (design only)

Two sub-options, both requiring privilege to activate:
- **B1 AppArmor profile** on the writer/cleanup executable: explicit
  allow-list of store paths and operations (`writer.lock` rw/k,
  `generations/` rw/k, deny `x`, deny rename/unlink outside permits); attacker
  processes run under a separate profile or the unconfined default with no
  store write rights enforced at the inode level via owner/group separation
  (B1 composes with path A).
- **B2 Landlock domain entered by the trusted service** after
  `PR_SET_NO_NEW_PRIVS`, denying write/rename on unlisted paths; self-imposed,
  so it hardens the trusted role against its own compromise, not external
  same-UID attackers.

Reviewable change list: profile text + `apparmor_parser -r` (B1, root), or a
std-adjacent Landlock shim behind an explicit feature build with tests (B2,
no privilege to *run* self-restriction, but productization needs review of the
no-new-deps rule). Rollback: `apparmor_parser -R` / remove feature flag.
Status: **design review only; no policy loaded, no profile installed**.

## 5. Same-UID object replacement analysis (predictions for P47-3)

Against a UID-owned store directory on ext4 with default modes and no active
MAC policy, the following attacker operations are predicted to **succeed at
the syscall level**; safety then depends on guarded-path refusal or detection:

| Operation | Predicted syscall result | Safety dependency | Attack case |
|---|---|---|---|
| unlink + recreate `writer.lock` while held | success | only new-entrant identity checks; domain split possible | ATK-01 |
| rename replacement over candidate | success | `CPV-027` refusal, zero removal | ATK-02 |
| rename parent directory | success | `CPV-028` refusal | ATK-03 |
| symlink substitution | success | `CPV-029` / symlink-lock rejection | ATK-08 |
| truncate/overwrite head or genesis | success | digest/lineage fail-closed on next read | ATK-04 |
| hardlink alias | success (same UID, access held) | inode identity sees one object; alias survives unlink | ATK-05 |
| chmod relaxation | success (owner) | proof-based authority ignores modes; wider exposure remains | ATK-06 |
| owner-marker rewrite | success | entry ownership verification fail-closed (DoS only) | ATK-09 |
| evidence segment rewrite | success | hash-chain detection | ATK-10 |
| protocol-compliant competing lock | `EWOULDBLOCK` | `CMV-017`/`KLV-001` deferral — the one true prevention row | ATK-07 |

Each prediction is tested by real independent child processes in P47-3 inside
a fresh disposable store; measured results replace this table in the final
report. Any prediction refuted by measurement is reported as measured.

## 6. Not-executable inventory and missing authorizations

| Desired experiment | Blocking requirement | P47 disposition |
|---|---|---|
| Attacker under a distinct UID without directory write | service account creation (root) | `NOT_EXECUTABLE_UNDER_CURRENT_HOST`; path A change list supplied |
| AppArmor-enforced same-UID domain separation | `CAP_MAC_ADMIN` profile load | `NOT_EXECUTABLE_UNDER_CURRENT_HOST`; path B1 profile design supplied |
| Landlock domain for the trusted binary | product decision + no-new-dep review | design-only (B2); no FFI added |
| VM-level MAC isolation | VM provisioning / hypervisor authorization | not provisioned; design criterion documented |
| SIGKILL / power loss / fs unmount | separate crash experiment charter | `NOT_RUN` (CMV-056 boundary) |
| Any production node, deployment dir, user data | prohibited outright | never touched |

No mock, in-process simulation or renamed unit test is used to fill any
`NOT_EXECUTABLE_UNDER_CURRENT_HOST` row. The control-environment attack runs
and the cooperative positive controls are real multi-process executions; the
missing rows are reported as authorization gaps with concrete, reviewable
change and rollback lists, which is the input condition for a possible
successor phase.
