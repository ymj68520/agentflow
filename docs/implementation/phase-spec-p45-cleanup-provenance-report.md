# Phase P45 — Cleanup Provenance Closure (A–T Report)

Charter: AF-PHASE-P45-EXECUTION@1.
Verdict target: `P45_LOCAL_CLEANUP_PROVENANCE_AND_EVIDENCE_CLOSURE_VERIFIED`.
Host: local Linux only; release state stays RELEASE_BLOCKED.

## A. Environment / Git

- Toolchain: rustc 1.96.1, `--locked --offline`, MSRV declarations stay 1.89.
- P44 baseline re-run before any change: 14 driver steps green, 1264 runtime
  tests, 2702 workspace tests, 35 specialized gates, 252 probes.
- `git diff --cached` stays empty; all work is untracked/working-tree state.
- `Cargo.lock` adds no registry dependency (only internal crates).

## B. Authorization

- New CPV family (56 codes) is the authoritative cleanup-provenance
  vocabulary; the DLV enum stays pinned at DLV-001..048 and carries CPV via
  the tuple variant `CleanupProvenanceEntry(CPV)`, following the P40/P43
  carrier convention.
- The testkit remains `publish=false`, dev-only relative to the runtime.

## C. P44 evidence reconciliation

The four EA findings are machine-closed, not merely documented:

- **EA-01** inventory contradiction: source-scanned 11-file/45-site registry,
  derived v2 gate-36 inventory projection, canonical-only matrix classes,
  hard gate rule against CLOSED+unclassified.
- **EA-02** projection drift: P43 gate-35 generation preserved with hashes;
  single-field versioned replacement recorded; 31 oracle corpora unchanged.
- **EA-03** process overcount: 17-field run-level ledger, 6 distinct
  runs/scenarios/inputs/PIDs; gate validates uniqueness.
- **EA-04** testkit graph: cargo-metadata edge-kind evidence; dev-only
  runtime edge machine-checked.

## D. Mutation inventory consistency

45 production mutation token sites across 11 registered durable files;
`unclassified_release_mutation_entries=0`, `disposition=CLOSED` derived from
the scanner rather than hardcoded. No `hard_link`/`fs::symlink(` creation,
`remove_dir` or `set_permissions` exists in production durable code.

## E. Store classification

Nine-class `StoreProvenance` classifier with full V0/V1 decode (magic,
version, identity, digest), strict generation naming and explicit
allowed/blocked file classes. Only three classes authorize cleanup.

## F. Inventory / entry audit

Dual-layer inventory published as
`p45-cleanup-mutation-entry-inventory.md` (19 fields per cleanup entry); the
gate scanner enforces every production token site is registered and every
registered file still contains sites.

## G. Cleanup entry inventory

Public entries (`safe_cleanup`, `crash_safe_cleanup`, maintenance, genesis
and protected-commit writes) traced to their final mutation points; the
provenance gate runs before any directory entry is touched.

## H. Store classification tests

PC-01..PC-20 all green, including before/after directory snapshots proving
zero removals on every fail-closed path.

## I. V0/V1/partial separation

Verified V1 and verified V0 stores keep distinct, approved contracts;
partial, corrupted, conflicting, foreign, unknown and legacy-V1-without-
genesis classes fail closed. The explicit P33 compatibility decision is
recorded (`p45-cleanup-provenance-decision.md`); dl04/dl05 tightened.

## J. Gate 37

`cleanup-provenance-closure`: 0 model errors, 18 oracle verdicts (10
RUNTIME, 3 RUNTIME_PROCESS, 2 EVIDENCE, 3 STRUCTURAL), 8/8 projection byte
matches, RELEASE_BLOCKED. The sweep now enumerates 36 specialized gates.

## K. File/directory identity

`lstat (device, inode)` identity module, `PlannedIdentity` capture and
`revalidate_candidate`; symlinks observed without following; hardlink alias
guard on protected inodes (CPV-032).

## L. Gate projections

Eight INTERNAL_DRAFT / NOT_GOLDEN_FROZEN projections plus a README; all
decisive fields derive from scans or emitted artifacts.

## M. Maintenance revalidation

`LocalHistoryMaintenance.planned_identities` captures plan-time file and
parent identities; execute revalidates before the unlink and maps drift to
HRV-011 (CPV-036 cross-reference). Existing GAV-026 genesis refusal intact.

## N. Cross-process cleanup

Independent `p45-cleanup-child` (classify/cleanup/identity); XP45-01..07
with run-level ledger; SIGKILL remains gated and NOT_RUN without
`AF_P34_ENABLE_CRASH_EXPERIMENT`.

## O. Cleanup authority

CA-01..CA-08 prove guard/cleanup/plan/recovery/testkit capabilities cannot
be substituted for one another; pointer, marker and lock stay outside
cleanup scope.

## P. Frozen compatibility

14 digest domains, 22 journal events, 11 runtime commands, ABI 775,
SpecificationId 74 and rules 531 unchanged; 31 historical oracle corpora
byte-identical; MSRV 1.89; DLV vocabulary unchanged.

## Q. Independent oracle / probes

256-case stdlib Python oracle: 184 RUNTIME, 64 RUNTIME_PROCESS, 4 EVIDENCE,
4 STRUCTURAL, all PASS; 24 tamper categories each flip ≥1 case. Release
probes grow 252→264, all independently verified with zero environmental
failures.

## R. Test totals

Runtime: 1264 (P44) → 1321 (P45): +20 PC, +12 UB, +8 CA, +8 XP45
integration tests (+48), plus +3 CPV unit, +2 identity unit, +2 provenance
unit and +2 matrix unit tests (+9). Workspace totals and exact counts are
recorded by the acceptance driver logs.

## S. Residual risks / non-claims

Hostile same-UID replacement races (CPV-054), production durable authority
(CPV-055) and real power-loss durability (CPV-056) remain unverified/blocked.
Cooperative-process safety is the stated scope; no `unsafe` was introduced.

## T. Next-phase inputs

The nine-class classifier, scanner registry and run-level ledger provide
the machine substrate any future production-authority phase would need to
supersede; the 264-probe surface and 36-gate sweep are the new baseline.
