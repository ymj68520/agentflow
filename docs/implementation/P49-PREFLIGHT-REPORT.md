# P49 Preflight Report — unprivileged static validation

Charter: `AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1`, step P49-A/A3.
Scope: non-privileged lint-equivalent checks, document/JSON schema
validation, hash verification, offline static tests and existing read-only
gates only. No fake VM, fake UID or fake errno was constructed; no C1/C2
success record exists anywhere in the P49 evidence. Marker logs/rc pairs
live under `evidence/p49-logs/`; every canonical rc is `0\n` and failed
attempts are preserved as `*.attempt1.*`.

## 1. Executed unprivileged checks

| Marker | Check | Result |
|---|---|---|
| `p49a-01` | A0 input-freeze generation (derived pins, 64-hex asserted) | PASS (attempt1 preserved: hand-copied 63-char constants rejected by the tool's own design) |
| `p49a-02` | inherited P48 governance validator v2 positive | PASS |
| `p49a-03` | inherited P48 isolation validator positive (16/21 ledger, 5 gaps) | PASS |
| `p49a-04` | A2 case-matrix generation, 28 cases | PASS (attempt1 preserved: missing-argument constructor bug) |
| `p49a-05` | P49 preflight validator positive | PASS (attempt1 preserved: syntax defect) |
| `p49a-06` | Gate P49-B0 record generation | PASS, 8/8 elements MISSING |
| `p49a-07` | preflight positive re-run with B0 record present | PASS, 18 guarded artifacts |
| `p49a-08` | preflight self-check, 15 tamper negatives | 15/15 rejected, hash guard clean |
| `p49a-09` | document/JSON hash sweep (63/65-char rejection) | PASS |
| `p49a-10` | frozen-guard recompute: 56 MATCH pins, 4 historical rows, F-01/F-02, lock | PASS |

## 2. Independent validator coverage

`tools/p49-preflight-validator.py` (stdlib, `python3 -I`) positive mode
re-derives the freeze pin table from disk (every MATCH row and computed
baseline), walks every `*sha256` JSON field enforcing full 64-hex values,
independently cross-checks the git HEAD via `git rev-parse HEAD`,
recomputes the matrix launch total from the case rows, verifies the B0
record's eight MISSING elements and permission-bit vocabulary, scans the
new Markdown deliverables for forbidden maturity claims and non-64 digest
tokens, and guards 18 frozen P47/P48 artifacts against write-through.

### Negative-mode → charter rejection-class mapping

| # | Negative mode | Rejection class from charter §1/A3 or §2/B4 |
|---|---|---|
| 1 | `p49-c1-executed-without-auth` | C1 execution claimed without authorization |
| 2 | `p49-same-uid-upgrade` | same-UID evidence masquerading as cross-UID |
| 3 | `p49-fabricated-eacces` | invented `EACCES` with no real syscall |
| 4 | `p49-hidden-attack-success` | deleted failure/attack-success condition |
| 5 | `p49-c0-counted-as-c1` | P48 C0 counted into P49 C1 totals |
| 6 | `p49-fake-snapshot` | fabricated snapshot/rollback evidence |
| 7 | `p49-launch-assertion-mix` | launch/assertion count conflation |
| 8 | `p49-stale-hash-63` | stale/63-character hash in a digest field |
| 9 | `p49-release-overclaim` | `RELEASE_READY` and equivalent overclaim |
| 10 | `p49-fabricated-vm` | invented VM identity / signed-packet PASS |
| 11 | `p49-api-substitution` | file writes substituted for socket authorization |
| 12 | `p49-frozen-drift` | frozen P48 artifact mutation (guard rejection) |
| 13 | `p49-missing-gap-row` | suppressed NOT_EXECUTED gap row |
| 14 | `p49-mock-evidence` | mock evidence attached to a security case |
| 15 | `p49-b0-gate-weakened` | B0 disposition/permission bit weakened |

Each negative mutates an isolated `/tmp` shadow tree; the before/after
guard over the real repository's 18 guarded artifacts reports zero
write-through (`p49a-08`).

## 3. Static facts reconfirmed without privilege

* Socket surface: repository-wide scan returns zero
  `UnixListener`/`UnixStream`/`SO_PEERCRED`/`std::os::unix::net`
  references and zero `setuid/seteuid/setgid` helpers →
  `NOT_EXECUTED_API_NOT_IMPLEMENTED` stands.
* No VM platform tooling installed (`qemu-img`, `virsh`, `vboxmanage`,
  `btrfs` absent); identity/provisioning binaries exist but require
  privilege and were never invoked.
* Kernel backstops read-only: `fs.protected_hardlinks=1`,
  `fs.protected_symlinks=1` (re-measurement items for any future VM).
* Gate numbering: history ends at Gate 40; candidate Gate 41 is free
  (only unrelated test-binary hash strings match a "41" search).
* Host identity unchanged from P49-0: uid/gid 1000, `CapEff=0`,
  AppArmor `unconfined`, `/tmp` root-owned `1777`.

## 4. Frozen surface and governance

* Git: zero staged entries, zero commits; HEAD is a valid 40-hex object id
  matching `git rev-parse HEAD` independently. The 17 tracked modifications
  predate P49 and are the same frozen working-state set; P49 adds new
  untracked paths only.
* `Cargo.lock`: MD5 `8034d85e…` and SHA-256 `5568b37d…` match the
  P45→P48 pins; new registry dependencies 0, new `unsafe` 0, production
  runtime changes 0, `Cargo.toml` edits 0.
* All 18 guarded P47/P48 artifacts hash identically to the freeze pins
  (`p49a-10`); the F-01 family stays preserved append-only and the new
  F-02 HEAD-pin erratum stays OPEN, never packaged as fixed.
* Forbidden maturity strings occur nowhere as claims; they exist only as
  detector tuples inside validator source.

## 5. Explicit non-actions

No VM was located or created, no account/group/ACL/MAC object changed, no
cross-UID process ran, no socket was opened, no snapshot/rollback occurred,
no SIGKILL/power/unmount/fault-injection action took place, and no
production/DNS/key asset was contacted. The two interface-dependent
conditions retain their honest dispositions:
`NOT_EXECUTED_API_NOT_IMPLEMENTED` (C1-API) and
`NOT_EXECUTED_INTERFACE_ABSENT` (C2-ADMIN-01).

## 6. Preflight verdict

P49-A static preflight **PASS**: every preparation artifact is internally
consistent, machine-verifiable and fail-closed against the fifteen
tamper classes. The preparation is complete; the admission disposition
remains `P49_NOT_AUTHORIZED` (see `p49-b0-gate-record.v1.json`),
`release_readiness=RELEASE_BLOCKED`, CMV-054/055/056 `BLOCKED`. The phase
stops at the authorization gate and does not start P49-B or P50.
