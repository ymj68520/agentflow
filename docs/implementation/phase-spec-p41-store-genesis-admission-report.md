# Phase Spec P41 — Store Genesis Admission Closure (A–T Report)

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NON_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN /
> RELEASE_BLOCKED. All evidence is local and advisory; no production,
> wire-protocol or power-loss claim is made.

## A. Environment / Git

- Toolchain: cargo/rustc stable, `--locked --offline -j1`, `RUST_TEST_THREADS=2`,
  MSRV `rust-version = "1.89"` (no `incompatible_msrv` allow).
- Actual HEAD (40-char, `git rev-parse HEAD`): `af141eaa3b3c45cb7aad2b683792efc5c79cc327`.
- The P40 terminal manifest recorded a 41-character value; the reconciliation
  addendum proves it is an inserted-digit transcription error with no history
  change.
- `Cargo.lock` md5 stays `bb48df4897a17ca3d2281e303f6250f0`; the new
  `p41-genesis-child` `[[bin]]` adds no dependency.

## B. Authorization

Genesis authority is minted only by `admit_fresh_genesis`, which requires an
explicit provenance-carrying `GenesisRequest`, a genuinely-fresh material
inspection and an `O_EXCL` stable lock. The sealed `VerifiedFreshNamespace`
and `GenesisAdmission` have no public constructor and no conversion from an
observational hint (probes 205/206/213).

## C. P40 Evidence Reconciliation

Three reconciliations are recorded in
`AF-PHASE-P40-FINAL-EVIDENCE-ADDENDUM@1`: the 41-vs-40 character HEAD
(transcription), gate-32's 23 unique verdicts vs the combined `runtime=17`
label (double-counted Q-17), and the `RECOMMENDED_RUNTIME_COVERAGE_SHORTFALL`
(146 combined vs 152 recommended). No historical artifact was edited.

## D. Genesis Entry Inventory

Nine release-reachable entry classes are catalogued in
`P41-STORE-GENESIS-ENTRY-INVENTORY`. Observational entries
(`classify_*`, `inspect_materials`, `classify_genesis_state`,
`classify_store_provenance`) cannot mint authority; only the sealed genesis
gate publishes. All eight GAP-P41 counterexamples are executed and closed
with a GNV diagnostic.

## E. Empty-State Semantics

A namespace is genuinely fresh only with no pointer, generation, candidate,
lock, unknown entry or foreign owner. The seven forbidden inferences are
pinned (GNV-026..031/043) and asserted in `p41_legacy_compat`.

## F. Fresh-Namespace Admission

`VerifiedFreshNamespace` carries the `TEST_ONLY_VERIFIED_FRESH_NAMESPACE`
provenance; foreign owner → GNV-038, unknown material → GNV-007, partial
namespace → GNV-025. A post-lock re-inspection closes the check-then-create
window.

## G. Lock Object

`GenesisLockGuard` combines `OpenOptions::create_new(true)` (O_EXCL) with a
retained descriptor, non-blocking `LOCK_EX` flock and held-vs-path
`(dev,inode)` validation. LK-01..LK-14 cover creation, reuse, contention,
inode drift, symlink escape, missing-lock and retained-on-release behavior.

## H. Owner / Store Identity

`GenesisRequestIdentity` and `GenesisIdentity` are deterministic SHA-256
digests over the bound material (no randomness/PID/wall clock). The owner
marker is written under the exclusive lock inside publication, eliminating
the pre-existing unbound marker window.

## I. Atomic Genesis Publication

One generation-1 V1 snapshot binds store identity, genesis identity,
owner/epoch, empty protected state, empty valid index and the commit
pointer, using the unchanged P33/P36 commit sequence (GENESIS_FORMAT admission
decision: no new frame/version).

## J. Genesis ACK

`GENESIS_ACK_RETURNED` follows the final root directory sync. The
`AfterSyncBeforeGenesisAck` fault models ACK uncertainty (durable data,
withheld ACK, GNV-032); recovery resolves the same genesis idempotently.

## K. Partial-Genesis Recovery

Ten internal `GenesisPhase` states classify lock-only, preparing, prepared,
published, recoverable, ACK-unknown, conflict, corrupted and history-unknown
namespaces. Twenty deterministic fault barriers each fail closed with a
recorded before/after state.

## L. Replay / Conflict

`replay_genesis` returns the identical genesis for an identical request
(GNV-039, no new generation), rejects same-slot/different-material (GNV-034)
and different requests on a committed store (GNV-036); corruption fails
closed (GNV-048). GI-01..GI-16 are executed.

## M. Controlled Child Recovery

The independent `p41-genesis-child` exposes `initialize`, `replay`,
`inspect`, `admit`, `fault` and `hold-lock`. CG-01..CG-12 run real process
scenarios; the single owned-child `SIGKILL` case is gated on
`AF_P34_ENABLE_CRASH_EXPERIMENT=1` and skips honestly otherwise — no
NOT_RUN case is ever marked as a passed termination.

## N. Legacy V0/V1

`StoreProvenance` distinguishes `NEWLY_VERIFIED_GENESIS_STORE`,
`EXISTING_VALID_LEGACY_STORE`, `LEGACY_V0_READ_ONLY`, `UNPROVISIONED` and
`CORRUPTED`. No V0 byte is migrated and no empty index is fabricated
(GNV-041..044).

## O. Fault / Threat Matrix

`p41_matrix.rs` produces F56 fault rows (one per GNV, each with a real test
and oracle group) and T32 threat rows covering the §15.2 surface, including
hostile-UID and power-loss non-claims. Unit tests assert dimensions, unique
diagnostics and non-empty references.

## P. Gate 33

`spec-check store-genesis-admission` runs three phases: model validation
(0 errors), an embedded oracle (RUNTIME / RUNTIME_PROCESS / STRUCTURAL /
EVIDENCE) and an 8/8 projection byte comparison, ending at
`RELEASE_BLOCKED`. The dispatch table now enumerates 32 specialized gates;
the P41 sweep adds no aggregate entry.

## Q. Independent Oracle / Probe Surface

The stdlib-only `store-genesis-admission-oracle.py` produces 224 cases
(140 RUNTIME, 56 RUNTIME_PROCESS, 12 STRUCTURAL, 16 EVIDENCE), failed=0, with
18/18 tamper self-checks detected. Release probes grow 204 → 216
(probes 205..216), all independently verified with zero environmental
failures.

## R. Historical Compatibility / Frozen Surfaces

Journal events (22), frozen opcodes (13), digest domains (14), specification
ids (74), rules (531), ABI (775) and the governance four-count are
unchanged. The six historical corpora and the P40 oracle are byte-identical;
the P40 gate and all prior gates re-execute cleanly.

## S. Residual Risks

Advisory flock + O_EXCL do not contain a hostile same-UID actor (OS-MAC
required); local file ordering is not block-device/power-loss durability;
the local genesis identity is not production PKI; multi-process
linearization under a hostile actor is unverified. All remain explicitly
blocked (GNV-054..056).

## T. Next-Phase Inputs / Stop

Stop condition met: every closure condition in §22 is satisfied by executed
evidence, all gates green, no frozen surface regressed, release stays
`RELEASE_BLOCKED`. Follow-up work would require separately authorized
OS-MAC, production-authority and power-loss experiments.
